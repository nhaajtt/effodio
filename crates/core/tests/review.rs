//! Faults found by the independent review. Each test is red until the fault is mended.

use effodio_core::guard;
use effodio_core::readers::{pdf, sandbox};
use effodio_core::store::Store;
use effodio_core::vault::Key;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// REVIEW 3: an index locked with a key, opened by a program that holds no key (`vault::current()` is `None` for every
/// caller that has not run `vault::ensure`), is judged "damaged": it is moved to `Backups\damaged-*.db` and a new, empty
/// index in the clear takes its place.
#[test]
fn a_locked_index_opened_without_a_key_is_refused_not_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("index.db");
    let key = Key::from_bytes([9u8; 32]);
    {
        let store = Store::open_with(&file, Some(&key)).unwrap();
        store.set_meta("people", "Ana, Binh").unwrap();
    }
    let before = std::fs::read(&file).unwrap();
    let opened = guard::open_guarded_with(&file, None);
    assert!(opened.is_err(), "the locked index was taken for a damaged one and a new index was started");
    assert_eq!(std::fs::read(&file).unwrap(), before, "the locked index was changed or moved");
}

fn pdf_with(objects: &[(&str, Option<&str>)]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (number, (dict, stream)) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{dict}\n", number + 1).bytes());
        if let Some(stream) = stream {
            out.extend(format!("stream\n{stream}\nendstream\n").bytes());
        }
        out.extend(b"endobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for offset in &offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

/// A page tree whose only child is the tree itself.
fn cyclic_tree() -> Vec<u8> {
    pdf_with(&[("<< /Type /Catalog /Pages 2 0 R >>", None), ("<< /Type /Pages /Kids [2 0 R] /Count 1 >>", None)])
}

/// A page that draws a form, which draws itself.
fn self_drawing_form() -> Vec<u8> {
    pdf_with(&[
        ("<< /Type /Catalog /Pages 2 0 R >>", None),
        ("<< /Type /Pages /Kids [3 0 R] /Count 1 >>", None),
        (
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> >> >>",
            None,
        ),
        ("<< /Length 5 >>", Some("/F Do")),
        (
            "<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Length 5 /Resources << /XObject << /F 5 0 R >> >> >>",
            Some("/F Do"),
        ),
    ])
}

/// Reads the PDF named in `REVIEW_PDF` as the indexer does (with the reader process in place, as the helper has it).
/// Only runs as the child of `runs_to_the_end`.
#[test]
fn child_reads_one_pdf() {
    if let Ok(path) = std::env::var("REVIEW_PDF") {
        let start =
            sandbox::start_of_this_program(&["child_reader", "--exact", "--ignored", "--test-threads=1"]).unwrap();
        sandbox::install(start, Default::default());
        let _ = pdf::page_texts(Path::new(&path));
    }
}

/// The reader process that `child_reads_one_pdf` starts.
#[test]
#[ignore = "the reader process of the tests, started by them"]
fn child_reader() {
    sandbox::serve().unwrap();
}

fn runs_to_the_end(name: &str, bytes: Vec<u8>) -> Result<(), String> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["child_reads_one_pdf", "--exact", "--test-threads=1"])
        .env("REVIEW_PDF", &path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return if status.success() { Ok(()) } else { Err(format!("the process died: {status}")) };
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("still running after 60 s".to_string());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// REVIEW 4: a PDF whose page tree contains itself must end in an error, not hold the indexer.
#[test]
fn a_pdf_page_tree_that_contains_itself_ends() {
    runs_to_the_end("cycle.pdf", cyclic_tree()).unwrap();
}

/// REVIEW 5: a PDF whose form draws itself must end in an error, not end the helper (stack overflow ends the process).
#[test]
fn a_pdf_form_that_draws_itself_ends() {
    runs_to_the_end("form.pdf", self_drawing_form()).unwrap();
}
