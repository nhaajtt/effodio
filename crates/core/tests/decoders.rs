//! What only Windows can decode (a picture format with a codec of its own, a PDF page drawn as a picture) is done by the
//! reader process. The reader here is this test program started again, and it ends itself in exactly those requests:
//! if the helper opened the file itself after that, the file would be indexed; it must be left out instead, and the
//! files next to it must be read.

#![cfg(windows)]

use effodio_core::crawler::{crawl, Root};
use effodio_core::indexer::{FakeEmbed, Indexer, Options};
use effodio_core::readers::sandbox::{self, Limits, OP_RENDER, OP_WIC};
use effodio_core::rules::Custom;
use effodio_core::store::Store;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Once;
use std::time::Duration;

/// The reader: it answers everything as the real one does, except that it ends itself when asked to decode through
/// Windows or to draw a page, as a codec that crashes on a hostile file would.
#[test]
#[ignore = "the reader process of the tests, started by them"]
fn child_reader() {
    sandbox::serve_ops(&|op, _| {
        if op == OP_WIC || op == OP_RENDER {
            std::process::abort();
        }
        None
    })
    .unwrap();
}

fn reader() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let start =
            sandbox::start_of_this_program(&["child_reader", "--exact", "--ignored", "--test-threads=1"]).unwrap();
        let limits = Limits {
            memory: 700 << 20,
            base: Duration::from_secs(10),
            per_mib: Duration::from_secs(1),
            cap: Duration::from_secs(20),
        };
        assert!(sandbox::install(start, limits));
    });
}

fn pdf_without_text() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>".to_string(),
        "<< /Length 28 >>\nstream\n0 0 0 rg 20 20 160 160 re f\nendstream".to_string(),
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

/// The state and the words said of the file whose name has `name` in it, after one run over the folder.
fn indexed(files: &Path, name: &str) -> (String, String) {
    let work = tempfile::tempdir().unwrap();
    let mut store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    let roots = vec![Root { path: files.to_path_buf(), exclude: vec![] }];
    let found = crawl(&roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&[files.to_path_buf()], &found.files).unwrap();
    let (stop, pause) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut embed = FakeEmbed;
    let options = Options { exposed: false, ..Options::default() };
    Indexer { store: &mut store, embed: &mut embed, options, stop: &stop, pause: &pause }.run(|_| {}).unwrap();
    store
        .db
        .query_row("SELECT state, coalesce(error, '') FROM files WHERE path LIKE ?", [format!("%{name}%")], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
}

#[test]
fn a_picture_only_windows_can_open_is_not_opened_by_the_helper_when_the_reader_dies_on_it() {
    reader();
    let files = tempfile::tempdir().unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("data").join("words.avif");
    std::fs::copy(from, files.path().join("words.avif")).unwrap();
    let (state, error) = indexed(files.path(), "words.avif");
    assert_eq!(state, "failed", "the helper decoded the picture itself");
    assert!(error.starts_with(sandbox::UNREADABLE_START), "{error}");
}

#[test]
fn a_pdf_page_drawn_by_windows_is_not_drawn_by_the_helper_when_the_reader_dies_on_it() {
    reader();
    let files = tempfile::tempdir().unwrap();
    std::fs::write(files.path().join("scan.pdf"), pdf_without_text()).unwrap();
    let (state, error) = indexed(files.path(), "scan.pdf");
    assert_eq!(state, "failed", "the helper drew the page itself");
    assert!(error.starts_with(sandbox::UNREADABLE_START), "{error}");
}
