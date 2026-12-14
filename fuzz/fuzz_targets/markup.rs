#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = effodio_core::readers::office::decode(data);
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = effodio_core::readers::office::html(text);
        let _ = effodio_core::readers::office::rtf(text);
        let _ = effodio_core::text::passages(text, 40);
        let _ = effodio_core::text::tidy(text);
    }
});
