//! "Not looked at" is not "clean": a file whose text could not be had (a recording, a picture whose words were not read,
//! a file that cannot be read) is recorded as not known, with the reason, and only "clean" opens a door.

use effodio_core::crawler::{crawl, Root};
use effodio_core::exposed::{self, Looked};
use effodio_core::indexer::{FakeEmbed, Indexer, Options};
use effodio_core::kinds::FileKind;
use effodio_core::rules::Custom;
use effodio_core::store::Store;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn card() -> &'static str {
    // 16 digits that pass the check-digit rule
    "4539 1488 0343 6467"
}

fn index(folder: &Path, store_file: &Path, ocr: bool) -> Store {
    let mut store = Store::open_with(store_file, None).unwrap();
    let roots = vec![Root { path: folder.to_path_buf(), exclude: vec![] }];
    let found = crawl(&roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&[folder.to_path_buf()], &found.files).unwrap();
    let (stop, pause) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut embed = FakeEmbed;
    let options = Options { ocr, ..Default::default() };
    Indexer { store: &mut store, embed: &mut embed, options, stop: &stop, pause: &pause }.run(|_| {}).unwrap();
    store
}

fn looked_at(store: &Store, name: &str) -> Option<Looked> {
    let (id, size, mtime): (i64, i64, f64) = store
        .db
        .query_row("SELECT id, size, mtime FROM files WHERE path LIKE ?", [format!("%{name}")], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    exposed::looked(&store.db, id, size as u64, mtime)
}

fn small_png(path: &Path) {
    // Noise, so that it does not pack down to nothing: pictures under 4 KB are not indexed.
    let mut state = 12345u32;
    image::RgbImage::from_fn(128, 128, |_, _| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        image::Rgb([(state >> 8) as u8, (state >> 16) as u8, (state >> 24) as u8])
    })
    .save(path)
    .unwrap();
}

#[test]
fn a_picture_whose_words_were_not_read_is_not_known_clean() {
    let work = tempfile::tempdir().unwrap();
    let files = work.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    small_png(&files.join("holiday.png"));
    std::fs::write(files.join("plain.txt"), "tomatoes and basil for the garden this summer\n").unwrap();
    std::fs::write(files.join("card.txt"), format!("my visa card {} thanks\n", card())).unwrap();
    let store = index(&files, &work.path().join("index.db"), false);
    assert_eq!(looked_at(&store, "plain.txt"), Some(Looked::Clean));
    assert_eq!(looked_at(&store, "card.txt"), Some(Looked::Found));
    match looked_at(&store, "holiday.png") {
        Some(Looked::Unknown(why)) => assert!(why.contains("words in the picture"), "{why}"),
        other => panic!("a picture whose words were not read is {other:?}"),
    }
}

#[test]
fn a_file_that_cannot_be_read_is_not_known_and_gets_the_reason() {
    let work = tempfile::tempdir().unwrap();
    let files = work.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("broken.docx"), b"this is not a zip file at all").unwrap();
    let store = index(&files, &work.path().join("index.db"), false);
    match looked_at(&store, "broken.docx") {
        Some(Looked::Unknown(why)) => assert!(!why.is_empty()),
        other => panic!("a file that could not be read is {other:?}"),
    }
}

#[test]
fn only_clean_opens_a_door() {
    let work = tempfile::tempdir().unwrap();
    let store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    for id in 1..=3 {
        store
            .db
            .execute(
                "INSERT INTO files(id, path, root, kind, size, mtime, state) VALUES(?, ?, 'r', 'doc', 10, 5.0, 'done')",
                (id, format!("C:\\r\\f{id}.txt")),
            )
            .unwrap();
    }
    exposed::set(&store.db, 1, "C:\\r\\f1.txt", 10, 5.0, &[]).unwrap();
    let found = exposed::scan_pieces(&[format!("visa card {}", card())]);
    assert!(!found.is_empty());
    exposed::set(&store.db, 2, "C:\\r\\f2.txt", 10, 5.0, &found).unwrap();
    exposed::set_unknown(&store.db, 3, 10, 5.0, "the file could not be read").unwrap();
    assert_eq!(exposed::seen_clean(&store.db, 1, 10, 5.0), Some(true));
    assert_eq!(exposed::seen_clean(&store.db, 2, 10, 5.0), Some(false));
    assert_eq!(exposed::seen_clean(&store.db, 3, 10, 5.0), Some(false), "not known opened a door");
    assert_eq!(exposed::looked(&store.db, 4, 10, 5.0), None);
}

#[test]
fn looking_again_at_a_file_that_cannot_be_read_keeps_what_was_known() {
    let work = tempfile::tempdir().unwrap();
    let store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    store
        .db
        .execute("INSERT INTO files(id, path, root, kind, size, mtime, state) VALUES(1, 'C:\\r\\a.txt', 'r', 'doc', 10, 5.0, 'done')", [])
        .unwrap();
    let found = exposed::scan_pieces(&[format!("visa card {}", card())]);
    exposed::set(&store.db, 1, "C:\\r\\a.txt", 10, 5.0, &found).unwrap();
    // Held open by another program: the look again can read nothing, and the file is the same file.
    exposed::set_unknown(&store.db, 1, 10, 5.0, "the file could not be read").unwrap();
    assert_eq!(exposed::looked(&store.db, 1, 10, 5.0), Some(Looked::Found), "the finding was erased");
    // The file changed in the meantime and cannot be read now: what was known is no longer about this file.
    exposed::set_unknown(&store.db, 1, 11, 6.0, "the file could not be read").unwrap();
    assert!(matches!(exposed::looked(&store.db, 1, 11, 6.0), Some(Looked::Unknown(_))));
}

#[test]
fn a_recording_is_not_known_until_what_was_said_is_written_down() {
    assert!(exposed::try_pieces(Path::new("C:\\none\\call.m4a"), FileKind::Audio, None).is_err());
    assert!(exposed::try_pieces(Path::new("C:\\none\\clip.mp4"), FileKind::Video, None).is_err());
    // A picture that was read and holds no words is looked at, and clean.
    assert_eq!(
        exposed::try_pieces(Path::new("C:\\none\\a.png"), FileKind::Image, Some("")).unwrap(),
        Vec::<String>::new()
    );
    assert!(exposed::try_pieces(Path::new("C:\\none\\a.png"), FileKind::Image, None).is_err());
}

#[test]
fn words_said_in_a_recording_are_found_from_the_index_in_order() {
    let work = tempfile::tempdir().unwrap();
    let store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    store
        .db
        .execute("INSERT INTO files(id, path, root, kind, size, mtime, state) VALUES(1, 'C:\\r\\call.m4a', 'r', 'audio', 10, 5.0, 'done')", [])
        .unwrap();
    for (id, loc, text) in [(10, 30.0, "second part"), (11, 0.0, "first part")] {
        store
            .db
            .execute("INSERT INTO segments(id, file, kind, modality, loc, excerpt, late) VALUES(?, 1, 'sound', 'none', ?, ?, 1)", (id, loc, text))
            .unwrap();
        store.db.execute("INSERT INTO fts(rowid, name, body, original) VALUES(?, '', ?, ?)", (id, text, text)).unwrap();
    }
    assert_eq!(exposed::spoken_pieces(&store.db, 1), vec!["first part".to_string(), "second part".to_string()]);
}

#[test]
fn an_index_from_before_gets_the_reason_column() {
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("index.db");
    {
        let store = Store::open_with(&file, None).unwrap();
        store.db.execute_batch("DROP TABLE exposed_seen; CREATE TABLE exposed_seen(file INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE, size INTEGER NOT NULL, mtime REAL NOT NULL);").unwrap();
    }
    let store = Store::open_with(&file, None).unwrap();
    store
        .db
        .execute("INSERT INTO files(id, path, root, kind, size, mtime, state) VALUES(1, 'C:\\r\\a.txt', 'r', 'doc', 10, 5.0, 'done')", [])
        .unwrap();
    exposed::set_unknown(&store.db, 1, 10, 5.0, "why").unwrap();
    assert!(matches!(exposed::looked(&store.db, 1, 10, 5.0), Some(Looked::Unknown(_))));
}
