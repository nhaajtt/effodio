//! Whole folders with hostile files in them, indexed as the app does it: the files before and after the hostile ones are
//! read, the hostile ones are left out with a reason, and they are not tried again until they change.

use effodio_core::crawler::{crawl, Root};
use effodio_core::indexer::{FakeEmbed, Indexer, Options};
use effodio_core::readers::sandbox::{self, Limits};
use effodio_core::rules::Custom;
use effodio_core::store::Store;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
#[ignore = "the reader process of the tests, started by them"]
fn child_reader() {
    sandbox::serve().unwrap();
}

fn pdf(objects: &[String]) -> Vec<u8> {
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

fn page(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .into(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ])
}

fn self_drawing_form() -> Vec<u8> {
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> >> >>"
            .into(),
        "<< /Length 5 >>\nstream\n/F Do\nendstream".into(),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Length 5 /Resources << /XObject << /F 5 0 R >> >> >>\nstream\n/F Do\nendstream"
            .into(),
    ])
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend(data);
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// A picture that says it is 60,000 by 60,000 pixels (10.8 GB as pixels) and holds nothing.
fn picture_bomb() -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(60_000u32.to_be_bytes());
    header.extend(60_000u32.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    // A comment, so that the file is not too small to be indexed at all.
    let mut comment = b"Comment\0".to_vec();
    comment.extend(vec![b'x'; 6000]);
    chunk(&mut out, b"tEXt", &comment);
    chunk(&mut out, b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A Word file whose text, once unpacked, is 2 GiB of nothing.
fn office_bomb(path: &Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("[Content_Types].xml", options).unwrap();
    zip.write_all(b"<Types/>").unwrap();
    zip.start_file("word/document.xml", options).unwrap();
    zip.write_all(b"<w:document><w:body><w:p><w:r><w:t>").unwrap();
    let block = vec![b'a'; 1 << 20];
    for _ in 0..2048 {
        zip.write_all(&block).unwrap();
    }
    zip.write_all(b"</w:t></w:r></w:p></w:body></w:document>").unwrap();
    zip.finish().unwrap();
}

fn run(store: &mut Store, folder: &Path) -> (usize, usize) {
    let roots = vec![Root { path: folder.to_path_buf(), exclude: vec![] }];
    let found = crawl(&roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&[folder.to_path_buf()], &found.files).unwrap();
    let (stop, pause) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut embed = FakeEmbed;
    let options = Options { ocr: false, ..Default::default() };
    let summary = Indexer { store, embed: &mut embed, options, stop: &stop, pause: &pause }.run(|_| {}).unwrap();
    (summary.indexed, summary.failed)
}

fn state_of(store: &Store, name: &str) -> (String, String) {
    store
        .db
        .query_row("SELECT state, coalesce(error, '') FROM files WHERE path LIKE ?", [format!("%{name}")], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
}

#[test]
fn hostile_files_are_left_out_with_a_reason_and_the_files_after_them_are_indexed() {
    let start = sandbox::start_of_this_program(&["child_reader", "--exact", "--ignored", "--test-threads=1"]).unwrap();
    sandbox::install(
        start,
        Limits {
            memory: 700 << 20,
            base: Duration::from_secs(8),
            per_mib: Duration::from_secs(1),
            cap: Duration::from_secs(20),
        },
    );
    let work = tempfile::tempdir().unwrap();
    let files = work.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("a-before.pdf"), page(&format!("the lanternfish before the hostile files, {}", "the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm"))).unwrap();
    std::fs::write(files.join("b-form.pdf"), self_drawing_form()).unwrap();
    std::fs::write(files.join("c-picture.png"), picture_bomb()).unwrap();
    office_bomb(&files.join("d-bomb.docx"));
    std::fs::write(files.join("e-after.pdf"), page(&format!("the harbour after the hostile files, {}", "the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm and the harbour keeps the boats safe in every storm"))).unwrap();
    std::fs::write(files.join("f-after.txt"), "tomatoes after the hostile files\n").unwrap();
    let mut store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    let started = std::time::Instant::now();
    run(&mut store, &files);
    assert!(started.elapsed() < Duration::from_secs(240), "{:?}", started.elapsed());
    for name in ["a-before.pdf", "e-after.pdf", "f-after.txt"] {
        let (state, error) = state_of(&store, name);
        assert_eq!(state, "done", "{name} was not indexed: {error}");
    }
    for name in ["b-form.pdf", "c-picture.png", "d-bomb.docx"] {
        let (state, error) = state_of(&store, name);
        assert_ne!(state, "done", "{name} was taken for read");
        assert!(!error.is_empty(), "{name}: left out without a reason");
        // The Word file is turned away by the reader's own limit on what one part may unpack to; the other two end the
        // reader process, and then the reason says so.
        if name != "d-bomb.docx" {
            assert!(error.starts_with(sandbox::UNREADABLE_START), "{name}: the reason is not in plain words: {error}");
            assert!(error.len() > sandbox::UNREADABLE_START.len() + 10, "{name}: no reason: {error}");
        }
    }
    // "Try them again" does not send the files the reader was ended for to a new reader; nothing is read again.
    assert_eq!(store.retry_failed().unwrap(), 0);
    let started = std::time::Instant::now();
    let (indexed, _) = run(&mut store, &files);
    assert_eq!(indexed, 0);
    assert!(started.elapsed() < Duration::from_secs(20), "the hostile files were read again");
    // The words of the files after the hostile ones are found.
    let found: i64 =
        store.db.query_row("SELECT COUNT(*) FROM fts WHERE fts MATCH 'harbour'", [], |row| row.get(0)).unwrap();
    assert!(found > 0);
}

/// What the fuzzer in CI found: a few bytes of header that claim eleven gigabytes of pixels were handed to the allocator.
#[test]
fn a_picture_that_claims_gigabytes_of_pixels_is_refused_before_anything_is_made_for_it() {
    let bomb = picture_bomb();
    assert!(effodio_core::readers::images::decode_bytes(&bomb).is_err());
    assert!(effodio_core::readers::images::load_bytes(&bomb).is_err());
}
