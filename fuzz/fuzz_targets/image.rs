#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("input.jpg");
    std::fs::write(&file, data).unwrap();
    let _ = effodio_core::readers::images::load(&file);
    let _ = effodio_core::readers::images::exif(&file);
    let _ = effodio_core::readers::images::decode_bytes(data);
});
