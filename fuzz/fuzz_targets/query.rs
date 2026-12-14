#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let parsed = effodio_core::query::parse(text, 2_000_000_000.0);
    let _ = effodio_core::query::parse_date(text, 2_000_000_000.0, true);
    let _ = effodio_core::search::in_folder(&effodio_core::text::fold(text), &parsed.text);
});
