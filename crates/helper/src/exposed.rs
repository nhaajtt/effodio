//! The helper's side of Exposed: the list of findings, looking again at files already indexed, showing one value, "not a
//! problem", and the Recycle Bin. A value is only ever put into the answer to `exposed_reveal`; nothing here writes one
//! anywhere.

use anyhow::{anyhow, Result};
use effodio_core::exposed;
use effodio_core::kinds::FileKind;
use effodio_core::store::Store;
use serde_json::{json, Value};

/// Text of a picture as the index holds it (read once when the picture was indexed).
fn indexed_words(store: &Store, file: i64) -> Option<String> {
    store
        .db
        .query_row(
            "SELECT f.original FROM segments s JOIN fts f ON f.rowid = s.id WHERE s.file = ? AND s.kind = 'ocr' LIMIT 1",
            [file],
            |row| row.get::<_, Option<String>>(0),
        )
        .ok()
        .flatten()
}

/// Whether a picture was read and had no words in it (as the indexer wrote down when it read it).
fn no_words(store: &Store, file: i64) -> bool {
    store
        .db
        .query_row("SELECT info FROM files WHERE id = ?", [file], |row| row.get::<_, String>(0))
        .ok()
        .and_then(|info| serde_json::from_str::<Value>(&info).ok())
        .is_some_and(|info| info["words"] == "none")
}

/// Whether the recording or video was listened to (what was said is in the index, if anything was).
fn listened(store: &Store, file: i64) -> bool {
    store.db.query_row("SELECT 1 FROM speech_scans WHERE file = ?", [file], |_| Ok(())).is_ok()
}

/// Looks at up to `limit` files after id `after`, from what the index already has for pictures and from the files for the
/// rest. Returns the next place to start, or null when all were looked at.
fn rescan(store: &Store, after: i64, limit: i64) -> Result<Value> {
    let mut select = store
        .db
        .prepare("SELECT id, path, kind, size, mtime FROM files WHERE id > ? AND state IN ('done', 'partial') ORDER BY id LIMIT ?")?;
    let rows = select
        .query_map([after, limit], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, f64>(4)?,
            ))
        })?
        .collect::<effodio_core::rusqlite::Result<Vec<_>>>()?;
    let mut last = after;
    for (id, path, kind, size, mtime) in &rows {
        last = *id;
        let kind = FileKind::parse(kind).unwrap_or(FileKind::Doc);
        // Three outcomes: looked at (clean or with findings), or not known with the reason. A file that cannot be read
        // now keeps what was known about it.
        let pieces: std::result::Result<Vec<String>, String> = match kind {
            FileKind::Image | FileKind::Screenshot => match indexed_words(store, *id) {
                Some(words) => Ok(vec![words]),
                None if no_words(store, *id) => Ok(Vec::new()),
                None => Err(exposed::WORDS_NOT_READ.to_string()),
            },
            FileKind::Audio | FileKind::Video if listened(store, *id) => Ok(exposed::spoken_pieces(&store.db, *id)),
            _ => exposed::try_pieces(std::path::Path::new(path), kind, None),
        };
        match pieces {
            Ok(pieces) => exposed::set(&store.db, *id, path, *size as u64, *mtime, &exposed::scan_pieces(&pieces))?,
            Err(why) => exposed::set_unknown(&store.db, *id, *size as u64, *mtime, &why)?,
        }
    }
    let (open, files) = exposed::counts(&store.db)?;
    Ok(
        json!({"next": if (rows.len() as i64) < limit { Value::Null } else { json!(last) }, "checked": rows.len(), "open": open, "files": files}),
    )
}

pub fn handle(store: &mut Store, request: &Value) -> Option<Result<Value>> {
    let op = request["op"].as_str()?;
    let answer = match op {
        "exposed_list" => (|| {
            let rows = exposed::list(&store.db, request["ignored"].as_bool().unwrap_or(false))?;
            let (open, files) = exposed::counts(&store.db)?;
            Ok(json!({"rows": rows, "open": open, "files": files}))
        })(),
        "exposed_rescan" => rescan(
            store,
            request["after"].as_i64().unwrap_or(0),
            request["limit"].as_i64().unwrap_or(200).clamp(1, 1000),
        ),
        "exposed_clear" => exposed::clear(&store.db).map(|_| json!({})),
        "exposed_ignore" => (|| {
            let id = request["finding"].as_i64().ok_or_else(|| anyhow!("which finding?"))?;
            exposed::dismiss(&store.db, id, request["ignore"].as_bool().unwrap_or(true))?;
            Ok(json!({}))
        })(),
        "exposed_reveal" => (|| {
            let id = request["finding"].as_i64().ok_or_else(|| anyhow!("which finding?"))?;
            let ocr = effodio_core::config::Config::read().map(|c| c.ocr).unwrap_or(true);
            Ok(match exposed::reveal_finding(&store.db, id, ocr)? {
                Ok(value) => json!({"value": value}),
                Err(reason) => json!({"refused": reason}),
            })
        })(),
        "exposed_recycle" => (|| {
            let id = request["finding"].as_i64().ok_or_else(|| anyhow!("which finding?"))?;
            Ok(match exposed::recycle_finding(&store.db, id, &exposed::recycle_bin)? {
                Ok(path) => {
                    store.forget_file(std::path::Path::new(&path))?;
                    json!({"recycled": true})
                }
                Err(reason) => json!({"refused": reason}),
            })
        })(),
        _ => return None,
    };
    Some(answer)
}
