//! An index made by the released 0.5.0 (tests/data/index-0.5.0.db: seven generated files, read with the real model)
//! opens and works with this code: nothing is lost, nothing is read again, and it can be searched by words and by the
//! vectors it holds.

use effodio_core::guard;
use effodio_core::query;
use effodio_core::search::{Searcher, Settings};
use effodio_core::store::Store;

/// What 0.5.0 wrote as the source of its vectors.
const SOURCE_0_5_0: &str = "embeddinggemma-2@bfcd298762cc/q8_0/v1";

fn copy_of_the_old_index(folder: &std::path::Path) -> std::path::PathBuf {
    let file = folder.join("index.db");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/index-0.5.0.db"), &file).unwrap();
    file
}

#[test]
fn the_index_of_the_released_version_opens_and_keeps_its_data() {
    let folder = tempfile::tempdir().unwrap();
    let file = copy_of_the_old_index(folder.path());
    let (store, recovery) = guard::open_guarded(&file).unwrap();
    assert!(recovery.is_none());
    let counts = store.counts().unwrap();
    assert_eq!((counts.files, counts.pending, counts.failed, counts.segments, counts.vectors), (7, 0, 0, 14, 7));
    // The same model: nothing is emptied.
    assert!(!store.claim_vector_source(SOURCE_0_5_0).unwrap());
    assert_eq!(store.counts().unwrap().vectors, 7);
    let hits: i64 =
        store.db.query_row("SELECT COUNT(*) FROM fts WHERE fts MATCH 'plumbing'", [], |r| r.get(0)).unwrap();
    assert_eq!(hits, 2);
}

#[test]
fn the_old_vectors_still_answer_searches() {
    let folder = tempfile::tempdir().unwrap();
    let file = copy_of_the_old_index(folder.path());
    let mut searcher = Searcher::new(Store::open(&file).unwrap(), true).unwrap();
    let words = query::parse("plumbing", 2_000_000_000.0);
    let hits = searcher.search(&words, None, None, None, &Settings::default()).unwrap();
    assert!(hits.iter().any(|hit| hit.path.ends_with("Northwind-Plumbing.txt")), "{hits:?}");
    // A stored vector as the query finds its own file first.
    let segment: i64 = searcher
        .store
        .db
        .query_row("SELECT id FROM segments WHERE vec IS NOT NULL AND file = (SELECT id FROM files WHERE path LIKE '%Denver.md')", [], |r| r.get(0))
        .unwrap();
    let vector = searcher.vector_of(segment).unwrap().unwrap();
    let hits = searcher
        .search(&query::parse("", 0.0), Some(&vector), None, None, &Settings { floor: 0.0, ..Settings::default() })
        .unwrap();
    assert!(hits[0].path.ends_with("Denver.md"), "{:?}", hits.first().map(|h| &h.path));
}

#[test]
fn another_model_empties_the_old_index_in_one_step_and_keeps_the_files_to_read_again() {
    let folder = tempfile::tempdir().unwrap();
    let file = copy_of_the_old_index(folder.path());
    let store = Store::open(&file).unwrap();
    assert!(store.claim_vector_source("another-model/v2").unwrap());
    let counts = store.counts().unwrap();
    assert_eq!((counts.files, counts.pending, counts.segments), (7, 7, 0));
}
