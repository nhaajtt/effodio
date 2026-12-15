//! The reader process as the app starts it: the built helper, started as `effodio-helper reader`, in its AppContainer
//! and job, sent the bytes of a PDF and giving back its words.

use effodio_core::readers::sandbox::{Limits, Pool, Start};
use std::path::PathBuf;

fn pdf(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (number, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", number + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for offset in &offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

#[test]
fn the_helper_started_as_a_reader_reads_a_pdf_in_its_container() {
    let start =
        Start { program: PathBuf::from(env!("CARGO_BIN_EXE_effodio-helper")), arguments: vec!["reader".into()] };
    let pool = Pool::new(start, Limits::default(), 1);
    let pages = pool.pdf(&pdf("harbour lanternfish")).unwrap();
    assert!(pages.join(" ").contains("lanternfish"), "{pages:?}");
    let again = pool.pdf(&pdf("second one")).unwrap();
    assert!(again.join(" ").contains("second"));
    assert!(pool.started() >= 2, "one reader served both files");
}

/// A program that reads two files and ends at once, while the reader for a third is being started.
#[test]
#[ignore = "run by the test below as a program of its own"]
fn child_reads_two_and_ends() {
    let Some(program) = std::env::var_os("READER_PROGRAM") else { return };
    let pool = Pool::new(Start { program: program.into(), arguments: vec!["reader".into()] }, Limits::default(), 1);
    pool.pdf(&pdf("one")).unwrap();
    pool.pdf(&pdf("two")).unwrap();
    std::process::exit(0);
}

/// Whenever the program ends, also in the middle of starting a reader, nothing of it may stay: a reader left behind
/// would hold the program's file for good, and an update could not replace it.
#[test]
fn no_reader_is_left_behind_by_a_program_that_ends_while_one_is_started() {
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_effodio-helper"));
    // Beside the helper, where its libraries are.
    let copy = helper.with_file_name(format!("reader-left-behind-{}.exe", std::process::id()));
    std::fs::copy(&helper, &copy).unwrap();
    for _ in 0..20 {
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["child_reads_two_and_ends", "--exact", "--ignored", "--test-threads=1"])
            .env("READER_PROGRAM", &copy)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(ended.success(), "the program could not read: {ended}");
    }
    // Windows does not let the file of a running program be deleted.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::remove_file(&copy).is_err() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!copy.exists(), "a reader is still running after the program that started it ended");
}
