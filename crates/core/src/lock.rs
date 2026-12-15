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

/// Whether `file` looks like an index locked with a key: not an SQLite file in the clear, whole pages, and a first
/// sixteen bytes that are random (a lock's salt) rather than zeros or words. A program that holds no key can tell this
/// much, and must not take such a file for a damaged one.
pub fn looks_locked(file: &Path) -> bool {
    use std::io::Read;
    let length = std::fs::metadata(file).map(|meta| meta.len()).unwrap_or(0);
    let mut head = [0u8; 16];
    let readable = std::fs::File::open(file).and_then(|mut open| open.read_exact(&mut head)).is_ok();
    let distinct = head.iter().collect::<std::collections::HashSet<_>>().len();
    readable && &head != PLAIN_HEADER && length >= 4096 && length.is_multiple_of(4096) && distinct >= 11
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
        let quoted = name.replace('"', "\"\"");
        let count = |db: &Connection| -> Result<i64> {
            Ok(db.query_row(&format!("SELECT COUNT(*) FROM \"{quoted}\""), [], |row| row.get(0))?)
        };
        let (a, b) = (count(&before)?, count(&after)?);
        if a != b {
            bail!("the locked copy has {b} rows in {name} where the file had {a}");
        }
        // The numbers of the rows are part of the content: word rows are joined to segments by them. (The word index's
        // own blocks are skipped: they are numbered by the index, not by the person's files.)
        if name.starts_with("fts_data") || name.starts_with("fts_idx") {
            continue;
        }
        let sum = |db: &Connection| -> Option<(i64, i64)> {
            db.query_row(
                &format!("SELECT COALESCE(SUM(rowid), 0), COALESCE(SUM(rowid * rowid % 1000003), 0) FROM \"{quoted}\""),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok()
        };
        // A table without a rowid has nothing to compare.
        if let (Some(a), Some(b)) = (sum(&before), sum(&after)) {
            if a != b {
                bail!("the locked copy numbers the rows of {name} differently from the file it was made from");
            }
        }
    }
    Ok(())
}

/// How an index file stands to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The first page reads: the key is the right one (the file may still be damaged further in).
    Fits,
    /// The file looks whole but nothing in it, and in no backup, opens with this key: it is another key's index.
    Wrong,
    /// The file is cut, zeroed, or its key is proven by a backup: it is damaged.
    Damaged,
}

fn schema_reads(file: &Path, key: &Key) -> Option<bool> {
    let db = connect(file, OpenFlags::SQLITE_OPEN_READ_ONLY, Some(key)).ok()?;
    match db.query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get::<_, i64>(0)) {
        Ok(_) => Some(true),
        Err(rusqlite::Error::SqliteFailure(error, _))
            if matches!(error.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt) =>
        {
            Some(false)
        }
        // Busy, no room, no rights: no verdict, and no reason to call it wrong.
        Err(_) => None,
    }
}

/// Tells a wrong key from a damaged file. A locked file shows nothing without its key, so: the first page reads (the
/// key is right); else a file that is cut, not whole pages, or zeroed is damaged; else a copy in `Backups` that this key
/// opens proves the key and so the damage; else the key is the wrong one. Used to decide before anything is moved.
pub fn fit(file: &Path, key: &Key) -> Fit {
    // An index from before the lock is not another key's: it is locked next.
    if is_plain(file) {
        return Fit::Fits;
    }
    match schema_reads(file, key) {
        Some(true) | None => return Fit::Fits,
        Some(false) => {}
    }
    use std::io::Read;
    let length = std::fs::metadata(file).map(|meta| meta.len()).unwrap_or(0);
    let mut head = [0u8; 16];
    let readable = std::fs::File::open(file).and_then(|mut open| open.read_exact(&mut head)).is_ok();
    if !readable || length < 4096 || !length.is_multiple_of(4096) || head.iter().all(|byte| *byte == 0) {
        return Fit::Damaged;
    }
    let proven = std::fs::read_dir(crate::guard::backups_folder(file)).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("index-") && name.ends_with(".db") && schema_reads(&entry.path(), key) == Some(true)
        })
    });
    if proven {
        Fit::Damaged
    } else {
        Fit::Wrong
    }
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

/// How many plain copies of the index are still in `Backups`: they hold the person's content in the clear until they
/// are locked, which is tried again at every start. Settings, Privacy says so while it is above zero.
pub fn plain_copies_left(file: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(crate::guard::backups_folder(file)) else { return 0 };
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".db.plain") || (name.ends_with(".db") && is_plain(&entry.path()))
        })
        .count()
}

/// Whether anything is left to do: a plain index, a half-done change, or a plain copy in `Backups`.
fn needs_work(file: &Path) -> bool {
    if beside(file, ".plain").exists() || beside(file, ".locking").exists() || (file.exists() && is_plain(file)) {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(crate::guard::backups_folder(file)) else { return false };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        name.ends_with(".locking") || name.ends_with(".db.plain") || (name.ends_with(".db") && is_plain(&entry.path()))
    })
}

/// Held while one program locks the index: the window and its helpers start together and each opens the index, but only
/// one may do the change. It is an operating system file lock, which Windows releases the moment the holder ends for
/// any reason, so a crash can never leave it held and a number that another program has since been given cannot fool it.
/// The file is in the person's temporary folder, named after the index, so nothing but the index stays in its folder.
struct Hold(std::fs::File);

impl Drop for Hold {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn hold_file(file: &Path) -> PathBuf {
    // FNV-1a over the path: the same name in every program of the same build, with no new dependency.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in file.to_string_lossy().to_lowercase().bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    std::env::temp_dir().join(format!("effodio-lock-{hash:016x}"))
}

/// Whether another program is locking this index right now: the window says "Locking your index" while it is.
pub fn being_locked(file: &Path) -> bool {
    let Ok(open) = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(hold_file(file)) else {
        return false;
    };
    match open.try_lock() {
        Ok(()) => {
            let _ = open.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(_) => false,
    }
}

/// For tests: takes the lock as a locking program would, and gives it back when dropped.
pub fn hold_for_test(file: &Path) -> impl Drop {
    hold(file).expect("the lock can be taken")
}

fn hold(file: &Path) -> Result<Hold> {
    let open = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(hold_file(file))?;
    let started = std::time::Instant::now();
    loop {
        match open.try_lock() {
            Ok(()) => return Ok(Hold(open)),
            Err(std::fs::TryLockError::WouldBlock) => {
                if started.elapsed() > Duration::from_secs(1800) {
                    bail!("another part of Effodio has been locking the index for over half an hour");
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

pub fn upgrade_with(file: &Path, key: &Key, hooks: &Hooks) -> Result<()> {
    if !needs_work(file) {
        return Ok(());
    }
    let _hold = hold(file)?;
    recover(file, key)?;
    // The index first: it is what the person searches. The copies after, and nothing about them can undo it.
    if file.exists() && is_plain(file) {
        lock_main(file, key, hooks)?;
    }
    lock_copies(file, key, hooks)
}

fn lock_main(file: &Path, key: &Key, hooks: &Hooks) -> Result<()> {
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
    check_room(folder, std::fs::metadata(file)?.len(), hooks)?;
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

fn check_room(folder: &Path, size: u64, hooks: &Hooks) -> Result<()> {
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
    Ok(())
}

/// Whether the plain file opens and checks out as it is: only a copy that fails this is no copy.
fn plain_is_sound(file: &Path) -> bool {
    let Ok(db) = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return false };
    db.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0)).map(|text| text == "ok").unwrap_or(false)
}

/// Locks one plain copy with the steps of the main file: locked copy written and read back, the plain one set aside,
/// the locked one put in its place, the plain one overwritten with zeros and deleted (a rename over it would leave its
/// blocks as they were).
fn lock_one(path: &Path, key: &Key, hooks: &Hooks) -> Result<()> {
    let busy = hooks.busy.unwrap_or(Duration::from_secs(10));
    let (copy, aside) = (beside(path, ".locking"), beside(path, ".plain"));
    check_room(path.parent().unwrap_or(Path::new(".")), std::fs::metadata(path)?.len(), hooks)?;
    write_locked_copy(path, &copy, key, busy)?;
    if let Err(error) = matches(path, &copy, key) {
        scrub(&copy).ok();
        return Err(error);
    }
    if let Err(error) = std::fs::rename(path, &aside) {
        scrub(&copy).ok();
        return Err(anyhow!("couldn't set the plain copy aside: {error}"));
    }
    std::fs::rename(&copy, path)?;
    scrub(&aside)?;
    Ok(())
}

/// Plain copies from before (`Backups/index-N.db`) are locked the same way. A copy is deleted only when it does not
/// open or fails its own check: that is no copy and still holds content in the clear. Any other trouble (no room, a
/// file another program holds) keeps it as it is, goes on to the next, and is tried again at the next start;
/// `plain_copies_left` says how many are waiting so that Settings can tell the person.
fn lock_copies(file: &Path, key: &Key, hooks: &Hooks) -> Result<()> {
    let folder = crate::guard::backups_folder(file);
    let Ok(entries) = std::fs::read_dir(&folder) else { return Ok(()) };
    let mut first: Option<anyhow::Error> = None; // only the first trouble is kept, for a debugger
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".locking") || name.ends_with(".db.plain") {
            // A leftover of an earlier try. A plain `.plain` leftover is only removed when its copy stands again.
            let base = folder.join(name.trim_end_matches(".locking").trim_end_matches(".plain"));
            if name.ends_with(".db.plain") && !base.exists() {
                std::fs::rename(&path, &base).ok();
            } else {
                scrub(&path).ok();
            }
            continue;
        }
        if !name.ends_with(".db") || !is_plain(&path) {
            continue;
        }
        let done = if plain_is_sound(&path) { lock_one(&path, key, hooks) } else { scrub(&path) };
        for suffix in ["-wal", "-shm"] {
            scrub(&beside(&path, suffix)).ok();
        }
        if let Err(error) = done {
            first.get_or_insert(error.context(format!("{name} stays as it is and is tried again at the next start")));
        }
    }
    // Not an error for the caller: the index is locked and usable. What is left is counted and tried again.
    drop(first);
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
