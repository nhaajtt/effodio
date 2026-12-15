//! What the local search door reads from a connection: one HTTP request, a few headers, a query string. Kept apart
//! from the app so it can be tested and fuzzed alone: whatever bytes arrive, it returns and holds at most `LIMIT` of them.

use std::io::{BufRead, BufReader, Read};

/// What the local search door asks the helper for: a search that gives only what the assistants' door gives.
pub fn door_search(words: &str, limit: u64) -> serde_json::Value {
    serde_json::json!({"op": "door_search", "q": words, "limit": limit})
}

/// The most that is read of a request.
pub const LIMIT: u64 = 16 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub target: String,
    /// The token after "Bearer " in an Authorization header.
    pub bearer: Option<String>,
    pub host: Option<String>,
}

/// The request line and headers, up to the blank line. `None` when nothing could be read.
pub fn read_request(stream: impl Read) -> Option<Request> {
    let mut reader = BufReader::new(stream.take(LIMIT));
    let mut line = String::new();
    // A request line that isn't text, or is cut off, is no request.
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let mut request = Request {
        method: parts.next().unwrap_or_default().to_string(),
        target: parts.next().unwrap_or_default().to_string(),
        ..Default::default()
    };
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) | Err(_) => break,
            Ok(_) if header.trim().is_empty() => break,
            Ok(_) => {}
        }
        let Some((name, value)) = header.split_once(':') else { continue };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "authorization" => request.bearer = value.strip_prefix("Bearer ").map(str::to_string),
            "host" => request.host = Some(value.to_string()),
            _ => {}
        }
    }
    Some(request)
}

/// Compares without stopping at the first difference, so timing says nothing about the token.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |sum, (x, y)| sum | (x ^ y)) == 0
}

pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => out.push(b' '),
            b'%' if index + 2 < bytes.len() && text.is_char_boundary(index + 1) && text.is_char_boundary(index + 3) => {
                match u8::from_str_radix(&text[index + 1..index + 3], 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            other => out.push(other),
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The value of `name` in a query string, decoded.
pub fn parameter(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| percent_decode(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_and_its_token_compared() {
        let raw = b"GET /search?q=dog+on%20the%20beach&limit=5 HTTP/1.1\r\nHost: 127.0.0.1:47600\r\nAuthorization: Bearer abc123\r\nX-Other: 1\r\n\r\nignored body";
        let request = read_request(&raw[..]).unwrap();
        assert_eq!((request.method.as_str(), request.host.as_deref()), ("GET", Some("127.0.0.1:47600")));
        assert_eq!(request.bearer.as_deref(), Some("abc123"));
        let (path, query) = request.target.split_once('?').unwrap();
        assert_eq!(path, "/search");
        assert_eq!(parameter(query, "q").as_deref(), Some("dog on the beach"));
        assert_eq!(parameter(query, "limit").as_deref(), Some("5"));
        assert_eq!(parameter(query, "none"), None);
        assert!(same(b"abc123", request.bearer.unwrap().as_bytes()));
        assert!(!same(b"short", b"longer"));
        assert!(!same(b"abc123", b"abc124"));
    }

    #[test]
    fn what_is_not_a_request_is_not_trusted() {
        assert!(read_request(&b""[..]).is_some_and(|r| r.method.is_empty() && r.bearer.is_none()));
        assert!(read_request(&[0xff, 0xfe, 0x00][..]).is_none());
        // A token that isn't a bearer one, and headers without a colon.
        let request = read_request(&b"GET / HTTP/1.1\r\nAuthorization: Basic abc\r\nnonsense\r\n\r\n"[..]).unwrap();
        assert_eq!(request.bearer, None);
    }

    #[test]
    fn a_huge_request_is_cut_off() {
        let mut raw = b"GET / HTTP/1.1\r\n".to_vec();
        raw.extend(std::iter::repeat_n(b'a', 10_000_000));
        let started = std::time::Instant::now();
        let request = read_request(&raw[..]).unwrap();
        assert!(request.bearer.is_none() && started.elapsed().as_secs() < 2);
    }

    #[test]
    fn decoding() {
        assert_eq!(percent_decode("dog+on+the%20beach%21"), "dog on the beach!");
        assert_eq!(percent_decode("h%C3%B3a+%C4%91%C6%A1n"), "hóa đơn");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%zzb"), "a%zzb");
        assert_eq!(percent_decode("%é%"), "%é%");
    }
}
