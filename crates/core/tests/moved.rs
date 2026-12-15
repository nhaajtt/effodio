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
