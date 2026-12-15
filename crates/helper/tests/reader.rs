//! The reader process as the app starts it: the built helper, started as `effodio-helper reader`, in its AppContainer
//! and job, sent the bytes of a PDF and giving back its words.

use effodio_core::readers::sandbox::{Limits, Pool, Start};
use std::path::PathBuf;

fn pdf(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (number, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", number + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for offset in &offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

#[test]
fn the_helper_started_as_a_reader_reads_a_pdf_in_its_container() {
    let start =
        Start { program: PathBuf::from(env!("CARGO_BIN_EXE_effodio-helper")), arguments: vec!["reader".into()] };
    let pool = Pool::new(start, Limits::default(), 1);
    let pages = pool.pdf(&pdf("harbour lanternfish")).unwrap();
    assert!(pages.join(" ").contains("lanternfish"), "{pages:?}");
    let again = pool.pdf(&pdf("second one")).unwrap();
    assert!(again.join(" ").contains("second"));
    assert_eq!(pool.started(), 1, "one reader served both files");
}
