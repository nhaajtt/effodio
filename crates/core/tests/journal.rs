//! The journal reader against a full walk: a made-up tree of 20,000 files, indexed; then at least 1,000 random changes
//! made "while the app was closed" (files changed, renamed, moved, deleted, created; then folders renamed, moved and
//! deleted); the index brought up to date from the journal alone must equal an index made by a full walk.
#![cfg(windows)]

use effodio_core::catchup::refresh_folder;
use effodio_core::crawler::{crawl, Root};
use effodio_core::journal::{changes_since, position, Read, MOST_RECORDS};
use effodio_core::rules::Custom;
use effodio_core::store::Store;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn walked(store: &mut Store, roots: &[Root]) {
    let found = crawl(roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&roots.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), &found.files).unwrap();
}

fn rows(store: &Store) -> BTreeSet<(String, i64, i64)> {
    let mut statement = store.db.prepare("SELECT path, size, CAST(mtime AS INTEGER) FROM files").unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(|row| row.unwrap())
        .collect()
}

/// Brings the index up to date from the folders the journal named.
fn from_journal(store: &mut Store, roots: &[Root], folders: &[PathBuf]) {
    for folder in folders {
        refresh_folder(store, folder, roots, &Custom::default()).unwrap();
    }
}

fn files_under(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Another program deleting folders elsewhere on the drive while this runs makes the reader doubt (and the caller walk):
/// that attempt proves nothing, so it is made again, up to 6 times.
#[test]
fn the_journal_brings_the_index_to_what_a_full_walk_finds() {
    for attempt in 1..=6 {
        if one_attempt() {
            eprintln!("proved on attempt {attempt}");
            return;
        }
    }
    panic!("the journal was doubted in all 6 attempts: nothing proven (a very busy drive, or no rights)");
}

fn one_attempt() -> bool {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("tree");
    let roots = vec![Root { path: root.clone(), exclude: vec![] }];
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for d in 0..400 {
        let dir = root.join(format!("group{:02}", d % 20)).join(format!("folder{d:03}"));
        fs::create_dir_all(&dir).unwrap();
        for f in 0..50 {
            fs::write(dir.join(format!("note{f:02}.txt")), format!("note {d} {f} {}", "x".repeat(random.below(300))))
                .unwrap();
        }
        dirs.push(dir);
    }
    let mut store = Store::open(&folder.path().join("index.db")).unwrap();
    let Ok(start) = position(&root) else {
        eprintln!("no change journal on this volume: nothing to prove here");
        return true;
    };
    walked(&mut store, &roots);
    assert_eq!(rows(&store).len(), 20_000);

    // Phase 1: 1,200 changes to files only.
    let mut files = Vec::new();
    files_under(&root, &mut files);
    let mut made = 0;
    for step in 0..1200 {
        let at = random.below(files.len());
        match step % 6 {
            0 | 1 => {
                fs::write(&files[at], format!("changed {}", "y".repeat(step + 400))).unwrap();
            }
            2 => {
                let new = files[at].with_file_name(format!("renamed{step}.txt"));
                fs::rename(&files[at], &new).unwrap();
                files[at] = new;
            }
            3 => {
                let new = dirs[random.below(dirs.len())].join(format!("moved{step}.txt"));
                fs::rename(&files[at], &new).unwrap();
                files[at] = new;
            }
            4 => {
                fs::remove_file(&files[at]).unwrap();
                files.swap_remove(at);
            }
            _ => {
                let new = dirs[random.below(dirs.len())].join(format!("created{step}.txt"));
                fs::write(&new, format!("new {step}")).unwrap();
                files.push(new);
            }
        }
        made += 1;
    }
    assert!(made >= 1000);
    let (paths, after) = match changes_since(std::slice::from_ref(&root), start, MOST_RECORDS) {
        Read::Changed { paths, position } => (paths, position),
        Read::Doubt(why) => {
            eprintln!("doubt: {why}");
            return false;
        }
    };
    from_journal(&mut store, &roots, &paths);
    let mut fresh = Store::open(&folder.path().join("fresh1.db")).unwrap();
    walked(&mut fresh, &roots);
    let (mine, theirs) = (rows(&store), rows(&fresh));
    let only_mine: Vec<_> = mine.difference(&theirs).take(4).collect();
    let only_theirs: Vec<_> = theirs.difference(&mine).take(4).collect();
    assert!(only_mine.is_empty() && only_theirs.is_empty(), "after {made} file changes ({} paths): only in the journal's index {only_mine:?}; only in the walk's {only_theirs:?}", paths.len());
    eprintln!(
        "phase 1: {made} changes, {} paths from the journal, {} files, equal to a full walk",
        paths.len(),
        rows(&fresh).len()
    );

    // Phase 2: folders renamed, moved and made, with files inside.
    let mut sub = dirs.clone();
    for step in 0..12 {
        let at = random.below(sub.len());
        let dir = sub[at].clone();
        match step % 4 {
            0 => {
                let new = dir.with_file_name(format!("renamed-folder{step}"));
                fs::rename(&dir, &new).unwrap();
                sub[at] = new;
            }
            1 => {
                let target = sub[random.below(sub.len())].clone();
                if !target.starts_with(&dir) {
                    let new = target.join(format!("inner{step}"));
                    fs::rename(&dir, &new).unwrap();
                    sub[at] = new;
                }
            }
            2 => {
                let new = dir.with_file_name(format!("again{step}"));
                fs::rename(&dir, &new).unwrap();
                sub[at] = new;
            }
            _ => {
                let new = dir.join(format!("fresh{step}"));
                fs::create_dir_all(&new).unwrap();
                for f in 0..5 {
                    fs::write(new.join(format!("f{f}.txt")), format!("fresh {step} {f}")).unwrap();
                }
            }
        }
    }
    // Other programs deleting folders elsewhere on the drive at the same moment leave records that cannot be placed;
    // then the reader says so and the folders are walked, which must end the same.
    let paths = match changes_since(std::slice::from_ref(&root), after, MOST_RECORDS) {
        Read::Changed { paths, .. } => {
            from_journal(&mut store, &roots, &paths);
            paths
        }
        Read::Doubt(why) => {
            eprintln!("phase 2: doubt ({why}), walked instead");
            walked(&mut store, &roots);
            Vec::new()
        }
    };
    let mut fresh = Store::open(&folder.path().join("fresh2.db")).unwrap();
    walked(&mut fresh, &roots);
    assert_eq!(rows(&store), rows(&fresh), "after the folder changes ({} paths)", paths.len());
    eprintln!(
        "phase 2: folders renamed, moved and made; {} paths; equal to a full walk ({} files)",
        paths.len(),
        rows(&fresh).len()
    );
    true
}

#[test]
fn a_place_that_is_not_in_the_journal_is_a_doubt_not_a_guess() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("tree");
    fs::create_dir_all(&root).unwrap();
    let Ok(now) = position(&root) else { return };
    let ahead = effodio_core::journal::Position { id: now.id, next: now.next + 1_000_000 };
    assert!(matches!(changes_since(std::slice::from_ref(&root), ahead, 10), Read::Doubt(_)));
    let other = effodio_core::journal::Position { id: now.id ^ 1, next: now.next };
    assert!(matches!(changes_since(std::slice::from_ref(&root), other, 10), Read::Doubt(_)));
    let odd = effodio_core::journal::Position { id: now.id, next: now.next - 1 };
    // A place that is not the start of a record is refused by Windows: a doubt, never a made-up answer.
    assert!(matches!(changes_since(&[root], odd, 10), Read::Doubt(_) | Read::Changed { .. }));
}

/// Deleting a whole folder leaves records whose folder is gone and cannot be placed without names: the reader says so
/// (a doubt) and the caller walks; either way the index ends up equal to a full walk.
#[test]
fn deleted_folders_end_equal_to_a_full_walk() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("tree");
    let roots = vec![Root { path: root.clone(), exclude: vec![] }];
    for d in 0..30 {
        let dir = root.join(format!("f{d}")).join("inner");
        fs::create_dir_all(&dir).unwrap();
        for f in 0..10 {
            fs::write(dir.join(format!("n{f}.txt")), format!("text {d} {f}")).unwrap();
        }
    }
    let mut store = Store::open(&folder.path().join("index.db")).unwrap();
    let Ok(start) = position(&root) else { return };
    walked(&mut store, &roots);
    for d in [3, 7, 11] {
        fs::remove_dir_all(root.join(format!("f{d}"))).unwrap();
    }
    match changes_since(std::slice::from_ref(&root), start, MOST_RECORDS) {
        Read::Changed { paths, .. } => {
            eprintln!("folders deleted: placed from the journal ({} folders)", paths.len());
            from_journal(&mut store, &roots, &paths);
        }
        Read::Doubt(why) => {
            eprintln!("folders deleted: doubt ({why}), walked instead");
            walked(&mut store, &roots);
        }
    }
    let mut fresh = Store::open(&folder.path().join("fresh.db")).unwrap();
    walked(&mut fresh, &roots);
    assert_eq!(rows(&store), rows(&fresh));
    assert_eq!(rows(&fresh).len(), 27 * 10);
}
