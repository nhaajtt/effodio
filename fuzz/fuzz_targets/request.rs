#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some(request) = effodio_core::request::read_request(data) {
        let (_, query) = request.target.split_once('?').unwrap_or((&request.target, ""));
        let _ = effodio_core::request::parameter(query, "q");
    }
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = effodio_core::request::percent_decode(text);
    }
});
