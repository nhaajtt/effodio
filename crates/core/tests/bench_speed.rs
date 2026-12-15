//! Speed on 5,000 ordinary files (text, Word, PDF, pictures), indexed with the stand-in embedder, so that what is timed
//! is reading, the Exposed look and the index, not a model. Set EFFODIO_SPEED_FOLDER to a folder of your own: the files
//! are made there once and reused, so that two builds read the very same files. Without it the test does nothing.
//! EFFODIO_SPEED_READER=<path of effodio-helper.exe> reads them through the reader process, as the app does.
//!
//!   EFFODIO_SPEED_FOLDER=... cargo test -p effodio-core --release --test bench_speed -- --nocapture

use effodio_core::crawler::{crawl, Root};
use effodio_core::indexer::{FakeEmbed, Indexer, Options};
use effodio_core::rules::Custom;
use effodio_core::store::Store;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const WORDS: &[&str] = &[
    "invoice", "garden", "meeting", "lemon", "river", "contract", "holiday", "recipe", "budget", "photo", "school",
    "winter", "bicycle", "dentist", "tax", "harbor", "orchard", "letter", "ticket", "paint", "kitchen", "report",
    "window", "market", "violin", "planet", "ladder", "coffee", "bridge", "number", "table", "chair", "morning",
];

fn sentence(rng: &mut Rng, base: u64, spread: u64) -> String {
    let words = base + rng.below(spread);
    (0..words).map(|_| WORDS[rng.below(WORDS.len() as u64) as usize]).collect::<Vec<_>>().join(" ")
}

fn pdf(text: &[String]) -> Vec<u8> {
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        String::new(), // pages, filled below
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    let mut kids = Vec::new();
    for page in text {
        let stream: String = page
            .lines()
            .enumerate()
            .map(|(i, l)| format!("BT /F1 11 Tf 56 {} Td ({l}) Tj ET\n", 760 - 14 * i))
            .collect();
        let content = objects.len() + 1;
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()));
        kids.push(format!("{} 0 R", objects.len() + 1));
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
        ));
    }
    objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len());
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

fn docx(paragraphs: &[String]) -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("word/document.xml", options).unwrap();
        let body: String = paragraphs.iter().map(|p| format!("<w:p><w:r><w:t>{p}</w:t></w:r></w:p>")).collect();
        write!(writer, "<w:document xmlns:w=\"x\"><w:body>{body}</w:body></w:document>").unwrap();
        writer.finish().unwrap();
    }
    buffer.into_inner()
}

fn picture(rng: &mut Rng, png: bool) -> Vec<u8> {
    let (width, height) = (640u32, 480u32);
    let (a, b, c) = (rng.below(255) as u8, rng.below(255) as u8, rng.below(255) as u8);
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        let wave = ((x * 7 + y * 3) % 251) as u8;
        image::Rgb([a.wrapping_add(wave), b.wrapping_add((x / 3) as u8), c.wrapping_add((y / 2) as u8)])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    let format = if png { image::ImageFormat::Png } else { image::ImageFormat::Jpeg };
    image.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// 1,500 text files, 1,000 Word files, 1,000 PDFs, 1,200 JPEG and 300 PNG pictures.
fn make(folder: &Path) {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let write = |name: String, bytes: Vec<u8>| {
        let path = folder.join(&name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    for i in 0..1500 {
        let lines = 3 + rng.below(20);
        let text = (0..lines).map(|_| sentence(&mut rng, 15, 40)).collect::<Vec<_>>().join("\n");
        write(format!("text/{}/note-{i}.txt", i % 25), text.into_bytes());
    }
    for i in 0..1000 {
        let count = 4 + rng.below(30);
        let paragraphs: Vec<String> = (0..count).map(|_| sentence(&mut rng, 20, 50)).collect();
        write(format!("word/{}/letter-{i}.docx", i % 20), docx(&paragraphs));
    }
    for i in 0..1000 {
        let count = 1 + rng.below(4);
        let mut pages: Vec<String> = Vec::new();
        for _ in 0..count {
            let lines = 20 + rng.below(20);
            pages.push((0..lines).map(|_| sentence(&mut rng, 8, 6)).collect::<Vec<_>>().join("\n"));
        }
        write(format!("pdf/{}/paper-{i}.pdf", i % 20), pdf(&pages));
    }
    for i in 0..1200 {
        write(format!("pictures/{}/photo-{i}.jpg", i % 30), picture(&mut rng, false));
    }
    for i in 0..300 {
        write(format!("pictures/{}/shot-{i}.png", i % 30), picture(&mut rng, true));
    }
}

#[test]
fn five_thousand_ordinary_files() {
    let Some(folder) = std::env::var_os("EFFODIO_SPEED_FOLDER").map(std::path::PathBuf::from) else {
        eprintln!("EFFODIO_SPEED_FOLDER is not set: skipped");
        return;
    };
    let files = folder.join("files");
    if !files.join("pictures").exists() {
        make(&files);
    }
    // READER BEGIN
    if let Some(reader) = std::env::var_os("EFFODIO_SPEED_READER") {
        // A path: the helper program itself, as the app starts it. Anything else: this test program.
        let start = if std::path::Path::new(&reader).is_file() {
            effodio_core::readers::sandbox::Start { program: reader.into(), arguments: vec!["reader".into()] }
        } else {
            effodio_core::readers::sandbox::start_of_this_program(&[
                "reader_main",
                "--exact",
                "--ignored",
                "--test-threads=1",
            ])
            .unwrap()
        };
        effodio_core::readers::sandbox::install(start, Default::default());
    }
    // READER END
    let work = tempfile::tempdir_in(&folder).unwrap();
    let mut store = Store::open_with(&work.path().join("index.db"), None).unwrap();
    let roots = vec![Root { path: files.clone(), exclude: vec![] }];
    let found = crawl(&roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&[files], &found.files).unwrap();
    let total = found.files.len();
    let (stop, pause) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut embed = FakeEmbed;
    let options = Options { ocr: false, ..Default::default() };
    let started = std::time::Instant::now();
    let mut indexer = Indexer { store: &mut store, embed: &mut embed, options, stop: &stop, pause: &pause };
    let summary = indexer.run(|_| {}).unwrap();
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "SPEED files {total} indexed {} failed {} seconds {seconds:.2} per second {:.1}",
        summary.indexed,
        summary.failed,
        total as f64 / seconds
    );
    // READER BEGIN
    println!("READERS started {}", effodio_core::readers::sandbox::started());
    // READER END
    assert_eq!(summary.failed, 0);
}

// READER BEGIN
/// What the reader process runs when this program is started as one.
#[test]
#[ignore = "the reader process of the speed test, started by it"]
fn reader_main() {
    effodio_core::readers::sandbox::serve().unwrap();
}
// READER END
