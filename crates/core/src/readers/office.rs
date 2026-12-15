//! The text of documents, spreadsheets and presentations. Office and OpenDocument files are zip archives of XML;
//! the rest is plain text with or without markup.

use crate::text::tidy;
use anyhow::{anyhow, bail, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::Read;
use std::path::Path;

/// One part of a document: a sheet, a slide, or the whole text.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// "Sheet: Budget", "Slide 3".
    pub label: Option<String>,
    pub text: String,
}

/// More than this is a data dump: the start is enough to find it by.
const MAX_CHARS: usize = 4_000_000;
const MAX_ENTRY_BYTES: u64 = 200 << 20;
/// All the parts of one file together, unpacked: a small file that unpacks to gigabytes is a trap, not a document.
const MAX_ARCHIVE_BYTES: u64 = 512 << 20;

/// The parts of a document. The file is read by the reader process when there is one (see `sandbox`).
pub fn read(path: &Path) -> Result<Vec<Part>> {
    super::sandbox::office_parts(path)
}

/// The same from the bytes of the file, in this process: this is what the reader process runs.
pub fn read_bytes(extension: &str, bytes: Vec<u8>) -> Result<Vec<Part>> {
    let parts = match extension {
        "docx" => vec![Part { label: None, text: docx(bytes)? }],
        "xlsx" => xlsx(bytes)?,
        "pptx" => pptx(bytes)?,
        "odt" => vec![Part { label: None, text: open_document(bytes)? }],
        "ods" | "odp" => vec![Part { label: None, text: open_document(bytes)? }],
        "epub" => vec![Part { label: None, text: epub(bytes)? }],
        "rtf" => vec![Part { label: None, text: rtf(&decode(&bytes)) }],
        "html" | "htm" => vec![Part { label: None, text: html(&decode(&bytes)) }],
        _ => vec![Part { label: None, text: decode(&bytes) }],
    };
    Ok(parts
        .into_iter()
        .map(|part| Part { label: part.label, text: tidy(&part.text).chars().take(MAX_CHARS).collect() })
        .filter(|part| !part.text.is_empty())
        .collect())
}

/// A text file as a string: UTF-8, UTF-16 with a byte-order mark, or whatever else read leniently.
pub fn plain(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(decode(&bytes))
}

pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], little: bool| -> String {
        let units: Vec<u16> =
            rest.as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    if little {
                        u16::from_le_bytes([pair[0], pair[1]])
                    } else {
                        u16::from_be_bytes([pair[0], pair[1]])
                    }
                })
                .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        // Windows-1252 covers what's left on most Western machines: every byte is a character.
        Err(_) => {
            let lossy = String::from_utf8_lossy(bytes);
            if lossy.chars().filter(|&c| c == '\u{FFFD}').count() * 20 > lossy.chars().count() {
                bytes.iter().map(|&b| b as char).collect()
            } else {
                lossy.into_owned()
            }
        }
    }
}

/// An Office, OpenDocument or e-book file opened, with how much more of it may still be unpacked.
struct Archive {
    zip: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    left: u64,
}

impl std::ops::Deref for Archive {
    type Target = zip::ZipArchive<std::io::Cursor<Vec<u8>>>;

    fn deref(&self) -> &Self::Target {
        &self.zip
    }
}

fn entry(archive: &mut Archive, name: &str) -> Result<String> {
    if archive.left == 0 {
        bail!("the file unpacks to more than can be read");
    }
    let file = archive.zip.by_name(name).map_err(|_| anyhow!("no {name} in the file"))?;
    if file.size() > MAX_ENTRY_BYTES {
        bail!("{name} is too large");
    }
    let mut bytes = Vec::new();
    // The size an entry claims can be a lie: what's read is counted, not what's claimed.
    file.take(MAX_ENTRY_BYTES.min(archive.left)).read_to_end(&mut bytes)?;
    archive.left -= bytes.len() as u64;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn open(bytes: Vec<u8>) -> Result<Archive> {
    Ok(Archive { zip: zip::ZipArchive::new(std::io::Cursor::new(bytes))?, left: MAX_ARCHIVE_BYTES })
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The text of a character or entity reference (`&amp;`, `&#233;`), which the reader hands over on its own.
fn reference(name: &quick_xml::events::BytesRef) -> Option<String> {
    if name.is_char_ref() {
        return name.resolve_char_ref().ok().flatten().map(String::from);
    }
    quick_xml::escape::unescape(&format!("&{};", &**name)).ok().map(|text| text.into_owned())
}

/// The text of an XML part: the content of `text_tags`, a line break after each of `break_tags`.
fn xml_text(xml: &str, text_tags: &[&str], break_tags: &[&str], tab_tags: &[&str]) -> String {
    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    let mut inside = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                if text_tags.contains(&local(tag.name().0)) {
                    inside += 1;
                }
            }
            Ok(Event::Empty(tag)) => {
                let name = tag.name();
                let name = local(name.0);
                if tab_tags.contains(&name) {
                    out.push('\t');
                } else if break_tags.contains(&name) {
                    out.push('\n');
                }
            }
            Ok(Event::End(tag)) => {
                let name = tag.name();
                let name = local(name.0);
                if text_tags.contains(&name) {
                    inside = inside.saturating_sub(1);
                }
                if break_tags.contains(&name) {
                    out.push('\n');
                }
            }
            Ok(Event::Text(text)) if inside > 0 => out.push_str(&text),
            Ok(Event::GeneralRef(name)) if inside > 0 => out.extend(reference(&name)),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn docx(bytes: Vec<u8>) -> Result<String> {
    let mut archive = open(bytes)?;
    let mut text = xml_text(&entry(&mut archive, "word/document.xml")?, &["t"], &["p", "br", "tr"], &["tab"]);
    for extra in ["word/footnotes.xml", "word/endnotes.xml", "word/comments.xml"] {
        if let Ok(xml) = entry(&mut archive, extra) {
            let more = xml_text(&xml, &["t"], &["p", "br"], &["tab"]);
            if !more.trim().is_empty() {
                text.push_str("\n\n");
                text.push_str(&more);
            }
        }
    }
    Ok(text)
}

/// Numbered entries of an archive folder ("ppt/slides/slide12.xml"), in number order.
fn numbered(archive: &zip::ZipArchive<std::io::Cursor<Vec<u8>>>, prefix: &str) -> Vec<(u32, String)> {
    let mut names: Vec<(u32, String)> = archive
        .file_names()
        .filter_map(|name| name.ok())
        .filter(|name| name.starts_with(prefix) && name.ends_with(".xml"))
        .filter_map(|name| {
            let number: String = name[prefix.len()..name.len() - 4].chars().filter(char::is_ascii_digit).collect();
            number.parse().ok().map(|n| (n, name.to_string()))
        })
        .collect();
    names.sort();
    names
}

fn pptx(bytes: Vec<u8>) -> Result<Vec<Part>> {
    let mut archive = open(bytes)?;
    let slides = numbered(&archive, "ppt/slides/slide");
    let mut parts = Vec::new();
    for (number, name) in slides {
        let mut text = xml_text(&entry(&mut archive, &name)?, &["t"], &["p", "br"], &[]);
        if let Ok(notes) = entry(&mut archive, &format!("ppt/notesSlides/notesSlide{number}.xml")) {
            let notes = xml_text(&notes, &["t"], &["p", "br"], &[]);
            // The notes page repeats the slide number as its own line.
            let notes: Vec<&str> =
                notes.lines().filter(|line| !line.trim().is_empty() && line.trim() != number.to_string()).collect();
            if !notes.is_empty() {
                text.push_str("\nNotes: ");
                text.push_str(&notes.join("\n"));
            }
        }
        parts.push(Part { label: Some(format!("Slide {number}")), text });
    }
    Ok(parts)
}

fn xlsx(bytes: Vec<u8>) -> Result<Vec<Part>> {
    let mut archive = open(bytes)?;
    // Shared strings: one <si> per string, its text in one or more <t>.
    let mut shared = Vec::new();
    if let Ok(xml) = entry(&mut archive, "xl/sharedStrings.xml") {
        let mut reader = Reader::from_str(&xml);
        let (mut current, mut in_text, mut in_phonetic) = (String::new(), false, false);
        loop {
            match reader.read_event() {
                Ok(Event::Start(tag)) => match local(tag.name().0) {
                    "si" => current.clear(),
                    "rPh" => in_phonetic = true,
                    "t" => in_text = !in_phonetic,
                    _ => {}
                },
                Ok(Event::End(tag)) => match local(tag.name().0) {
                    "si" => shared.push(std::mem::take(&mut current)),
                    "rPh" => in_phonetic = false,
                    "t" => in_text = false,
                    _ => {}
                },
                Ok(Event::Text(text)) if in_text => current.push_str(&text),
                Ok(Event::GeneralRef(name)) if in_text => current.extend(reference(&name)),
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    // Sheet names, in order.
    let mut names = Vec::new();
    if let Ok(xml) = entry(&mut archive, "xl/workbook.xml") {
        let mut reader = Reader::from_str(&xml);
        loop {
            match reader.read_event() {
                Ok(Event::Empty(tag)) | Ok(Event::Start(tag)) if local(tag.name().0) == "sheet" => {
                    for attribute in tag.attributes().flatten() {
                        if attribute.key.0 == "name" {
                            names.push(
                                attribute
                                    .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                    .map(|v| v.into_owned())
                                    .unwrap_or_default(),
                            );
                        }
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    let mut parts = Vec::new();
    for (index, (_, name)) in numbered(&archive, "xl/worksheets/sheet").into_iter().enumerate() {
        let xml = entry(&mut archive, &name)?;
        let mut reader = Reader::from_str(&xml);
        let mut text = String::new();
        let (mut cell_type, mut in_value, mut row_has_cells) = (String::new(), false, false);
        let mut raw = String::new();
        loop {
            match reader.read_event() {
                Ok(Event::Start(tag)) => match local(tag.name().0) {
                    "row" => row_has_cells = false,
                    "c" => {
                        cell_type.clear();
                        for attribute in tag.attributes().flatten() {
                            if attribute.key.0 == "t" {
                                cell_type = attribute.value.to_string();
                            }
                        }
                    }
                    "v" | "t" => {
                        in_value = true;
                        raw.clear();
                    }
                    _ => {}
                },
                Ok(Event::End(tag)) => match local(tag.name().0) {
                    "row" => {
                        if row_has_cells {
                            text.push('\n');
                        }
                    }
                    "v" | "t" => {
                        in_value = false;
                        // A cell's value can come in pieces (text, then `&amp;`, then text): it is used whole, here.
                        let value = if cell_type == "s" {
                            raw.trim().parse::<usize>().ok().and_then(|i| shared.get(i)).cloned().unwrap_or_default()
                        } else {
                            std::mem::take(&mut raw)
                        };
                        if !value.is_empty() {
                            if row_has_cells {
                                text.push('\t');
                            }
                            text.push_str(&value);
                            row_has_cells = true;
                        }
                    }
                    _ => {}
                },
                Ok(Event::Text(value)) if in_value => raw.push_str(&value),
                Ok(Event::GeneralRef(name)) if in_value => raw.extend(reference(&name)),
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            if text.len() > MAX_CHARS {
                break;
            }
        }
        let label = names.get(index).cloned().unwrap_or_else(|| format!("Sheet {}", index + 1));
        if !text.trim().is_empty() {
            parts.push(Part { label: Some(format!("Sheet: {label}")), text: format!("{label}\n{text}") });
        }
    }
    Ok(parts)
}

fn open_document(bytes: Vec<u8>) -> Result<String> {
    let mut archive = open(bytes)?;
    let xml = entry(&mut archive, "content.xml")?;
    Ok(xml_text(&xml, &["p", "h", "span", "a"], &["p", "h", "table-row", "line-break"], &["tab", "table-cell"]))
}

fn epub(bytes: Vec<u8>) -> Result<String> {
    let mut archive = open(bytes)?;
    let mut names: Vec<String> = archive
        .file_names()
        .filter_map(|name| name.ok())
        .filter(|name| name.ends_with(".xhtml") || name.ends_with(".html") || name.ends_with(".htm"))
        .map(|name| name.into_owned())
        .collect();
    names.sort();
    let mut out = String::new();
    for name in names {
        if let Ok(page) = entry(&mut archive, &name) {
            out.push_str(&html(&page));
            out.push_str("\n\n");
        }
        if out.len() > MAX_CHARS {
            break;
        }
    }
    Ok(out)
}

/// The visible text of an HTML page: tags dropped, scripts and styles with their content, blocks as lines.
pub fn html(source: &str) -> String {
    let mut out = String::with_capacity(source.len() / 2);
    let mut rest = source;
    let mut skip_until: Option<&str> = None;
    while let Some(open) = rest.find('<') {
        if skip_until.is_none() {
            out.push_str(&entities(&rest[..open]));
        }
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else { break };
        let tag = after[..close].trim().to_ascii_lowercase();
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if let Some(until) = skip_until {
            if tag.starts_with('/') && name == until {
                skip_until = None;
            }
        } else if !tag.starts_with('/') && !tag.ends_with('/') {
            skip_until = match name.as_str() {
                "script" => Some("script"),
                "style" => Some("style"),
                "noscript" => Some("noscript"),
                "svg" => Some("svg"),
                _ => None,
            };
        }
        if matches!(
            name.as_str(),
            "p" | "div"
                | "br"
                | "li"
                | "tr"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "section"
                | "article"
                | "blockquote"
                | "pre"
                | "title"
                | "table"
                | "ul"
                | "ol"
        ) {
            out.push('\n');
        } else if matches!(name.as_str(), "td" | "th") {
            out.push('\t');
        }
        rest = &after[close + 1..];
    }
    if skip_until.is_none() {
        out.push_str(&entities(rest));
    }
    out
}

fn entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        // An entity's name is short: look for its `;` nearby only, or a page of bare `&`s takes forever.
        let end = tail.bytes().take(11).position(|byte| byte == b';');
        let replaced = end.and_then(|end| {
            let name = &tail[..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|n| n.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, end))
        });
        match replaced {
            Some((c, end)) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text of an RTF file: control words dropped, \par as a line, \'hh and \uN as their characters. Font tables,
/// pictures and the like (destinations) are skipped.
pub fn rtf(source: &str) -> String {
    const SKIPPED: &[&str] = &[
        "fonttbl",
        "colortbl",
        "stylesheet",
        "info",
        "pict",
        "object",
        "header",
        "footer",
        "themedata",
        "datastore",
        "latentstyles",
        "generator",
        "listtable",
        "listoverridetable",
        "rsidtbl",
        "xmlnstbl",
    ];
    let bytes = source.as_bytes();
    let mut out = String::new();
    let mut depth = 0usize;
    let mut skip_depth: Option<usize> = None;
    let mut i = 0;
    let mut pending_skip = 0usize; // characters to drop after \uN
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                match bytes[i] {
                    b'\\' | b'{' | b'}' => {
                        if skip_depth.is_none() {
                            out.push(bytes[i] as char);
                        }
                        i += 1;
                    }
                    b'\'' => {
                        let hex = source.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
                        if let Some(byte) = hex {
                            if pending_skip > 0 {
                                pending_skip -= 1;
                            } else if skip_depth.is_none() {
                                out.push(byte as char);
                            }
                        }
                        i += 3;
                    }
                    b'*' => {
                        skip_depth.get_or_insert(depth);
                        i += 1;
                    }
                    b'~' => {
                        out.push(' ');
                        i += 1;
                    }
                    _ => {
                        let start = i;
                        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word = &source[start..i];
                        let number_start = i;
                        if i < bytes.len() && bytes[i] == b'-' {
                            i += 1;
                        }
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        let number: Option<i32> = source[number_start..i].parse().ok();
                        if i < bytes.len() && bytes[i] == b' ' {
                            i += 1;
                        }
                        if word.is_empty() {
                            // A backslash before something that isn't a control word: step over that whole character.
                            i = i.max(start + source[start..].chars().next().map_or(1, char::len_utf8));
                            continue;
                        }
                        if SKIPPED.contains(&word) {
                            skip_depth.get_or_insert(depth);
                        } else if skip_depth.is_none() {
                            match word {
                                "par" | "line" | "row" | "sect" | "page" => out.push('\n'),
                                "tab" | "cell" => out.push('\t'),
                                "u" => {
                                    if let Some(code) = number {
                                        let code = if code < 0 { (code + 65536) as u32 } else { code as u32 };
                                        if let Some(c) = char::from_u32(code) {
                                            out.push(c);
                                        }
                                        pending_skip = 1;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            // Inside a character (after a malformed \' escape): on to the next one.
            _ if !source.is_char_boundary(i) => i += 1,
            _ => {
                let c = source[i..].chars().next().unwrap();
                if pending_skip > 0 {
                    pending_skip -= 1;
                } else if skip_depth.is_none() {
                    out.push(c);
                }
                i += c.len_utf8();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn archive(path: &Path, entries: &[(&str, &str)]) {
        let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, content) in entries {
            writer.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn word_documents() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.docx");
        archive(
            &path,
            &[(
                "word/document.xml",
                r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:t>Hợp đồng thuê nhà</w:t></w:r></w:p>
            <w:p><w:r><w:t>Pets are </w:t></w:r><w:r><w:t>allowed &amp; welcome.</w:t></w:r></w:p>
            </w:body></w:document>"#,
            )],
        );
        let parts = read(&path).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].text, "Hợp đồng thuê nhà\nPets are allowed & welcome.");
    }

    #[test]
    fn spreadsheets_by_sheet() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.xlsx");
        archive(
            &path,
            &[
                (
                    "xl/sharedStrings.xml",
                    "<sst><si><t>Item</t></si><si><r><t>Cof</t></r><r><t>fee</t></r></si><si><t>R&amp;D</t></si></sst>",
                ),
                (
                    "xl/workbook.xml",
                    r#"<workbook><sheets><sheet name="Budget &amp; plan" sheetId="1"/></sheets></workbook>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet><sheetData>
                <row><c t="s"><v>0</v></c><c><v>2026</v></c></row>
                <row><c t="s"><v>1</v></c><c><v>4.5</v></c></row>
                <row><c t="s"><v>2</v></c><c t="inlineStr"><is><t>Tea &amp; cake</t></is></c></row></sheetData></worksheet>"#,
                ),
            ],
        );
        let parts = read(&path).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].label.as_deref(), Some("Sheet: Budget & plan"));
        assert_eq!(parts[0].text, "Budget & plan\nItem 2026\nCoffee 4.5\nR&D Tea & cake");
    }

    #[test]
    fn slides_with_notes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pptx");
        archive(&path, &[
            ("ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>Roadmap</a:t></a:r></a:p></p:sld>"),
            ("ppt/slides/slide1.xml", "<p:sld><a:p><a:r><a:t>Welcome</a:t></a:r></a:p></p:sld>"),
            ("ppt/notesSlides/notesSlide1.xml", "<p:notes><a:p><a:r><a:t>Say hello first</a:t></a:r></a:p><a:p><a:r><a:t>1</a:t></a:r></a:p></p:notes>"),
        ]);
        let parts = read(&path).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].label.as_deref(), Some("Slide 1"));
        assert_eq!(parts[0].text, "Welcome\n\nNotes: Say hello first");
        assert_eq!(parts[1].text, "Roadmap");
    }

    #[test]
    fn html_and_rtf_lose_their_markup() {
        let page = "<html><head><style>p{color:red}</style><script>var a='<p>no</p>';</script></head>\
                    <body><h1>Title</h1><p>Fish &amp; chips &#233;</p></body></html>";
        assert_eq!(tidy(&html(page)), "Title\n\nFish & chips é");
        let document = r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}\f0 Hello \b world\b0\par caf\'e9 \u272?{\*\generator x;}}";
        assert_eq!(tidy(&rtf(document)), "Hello world\ncafé Đ");
    }

    #[test]
    fn rtf_with_odd_bytes_after_a_backslash() {
        // A backslash before a letter outside ASCII, or a \' with too few hex digits before one, is malformed but
        // must not stop the reading.
        assert_eq!(tidy(&rtf(r"{\rtf1 caf\é au lait}")), "caf au lait");
        assert_eq!(tidy(&rtf(r"{\rtf1 a\'4é b}")), "a b");
        assert_eq!(tidy(&rtf(r"{\rtf1 x\")), "x");
    }

    #[test]
    fn pages_full_of_ampersands_read_quickly() {
        let page = "&".repeat(2_000_000);
        let started = std::time::Instant::now();
        assert_eq!(html(&page).len(), page.len());
        assert!(started.elapsed().as_secs() < 2, "took {:?}", started.elapsed());
        assert_eq!(html("a &amp;&lt; &#x41;&#66; &bogus; &"), "a &< AB &bogus; &");
    }

    #[test]
    fn an_archive_that_unpacks_to_too_much() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pptx");
        // Ten slides of 60 MB each squeeze to almost nothing; together they're more than one file may unpack to.
        let big = format!("<p:sld><a:p><a:r><a:t>Slide</a:t></a:r></a:p>{}</p:sld>", " ".repeat(60 << 20));
        let names: Vec<String> = (1..=10).map(|n| format!("ppt/slides/slide{n}.xml")).collect();
        let entries: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), big.as_str())).collect();
        archive(&path, &entries);
        assert!(std::fs::metadata(&path).unwrap().len() < 10 << 20);
        let mut opened = open(std::fs::read(&path).unwrap()).unwrap();
        let mut read = 0u64;
        for name in &names {
            read += entry(&mut opened, name).map_or(0, |text| text.len() as u64);
        }
        assert!(read <= MAX_ARCHIVE_BYTES, "{read}");
        assert!(read > 0);
    }

    #[test]
    fn text_encodings() {
        assert_eq!(decode(b"\xEF\xBB\xBFhello"), "hello");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode("xin chào".as_bytes()), "xin chào");
    }
}
