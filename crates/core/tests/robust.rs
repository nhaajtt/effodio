//! Whatever bytes or text arrive, the readers and parsers return (an error is fine, a panic or a hang is not), and
//! what has a rule obeys it: the query parser, the path rules, the folder filter, the score scale.

use effodio_core::kinds::{FileKind, Modality};
use effodio_core::query;
use effodio_core::readers::{images, office, pdf};
use effodio_core::rules::{self, Custom};
use effodio_core::search::{in_folder, meaning};
use effodio_core::text;
use proptest::prelude::*;
use std::path::Path;

fn written(extension: &str, bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(format!("input.{extension}"));
    std::fs::write(&file, bytes).unwrap();
    (folder, file)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn documents_of_any_bytes_return(bytes in proptest::collection::vec(any::<u8>(), 0..4096), pick in 0usize..9) {
        let extension = ["docx", "xlsx", "pptx", "odt", "epub", "rtf", "html", "txt", "ods"][pick];
        let (_folder, file) = written(extension, &bytes);
        let _ = office::read(&file);
    }

    #[test]
    fn a_zip_that_is_cut_or_flipped_returns(cut in 0usize..1500, flip in 0usize..1500, value in any::<u8>()) {
        // A real small docx, damaged.
        let mut docx = Vec::new();
        {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut docx));
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("word/document.xml", options).unwrap();
            zip.write_all(b"<w:document xmlns:w=\"x\"><w:body><w:p><w:r><w:t>Harbour tide tables</w:t></w:r></w:p></w:body></w:document>").unwrap();
            zip.finish().unwrap();
        }
        if flip < docx.len() { docx[flip] = value; }
        docx.truncate(docx.len().saturating_sub(cut % (docx.len() + 1)));
        let (_folder, file) = written("docx", &docx);
        let _ = office::read(&file);
    }

    #[test]
    fn pdfs_of_any_bytes_return(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let mut pdf_bytes = b"%PDF-1.4\n".to_vec();
        pdf_bytes.extend(bytes);
        let (_folder, file) = written("pdf", &pdf_bytes);
        let _ = pdf::page_texts(&file);
    }

    #[test]
    fn pictures_of_any_bytes_return(bytes in proptest::collection::vec(any::<u8>(), 0..4096), pick in 0usize..3) {
        let (_folder, file) = written(["jpg", "png", "webp"][pick], &bytes);
        let _ = images::load(&file);
        let _ = images::exif(&file);
    }

    #[test]
    fn markup_and_encodings_of_any_text_return(text in "\\PC{0,2000}", bytes in proptest::collection::vec(any::<u8>(), 0..2000)) {
        let _ = office::html(&text);
        let _ = office::rtf(&text);
        let _ = office::decode(&bytes);
    }

    #[test]
    fn queries_of_any_text_return_and_settle(input in "\\PC{0,200}") {
        let once = query::parse(&input, 2_000_000_000.0);
        // What is left as words is words: reading them again changes nothing.
        let again = query::parse(&once.text, 2_000_000_000.0);
        prop_assert_eq!(&again.text, &once.text);
        prop_assert!(!again.has_filters(), "{:?}", again);
    }

    #[test]
    fn queries_of_filter_like_text_return(input in "((kind|in|ext|after|before|color|person|with|subject|-|\"|:|[a-z0-9._-]{1,6}| ){1,12})") {
        let query = query::parse(&input, 2_000_000_000.0);
        if let (Some(after), Some(before)) = (query.after, query.before) {
            prop_assert!(after.is_finite() && before.is_finite());
        }
    }

    #[test]
    fn dates_of_any_text_return(value in "\\PC{0,40}") {
        let _ = query::parse_date(&value, 2_000_000_000.0, false);
        let _ = query::parse_date(&value, 2_000_000_000.0, true);
    }

    #[test]
    fn text_helpers_of_any_text_return(input in "\\PC{0,3000}", limit in 0usize..400) {
        let folded = text::fold(&input);
        prop_assert_eq!(text::fold(&folded), folded.clone());
        let (with_offsets, offsets) = text::fold_with_offsets(&input);
        prop_assert_eq!(&with_offsets, &folded);
        prop_assert_eq!(offsets.len(), with_offsets.len() + 1);
        prop_assert!(offsets.iter().all(|&at| at <= input.len()));
        let _ = text::tidy(&input);
        let _ = text::passages(&input, limit);
        let _ = text::excerpt(&input, limit);
        let _ = text::snippet(&input, &["a".to_string(), folded.chars().take(3).collect()], limit);
    }

    #[test]
    fn path_rules_of_any_name_return(name in "\\PC{0,60}", parent in "\\PC{0,30}", size in any::<u64>()) {
        let path = Path::new(&parent).join(&name);
        let _ = rules::accept(&path, size, false, &Custom::default());
        let _ = rules::is_secret(&path);
        let _ = rules::skip_folder(&path, &Custom { skip_folders: vec![name.clone()], ..Default::default() });
    }

    #[test]
    fn a_folder_filter_matches_whole_folder_names(
        outer in "[a-z0-9]{1,8}", wanted in "[a-z0-9]{1,8}", inner in "[a-z0-9]{1,8}", extra in "[a-z0-9-]{1,3}",
    ) {
        let inside = format!("c:\\{outer}\\{wanted}\\{inner}\\file.txt");
        prop_assert!(in_folder(&inside, &wanted));
        let longer = format!("c:\\{outer}\\{wanted}{extra}\\{inner}\\file.txt");
        let shorter_or_same_elsewhere = !(outer == wanted || inner == wanted || format!("{wanted}{extra}") == wanted);
        if shorter_or_same_elsewhere {
            prop_assert!(!in_folder(&longer, &wanted));
        }
        // The file's own name is not a folder.
        let as_file = format!("c:\\{outer}\\{inner}\\{wanted}");
        prop_assert!(!in_folder(&as_file, &wanted) || outer == wanted || inner == wanted);
    }

    #[test]
    fn the_score_scale_is_finite_and_keeps_order(scores in proptest::collection::vec(-1.0f32..1.0, 1..200)) {
        let modality = vec![Modality::Text; scores.len()];
        let sets = vec![true; scores.len()];
        let z = meaning(&scores, &modality, &sets);
        prop_assert!(z.iter().all(|v| v.is_finite()));
        for a in 0..scores.len() {
            for b in 0..scores.len() {
                if scores[a] > scores[b] {
                    prop_assert!(z[a] >= z[b]);
                }
            }
        }
        let _ = FileKind::Doc;
    }
}
