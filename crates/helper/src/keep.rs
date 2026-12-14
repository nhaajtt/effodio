//! What the person made by hand, kept apart from what Effodio reads from their files.
//!
//! The index can always be made again from the files, so losing it costs only time. These can't be made again: the
//! settings (which folders, the rules), the names given to people and which faces carry them, and the saved searches.
//! `export` writes them to one file locked by a passphrase, which opens on any computer; `import` puts them back, also
//! into an index that was made again.

use anyhow::{anyhow, bail, Context, Result};
use effodio_core::config::Config;
use effodio_core::private;
use effodio_core::rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;

const VERSION: u64 = 1;

fn has(db: &Connection, table: &str) -> bool {
    db.query_row("SELECT 1 FROM sqlite_master WHERE name = ?", [table], |_| Ok(())).optional().ok().flatten().is_some()
}

pub fn gather(db: &Connection, settings: &Config) -> Result<Value> {
    // The door's token is a secret of this computer, not a choice: a new one is made when the door is turned on.
    let mut settings = settings.clone();
    settings.door.token.clear();
    let mut people = Vec::new();
    let mut faces = Vec::new();
    if has(db, "people") {
        let mut select = db.prepare("SELECT name, created FROM people ORDER BY id")?;
        for row in select
            .query_map([], |row| Ok(json!({"name": row.get::<_, String>(0)?, "created": row.get::<_, f64>(1)?})))?
        {
            people.push(row?);
        }
    }
    if has(db, "faces") {
        // Only faces somebody named or un-named by hand: the rest follow from those by likeness.
        let mut select = db.prepare(
            "SELECT files.path, faces.x, faces.y, faces.w, faces.h, people.name
             FROM faces JOIN files ON files.id = faces.file LEFT JOIN people ON people.id = faces.person
             WHERE faces.fixed = 1 ORDER BY faces.id",
        )?;
        let rows = select.query_map([], |row| {
            Ok(json!({"path": row.get::<_, String>(0)?, "x": row.get::<_, f64>(1)?, "y": row.get::<_, f64>(2)?,
                      "w": row.get::<_, f64>(3)?, "h": row.get::<_, f64>(4)?, "person": row.get::<_, Option<String>>(5)?}))
        })?;
        for row in rows {
            faces.push(row?);
        }
    }
    let mut collections = Vec::new();
    let mut select = db.prepare("SELECT name, query, created FROM collections ORDER BY id")?;
    for row in select.query_map([], |row| {
        Ok(json!({"name": row.get::<_, String>(0)?, "query": row.get::<_, String>(1)?, "created": row.get::<_, f64>(2)?}))
    })? {
        collections.push(row?);
    }
    Ok(json!({
        "effodio_export": VERSION,
        "made": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "settings": settings,
        "people": people,
        "faces": faces,
        "collections": collections,
    }))
}

/// Writes what was made by hand to `file`, locked by `passphrase`. Returns how many of each.
pub fn export(db: &Connection, settings: &Config, passphrase: &str, file: &Path) -> Result<Value> {
    // Only an earlier export (or nothing) is replaced: a file of the person that is something else is never overwritten.
    if let Ok(mut old) = std::fs::File::open(file) {
        use std::io::Read;
        let mut head = [0u8; 8];
        let read = old.read(&mut head).unwrap_or(0);
        if read > 0 && !private::is_export(&head[..read]) {
            bail!("{} is not an Effodio export, so it is not replaced; choose another name", file.display());
        }
    }
    let data = gather(db, settings)?;
    let locked = private::lock_with_passphrase(passphrase, &serde_json::to_vec(&data)?)?;
    effodio_core::vault::write_atomic(file, &locked)?;
    Ok(json!({
        "file": file,
        "people": data["people"].as_array().map(Vec::len),
        "faces": data["faces"].as_array().map(Vec::len),
        "collections": data["collections"].as_array().map(Vec::len),
    }))
}

/// Puts an export back. Names and saved searches that are there already are left alone; a face is matched by its file
/// and where it sits in the picture, so faces not read yet are counted as waiting: import again after the files are read.
pub fn import(db: &Connection, passphrase: &str, file: &Path) -> Result<Value> {
    let bytes = std::fs::read(file).with_context(|| format!("can't read {}", file.display()))?;
    let data: Value = serde_json::from_slice(&private::unlock_with_passphrase(passphrase, &bytes)?)
        .map_err(|_| anyhow!("the export is damaged"))?;
    if data["effodio_export"].as_u64() != Some(VERSION) {
        bail!("this export was made by a version of Effodio that this one can't read");
    }
    let (mut people, mut collections, mut matched, mut waiting) = (0, 0, 0, 0);
    if has(db, "people") {
        for person in data["people"].as_array().into_iter().flatten() {
            let name = person["name"].as_str().unwrap_or_default();
            if !name.is_empty() {
                people += db.execute(
                    "INSERT OR IGNORE INTO people(name, created) VALUES(?, ?)",
                    params![name, person["created"].as_f64().unwrap_or(0.0)],
                )?;
            }
        }
    }
    for collection in data["collections"].as_array().into_iter().flatten() {
        let (name, query) =
            (collection["name"].as_str().unwrap_or_default(), collection["query"].as_str().unwrap_or_default());
        let known: Option<i64> = db
            .query_row("SELECT id FROM collections WHERE name = ? AND query = ?", params![name, query], |row| {
                row.get(0)
            })
            .optional()?;
        if known.is_none() && !name.is_empty() {
            collections += db.execute(
                "INSERT INTO collections(name, query, created) VALUES(?, ?, ?)",
                params![name, query, collection["created"].as_f64().unwrap_or(0.0)],
            )?;
        }
    }
    for face in data["faces"].as_array().into_iter().flatten() {
        if !has(db, "faces") {
            waiting += 1;
            continue;
        }
        let place = |key: &str| face[key].as_f64().unwrap_or(-1.0);
        let found: Option<i64> = db
            .query_row(
                "SELECT faces.id FROM faces JOIN files ON files.id = faces.file
                 WHERE files.path = ?1 AND abs(faces.x - ?2) < 0.004 AND abs(faces.y - ?3) < 0.004
                   AND abs(faces.w - ?4) < 0.004 AND abs(faces.h - ?5) < 0.004",
                params![face["path"].as_str().unwrap_or_default(), place("x"), place("y"), place("w"), place("h")],
                |row| row.get(0),
            )
            .optional()?;
        match found {
            Some(id) => {
                let person: Option<i64> = match face["person"].as_str() {
                    Some(name) => {
                        db.query_row("SELECT id FROM people WHERE name = ?", [name], |row| row.get(0)).optional()?
                    }
                    None => None,
                };
                db.execute("UPDATE faces SET person = ?, fixed = 1 WHERE id = ?", params![person, id])?;
                matched += 1;
            }
            None => waiting += 1,
        }
    }
    Ok(
        json!({"people": people, "collections": collections, "faces": matched, "faces_waiting": waiting, "settings": data["settings"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use effodio_core::store::Store;

    #[test]
    fn what_was_made_by_hand_goes_out_and_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_with(&folder.path().join("a.db"), None).unwrap();
        crate::faces::prepare(&store.db).unwrap();
        store.db.execute("INSERT INTO files(id, path, root, kind, size, mtime) VALUES(1, 'C:\\p\\a.jpg', 'C:\\p', 'image', 1, 1)", []).unwrap();
        store.db.execute("INSERT INTO people(id, name, created) VALUES(1, 'Grandma Rosalind', 5)", []).unwrap();
        store.db.execute("INSERT INTO faces(file, x, y, w, h, score, vec, person, fixed) VALUES(1, .1, .2, .3, .3, 1, x'00', 1, 1)", []).unwrap();
        store
            .db
            .execute("INSERT INTO collections(name, query, created) VALUES('Taxes 2025', 'receipts', 9)", [])
            .unwrap();
        let mut settings = Config::default();
        settings.door.token = "secret-token-secret-token-0000".into();
        let file = folder.path().join("keep.effodio");
        export(&store.db, &settings, "a long passphrase", &file).unwrap();
        let raw = std::fs::read(&file).unwrap();
        for planted in ["Rosalind", "Taxes", "receipts", "secret-token"] {
            assert!(
                !raw.windows(planted.len()).any(|w| w == planted.as_bytes()),
                "{planted} is in the export in the clear"
            );
        }
        // Into a new index that has read the same photo again, and not yet read another.
        let again = Store::open_with(&folder.path().join("b.db"), None).unwrap();
        crate::faces::prepare(&again.db).unwrap();
        again.db.execute("INSERT INTO files(id, path, root, kind, size, mtime) VALUES(1, 'C:\\p\\a.jpg', 'C:\\p', 'image', 1, 1)", []).unwrap();
        again
            .db
            .execute("INSERT INTO faces(file, x, y, w, h, score, vec) VALUES(1, .1005, .2, .3, .3, 1, x'00')", [])
            .unwrap();
        assert!(import(&again.db, "wrong passphrase!", &file).is_err());
        let done = import(&again.db, "a long passphrase", &file).unwrap();
        assert_eq!(
            (done["people"].as_i64(), done["collections"].as_i64(), done["faces"].as_i64()),
            (Some(1), Some(1), Some(1))
        );
        let name: String = again
            .db
            .query_row(
                "SELECT people.name FROM faces JOIN people ON people.id = faces.person WHERE faces.fixed = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(name, "Grandma Rosalind");
        assert_eq!(done["settings"]["door"]["token"], "");
        // Twice changes nothing.
        let twice = import(&again.db, "a long passphrase", &file).unwrap();
        assert_eq!((twice["people"].as_i64(), twice["collections"].as_i64()), (Some(0), Some(0)));
    }

    #[test]
    fn a_file_that_is_not_an_export_is_never_overwritten() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_with(&folder.path().join("a.db"), None).unwrap();
        crate::faces::prepare(&store.db).unwrap();
        let settings = Config::default();
        let theirs = folder.path().join("thesis.docx");
        std::fs::write(&theirs, b"years of work").unwrap();
        assert!(export(&store.db, &settings, "a long passphrase", &theirs).is_err());
        assert_eq!(std::fs::read(&theirs).unwrap(), b"years of work");
        // An earlier export of ours, and a name not used yet, are fine.
        let mine = folder.path().join("keep.effodio");
        export(&store.db, &settings, "a long passphrase", &mine).unwrap();
        export(&store.db, &settings, "a long passphrase", &mine).unwrap();
        assert!(private::is_export(&std::fs::read(&mine).unwrap()));
    }
}
