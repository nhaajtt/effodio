#![no_main]
use libfuzzer_sys::fuzz_target;

// The first byte picks the kind of document; the rest is its content.
fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else { return };
    let extension = ["docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "rtf", "html", "txt"][pick as usize % 10];
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(format!("input.{extension}"));
    std::fs::write(&file, rest).unwrap();
    let _ = effodio_core::readers::office::read(&file);
});
