//! Locking an index that was written in the clear (every index before 0.6), in place, without a moment where the work
//! can be lost.
//!
//! The order of steps, and what a program ended after each one leaves behind (`upgrade` picks up from any of them):
//!
//! 1. `index.db` is plain; its log is folded into it.            Nothing changed.
//! 2. A locked copy is written to `index.db.locking`.            A stray file, locked, deleted at the next start.
//! 3. The copy is opened with the key and compared table by table with the plain file.  Same.
//! 4. `index.db` is renamed to `index.db.plain`.                 No `index.db`: the finished copy takes its place.
//! 5. `index.db.locking` is renamed to `index.db`.               Both exist: the plain one is the one to remove.
//! 6. `index.db.plain` is overwritten with zeros and deleted.    Done.
//!
//! The plain file is only ever removed once the locked one has been read back and matched, so a lost race or a kill
//! never costs the index; at worst the index is read from the person's files again, which is what it is made from.

use crate::store::connect;
use crate::vault::Key;
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PLAIN_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// The steps of the change, for tests that end the program after each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Folded,
    Written,
    Verified,
    PlainSetAside,
    Swapped,
    Scrubbed,
}

pub const STEPS: [Step; 6] =
    [Step::Folded, Step::Written, Step::Verified, Step::PlainSetAside, Step::Swapped, Step::Scrubbed];

/// Test levers: end after a step as if the program had been killed there, pretend the disk has this much room, wait
/// this long for a file that another program has open.
#[derive(Clone, Debug, Default)]
pub struct Hooks {
    pub stop_after: Option<Step>,
    pub free_bytes: Option<u64>,
    pub busy: Option<Duration>,
}

#[derive(Debug)]
pub struct Interrupted(pub Step);

impl std::fmt::Display for Interrupted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "ended after {:?}", self.0)
    }
}

impl std::error::Error for Interrupted {}

fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    file.with_file_name(name)
}

/// Whether `file` is an SQLite file written in the clear.
pub fn is_plain(file: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 16];
    std::fs::File::open(file).and_then(|mut open| open.read_exact(&mut head)).is_ok() && &head == PLAIN_HEADER
}

/// Overwrites a file with zeros, flushes, and deletes it. On a solid-state disk the drive may keep the old blocks
/// where it wrote them first, which no program can reach; the README says so.
pub fn scrub(file: &Path) -> Result<()> {
    let length = match std::fs::metadata(file) {
        Ok(meta) => meta.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    {
        let mut open = std::fs::OpenOptions::new().write(true).open(file)?;
        let zeros = vec![0u8; 1 << 20];
        open.seek(std::io::SeekFrom::Start(0))?;
        let mut left = length;
        while left > 0 {
            let part = left.min(zeros.len() as u64) as usize;
            open.write_all(&zeros[..part])?;
            left -= part as u64;
        }
        open.sync_all()?;
    }
    std::fs::remove_file(file)?;
    Ok(())
}

#[cfg(windows)]
fn free_on_disk(folder: &Path) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut free = 0u64;
    // SAFETY: the pointer is to a local that lives through the call.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free)
}

#[cfg(not(windows))]
fn free_on_disk(_folder: &Path) -> Option<u64> {
    None
}

fn sql_text(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

fn tables(db: &Connection) -> Result<Vec<String>> {
    let mut statement = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

/// Writes a locked copy of the plain file `source` at `target`.
fn write_locked_copy(source: &Path, target: &Path, key: &Key, busy: Duration) -> Result<()> {
    std::fs::remove_file(target).ok();
    let plain = Connection::open(source).with_context(|| format!("can't open {}", source.display()))?;
    plain.busy_timeout(busy)?;
    // Sorting for the new indexes would spill into plain temporary files otherwise.
    plain.execute_batch("PRAGMA temp_store = MEMORY;")?;
    let exported = (|| -> Result<()> {
        plain.execute_batch(&format!("ATTACH DATABASE '{}' AS locked KEY \"{}\";", sql_text(target), key.pragma()))?;
        plain.query_row("SELECT sqlcipher_export('locked')", [], |_| Ok(()))?;
        let version: i64 = plain.query_row("PRAGMA main.user_version", [], |row| row.get(0))?;
        plain.execute_batch(&format!("PRAGMA locked.user_version = {version}; DETACH DATABASE locked;"))?;
        Ok(())
    })();
    drop(plain);
    if let Err(error) = exported {
        scrub(target).ok();
        return Err(error);
    }
    Ok(())
}

/// The locked copy has the same tables and the same number of rows in each as the plain file, and checks out.
fn matches(plain: &Path, locked: &Path, key: &Key) -> Result<()> {
    let before = Connection::open_with_flags(plain, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let after = connect(locked, OpenFlags::SQLITE_OPEN_READ_ONLY, Some(key))?;
    let verdict: String = after.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if verdict != "ok" {
        bail!("the locked copy does not check out: {verdict}");
    }
    let (names, there) = (tables(&before)?, tables(&after)?);
    if names != there {
        bail!("the locked copy has other tables than the file it was made from");
    }
    for name in names {
        let count = |db: &Connection| -> Result<i64> {
            Ok(db.query_row(&format!("SELECT COUNT(*) FROM \"{}\"", name.replace('"', "\"\"")), [], |row| row.get(0))?)
        };
        let (a, b) = (count(&before)?, count(&after)?);
        if a != b {
            bail!("the locked copy has {b} rows in {name} where the file had {a}");
        }
    }
    Ok(())
}

/// Whether `file` opens under `key` and checks out.
pub fn opens_with(file: &Path, key: &Key) -> bool {
    let Ok(db) = connect(file, OpenFlags::SQLITE_OPEN_READ_ONLY, Some(key)) else { return false };
    db.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0)).map(|text| text == "ok").unwrap_or(false)
}

/// The log and shared-memory files that belonged to the plain index must not stay beside the locked one.
fn clear_log(file: &Path) {
    for suffix in ["-wal", "-shm"] {
        scrub(&beside(file, suffix)).ok();
    }
}

/// Finishes or undoes whatever an earlier run left half done.
fn recover(file: &Path, key: &Key) -> Result<()> {
    let (marker, copy) = (beside(file, ".plain"), beside(file, ".locking"));
    if marker.exists() {
        if !file.exists() {
            if copy.exists() && !is_plain(&copy) && opens_with(&copy, key) {
                clear_log(file);
                std::fs::rename(&copy, file)?;
                scrub(&marker)?;
            } else {
                // Only the plain file is left: it is the index again, and the change starts over.
                std::fs::rename(&marker, file)?;
            }
        } else if is_plain(file) || opens_with(file, key) {
            scrub(&marker)?;
        } else {
            bail!(
                "the index can't be opened with this key, and a plain copy of it was set aside at {}",
                marker.display()
            );
        }
    }
    if copy.exists() {
        scrub(&copy)?;
    }
    Ok(())
}

/// Locks a plain index (and any plain copies in `Backups`) under `key`. Does nothing for a file that is locked
/// already or doesn't exist. An error leaves the index as it was, or finished by the next call.
pub fn upgrade(file: &Path, key: &Key) -> Result<()> {
    upgrade_with(file, key, &Hooks::default())
}

fn stop(hooks: &Hooks, step: Step) -> Result<()> {
    if hooks.stop_after == Some(step) {
        return Err(Interrupted(step).into());
    }
    Ok(())
}

/// Whether anything is left to do: a plain index, a half-done change, or a plain copy in `Backups`.
fn needs_work(file: &Path) -> bool {
    if beside(file, ".plain").exists() || beside(file, ".locking").exists() || (file.exists() && is_plain(file)) {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(crate::guard::backups_folder(file)) else { return false };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        name.ends_with(".locking") || (name.ends_with(".db") && is_plain(&entry.path()))
    })
}

/// Held while one program locks the index: the window and its helpers start together and each opens the index, but only
/// one may do the change. The file names the program that holds it; one left by a program that was ended is taken over.
struct Hold(PathBuf);

impl Drop for Hold {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a handle is opened, asked once, and closed.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let running = GetExitCodeProcess(handle, &mut code).is_ok() && code == 259;
        let _ = CloseHandle(handle);
        running
    }
}

#[cfg(not(windows))]
fn alive(_pid: u32) -> bool {
    true
}

fn hold(file: &Path) -> Result<Hold> {
    let path = beside(file, ".upgrading");
    let started = std::time::Instant::now();
    loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut open) => {
                let _ = write!(open, "{}", std::process::id());
                return Ok(Hold(path));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let owner: Option<u32> = std::fs::read_to_string(&path).ok().and_then(|text| text.trim().parse().ok());
                let young = std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .map(|t| t.elapsed().unwrap_or_default() < Duration::from_secs(5))
                    .unwrap_or(true);
                let gone = match owner {
                    Some(pid) => pid != std::process::id() && !alive(pid),
                    None => !young,
                };
                if gone {
                    std::fs::remove_file(&path).ok();
                    continue;
                }
                if started.elapsed() > Duration::from_secs(1800) {
                    bail!("another part of Effodio has been locking the index for over half an hour");
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub fn upgrade_with(file: &Path, key: &Key, hooks: &Hooks) -> Result<()> {
    if !needs_work(file) {
        return Ok(());
    }
    let _hold = hold(file)?;
    recover(file, key)?;
    lock_copies(file, key, hooks)?;
    if !file.exists() || !is_plain(file) {
        return Ok(());
    }
    let busy = hooks.busy.unwrap_or(Duration::from_secs(10));
    let folder = file.parent().unwrap_or(Path::new("."));
    let (marker, copy) = (beside(file, ".plain"), beside(file, ".locking"));

    // 1. Fold the log into the file. A program that has the index open keeps this from finishing.
    {
        let plain = Connection::open(file)?;
        plain.busy_timeout(busy)?;
        let (blocked, _, _): (i64, i64, i64) = plain
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        if blocked != 0 {
            bail!("the index is in use by another program, so it was not locked yet; it will be tried again at the next start");
        }
    }
    stop(hooks, Step::Folded)?;

    // 2. Room for the copy first: it is about as big as the file, and the plain one stays until the copy is proven.
    let size = std::fs::metadata(file)?.len();
    let need = size + size / 4 + (16 << 20);
    if let Some(free) = hooks.free_bytes.or_else(|| free_on_disk(folder)) {
        if free < need {
            bail!(
                "there is not enough room on the disk to lock the index: {} MB are needed and {} MB are free. Nothing was changed.",
                need >> 20,
                free >> 20
            );
        }
    }
    write_locked_copy(file, &copy, key, busy).context("couldn't write the locked copy of the index")?;
    stop(hooks, Step::Written)?;

    // 3.
    if let Err(error) = matches(file, &copy, key) {
        scrub(&copy).ok();
        return Err(error.context("the locked copy of the index was not used"));
    }
    stop(hooks, Step::Verified)?;

    // 4 and 5.
    std::fs::rename(file, &marker).context("couldn't set the plain index aside; another program may have it open")?;
    // Somebody wrote to the index between the check and now: their work is in the plain file's log, which the locked
    // copy doesn't have. Back to the plain file; the next start does it all again.
    if std::fs::metadata(beside(file, "-wal")).map(|meta| meta.len() > 0).unwrap_or(false) {
        std::fs::rename(&marker, file)?;
        scrub(&copy).ok();
        bail!("the index changed while it was being locked; it will be tried again at the next start");
    }
    stop(hooks, Step::PlainSetAside)?;
    clear_log(file);
    std::fs::rename(&copy, file)?;
    stop(hooks, Step::Swapped)?;

    // 6.
    scrub(&marker)?;
    stop(hooks, Step::Scrubbed)?;
    Ok(())
}

/// Plain copies from before (`Backups/index-N.db`) are locked the same way; one that can't be read is deleted, since
/// a copy that can't be opened is no copy and still holds the person's content in the clear.
fn lock_copies(file: &Path, key: &Key, hooks: &Hooks) -> Result<()> {
    let folder = crate::guard::backups_folder(file);
    let Ok(entries) = std::fs::read_dir(&folder) else { return Ok(()) };
    let busy = hooks.busy.unwrap_or(Duration::from_secs(10));
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".locking") {
            scrub(&path)?;
            continue;
        }
        if !name.ends_with(".db") || !is_plain(&path) {
            continue;
        }
        let copy = beside(&path, ".locking");
        let done = write_locked_copy(&path, &copy, key, busy).and_then(|_| matches(&path, &copy, key));
        match done {
            Ok(()) => {
                std::fs::rename(&copy, &path).map_err(|error| anyhow!("{error}"))?;
            }
            Err(_) => {
                scrub(&copy).ok();
                scrub(&path)?;
            }
        }
        for suffix in ["-wal", "-shm"] {
            scrub(&beside(&path, suffix)).ok();
        }
    }
    Ok(())
}

const LOCKED_MARK: &[u8; 5] = b"EFFC1";
const PICTURE_FOLDERS: [&str; 4] = ["thumbs", "faces", "pages", "frames"];
/// Folders whose files are handed to another program as plain files for a while (speech to listen to, a prompt to
/// answer from). Anything left in them by a program that was ended is removed at the next start.
const HANDOFF_FOLDERS: [&str; 3] = ["speech", "answers", "work"];

fn is_locked_file(file: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 5];
    std::fs::File::open(file).and_then(|mut open| open.read_exact(&mut head)).is_ok() && &head == LOCKED_MARK
}

/// Cleans the cache of anything that shows the person's content in the clear:
/// - pictures made before the vault (thumbnails, face crops, pages, frames) are removed, once; they are made again as
///   they are needed, and then locked;
/// - files left in the hand-off folders by a program that was ended, if older than `age`;
/// - a settings copy left by the estimate, a sample picture from an earlier session.
///
/// Returns how many files were removed.
pub fn sweep_cache(cache: &Path, age: Duration) -> usize {
    let mut removed = 0;
    let old = |file: &Path| {
        std::fs::metadata(file)
            .and_then(|m| m.modified())
            .map(|t| t.elapsed().unwrap_or_default() >= age)
            .unwrap_or(true)
    };
    let mark = cache.join(".locked-1");
    if !mark.exists() {
        for folder in PICTURE_FOLDERS {
            if let Ok(entries) = std::fs::read_dir(cache.join(folder)) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() && !is_locked_file(&path) && scrub(&path).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
        if cache.exists() {
            std::fs::write(&mark, b"").ok();
        }
    }
    for folder in HANDOFF_FOLDERS.iter().map(|name| cache.join(name)).chain([cache.join("examples")]) {
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && old(&path) && scrub(&path).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(cache) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if name.starts_with("estimate-") && name.ends_with(".json") && old(&path) && scrub(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}
