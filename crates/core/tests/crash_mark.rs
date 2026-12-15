//! A file that kills the helper must not stop the index for good: what runs in the helper process leaves a mark before
//! it starts on a file, and a run that finds the mark of a run that died settles that file as "could not be read" and
//! goes on. The helper is stood in for by a copy of this test program that is ended in the middle of a file.

use effodio_core::crawler::{crawl, Root};
use effodio_core::indexer::{Embed, FakeEmbed, Indexer, Options};
use effodio_core::readers::Picture;
use effodio_core::rules::Custom;
use effodio_core::store::Store;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// The size of the pictures that end the process, as a decoder that crashes on a hostile file would.
const BOMB_SIDE: usize = 50;

struct Planted(FakeEmbed);

impl Embed for Planted {
    fn texts(&mut self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        self.0.texts(texts)
    }
    fn image(&mut self, picture: &Picture, budget: usize) -> anyhow::Result<Vec<f32>> {
        if picture.width == BOMB_SIDE {
            std::process::abort();
        }
        self.0.image(picture, budget)
    }
    fn audio(&mut self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        self.0.audio(samples)
    }
}

fn noise(path: &Path, side: usize, seed: u64) {
    let mut state = seed | 1;
    let bytes: Vec<u8> = (0..side * side * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    image::RgbImage::from_raw(side as u32, side as u32, bytes).unwrap().save(path).unwrap();
}

/// What the helper's `index` does with a folder, in the child run of this program.
#[test]
fn child_run() {
    let Some(work) = std::env::var_os("EFFODIO_CRASH_CHILD").map(PathBuf::from) else { return };
    let mut store = Store::open_with(&work.join("index.db"), None).unwrap();
    let roots = vec![Root { path: work.join("files"), exclude: vec![] }];
    let found = crawl(&roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&[work.join("files")], &found.files).unwrap();
    let (stop, pause) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut embed = Planted(FakeEmbed);
    let options = Options { ocr: false, exposed: false, ..Options::default() };
    let mut indexer = Indexer { store: &mut store, embed: &mut embed, options, stop: &stop, pause: &pause };
    indexer.run(|_| {}).unwrap();
}

fn run_child(work: &Path) -> bool {
    Command::new(std::env::current_exe().unwrap())
        .args(["child_run", "--exact", "--test-threads=1"])
        .env("EFFODIO_CRASH_CHILD", work)
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn files_after_two_files_that_kill_the_helper_are_indexed() {
    let work = tempfile::tempdir().unwrap();
    let files = work.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    // The two that end the process are the smallest, so every other file waits behind them.
    noise(&files.join("bomb-one.png"), BOMB_SIDE, 11);
    noise(&files.join("bomb-two.png"), BOMB_SIDE, 12);
    for n in 0..6u64 {
        noise(&files.join(format!("fine-{n}.png")), 60, 100 + n);
    }
    assert!(!run_child(work.path()), "the first run was not ended by the first file");
    assert!(!run_child(work.path()), "the second run was not ended by the second file");
    assert!(run_child(work.path()), "the third run did not get past the two files that ended the others");
    let store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    let state = |pattern: &str| -> Vec<(String, Option<String>)> {
        let mut select = store.db.prepare("SELECT state, error FROM files WHERE path LIKE ? ORDER BY path").unwrap();
        select.query_map([pattern], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
    };
    let fine = state("%fine-%");
    assert_eq!(fine.len(), 6);
    assert!(fine.iter().all(|(state, _)| state == "done"), "files behind the two were not indexed: {fine:?}");
    let bombs = state("%bomb-%");
    assert_eq!(bombs.len(), 2);
    for (state, error) in &bombs {
        let error = error.clone().unwrap_or_default();
        assert_eq!(state, "failed");
        assert!(error.starts_with("Effodio stopped while it was reading this file"), "reason in plain words: {error}");
    }
    // "Try them again" does not send them into the same fault: they wait until the file changes.
    assert_eq!(store.retry_failed().unwrap(), 0);
    assert_eq!(state("%bomb-%").len(), 2);
    assert!(state("%bomb-%").iter().all(|(state, _)| state == "failed"));
}

#[test]
fn marks_of_faces_and_speech_are_found_once_and_kept_apart() {
    let work = tempfile::tempdir().unwrap();
    let store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    store.start_extra("faces", &[3, 4, 5]).unwrap();
    store.start_extra("speech", &[9]).unwrap();
    store.done_extra("faces", &[4]).unwrap();
    assert_eq!(store.take_extra("faces").unwrap(), vec![3, 5]);
    assert!(store.take_extra("faces").unwrap().is_empty(), "a mark is found once");
    assert_eq!(store.take_extra("speech").unwrap(), vec![9]);
}
