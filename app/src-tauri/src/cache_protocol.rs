//! Pictures from the cache (thumbnails, pages, frames, faces) are locked on the disk, so the window can't load them as
//! files. They come through here: the file is opened, unlocked in memory, and handed to the page. Only files under the
//! cache folder, and only pictures.

use effodio_core::{config, private, request};
use std::path::Path;
use tauri::http::{header, Request, Response, StatusCode};

pub const SCHEME: &str = "effodio-cache";

fn plain(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).expect("a response with no body")
}

pub fn serve(request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let wanted = request::percent_decode(request.uri().path().trim_start_matches('/'));
    let (Ok(cache), Ok(file)) =
        (std::fs::canonicalize(config::cache_folder()), std::fs::canonicalize(Path::new(&wanted)))
    else {
        return plain(StatusCode::NOT_FOUND);
    };
    if !file.starts_with(&cache) {
        return plain(StatusCode::FORBIDDEN);
    }
    let kind = match file.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        _ => return plain(StatusCode::FORBIDDEN),
    };
    match private::read_file(&file) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, kind)
            .header(header::CACHE_CONTROL, "no-store")
            // The page is served from another origin than this scheme; only this app's own window can reach it.
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes)
            .unwrap_or_else(|_| plain(StatusCode::INTERNAL_SERVER_ERROR)),
        Err(_) => plain(StatusCode::NOT_FOUND),
    }
}
