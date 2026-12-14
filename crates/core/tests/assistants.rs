//! The list of assistants and the judging of paths, without any server in between.

use effodio_core::assistants::{self, Assistant, Denied};
use std::fs;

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
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    assert!(assistants::add(home.path(), "x", &[], 30, 30).is_err(), "there is no everything");
    assert!(assistants::add(home.path(), "", &[folder.path().into()], 30, 30).is_err());
    assert!(assistants::add(home.path(), "x", &[folder.path().into()], 0, 30).is_err());
    assert!(assistants::add(home.path(), "x", &[folder.path().into()], 4000, 30).is_err());
    assert!(assistants::add(home.path(), "x", &["C:\\".into()], 30, 30).is_err(), "a whole drive is not a subject");
    assert!(assistants::add(home.path(), "x", &["C:\\Windows".into()], 30, 30).is_err());
    if let Ok(profile) = std::env::var("USERPROFILE") {
        assert!(
            assistants::add(home.path(), "x", &[profile.into()], 30, 30).is_err(),
            "the whole profile is not a subject"
        );
    }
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

#[test]
fn the_rate_is_limited() {
    let mut rate = assistants::Rate::new(3);
    assert!(rate.allow() && rate.allow() && rate.allow());
    assert!(!rate.allow());
}
