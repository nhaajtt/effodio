//! The list of assistants and the judging of paths, without any server in between.

use effodio_core::assistants::{self, Assistant, Denied, Guard};
use std::fs;
use std::path::{Path, PathBuf};

/// A made-up profile, so that the folders of these tests (made under the real temporary folder, which is inside the real
/// AppData) are judged like ordinary folders of a person. Set once, before any test reads the environment.
fn profile() -> PathBuf {
    static ONCE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let profile = root.join("Users").join("Anna Müller");
        fs::create_dir_all(profile.join("AppData").join("Local").join("Effodio")).unwrap();
        fs::create_dir_all(profile.join("AppData").join("Roaming")).unwrap();
        std::env::set_var("USERPROFILE", &profile);
        std::env::set_var("LOCALAPPDATA", profile.join("AppData").join("Local"));
        std::env::set_var("APPDATA", profile.join("AppData").join("Roaming"));
        std::env::set_var("EFFODIO_HOME", profile.join("AppData").join("Local").join("Effodio"));
        profile
    })
    .clone()
}

fn given(folder: &std::path::Path, days_left: i64) -> Assistant {
    let now = assistants::now_secs() as i64;
    Assistant {
        id: "abcd0123".into(),
        name: "test".into(),
        secret_hash: assistants::hash_secret("the secret"),
        folders: vec![assistants::plain(&fs::canonicalize(folder).unwrap())],
        expires: (now + days_left * 86400) as u64,
        enabled: true,
        created: now as u64,
        per_minute: 30,
    }
}

#[test]
fn only_the_right_secret_fits_and_the_hash_is_not_the_secret() {
    let folder = tempfile::tempdir().unwrap();
    let a = given(folder.path(), 1);
    assert!(assistants::secret_fits(&a, "the secret"));
    assert!(!assistants::secret_fits(&a, "the secreT"));
    assert!(!assistants::secret_fits(&a, ""));
    assert!(!a.secret_hash.contains("the secret"));
}

#[test]
fn an_assistant_that_is_off_or_ended_is_not_usable() {
    let folder = tempfile::tempdir().unwrap();
    let mut a = given(folder.path(), 1);
    let now = assistants::now_secs();
    assert!(assistants::usable(&a, now));
    assert!(!assistants::usable(&a, a.expires), "the end date is the end");
    assert!(!assistants::usable(&a, a.expires + 1));
    a.enabled = false;
    assert!(!assistants::usable(&a, now));
}

#[test]
fn nothing_wide_is_offered_and_an_assistant_needs_folders_a_name_and_an_end() {
    profile();
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    assert!(assistants::add(home.path(), "x", &[], 30, 30).is_err(), "there is no everything");
    assert!(assistants::add(home.path(), "", &[folder.path().into()], 30, 30).is_err());
    assert!(assistants::add(home.path(), "x", &[folder.path().into()], 0, 30).is_err());
    assert!(assistants::add(home.path(), "x", &[folder.path().into()], 4000, 30).is_err());
    assert!(assistants::add(home.path(), "x", &["C:\\".into()], 30, 30).is_err(), "a whole drive is not a subject");
    assert!(assistants::add(home.path(), "x", &["C:\\Windows".into()], 30, 30).is_err());
    assert!(assistants::add(home.path(), "x", &[profile()], 30, 30).is_err(), "the whole profile is not a subject");
    assert!(assistants::add(home.path(), "x", &[folder.path().join("missing")], 30, 30).is_err());
    let (a, secret) = assistants::add(home.path(), "Reader", &[folder.path().into()], 30, 30).unwrap();
    assert!(assistants::secret_fits(&a, &secret));
    // Only the hash is on disk.
    let on_disk = fs::read(home.path().join("assistants.json")).unwrap();
    assert!(!String::from_utf8_lossy(&on_disk).contains(&secret));
    // Off, on, removed.
    assert!(assistants::set(home.path(), &a.id, Some(false)).unwrap());
    assert!(!assistants::load(home.path()).unwrap()[0].enabled);
    assert!(assistants::set(home.path(), &a.id, None).unwrap());
    assert!(assistants::load(home.path()).unwrap().is_empty());
}

#[test]
fn a_path_inside_the_folder_is_judged_by_its_real_name_and_everything_else_is_the_same_refusal() {
    profile();
    let work = tempfile::tempdir().unwrap();
    let (a, b) = (work.path().join("a"), work.path().join("ab"));
    fs::create_dir_all(a.join("sub")).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join("sub").join("one.txt"), "one").unwrap();
    fs::write(b.join("two.txt"), "two").unwrap();
    let assistant = given(&a, 1);
    let inside = a.join("sub").join("one.txt");
    assert!(assistants::judge(&inside.to_string_lossy(), &assistant, false).is_ok());
    // A folder whose name only starts the same is another folder.
    assert_eq!(assistants::judge(&b.join("two.txt").to_string_lossy(), &assistant, false), Err(Denied));
    // `..` is refused even where it would lead back inside.
    assert_eq!(
        assistants::judge(&a.join("sub").join("..").join("sub").join("one.txt").to_string_lossy(), &assistant, false),
        Err(Denied)
    );
    // Missing, a folder asked for as a file, a file asked for as a folder.
    assert_eq!(assistants::judge(&a.join("none.txt").to_string_lossy(), &assistant, false), Err(Denied));
    assert_eq!(assistants::judge(&a.join("sub").to_string_lossy(), &assistant, false), Err(Denied));
    assert_eq!(assistants::judge(&inside.to_string_lossy(), &assistant, true), Err(Denied));
    assert!(assistants::judge(&a.join("sub").to_string_lossy(), &assistant, true).is_ok());
    // Forms that are not ordinary paths.
    for bad in [
        "",
        "one.txt",
        "..\\a\\sub\\one.txt",
        "\\\\?\\C:\\x",
        "\\\\.\\C:\\x",
        "\\\\server\\share\\x",
        "C:one.txt",
        "C:\\a\\x.txt:stream",
        "C:\\a\\CON",
        "C:\\a\\nul.txt",
        "C:\\a\\*.txt",
        "C:\\a\\x\0y",
    ] {
        assert!(assistants::ordinary(bad).is_none(), "{bad:?}");
    }
    // A hard link to a file outside is not given from inside.
    let link = a.join("hard.txt");
    fs::hard_link(b.join("two.txt"), &link).unwrap();
    assert_eq!(assistants::judge(&link.to_string_lossy(), &assistant, false), Err(Denied));
    // A grant whose folder was replaced by a junction to another place gives nothing.
    let moved = work.path().join("a-moved");
    fs::rename(&a, &moved).unwrap();
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&a).arg(&b).output().unwrap();
    assert!(made.status.success());
    assert_eq!(assistants::judge(&b.join("two.txt").to_string_lossy(), &assistant, false), Err(Denied));
    assert_eq!(assistants::judge(&a.join("two.txt").to_string_lossy(), &assistant, false), Err(Denied));
}

fn empty_log() -> rusqlite::Connection {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(assistants::SCHEMA).unwrap();
    db
}

#[test]
fn the_rate_is_limited_by_the_assistant_not_by_its_name_or_the_log() {
    let db = empty_log();
    assert!((0..3).all(|_| assistants::take_turn(&db, "one", 3)));
    assert!(!assistants::take_turn(&db, "one", 3));
    // Emptying the log gives nothing back, and another assistant has its own count.
    assistants::clear_log(&db).unwrap();
    assert!(!assistants::take_turn(&db, "one", 3));
    assert!(assistants::take_turn(&db, "two", 3));
    // A minute later the first one is let in again.
    db.execute("UPDATE assistant_rate SET at = at - 61", []).unwrap();
    assert!(assistants::take_turn(&db, "one", 3));
    // The clock was set back an hour: what was counted before does not hold it back for an hour.
    db.execute("UPDATE assistant_rate SET at = at + 3600", []).unwrap();
    assert!((0..3).all(|_| assistants::take_turn(&db, "one", 3)));
    // Without its count nothing is given.
    db.execute_batch("DROP TABLE assistant_rate").unwrap();
    assert!(!assistants::take_turn(&db, "three", 3));
}

#[test]
fn requests_turned_away_do_not_push_out_what_was_given() {
    let db = empty_log();
    let given = vec!["C:\\Docs\\diary.txt".to_string()];
    for _ in 0..600 {
        assistants::log(&db, "Reader", "read", "diary", &given, "").unwrap();
    }
    for _ in 0..assistants::LOG_KEEP + 10 {
        assistants::log_turned_away(&db, "Reader", "read", assistants::TOO_MANY).unwrap();
    }
    let count = |what: &str| -> i64 { db.query_row(what, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT COUNT(*) FROM assistant_log WHERE files LIKE '%diary%'"), 600);
    assert_eq!(count("SELECT COUNT(*) FROM assistant_log"), 601);
}

fn anna() -> Guard {
    Guard {
        profile: vec!["c:\\users\\anna müller".into()],
        closed: vec![
            "c:\\windows".into(),
            "c:\\program files".into(),
            "c:\\program files (x86)".into(),
            "c:\\programdata".into(),
            "c:\\users\\anna müller\\appdata".into(),
        ],
        own: vec!["c:\\users\\anna müller\\appdata\\local\\effodio".into()],
    }
}

#[test]
fn folders_wider_than_the_profile_or_holding_secrets_are_refused_with_a_sentence() {
    let guard = anna();
    for bad in [
        "C:\\",
        "D:\\",
        "C:\\Users",
        "C:\\Users\\Anna Müller",
        "c:\\users\\anna müller\\",
        "C:\\ProgramData",
        "C:\\ProgramData\\Some Program",
        "C:\\Program Files",
        "C:\\Program Files\\App",
        "C:\\Program Files (x86)\\App",
        "C:\\Windows",
        "C:\\Windows\\System32",
        "C:\\Users\\Anna Müller\\AppData",
        "C:\\Users\\Anna Müller\\AppData\\Local\\Google\\Chrome\\User Data",
        "C:\\Users\\Anna Müller\\AppData\\Local\\Effodio",
        "C:\\Users\\Anna Müller\\AppData\\Local\\Effodio\\Models",
        "C:\\Users\\Anna Müller\\.ssh",
        "C:\\Users\\Anna Müller\\Documents\\.aws",
        "C:\\Users\\Anna Müller\\.gnupg",
        "C:\\Users\\Anna Müller\\.kube",
        "D:\\Backup\\KeePass",
        "\\\\UNC\\server\\share",
        "\\\\UNC\\server\\share\\Documents",
    ] {
        let reason = guard.refusal(Path::new(bad));
        assert!(reason.is_some(), "{bad} must be refused");
        assert!(reason.unwrap().len() > 30, "a refusal says why in a sentence");
    }
    assert_eq!(guard.refusal(Path::new("\\\\UNC\\server\\share\\x")), Some(assistants::A_SHARE));
}

#[test]
fn an_honest_persons_ordinary_folders_are_given() {
    let guard = anna();
    for good in [
        "C:\\Users\\Anna Müller\\Documents",
        "C:\\Users\\Anna Müller\\Documents\\Steuer 2025 & Rechnungen",
        "C:\\Users\\Anna Müller\\OneDrive - Müller GmbH\\Dokumente",
        "C:\\Users\\Anna Müller\\Dropbox",
        "C:\\Users\\Anna Müller\\Desktop\\Bewerbung",
        "D:\\Projekte\\Köln",
        "E:\\Fotos\\Urlaub Österreich",
        "C:\\Data",
        "C:\\Users\\Bob\\Documents",
        "C:\\Program Files Backup\\Notes",
        "C:\\Windows Notes",
    ] {
        assert_eq!(guard.refusal(Path::new(good)), None, "{good} must be given");
    }
    // The same on real folders, judged by the real environment of a made-up profile.
    let me = profile();
    let documents = me.join("Documents").join("Rechnungen Müller & Söhne");
    fs::create_dir_all(&documents).unwrap();
    let one_drive = me.join("OneDrive - Müller GmbH");
    fs::create_dir_all(&one_drive).unwrap();
    for folder in [&documents, &one_drive] {
        assert!(assistants::grantable(folder).is_ok(), "{}", folder.display());
    }
    // A folder inside AppData, and the profile itself, are not.
    assert!(assistants::grantable(&me.join("AppData").join("Local")).is_err());
    assert!(assistants::grantable(&me).is_err());
}

#[test]
fn a_folder_that_became_too_wide_gives_nothing_at_the_next_request() {
    let me = profile();
    let folder = me.join("Documents").join("Shared");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("note.txt"), "note").unwrap();
    let assistant = given(&folder, 1);
    let file = folder.join("note.txt").to_string_lossy().into_owned();
    assert!(assistants::judge(&file, &assistant, false).is_ok());
    // The same folder now stands where the guard says "closed" (as if it were moved into AppData, or a new rule came).
    let mut guard = Guard::current();
    guard.closed.push(assistants::plain(&fs::canonicalize(&folder).unwrap()).to_lowercase());
    assert_eq!(assistants::judge_with(&file, &assistant, false, &guard), Err(Denied));
    assert!(assistants::hold(&file, &assistant, &guard).is_err());
}

#[test]
fn the_log_keeps_a_month_and_the_newest_lines_and_cannot_be_written_without_its_table() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    assert!(
        assistants::log(&db, "a", "read", "x", &[], "").is_err(),
        "no table: the record fails, so nothing may be given"
    );
    db.execute_batch(assistants::SCHEMA).unwrap();
    let count = || -> i64 { db.query_row("SELECT COUNT(*) FROM assistant_log", [], |r| r.get(0)).unwrap() };
    db.execute_batch("BEGIN").unwrap();
    for n in 0..(assistants::LOG_KEEP + 500) {
        assistants::log(&db, "a", "read", &format!("n{n}"), &[], "").unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(count(), assistants::LOG_KEEP + 500, "lines of the last month stay, however many");
    // A month later the oldest go, and the newest stay.
    db.execute("UPDATE assistant_log SET at = at - ?", [assistants::LOG_AGE + 60.0]).unwrap();
    for n in 0..10 {
        assistants::log(&db, "a", "read", &format!("later{n}"), &[], "").unwrap();
    }
    assert_eq!(count(), assistants::LOG_KEEP);
    assert_eq!(assistants::read_log(&db, 1).unwrap()[0].asked, "later9");
}

#[test]
fn a_held_file_cannot_be_swapped_for_another_place_between_judging_and_reading() {
    let me = profile();
    let work = me.join("Documents").join("swap");
    let (a, b) = (work.join("a"), work.join("b"));
    fs::create_dir_all(a.join("sub")).unwrap();
    fs::create_dir_all(b.join("sub")).unwrap();
    fs::write(a.join("sub").join("f.txt"), "ALPHA").unwrap();
    fs::write(b.join("sub").join("f.txt"), "BRAVO").unwrap();
    let assistant = given(&a, 1);
    let file = a.join("sub").join("f.txt").to_string_lossy().into_owned();
    let held = assistants::hold(&file, &assistant, &Guard::current()).unwrap();
    // While it is held neither the file, nor its folder, nor the grant's folder can be moved away.
    assert!(fs::rename(a.join("sub").join("f.txt"), a.join("sub").join("g.txt")).is_err());
    assert!(fs::rename(a.join("sub"), a.join("sub2")).is_err());
    assert!(fs::rename(&a, work.join("a2")).is_err());
    assert!(fs::remove_file(a.join("sub").join("f.txt")).is_err());
    assert_eq!(fs::read_to_string(&held.real).unwrap(), "ALPHA");
    drop(held);
    // A thread swaps the grant's folder for a junction to B again and again; whatever is held is always ALPHA, and every
    // other attempt is a refusal.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let swapper = {
        let (stop, a, b, work) = (stop.clone(), a.clone(), b.clone(), work.clone());
        std::thread::spawn(move || {
            let away = work.join("a-away");
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if fs::rename(&a, &away).is_ok() {
                    let _ = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&a).arg(&b).output();
                    std::thread::sleep(std::time::Duration::from_millis(3));
                    let _ = std::process::Command::new("cmd").args(["/c", "rmdir"]).arg(&a).output();
                    let _ = fs::rename(&away, &a);
                }
            }
        })
    };
    let mut held_count = 0;
    for _ in 0..300 {
        if let Ok(held) = assistants::hold(&file, &assistant, &Guard::current()) {
            held_count += 1;
            let text = fs::read_to_string(&held.real).unwrap_or_default();
            assert_ne!(text, "BRAVO", "the content of another place was given");
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    swapper.join().unwrap();
    eprintln!("held {held_count} of 300 while a thread swapped the folder");
}

// ------------------------------------------------------------------------------------------------ scope

mod scope {
    use effodio_core::query;
    use effodio_core::search::{Searcher, Settings};
    use effodio_core::store::{to_half, Store, DIMENSION};
    use std::collections::HashSet;

    fn vector(seed: u64, towards: Option<&[f32]>) -> Vec<f32> {
        let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut v: Vec<f32> = (0..DIMENSION)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((state >> 33) as f32 / (1u64 << 31) as f32) - 0.5
            })
            .collect();
        if let Some(t) = towards {
            for (x, y) in v.iter_mut().zip(t) {
                *x = *x * 0.05 + y;
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / norm).collect()
    }

    /// Files 1..=12 are A's; with `others`, files 13.. are B's: 500 files that fit the query better than any of A's.
    fn index(file: &std::path::Path, others: usize) -> Vec<f32> {
        let store = Store::open_with(file, None).unwrap();
        let query = vector(1, None);
        let db = &store.db;
        for n in 0..(12 + others) {
            let a = n < 12;
            let id = n as i64 + 1;
            let path = if a { format!("C:\\data\\A\\f{n}.txt") } else { format!("C:\\data\\B\\f{n}.txt") };
            db.execute(
                "INSERT INTO files(id, path, root, kind, size, mtime, state) VALUES(?, ?, 'C:\\data', 'doc', 10, 1000000, 'done')",
                (id, &path),
            )
            .unwrap();
            let words =
                if a { format!("garden notes {n} quince") } else { format!("garden quince quince quince {n} zebra") };
            let v = if n == 0 {
                query.clone()
            } else if a {
                vector(100 + n as u64, None)
            } else {
                vector(5000 + n as u64, Some(&query))
            };
            db.execute(
                "INSERT INTO segments(id, file, kind, modality, loc, excerpt, vec) VALUES(?, ?, 'chunk', 'text', 1, ?, ?)",
                (id, id, &words, to_half(&v)),
            )
            .unwrap();
            db.execute(
                "INSERT INTO fts(rowid, name, body, original) VALUES(?, ?, ?, ?)",
                (id, format!("f{n}"), &words, &words),
            )
            .unwrap();
        }
        query
    }

    fn answer(file: &std::path::Path, query_vector: &[f32], text: &str) -> String {
        let mut searcher = Searcher::new(Store::open_with(file, None).unwrap(), true).unwrap();
        let scope: HashSet<i64> = (1..=12).collect();
        let settings = Settings { floor: 0.0, limit: 60, scope: Some(scope), ..Settings::default() };
        let hits = searcher.search(&query::parse(text, 0.0), Some(query_vector), None, None, &settings).unwrap();
        serde_json::to_string(&hits).unwrap()
    }

    #[test]
    fn the_answers_for_a_grant_are_the_same_whether_other_files_are_none_or_many_and_better() {
        let dir = tempfile::tempdir().unwrap();
        let (alone, crowded) = (dir.path().join("alone.db"), dir.path().join("crowded.db"));
        let q = index(&alone, 0);
        index(&crowded, 500);
        for text in ["garden quince", "quince", "zebra", "garden notes 3", "grok"] {
            let (one, many) = (answer(&alone, &q, text), answer(&crowded, &q, text));
            assert_eq!(one, many, "query {text:?}");
            if text == "garden quince" {
                assert!(one.contains("\"file\":1,"), "the grant's own best file is found: {one}");
            }
            assert!(!many.contains("zebra") || text == "zebra", "nothing of B in {text:?}");
        }
    }
}

#[test]
fn a_secret_name_below_a_granted_folder_gives_nothing_and_a_grant_holding_a_closed_place_is_refused() {
    let me = profile();
    let folder = me.join("Documents").join("Project");
    for name in [".ssh", ".aws", "KeePass"] {
        fs::create_dir_all(folder.join(name)).unwrap();
        fs::write(folder.join(name).join("config"), "host").unwrap();
    }
    fs::write(folder.join("plain.txt"), "plain").unwrap();
    let assistant = given(&folder, 1);
    let guard = Guard::current();
    let plain_file = folder.join("plain.txt").to_string_lossy().into_owned();
    assert!(assistants::judge_with(&plain_file, &assistant, false, &guard).is_ok(), "the honest file is still given");
    for name in [".ssh", ".aws", "KeePass"] {
        let file = folder.join(name).join("config").to_string_lossy().into_owned();
        assert_eq!(assistants::judge_with(&file, &assistant, false, &guard), Err(Denied), "{name}");
        assert!(assistants::hold(&file, &assistant, &guard).is_err(), "{name}");
        let dir = folder.join(name).to_string_lossy().into_owned();
        assert_eq!(assistants::judge_with(&dir, &assistant, true, &guard), Err(Denied), "{name} as a folder");
    }
    // AppData moved to another drive: a grant that holds it is refused, one beside it is not.
    let guard =
        Guard { profile: vec!["c:\\users\\anna".into()], closed: vec!["d:\\moved\\appdata".into()], own: vec![] };
    assert!(guard.refusal(Path::new("D:\\moved")).is_some());
    assert!(guard.refusal(Path::new("D:\\moved\\appdata\\x")).is_some());
    assert_eq!(guard.refusal(Path::new("D:\\moved-notes")), None);
    assert_eq!(guard.refusal(Path::new("D:\\moved\\other")), None);
}

#[test]
fn two_assistants_cannot_share_a_name_so_the_record_tells_them_apart() {
    profile();
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    assistants::add(home.path(), "Reader", &[folder.path().into()], 7, 30).unwrap();
    assert!(assistants::add(home.path(), " reader ", &[folder.path().into()], 7, 30).is_err(), "same name, any case");
    assert!(
        assistants::add(home.path(), "--folder", &[folder.path().into()], 7, 30).is_err(),
        "a name is not an option"
    );
    assert!(assistants::add(home.path(), "Writer", &[folder.path().into()], 7, 30).is_ok());
}
