//! The index file looked after: checked when it is opened for long work, copied now and then (three generations), and
//! put back from a copy when it is found damaged. The index only holds what was read from the person's files, so the
//! worst outcome is reading them again; the damaged file is kept beside the copies rather than deleted.

use crate::store::{connect, Store};
use crate::vault::{self, Key};
use anyhow::{bail, Context, Result};
use rusqlite::{ErrorCode, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How many older copies are kept besides the newest.
const GENERATIONS: usize = 3;

/// What was done about a damaged index, in words for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    pub message: String,
    /// Where the damaged file was put.
    pub damaged: PathBuf,
    /// The copy that was put back, if there was a good one.
    pub restored_from: Option<PathBuf>,
}

pub fn backups_folder(file: &Path) -> PathBuf {
    file.parent().unwrap_or(Path::new(".")).join("Backups")
}

fn copy_path(file: &Path, generation: usize) -> PathBuf {
    backups_folder(file).join(format!("index-{generation}.db"))
}

/// `Ok(true)` for a sound file, `Ok(false)` when the file is damaged, an error when it can't be judged (it is busy, or
/// can't be read): that is no reason to replace it.
fn sound(file: &Path, key: Option<&Key>) -> Result<bool> {
    let opened = connect(file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX, key);
    let db = match opened {
        Ok(db) => db,
        Err(error) => match error.downcast_ref::<rusqlite::Error>() {
            Some(rusqlite::Error::SqliteFailure(inner, _)) if is_damage(inner.code) => return Ok(false),
            _ => return Err(error),
        },
    };
    db.busy_timeout(Duration::from_secs(10))?;
    let answer: rusqlite::Result<String> = db.query_row("PRAGMA quick_check(1)", [], |row| row.get(0));
    match answer {
        Ok(text) => Ok(text == "ok"),
        Err(rusqlite::Error::SqliteFailure(error, _)) if is_damage(error.code) => Ok(false),
        Err(error) => Err(error).with_context(|| format!("can't check {}", file.display())),
    }
}

fn is_damage(code: ErrorCode) -> bool {
    matches!(code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
}

fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    file.with_file_name(name)
}

/// Opens the index for long work. A damaged file is replaced by the newest sound copy, or by a new empty index when
/// there is none; the damaged one is kept. A file that doesn't exist yet is simply created.
pub fn open_guarded(file: &Path) -> Result<(Store, Option<Recovery>)> {
    open_guarded_with(file, vault::current().as_ref())
}

pub fn open_guarded_with(file: &Path, key: Option<&Key>) -> Result<(Store, Option<Recovery>)> {
    if let Some(key) = key {
        // A plain index from before is locked before anything judges it: under a key it would look damaged.
        crate::lock::upgrade(file, key)?;
    }
    // A locked index met by a program that holds no key is not a damaged index: nothing is moved or replaced.
    if key.is_none() && file.exists() && crate::lock::looks_locked(file) {
        bail!("the index is locked with a key and this program holds none, so it was left as it is");
    }
    if !file.exists() || sound(file, key)? {
        return Ok((Store::open_with(file, key)?, None));
    }
    if let Some(key) = key {
        // A key that is not this index's would look like damage and move the index aside: it is told apart first.
        if crate::lock::fit(file, key) == crate::lock::Fit::Wrong {
            return Err(vault::Lost::WrongKey.into());
        }
    }
    let folder = backups_folder(file);
    std::fs::create_dir_all(&folder)?;
    // Two programs may find it at the same moment: one repairs, the other asks to try again.
    let lock = folder.join("repair.lock");
    if let Ok(age) = std::fs::metadata(&lock).and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default()) {
        if age < Duration::from_secs(120) {
            bail!("the index is being repaired by another part of Effodio; try again in a moment");
        }
        std::fs::remove_file(&lock).ok();
    }
    std::fs::OpenOptions::new().write(true).create_new(true).open(&lock).context("can't start repairing the index")?;
    let result = repair(file, &folder, key);
    std::fs::remove_file(&lock).ok();
    let recovery = result?;
    Ok((Store::open_with(file, key)?, Some(recovery)))
}

fn repair(file: &Path, folder: &Path, key: Option<&Key>) -> Result<Recovery> {
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let damaged = folder.join(format!("damaged-{stamp}.db"));
    std::fs::rename(file, &damaged)?;
    // Its log and shared-memory files belong to it, and must not be applied to another file.
    for suffix in ["-wal", "-shm"] {
        let old = beside(file, suffix);
        if old.exists() {
            std::fs::rename(&old, beside(&damaged, suffix)).or_else(|_| std::fs::remove_file(&old))?;
        }
    }
    for generation in 1..=GENERATIONS {
        let copy = copy_path(file, generation);
        if copy.exists() && sound(&copy, key).unwrap_or(false) {
            let temporary = beside(file, ".restoring");
            std::fs::copy(&copy, &temporary)?;
            std::fs::rename(&temporary, file)?;
            let date = std::fs::metadata(&copy).and_then(|m| m.modified()).ok();
            return Ok(Recovery {
                message: format!(
                    "The index file was damaged. Effodio put back its copy from {}; files that changed since are read again. The damaged file is kept in {}.",
                    date.map(describe).unwrap_or_else(|| "an earlier day".into()),
                    folder.display()
                ),
                damaged,
                restored_from: Some(copy),
            });
        }
    }
    Ok(Recovery {
        message: format!(
            "The index file was damaged and no good copy was found, so Effodio started a new index and reads your files again. The damaged file is kept in {}.",
            folder.display()
        ),
        damaged,
        restored_from: None,
    })
}

fn describe(time: SystemTime) -> String {
    let days = time.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 { month_part + 3 } else { month_part - 9 };
    let year = year_of_era + era * 400 + (month <= 2) as i64;
    format!("{year}-{month:02}-{day:02}")
}

/// Copies the index with SQLite's own backup, if the newest copy is older than `every` (or there is none), and keeps
/// the last three. The new copy is checked before it takes its place; a failed one changes nothing. Returns whether a
/// copy was made. Safe while the index is being written to.
pub fn backup_if_due(file: &Path, every: Duration) -> Result<bool> {
    backup_if_due_with(file, every, vault::current().as_ref())
}

pub fn backup_if_due_with(file: &Path, every: Duration, key: Option<&Key>) -> Result<bool> {
    let newest = copy_path(file, 1);
    let fresh = std::fs::metadata(&newest)
        .and_then(|m| m.modified())
        .map(|time| time.elapsed().unwrap_or_default() < every)
        .unwrap_or(false);
    if fresh || !file.exists() {
        return Ok(false);
    }
    let folder = backups_folder(file);
    std::fs::create_dir_all(&folder)?;
    let temporary = folder.join("index-new.tmp");
    std::fs::remove_file(&temporary).ok();
    {
        let source = connect(file, OpenFlags::SQLITE_OPEN_READ_ONLY, key)?;
        source.busy_timeout(Duration::from_secs(10))?;
        // The copy is locked by the same key, page for page: it never exists in the clear.
        let mut target = connect(&temporary, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE, key)?;
        let backup = rusqlite::backup::Backup::new(&source, &mut target)?;
        backup.run_to_completion(256, Duration::from_millis(5), None)?;
    }
    if !sound(&temporary, key)? {
        std::fs::remove_file(&temporary).ok();
        bail!("the copy of the index did not check out, so the earlier copies were kept");
    }
    for generation in (1..GENERATIONS).rev() {
        let older = copy_path(file, generation);
        if older.exists() {
            std::fs::rename(&older, copy_path(file, generation + 1))?;
        }
    }
    std::fs::rename(&temporary, newest)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::FileKind;
    use crate::store::Seen;

    fn index_with(file: &Path, count: usize) {
        let mut store = Store::open(file).unwrap();
        let seen: Vec<Seen> = (0..count)
            .map(|n| Seen {
                path: format!("C:\\lib\\f{n}.txt").into(),
                root: "C:\\lib".into(),
                kind: FileKind::Doc,
                size: 10 + n as u64,
                modified: 1_000_000.0,
            })
            .collect();
        store.reconcile(&[], &seen).unwrap();
        store.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    }

    fn files(file: &Path) -> i64 {
        Store::open(file).unwrap().db.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_sound_index_opens_untouched_and_is_copied_once_a_day() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("index.db");
        index_with(&file, 5);
        let (store, recovery) = open_guarded(&file).unwrap();
        drop(store);
        assert_eq!(recovery, None);
        assert!(backup_if_due(&file, Duration::from_secs(86_400)).unwrap());
        assert!(!backup_if_due(&file, Duration::from_secs(86_400)).unwrap());
        assert_eq!(files(&copy_path(&file, 1)), 5);
    }

    #[test]
    fn three_generations_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("index.db");
        for round in 1..=5 {
            index_with(&file, round);
            assert!(backup_if_due(&file, Duration::ZERO).unwrap());
        }
        assert_eq!((files(&copy_path(&file, 1)), files(&copy_path(&file, 2)), files(&copy_path(&file, 3))), (5, 4, 3));
        assert!(!copy_path(&file, 4).exists());
    }

    #[test]
    fn a_damaged_index_is_put_back_from_a_copy() {
        for damage in ["header", "middle"] {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("index.db");
            index_with(&file, 400);
            assert!(backup_if_due(&file, Duration::ZERO).unwrap());
            index_with(&file, 450);
            let mut bytes = std::fs::read(&file).unwrap();
            match damage {
                "header" => bytes[..64].fill(0x5a),
                _ => {
                    let at = (bytes.len() / 2) & !4095;
                    bytes[at..at + 4096].fill(0xff);
                }
            }
            std::fs::write(&file, &bytes).unwrap();
            let (store, recovery) = open_guarded(&file).unwrap();
            let recovery = recovery.unwrap_or_else(|| panic!("{damage}: damage not found"));
            assert_eq!(store.db.query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0)).unwrap(), 400);
            assert_eq!(recovery.restored_from, Some(copy_path(&file, 1)));
            assert!(recovery.damaged.exists());
            assert!(recovery.message.starts_with("The index file was damaged. Effodio put back its copy from 20"));
        }
    }

    #[test]
    fn without_a_copy_a_new_index_starts_and_the_damaged_file_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("index.db");
        index_with(&file, 10);
        std::fs::write(&file, b"this is not a database at all, but it is long enough to be taken for one").unwrap();
        let (store, recovery) = open_guarded(&file).unwrap();
        let recovery = recovery.unwrap();
        assert_eq!(store.db.query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(recovery.restored_from, None);
        assert!(recovery.message.contains("no good copy"));
        assert!(recovery.damaged.exists());
    }

    #[test]
    fn a_damaged_copy_is_not_put_back() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("index.db");
        index_with(&file, 20);
        assert!(backup_if_due(&file, Duration::ZERO).unwrap());
        index_with(&file, 30);
        assert!(backup_if_due(&file, Duration::ZERO).unwrap());
        // The newest copy is damaged too: the one before it is used.
        std::fs::write(copy_path(&file, 1), b"damaged damaged damaged damaged damaged damaged damaged damaged!!!!")
            .unwrap();
        std::fs::write(&file, b"also damaged, also damaged, also damaged, also damaged, also damaged!!!!").unwrap();
        let (store, recovery) = open_guarded(&file).unwrap();
        assert_eq!(store.db.query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
        assert_eq!(recovery.unwrap().restored_from, Some(copy_path(&file, 2)));
    }
}
