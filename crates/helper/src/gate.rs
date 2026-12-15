//! What may leave for a program that is not Effodio's window (the assistants' door, the local search door): the file
//! must be in the index, in a folder that was given, and looked at in its present state without a finding; and the very
//! text that is about to leave is looked at once more, whatever the record says.

use effodio_core::exposed::{self, Looked};
use effodio_core::kinds::FileKind;
use effodio_core::rusqlite::{Connection, OptionalExtension};
use std::path::Path;

/// What is said when something was left out because it may hold private data.
pub fn held_back(count: usize) -> String {
    let what = if count == 1 { "One result was" } else { "Some results were" };
    format!("{what} held back: it may hold private data (a card number, a key or a password), so it is not shown here.")
}

/// A file may be given when it is in the index, its path in the index is this very file, and it was looked at in its
/// present state without a finding. A file not looked at yet, or that could not be looked at before, is looked at now;
/// one that cannot be looked at is not given.
pub fn clear(db: &Connection, real: &Path, ocr: bool) -> Option<(i64, FileKind)> {
    let path = effodio_core::assistants::plain(real);
    let row: Option<(i64, String, String, i64, f64)> = db
        .query_row("SELECT id, path, kind, size, mtime FROM files WHERE path = ?1 COLLATE NOCASE", [&path], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()
        .ok()?;
    let (id, indexed_path, kind, size, mtime) = row?;
    // The index's own path must be this very file.
    if std::fs::canonicalize(&indexed_path).ok().as_deref() != Some(real) {
        return None;
    }
    let kind = FileKind::parse(&kind)?;
    match exposed::looked(db, id, size as u64, mtime) {
        Some(Looked::Clean) => Some((id, kind)),
        Some(Looked::Found) => None,
        Some(Looked::Unknown(_)) | None => {
            if exposed::standing(real, size as u64, mtime) != exposed::Standing::Same {
                return None;
            }
            match exposed::try_read_pieces(real, kind, ocr) {
                Ok(pieces) => {
                    let places = exposed::scan_pieces(&pieces);
                    exposed::set(db, id, &indexed_path, size as u64, mtime, &places).ok()?;
                    places.is_empty().then_some((id, kind))
                }
                Err(why) => {
                    let _ = exposed::set_unknown(db, id, size as u64, mtime, &why);
                    None
                }
            }
        }
    }
}
