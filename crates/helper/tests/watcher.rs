//! A file moved while the app runs reaches the helper as the watcher gives it: the old path gone, the new one seen,
//! one path at a time, in no order. The row of the moved file keeps what it holds, the names given by hand above all.

use effodio_core::config::Config;
use effodio_core::crawler::crawl;
use effodio_core::store::Store;
use effodio_core::vault::Key;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

struct Home {
    folder: tempfile::TempDir,
}

const FACES: &str = "
CREATE TABLE IF NOT EXISTS people(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, created REAL NOT NULL);
CREATE TABLE IF NOT EXISTS faces(
    id INTEGER PRIMARY KEY, file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL, score REAL NOT NULL, vec BLOB NOT NULL,
    person INTEGER REFERENCES people(id) ON DELETE SET NULL, fixed INTEGER NOT NULL DEFAULT 0);
";

impl Home {
    fn new() -> Home {
        let folder = tempfile::tempdir().unwrap();
        let home = Home { folder };
        std::fs::create_dir_all(home.root()).unwrap();
        std::fs::create_dir_all(home.folder.path().join("state")).unwrap();
        let config = format!("{{\"roots\":[{{\"path\":{}}}]}}", serde_json::to_string(&home.root()).unwrap());
        std::fs::write(home.config(), config).unwrap();
        home
    }
    fn root(&self) -> PathBuf {
        self.folder.path().join("Photos")
    }
    fn config(&self) -> PathBuf {
        self.folder.path().join("config.json")
    }
    fn db(&self) -> PathBuf {
        self.folder.path().join("index.db")
    }
    fn store(&self) -> Store {
        Store::open_with(&self.db(), Some(&Key::from_bytes([5u8; 32]))).unwrap()
    }
    /// A picture of its own bytes (size and time as given).
    fn picture(&self, relative: &str, size: usize, seconds: u64) -> PathBuf {
        let path = relative.split('/').fold(self.root(), |path, part| path.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![7u8; size]).unwrap();
        stamp(&path, seconds);
        path
    }
    /// What the first full walk would have left: every file known, read, and named by hand where `named`.
    fn index(&self, named: &[&Path]) {
        let config = Config::read_from(&self.config()).unwrap();
        let found = crawl(&config.roots, &config.rules, &AtomicBool::new(false));
        let mut store = self.store();
        store.reconcile(&config.root_paths(), &found.files).unwrap();
        store.db.execute("UPDATE files SET state = 'done', info = '{\"words\":\"read\"}'", []).unwrap();
        // Every file that was read has its fingerprint.
        for file in &found.files {
            let hash = effodio_core::indexer::full_hash(&file.path).unwrap();
            let path = file.path.to_string_lossy();
            store.db.execute("UPDATE files SET hash = ? WHERE path = ?", [hash.as_str(), &path]).unwrap();
        }
        store.db.execute_batch(FACES).unwrap();
        store.db.execute("INSERT INTO people(name, created) VALUES('Ana', 1)", []).unwrap();
        for path in named {
            let file: i64 = store
                .db
                .query_row("SELECT id FROM files WHERE path = ?", [path.to_string_lossy()], |row| row.get(0))
                .unwrap();
            store
                .db
                .execute(
                    "INSERT INTO faces(file, x, y, w, h, score, vec, person, fixed) VALUES(?, 0, 0, 1, 1, 1, x'00', 1, 1)",
                    [file],
                )
                .unwrap();
        }
    }
    /// The helper as the app starts it for the watcher. It may fail afterwards, loading a model that is not here
    /// when something is left to read: what is asked is what it did to the index before.
    fn watcher_says(&self, paths: &[&Path]) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_effodio-helper"));
        command.arg("touch").arg("--key-stdin").arg("--db").arg(self.db()).arg("--config").arg(self.config());
        command.args(paths).arg("--detached").env("EFFODIO_HOME", self.folder.path().join("state"));
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let hex: String = [5u8; 32].iter().map(|byte| format!("{byte:02x}")).collect();
        writeln!(child.stdin.take().unwrap(), "{hex}").unwrap();
        let output = child.wait_with_output().unwrap();
        println!(
            "helper touch: {} | {} | {}",
            output.status,
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    /// (path, state, named by hand) of every row.
    fn rows(&self) -> Vec<(String, String, i64)> {
        let store = self.store();
        let mut select = store
            .db
            .prepare(
                "SELECT path, state, (SELECT COUNT(*) FROM faces WHERE faces.file = files.id AND fixed = 1)
                 FROM files ORDER BY path",
            )
            .unwrap();
        select.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().map(Result::unwrap).collect()
    }
}

fn stamp(path: &Path, seconds: u64) {
    let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
}

fn name_of(home: &Home, path: &Path) -> String {
    path.strip_prefix(home.root()).unwrap().to_string_lossy().into_owned()
}

#[test]
fn a_name_given_by_hand_survives_a_file_moved_while_the_app_runs() {
    let home = Home::new();
    let old = home.picture("2020/IMG_1.jpg", 9000, 1_700_000_000);
    home.index(&[&old]);
    let new = home.root().join("Family").join("IMG_1.jpg");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    home.watcher_says(&[&old, &new]);
    let rows = home.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (name_of(&home, Path::new(&rows[0].0)), rows[0].1.as_str(), rows[0].2),
        ("Family\\IMG_1.jpg".into(), "done", 1)
    );
    // The same, the other way round: the new path comes first.
    let back = home.root().join("Back.jpg");
    std::fs::rename(&new, &back).unwrap();
    home.watcher_says(&[&back, &new]);
    let rows = home.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].1.as_str(), rows[0].2), ("done", 1), "{rows:?}");
}

#[test]
fn a_folder_of_ten_renamed_while_the_app_runs_keeps_every_row() {
    let home = Home::new();
    let mut old = Vec::new();
    for n in 0..10 {
        old.push(home.picture(&format!("Trip/IMG_{n}.jpg"), 9000 + n, 1_700_000_000 + n as u64));
    }
    home.index(&[&old[0], &old[7]]);
    let from = home.root().join("Trip");
    let to = home.root().join("Italy 2019");
    std::fs::rename(&from, &to).unwrap();
    home.watcher_says(&[&from, &to]);
    let rows = home.rows();
    assert_eq!(rows.len(), 10, "{rows:?}");
    assert!(rows.iter().all(|row| row.0.contains("Italy 2019") && row.1 == "done"), "read again: {rows:?}");
    assert_eq!(rows.iter().map(|row| row.2).sum::<i64>(), 2, "names given by hand: {rows:?}");
}

#[test]
fn a_move_that_reaches_the_watcher_in_two_rounds_is_still_a_move() {
    let home = Home::new();
    let old = home.picture("Phone/IMG_1.jpg", 9000, 1_700_000_000);
    home.index(&[&old]);
    // Round one: the copy to another place is seen, the original is still there.
    let copy = home.picture("Backup/IMG_1.jpg", 9000, 1_700_000_000);
    home.watcher_says(&[&copy]);
    assert_eq!(home.rows().len(), 2, "{:?}", home.rows());
    // Round two, later: the original is deleted.
    std::fs::remove_file(&old).unwrap();
    home.watcher_says(&[&old]);
    let rows = home.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (name_of(&home, Path::new(&rows[0].0)), rows[0].1.as_str(), rows[0].2),
        ("Backup\\IMG_1.jpg".into(), "done", 1)
    );
}

#[test]
fn two_identical_copies_moved_while_the_app_runs_are_not_guessed() {
    let home = Home::new();
    let one = home.picture("a/one.jpg", 9000, 1_700_000_000);
    let two = home.picture("a/two.jpg", 9000, 1_700_000_000);
    home.index(&[&one, &two]);
    let (new_one, new_two) = (home.root().join("b").join("one.jpg"), home.root().join("b").join("two.jpg"));
    std::fs::create_dir_all(new_one.parent().unwrap()).unwrap();
    std::fs::rename(&one, &new_one).unwrap();
    std::fs::rename(&two, &new_two).unwrap();
    home.watcher_says(&[&one, &two, &new_one, &new_two]);
    let rows = home.rows();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|row| row.0.contains("\\b\\") && row.1 == "pending" && row.2 == 0), "guessed: {rows:?}");
}
