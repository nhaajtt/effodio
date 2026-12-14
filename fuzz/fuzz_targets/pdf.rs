#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("input.pdf");
    std::fs::write(&file, data).unwrap();
    let _ = effodio_core::readers::pdf::page_texts(&file);
});
