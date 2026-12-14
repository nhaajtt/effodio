//! The key goes to a helper through its standard input, never through its environment: environment blocks end up in
//! crash reports and process listings, a pipe does not.

use effodio_core::store::Store;
use effodio_core::vault::Key;
use std::io::Write;
use std::process::{Command, Stdio};

fn locked_home(key: &Key) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    drop(Store::open_with(&home.path().join("index.db"), Some(key)).unwrap());
    home
}

fn hex(key: &Key) -> String {
    key.bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn status(home: &std::path::Path, extra: &[&str], stdin_line: Option<&str>, env: &[(&str, String)]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_effodio-helper"));
    command.arg("status").args(extra).env("EFFODIO_HOME", home).stdout(Stdio::piped()).stderr(Stdio::null());
    for (name, value) in env {
        command.env(name, value);
    }
    command.stdin(if stdin_line.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = command.spawn().unwrap();
    if let Some(line) = stdin_line {
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{line}").unwrap();
    }
    let output = child.wait_with_output().unwrap();
    (output.status.success(), String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn the_key_given_on_standard_input_opens_the_index() {
    let key = Key::from_bytes([3u8; 32]);
    let home = locked_home(&key);
    let (ok, out) = status(home.path(), &["--key-stdin"], Some(&hex(&key)), &[]);
    assert!(ok, "the helper did not accept the key on its input: {out}");
    assert!(out.contains("\"files\":0"), "{out}");
}

#[test]
fn a_key_in_the_environment_is_not_a_way_in() {
    let key = Key::from_bytes([3u8; 32]);
    let home = locked_home(&key);
    let (ok, out) = status(home.path(), &[], None, &[("EFFODIO_KEY_HANDOFF", hex(&key))]);
    assert!(!ok, "the helper took a key from its environment: {out}");
}

#[test]
fn a_bad_line_on_standard_input_is_refused_without_touching_the_index() {
    let key = Key::from_bytes([3u8; 32]);
    let home = locked_home(&key);
    let before = std::fs::read(home.path().join("index.db")).unwrap();
    let (ok, _) = status(home.path(), &["--key-stdin"], Some("not a key"), &[]);
    assert!(!ok);
    assert_eq!(std::fs::read(home.path().join("index.db")).unwrap(), before);
}
