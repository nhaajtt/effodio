//! A moved file is the same file: the row keeps everything it holds and only its place changes.

use effodio_core::kinds::FileKind;
use effodio_core::store::{Seen, Store};
use std::path::{Path, PathBuf};

fn seen(root: &Path, relative: &str, size: u64, modified: f64) -> Seen {
    Seen { path: root.join(relative), root: root.to_path_buf(), kind: FileKind::Image, size, modified }
}

fn store() -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open_with(&folder.path().join("index.db"), None).unwrap();
    (folder, store)
}

fn mark_done(store: &Store) {
    store.db.execute("UPDATE files SET state = 'done', info = '{\"words\":\"read\"}'", []).unwrap();
}

#[test]
fn a_renamed_folder_with_ten_thousand_pictures_is_not_read_again() {
    let (folder, mut store) = store();
    let root = folder.path().join("Photos");
    std::fs::create_dir_all(&root).unwrap();
    let before: Vec<Seen> = (0..10_000)
        .map(|n| seen(&root, &format!("Trip\\IMG_{n}.jpg"), 100_000 + n, 1_700_000_000.0 + n as f64))
        .collect();
    store.reconcile(std::slice::from_ref(&root), &before).unwrap();
    mark_done(&store);
    let ids: i64 = store.db.query_row("SELECT SUM(id) FROM files", [], |r| r.get(0)).unwrap();
    // "Trip" becomes "Italy 2019".
    let after: Vec<Seen> = before
        .iter()
        .map(|s| Seen {
            path: PathBuf::from(s.path.to_string_lossy().replace("\\Trip\\", "\\Italy 2019\\")),
            ..s.clone()
        })
        .collect();
    let started = std::time::Instant::now();
    let (added, changed, removed) = store.reconcile(std::slice::from_ref(&root), &after).unwrap();
    println!("RECONCILE 10000 renamed files in {:.2} s", started.elapsed().as_secs_f64());
    assert_eq!((added, changed, removed), (0, 0, 0));
    let pending: i64 =
        store.db.query_row("SELECT COUNT(*) FROM files WHERE state != 'done'", [], |r| r.get(0)).unwrap();
    assert_eq!(pending, 0, "files of the renamed folder were put back to be read again");
    assert_eq!(store.db.query_row("SELECT SUM(id) FROM files", [], |r| r.get::<_, i64>(0)).unwrap(), ids);
    let on_new_path: i64 =
        store.db.query_row("SELECT COUNT(*) FROM files WHERE path LIKE '%Italy 2019%'", [], |r| r.get(0)).unwrap();
    assert_eq!(on_new_path, 10_000);
}

#[test]
fn a_moved_file_is_found_by_its_new_folder_name() {
    let (folder, mut store) = store();
    let root = folder.path().join("Photos");
    std::fs::create_dir_all(&root).unwrap();
    store.reconcile(std::slice::from_ref(&root), &[seen(&root, "Old\\beach.jpg", 5000, 1.7e9)]).unwrap();
    let file: i64 = store.db.query_row("SELECT id FROM files", [], |r| r.get(0)).unwrap();
    store.db.execute("INSERT INTO segments(id, file, kind, modality) VALUES(1, ?, 'name', 'none')", [file]).unwrap();
    store
        .db
        .execute(
            "INSERT INTO fts(rowid, name, body, original) VALUES(1, ?, '', ?)",
            (effodio_core::text::fold(&effodio_core::store::search_name(&root.join("Old\\beach.jpg"))), "x"),
        )
        .unwrap();
    store.reconcile(std::slice::from_ref(&root), &[seen(&root, "Lisbon\\beach.jpg", 5000, 1.7e9)]).unwrap();
    let hits: i64 = store.db.query_row("SELECT COUNT(*) FROM fts WHERE fts MATCH 'lisbon'", [], |r| r.get(0)).unwrap();
    let stale: i64 = store.db.query_row("SELECT COUNT(*) FROM fts WHERE fts MATCH 'old'", [], |r| r.get(0)).unwrap();
    assert_eq!((hits, stale), (1, 0));
}

#[test]
fn in_any_doubt_the_old_row_goes_and_the_new_one_is_read() {
    let (folder, mut store) = store();
    let root = folder.path().join("Photos");
    std::fs::create_dir_all(&root).unwrap();
    // Two files that are alike in size, time and kind: which went where is not known.
    store
        .reconcile(
            std::slice::from_ref(&root),
            &[seen(&root, "a\\one.jpg", 500, 1.7e9), seen(&root, "a\\two.jpg", 500, 1.7e9)],
        )
        .unwrap();
    mark_done(&store);
    let (added, _, removed) = store
        .reconcile(
            std::slice::from_ref(&root),
            &[seen(&root, "b\\one.jpg", 500, 1.7e9), seen(&root, "b\\two.jpg", 500, 1.7e9)],
        )
        .unwrap();
    assert_eq!((added, removed), (2, 2));
    let pending: i64 =
        store.db.query_row("SELECT COUNT(*) FROM files WHERE state = 'pending'", [], |r| r.get(0)).unwrap();
    assert_eq!(pending, 2);
    // A file that changed is not a moved one.
    let (_, _, removed) =
        store.reconcile(std::slice::from_ref(&root), &[seen(&root, "c\\one.jpg", 501, 1.7e9)]).unwrap();
    assert_eq!(removed, 2);
}

#[test]
fn a_copy_that_stays_beside_the_original_is_not_a_move() {
    let (folder, mut store) = store();
    let root = folder.path().join("Photos");
    std::fs::create_dir_all(&root).unwrap();
    store.reconcile(std::slice::from_ref(&root), &[seen(&root, "x.jpg", 800, 1.7e9)]).unwrap();
    mark_done(&store);
    let (added, _, removed) = store
        .reconcile(
            std::slice::from_ref(&root),
            &[seen(&root, "x.jpg", 800, 1.7e9), seen(&root, "copy\\x.jpg", 800, 1.7e9)],
        )
        .unwrap();
    assert_eq!((added, removed), (1, 0));
}

/// A file goes and a different one of the same size, time and kind appears.
fn swapped(old: (&str, &[u8]), new: (&str, &[u8])) -> (Store, i64, tempfile::TempDir) {
    let (folder, mut store) = store();
    let root = folder.path().join("Docs");
    let time = 1_700_000_000.0;
    let put = |(name, bytes): (&str, &[u8])| {
        std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        std::fs::write(root.join(name), bytes).unwrap();
        Seen { kind: FileKind::Doc, ..seen(&root, name, bytes.len() as u64, time) }
    };
    store.reconcile(std::slice::from_ref(&root), &[put(old)]).unwrap();
    let id: i64 = store.db.query_row("SELECT id FROM files", [], |r| r.get(0)).unwrap();
    mark_done(&store);
    let hash = blake3::hash(old.1).to_hex()[..32].to_string();
    store.db.execute("UPDATE files SET hash = ?", [hash]).unwrap();
    effodio_core::exposed::set(&store.db, id, "x", old.1.len() as u64, time, &[]).unwrap();
    std::fs::remove_file(root.join(old.0)).unwrap();
    store.reconcile(std::slice::from_ref(&root), &[put(new)]).unwrap();
    (store, id, folder)
}

#[test]
fn a_different_file_of_the_same_size_and_time_does_not_inherit_the_words_or_the_clean_mark() {
    for (old, new) in [("a-notes.txt", "b-keys.txt"), ("Old\\notes.txt", "New\\notes.txt")] {
        let (store, _, _folder) = swapped((old, b"garden"), (new, b"secret"));
        let (id, state): (i64, String) =
            store.db.query_row("SELECT id, state FROM files", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(state, "pending", "{new} was never read");
        assert_eq!(effodio_core::exposed::seen_clean(&store.db, id, 6, 1_700_000_000.0), None, "{new}");
    }
}

#[test]
fn a_file_renamed_with_the_same_content_keeps_its_row() {
    for (old, new) in [("a-notes.txt", "b-notes.txt"), ("Old\\notes.txt", "New\\notes.txt")] {
        let (store, id, _folder) = swapped((old, b"garden"), (new, b"garden"));
        let now: (i64, String) =
            store.db.query_row("SELECT id, state FROM files", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(now, (id, "done".to_string()), "{new}");
    }
}

/// A program that saves by deleting and renaming: the watcher gives one path as gone and as seen in one batch.
#[test]
fn a_path_that_is_gone_and_seen_in_one_batch_stays_in_the_index() {
    let (folder, mut store) = store();
    let root = folder.path().join("Docs");
    std::fs::create_dir_all(&root).unwrap();
    store.reconcile(std::slice::from_ref(&root), &[seen(&root, "letter.jpg", 100, 1.7e9)]).unwrap();
    store.watched(&[root.join("letter.jpg")], &[], &[seen(&root, "letter.jpg", 120, 1.7e9 + 50.0)]).unwrap();
    let rows: i64 = store.db.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 1, "the file that was saved again is not in the index any more");
}

#[test]
fn moving_or_deleting_thirty_thousand_files_takes_seconds() {
    let (folder, mut store) = store();
    let root = folder.path().join("Photos");
    std::fs::create_dir_all(&root).unwrap();
    let before: Vec<Seen> =
        (0..30_000).map(|k| seen(&root, &format!("Trip\\IMG_{k}.jpg"), 100_000 + k, 1.7e9 + k as f64)).collect();
    store.reconcile(std::slice::from_ref(&root), &before).unwrap();
    mark_done(&store);
    let after: Vec<Seen> = before
        .iter()
        .map(|s| Seen { path: PathBuf::from(s.path.to_string_lossy().replace("\\Trip\\", "\\Italy\\")), ..s.clone() })
        .collect();
    let started = std::time::Instant::now();
    store.reconcile(std::slice::from_ref(&root), &after).unwrap();
    let renamed = started.elapsed().as_secs_f64();
    let started = std::time::Instant::now();
    store.watched(&[root.join("Italy")], &[], &[]).unwrap();
    let deleted = started.elapsed().as_secs_f64();
    println!("MOVES 30000 files: renamed {renamed:.2} s, deleted {deleted:.2} s");
    assert_eq!(store.db.query_row("SELECT COUNT(*) FROM files", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    // Ten times the aim: a slow test computer is not a fault, a time that grows with the square is.
    assert!(renamed < 30.0 && deleted < 30.0, "renamed {renamed:.2} s, deleted {deleted:.2} s");
}
