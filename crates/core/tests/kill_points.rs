//! A program that writes the index and is ended at any moment (a crash, a power cut, Task Manager) leaves an index that
//! checks out, with every file either whole or still waiting: never half read, never rows without their words.

use effodio_core::guard;
use effodio_core::indexer::FakeEmbed;
use effodio_core::kinds::{FileKind, Modality, SegmentKind};
use effodio_core::store::{Seen, Segment, Store};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const FILES: usize = 40_000;

/// The child: reads waiting files into the index as fast as it can, until it is killed.
#[test]
fn child_writer() {
    let Some(file) = std::env::var_os("EFFODIO_KILL_CHILD") else { return };
    let mut store = Store::open(Path::new(&file)).unwrap();
    loop {
        let batch = store.waiting("pending", 8).unwrap();
        if batch.is_empty() {
            return;
        }
        for row in batch {
            let mut segments = vec![Segment::new(SegmentKind::Name, Modality::None)];
            for part in 0..3 {
                let mut segment = Segment::new(SegmentKind::Chunk, Modality::Text);
                let text = format!("harbour tide table {} part {part}", row.id);
                segment.loc = Some(part as f64 + 1.0);
                segment.vector = Some(FakeEmbed::vector(&text));
                segment.excerpt = Some(text.clone());
                segment.text = Some(text);
                segments.push(segment);
            }
            store
                .save(row.id, &format!("file {}", row.id), &segments, &Default::default(), "done", 0, None, true)
                .unwrap();
        }
    }
}

fn check(file: &Path) -> (i64, i64) {
    let (store, recovery) = guard::open_guarded(file).unwrap();
    assert!(recovery.is_none(), "the index did not check out after the program was ended");
    let one = |sql: &str| -> i64 { store.db.query_row(sql, [], |row| row.get(0)).unwrap() };
    // Whole files have all their segments and their words; waiting files have none.
    assert_eq!(one("SELECT COUNT(*) FROM files WHERE state = 'done' AND (SELECT COUNT(*) FROM segments WHERE file = files.id) != 4"), 0);
    assert_eq!(one("SELECT COUNT(*) FROM files WHERE state != 'done' AND EXISTS (SELECT 1 FROM segments WHERE file = files.id)"), 0);
    assert_eq!(one("SELECT COUNT(*) FROM fts"), one("SELECT COUNT(*) FROM segments"));
    assert_eq!(one("SELECT COUNT(*) FROM segments WHERE file NOT IN (SELECT id FROM files)"), 0);
    (one("SELECT COUNT(*) FROM files WHERE state = 'done'"), one("SELECT COUNT(*) FROM files"))
}

#[test]
fn ending_the_writer_at_any_moment_leaves_a_sound_index() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("index.db");
    {
        let mut store = Store::open(&file).unwrap();
        let seen: Vec<Seen> = (0..FILES)
            .map(|n| Seen {
                path: format!("C:\\lib\\f{n}.txt").into(),
                root: "C:\\lib".into(),
                kind: FileKind::Doc,
                size: 10 + n as u64,
                modified: 1_000_000.0,
            })
            .collect();
        store.reconcile(&[], &seen).unwrap();
    }
    let mut last = 0;
    for (round, wait) in [40u64, 90, 15, 160, 60, 25, 220, 5].into_iter().enumerate() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["child_writer", "--exact", "--nocapture", "--test-threads=1"])
            .env("EFFODIO_KILL_CHILD", &file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(wait + 150));
        child.kill().unwrap();
        child.wait().unwrap();
        let (done, files) = check(&file);
        assert_eq!(files as usize, FILES);
        assert!(done >= last, "round {round}: files went back from {last} to {done}");
        last = done;
    }
    assert!(
        last > 0 && last < FILES as i64,
        "the writer was ended before it did anything, or after it was done: {last}"
    );
    // Let it finish: everything that was waiting is read, once.
    let finished = Command::new(std::env::current_exe().unwrap())
        .args(["child_writer", "--exact", "--nocapture", "--test-threads=1"])
        .env("EFFODIO_KILL_CHILD", &file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(finished.success());
    assert_eq!(check(&file), (FILES as i64, FILES as i64));
}
