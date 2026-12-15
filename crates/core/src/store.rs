//! The index: one SQLite file with every file, its segments (each with a half-precision vector or none) and a keyword
//! index over names and text.

use crate::kinds::{FileKind, Modality, SegmentKind};
use crate::text;
use crate::vault::{self, Key};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};

pub const DIMENSION: usize = 768;

/// A vector as stored: 768 × float16, little endian (1.5 KB).
pub fn to_half(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vector.len() * 2);
    for &value in vector {
        out.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
    }
    out
}

pub fn from_half(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<2>().0.iter().map(|pair| half::f16::from_le_bytes([pair[0], pair[1]]).to_f32()).collect()
}

/// What keyword search knows a file by: its name and the two folders above it.
pub fn search_name(path: &Path) -> String {
    let mut parts: Vec<String> = path
        .ancestors()
        .skip(1)
        .take(2)
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    parts.reverse();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // "IMG_2214.jpg" also as "IMG 2214 jpg", so that parts of a name match.
    let spaced = name.replace(['_', '-', '.'], " ");
    parts.push(name);
    parts.push(spaced);
    parts.join(" ")
}

/// A file as the crawler saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub path: PathBuf,
    pub root: PathBuf,
    pub kind: FileKind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: f64,
}

/// One piece of a file, ready to store.
#[derive(Clone, Debug)]
pub struct Segment {
    pub kind: SegmentKind,
    pub modality: Modality,
    /// A PDF page (from 1), or seconds into a recording.
    pub loc: Option<f64>,
    pub loc_end: Option<f64>,
    /// What a result shows under the file's name.
    pub excerpt: Option<String>,
    /// The text keyword search matches, as written.
    pub text: Option<String>,
    pub vector: Option<Vec<f32>>,
    /// Added by the later pass over a long file: scored, but it doesn't set a query's scale.
    pub late: bool,
}

impl Segment {
    pub fn new(kind: SegmentKind, modality: Modality) -> Segment {
        Segment { kind, modality, loc: None, loc_end: None, excerpt: None, text: None, vector: None, late: false }
    }
}

#[derive(Clone, Debug)]
pub struct FileRow {
    pub id: i64,
    pub path: String,
    pub kind: FileKind,
    pub size: u64,
    pub modified: f64,
    pub state: String,
    pub progress: i64,
    pub info: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Counts {
    pub files: i64,
    pub pending: i64,
    pub partial: i64,
    pub failed: i64,
    pub segments: i64,
    pub vectors: i64,
    pub by_kind: Vec<(String, i64)>,
}

/// A connection to an index file, keyed before anything else is asked of it. Whatever SQLite keeps for the file besides
/// the file itself (the log, the rollback journal, spilled sort pages) is locked by the same key, and temporary tables
/// stay in memory.
pub(crate) fn connect(file: &Path, flags: OpenFlags, key: Option<&Key>) -> Result<Connection> {
    let db = Connection::open_with_flags(file, flags).with_context(|| format!("can't open {}", file.display()))?;
    if let Some(key) = key {
        // A wrong key is an answer, not an event: SQLCipher need not print it.
        db.execute_batch("PRAGMA cipher_log_level = NONE;").ok();
        db.execute_batch(&format!("PRAGMA key = \"{}\";", key.pragma()))?;
        db.pragma_update(None, "temp_store", "MEMORY")?;
    }
    Ok(db)
}

pub struct Store {
    pub db: Connection,
    pub file: PathBuf,
}

/// How the words for the person begin when a run died while it was reading a file.
pub const CRASHED_START: &str = "Effodio stopped while it was reading this file";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS files(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    root TEXT NOT NULL,
    kind TEXT NOT NULL,
    size INTEGER NOT NULL,
    mtime REAL NOT NULL,
    info TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'pending',
    progress INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    hash TEXT,
    indexed_at REAL
);
CREATE INDEX IF NOT EXISTS files_state ON files(state);
CREATE INDEX IF NOT EXISTS files_hash ON files(hash);
CREATE TABLE IF NOT EXISTS segments(
    id INTEGER PRIMARY KEY,
    file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    modality TEXT NOT NULL,
    loc REAL,
    loc_end REAL,
    excerpt TEXT,
    late INTEGER NOT NULL DEFAULT 0,
    vec BLOB
);
CREATE INDEX IF NOT EXISTS segments_file ON segments(file);
CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(
    name, body, original UNINDEXED, tokenize = 'porter unicode61 remove_diacritics 2'
);
-- The file the helper is reading right now. A row found at the start of a run belongs to a run that died on it.
CREATE TABLE IF NOT EXISTS reading(file INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE, started REAL NOT NULL);
-- The same for what is read after the first pass (faces, speech): which of them the helper was on.
CREATE TABLE IF NOT EXISTS reading_extra(what TEXT NOT NULL, file INTEGER NOT NULL, PRIMARY KEY(what, file));
CREATE TABLE IF NOT EXISTS collections(
    id INTEGER PRIMARY KEY, name TEXT NOT NULL, query TEXT NOT NULL, created REAL NOT NULL
);
";

impl Store {
    /// Opens the index under the key this program holds (see `vault`); with none, as a plain file (tests, tools). A plain
    /// index met while a key is held is locked first (`lock::upgrade`).
    pub fn open(file: &Path) -> Result<Store> {
        Store::open_with(file, vault::current().as_ref())
    }

    pub fn open_with(file: &Path, key: Option<&Key>) -> Result<Store> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).ok();
        }
        if let Some(key) = key {
            crate::lock::upgrade(file, key)?;
        }
        let db = connect(file, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE, key)?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        db.execute_batch(SCHEMA)?;
        db.execute_batch(crate::exposed::SCHEMA)?;
        crate::exposed::migrate(&db)?;
        db.execute_batch(crate::assistants::SCHEMA)?;
        Ok(Store { db, file: file.to_path_buf() })
    }

    pub fn open_read_only(file: &Path) -> Result<Store> {
        let key = vault::current();
        let db = connect(file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX, key.as_ref())?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(Store { db, file: file.to_path_buf() })
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM meta WHERE key = ?", [key], |row| row.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO meta(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Makes sure every vector in the index came from `source` (the model, its revision, the vector version). An
    /// index made by another one is emptied, so its files are read again. Returns whether it was.
    pub fn claim_vector_source(&self, source: &str) -> Result<bool> {
        self.claim_vector_source_with(source, usize::MAX)
    }

    /// As `claim_vector_source`; `crash_after` stops after that many steps, as a power cut would (for tests). All the
    /// steps are one transaction, so a stop in the middle changes nothing.
    fn claim_vector_source_with(&self, source: &str, crash_after: usize) -> Result<bool> {
        let current = self.meta("vector_source")?;
        if current.as_deref() == Some(source) {
            return Ok(false);
        }
        let emptied = current.is_some();
        let empty = [
            "DELETE FROM fts; DELETE FROM segments;",
            "UPDATE files SET state = 'pending', progress = 0, error = NULL, indexed_at = NULL;",
        ];
        let remember = "INSERT INTO meta(key, value) VALUES('vector_source', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value";
        let transaction = self.db.unchecked_transaction()?;
        let mut done = 0;
        if emptied {
            for step in empty {
                if done >= crash_after {
                    bail!("stopped after {done} steps");
                }
                transaction.execute_batch(step)?;
                done += 1;
            }
        }
        if done >= crash_after {
            bail!("stopped after {done} steps");
        }
        transaction.execute(remember, [source])?;
        transaction.commit()?;
        Ok(emptied)
    }

    /// Records what the crawler saw: new files and changed ones become pending, and files of `roots` that are gone
    /// leave the index. Returns (added, changed, removed).
    pub fn reconcile(&mut self, roots: &[PathBuf], seen: &[Seen]) -> Result<(usize, usize, usize)> {
        let transaction = self.db.transaction()?;
        let (mut added, mut changed, mut removed) = (0, 0, 0);
        {
            let mut known = std::collections::HashMap::new();
            let mut select = transaction.prepare("SELECT id, path, size, mtime, root FROM files")?;
            let rows = select.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            for row in rows {
                let (id, path, size, mtime, root) = row?;
                known.insert(path, (id, size, mtime, root));
            }
            let mut insert =
                transaction.prepare("INSERT INTO files(path, root, kind, size, mtime) VALUES(?, ?, ?, ?, ?)")?;
            let mut update = transaction.prepare(
                "UPDATE files SET size = ?, mtime = ?, kind = ?, root = ?, state = 'pending', progress = 0,
                 error = NULL, hash = NULL WHERE id = ?",
            )?;
            // Files at a path the index has not seen: new, or an old one that was moved.
            let mut fresh: Vec<&Seen> = Vec::new();
            for file in seen {
                let path = file.path.to_string_lossy().into_owned();
                match known.remove(&path) {
                    None => fresh.push(file),
                    Some((id, size, mtime, _)) => {
                        let root = file.root.to_string_lossy().into_owned();
                        if size != file.size as i64 || (mtime - file.modified).abs() > 1.0 {
                            delete_segments(&transaction, id)?;
                            update.execute(params![file.size as i64, file.modified, file.kind.as_str(), root, id])?;
                            changed += 1;
                        }
                    }
                }
            }
            // What's left wasn't seen: gone, or its folder isn't searched any more. A root that couldn't be crawled
            // this time (an unplugged drive, a share that's offline, a folder that can't be listed) keeps its files.
            let crawled: Vec<String> = roots.iter().map(|r| r.to_string_lossy().into_owned()).collect();
            let mut gone: Vec<(i64, String, i64, f64)> = Vec::new();
            for (path, (id, size, mtime, root)) in known {
                let folder_still_chosen = crawled.contains(&root);
                let root_exists = std::fs::read_dir(&root).is_ok();
                if folder_still_chosen && !root_exists {
                    continue;
                }
                gone.push((id, path, size, mtime));
            }
            // A file that is gone and a new one of the same size, time and kind, one to one with nothing else
            // like it, are the same file moved: the row keeps everything it holds (faces named by hand, words
            // read, vectors) and only its place changes. In any doubt the old row goes and the new one is read.
            let old: Vec<OldRow> = gone
                .iter()
                .map(|(id, _, size, mtime)| {
                    let kind: String =
                        transaction.query_row("SELECT kind FROM files WHERE id = ?", [id], |row| row.get(0))?;
                    Ok(OldRow { id: *id, size: *size, mtime: *mtime, kind })
                })
                .collect::<Result<_>>()?;
            let mut moved_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
            let mut taken: std::collections::HashSet<usize> = std::collections::HashSet::new();
            for (from, to) in pair_moves(&old, &fresh) {
                move_row(&transaction, old[from].id, fresh[to])?;
                taken.insert(to);
                moved_ids.insert(old[from].id);
            }
            for (at, file) in fresh.iter().enumerate() {
                if taken.contains(&at) {
                    continue;
                }
                insert.execute(params![
                    file.path.to_string_lossy(),
                    file.root.to_string_lossy(),
                    file.kind.as_str(),
                    file.size as i64,
                    file.modified
                ])?;
                added += 1;
            }
            for (id, ..) in &gone {
                if moved_ids.contains(id) {
                    continue;
                }
                delete_segments(&transaction, *id)?;
                transaction.execute("DELETE FROM files WHERE id = ?", [id])?;
                removed += 1;
            }
        }
        transaction.commit()?;
        Ok((added, changed, removed))
    }

    /// One file seen again (the watcher): pending when new or changed. Returns whether it needs indexing.
    pub fn touch(&mut self, file: &Seen) -> Result<bool> {
        let path = file.path.to_string_lossy().into_owned();
        let known: Option<(i64, i64, f64)> = self
            .db
            .query_row("SELECT id, size, mtime FROM files WHERE path = ?", [&path], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        match known {
            None => {
                self.db.execute(
                    "INSERT INTO files(path, root, kind, size, mtime) VALUES(?, ?, ?, ?, ?)",
                    params![path, file.root.to_string_lossy(), file.kind.as_str(), file.size as i64, file.modified],
                )?;
                Ok(true)
            }
            Some((id, size, mtime)) if size != file.size as i64 || (mtime - file.modified).abs() > 1.0 => {
                let transaction = self.db.transaction()?;
                delete_segments(&transaction, id)?;
                transaction.execute(
                    "UPDATE files SET size = ?, mtime = ?, state = 'pending', progress = 0, error = NULL, hash = NULL
                     WHERE id = ?",
                    params![file.size as i64, file.modified, id],
                )?;
                transaction.commit()?;
                Ok(true)
            }
            Some(_) => Ok(false),
        }
    }

    /// What the watcher gave together, one batch: paths that are gone (a file, or a folder with all it held), files the
    /// rules now leave out, and files seen. A gone row and a new file that are the same file moved keep the row, as in
    /// `reconcile`. A move that arrives in two rounds (the copy seen first, the original gone later) is the same: a
    /// forgotten row takes the place of the one row added after it that is alike and holds nothing by hand. Returns
    /// whether something is left to read.
    pub fn watched(&mut self, gone: &[PathBuf], left_out: &[PathBuf], seen: &[Seen]) -> Result<bool> {
        let transaction = self.db.transaction()?;
        let mut to_read = false;
        // The rows that lost their place: a gone path is a file or a folder, a left-out one a file.
        let mut lost: Vec<(i64, OldRow, bool)> = Vec::new();
        {
            let mut select = transaction.prepare(
                "SELECT id, size, mtime, kind FROM files WHERE path = ?1 OR (?2 AND path LIKE ?3 ESCAPE '\\')",
            )?;
            for (paths, folders) in [(gone, true), (left_out, false)] {
                for path in paths {
                    let exact = path.to_string_lossy().into_owned();
                    let prefix = format!("{}%", like_escape(&format!("{exact}{}", std::path::MAIN_SEPARATOR)));
                    let rows = select.query_map(params![exact, folders, prefix], |row| {
                        Ok(OldRow { id: row.get(0)?, size: row.get(1)?, mtime: row.get(2)?, kind: row.get(3)? })
                    })?;
                    for row in rows {
                        let row = row?;
                        if !lost.iter().any(|(id, ..)| *id == row.id) {
                            lost.push((row.id, row, folders));
                        }
                    }
                }
            }
        }
        // Files seen: a known one is read again when it changed, a new one is a candidate for a moved row.
        let mut fresh: Vec<&Seen> = Vec::new();
        for file in seen {
            let path = file.path.to_string_lossy().into_owned();
            let known: Option<(i64, i64, f64)> = transaction
                .query_row("SELECT id, size, mtime FROM files WHERE path = ?", [&path], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            match known {
                None => fresh.push(file),
                Some((id, size, mtime)) => {
                    if size != file.size as i64 || (mtime - file.modified).abs() > 1.0 {
                        delete_segments(&transaction, id)?;
                        transaction.execute(
                            "UPDATE files SET size = ?, mtime = ?, state = 'pending', progress = 0, error = NULL,
                             hash = NULL WHERE id = ?",
                            params![file.size as i64, file.modified, id],
                        )?;
                        to_read = true;
                    }
                }
            }
        }
        // Only what is gone can have moved; a file left out is still where it was.
        let candidates: Vec<usize> = (0..lost.len()).filter(|at| lost[*at].2).collect();
        let old: Vec<OldRow> = candidates
            .iter()
            .map(|at| OldRow {
                id: lost[*at].1.id,
                size: lost[*at].1.size,
                mtime: lost[*at].1.mtime,
                kind: lost[*at].1.kind.clone(),
            })
            .collect();
        let mut settled: std::collections::HashSet<i64> = std::collections::HashSet::new();
        let mut taken: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for (from, to) in pair_moves(&old, &fresh) {
            move_row(&transaction, old[from].id, fresh[to])?;
            settled.insert(old[from].id);
            taken.insert(to);
        }
        for (at, file) in fresh.iter().enumerate() {
            if taken.contains(&at) {
                continue;
            }
            transaction.execute(
                "INSERT INTO files(path, root, kind, size, mtime) VALUES(?, ?, ?, ?, ?)",
                params![
                    file.path.to_string_lossy(),
                    file.root.to_string_lossy(),
                    file.kind.as_str(),
                    file.size as i64,
                    file.modified
                ],
            )?;
            to_read = true;
        }
        // The rest is forgotten, unless a row added after it, alike and holding nothing by hand, shows that the file
        // went to a place the watcher told first: then the old row (with all it holds) takes that place.
        let by_hand = table_exists(&transaction, "faces");
        let lost_ids: std::collections::HashSet<i64> = lost.iter().map(|(id, ..)| *id).collect();
        for (id, row, folders) in &lost {
            if settled.contains(id) {
                continue;
            }
            if *folders {
                let like_this = lost
                    .iter()
                    .filter(|(other, o, f)| {
                        *f && !settled.contains(other) && alike(row, o.size as u64, o.mtime, &o.kind)
                    })
                    .count();
                let mut select = transaction
                    .prepare("SELECT id, path, root FROM files WHERE id > ? AND size = ? AND mtime = ? AND kind = ?")?;
                let later: Vec<(i64, String, String)> = select
                    .query_map(params![row.id, row.size, row.mtime, row.kind], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                drop(select);
                // Another row alike that was there before, or one that is going too, makes it a doubt.
                let doubt = transaction.query_row(
                    "SELECT COUNT(*) FROM files WHERE id <= ? AND id != ? AND size = ? AND mtime = ? AND kind = ?",
                    params![row.id, row.id, row.size, row.mtime, row.kind],
                    |r| r.get::<_, i64>(0),
                )? > 0;
                if let [(candidate, path, root)] = later.as_slice() {
                    let named = by_hand
                        && transaction.query_row(
                            "SELECT COUNT(*) FROM faces WHERE file = ? AND fixed = 1",
                            [candidate],
                            |r| r.get::<_, i64>(0),
                        )? > 0;
                    if like_this == 1 && !doubt && !named && !lost_ids.contains(candidate) {
                        delete_segments(&transaction, *candidate)?;
                        transaction.execute("DELETE FROM files WHERE id = ?", [candidate])?;
                        transaction
                            .execute("UPDATE files SET path = ?, root = ? WHERE id = ?", params![path, root, id])?;
                        transaction.execute(
                            "UPDATE fts SET name = ?, original = ? WHERE rowid IN (SELECT id FROM segments WHERE file = ? AND kind = 'name')",
                            params![text::fold(&search_name(Path::new(path))), search_name(Path::new(path)), id],
                        )?;
                        continue;
                    }
                }
            }
            delete_segments(&transaction, *id)?;
            transaction.execute("DELETE FROM files WHERE id = ?", [id])?;
        }
        transaction.commit()?;
        Ok(to_read)
    }

    /// A file that's gone (the watcher), or a whole folder (`path` as a prefix).
    pub fn forget(&mut self, path: &Path) -> Result<usize> {
        let exact = path.to_string_lossy().into_owned();
        let prefix = format!("{}%", like_escape(&format!("{exact}{}", std::path::MAIN_SEPARATOR)));
        let transaction = self.db.transaction()?;
        let ids: Vec<i64> = {
            let mut select = transaction.prepare("SELECT id FROM files WHERE path = ? OR path LIKE ? ESCAPE '\\'")?;
            let rows = select.query_map(params![exact, prefix], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in &ids {
            delete_segments(&transaction, *id)?;
            transaction.execute("DELETE FROM files WHERE id = ?", [id])?;
        }
        transaction.commit()?;
        Ok(ids.len())
    }

    /// One file leaves the index; nothing else, whatever else shares the start of its path.
    pub fn forget_file(&mut self, path: &Path) -> Result<bool> {
        let exact = path.to_string_lossy().into_owned();
        let transaction = self.db.transaction()?;
        let id: Option<i64> =
            transaction.query_row("SELECT id FROM files WHERE path = ?", [&exact], |row| row.get(0)).optional()?;
        if let Some(id) = id {
            delete_segments(&transaction, id)?;
            transaction.execute("DELETE FROM files WHERE id = ?", [id])?;
        }
        transaction.commit()?;
        Ok(id.is_some())
    }

    /// Files waiting to be read (`pending`), or long files waiting for their later pages (`partial`), smallest first
    /// within a kind so that the index fills quickly.
    pub fn waiting(&self, state: &str, limit: usize) -> Result<Vec<FileRow>> {
        let mut select = self.db.prepare(
            "SELECT id, path, kind, size, mtime, state, progress, info FROM files WHERE state = ?
             ORDER BY CASE kind WHEN 'screenshot' THEN 0 WHEN 'image' THEN 1 WHEN 'doc' THEN 2 WHEN 'pdf' THEN 3
                                WHEN 'audio' THEN 4 ELSE 5 END, size LIMIT ?",
        )?;
        let rows = select.query_map(params![state, limit as i64], file_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn file(&self, id: i64) -> Result<Option<FileRow>> {
        Ok(self
            .db
            .query_row(
                "SELECT id, path, kind, size, mtime, state, progress, info FROM files WHERE id = ?",
                [id],
                file_row,
            )
            .optional()?)
    }

    pub fn file_by_path(&self, path: &str) -> Result<Option<FileRow>> {
        Ok(self
            .db
            .query_row(
                "SELECT id, path, kind, size, mtime, state, progress, info FROM files WHERE path = ?",
                [path],
                file_row,
            )
            .optional()?)
    }

    /// Stores a file's segments. `state`: `done`, or `partial` with `progress` (the last page or passage read) when
    /// a later pass has more to do. `replace` drops what the file had (a first pass); a later pass adds to it.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &mut self, file: i64, name: &str, segments: &[Segment], info: &serde_json::Map<String, serde_json::Value>,
        state: &str, progress: i64, hash: Option<&str>, replace: bool,
    ) -> Result<()> {
        let transaction = self.db.transaction()?;
        if replace {
            delete_segments(&transaction, file)?;
        }
        {
            let mut insert = transaction.prepare(
                "INSERT INTO segments(file, kind, modality, loc, loc_end, excerpt, late, vec)
                 VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
            )?;
            let mut index = transaction.prepare("INSERT INTO fts(rowid, name, body, original) VALUES(?, ?, ?, ?)")?;
            for segment in segments {
                insert.execute(params![
                    file,
                    segment.kind.as_str(),
                    segment.modality.as_str(),
                    segment.loc,
                    segment.loc_end,
                    segment.excerpt,
                    segment.late as i64,
                    segment.vector.as_deref().map(to_half),
                ])?;
                let id = transaction.last_insert_rowid();
                let folded_name = if segment.kind == SegmentKind::Name { text::fold(name) } else { String::new() };
                match &segment.text {
                    Some(original) if !original.trim().is_empty() => {
                        index.execute(params![id, folded_name, text::fold(original), original])?;
                    }
                    _ if segment.kind == SegmentKind::Name => {
                        index.execute(params![id, folded_name, "", name])?;
                    }
                    _ => {}
                }
            }
        }
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        transaction.execute(
            "UPDATE files SET state = ?, progress = ?, info = ?, error = NULL, indexed_at = ?,
             hash = coalesce(?, hash) WHERE id = ?",
            params![state, progress, serde_json::Value::Object(info.clone()).to_string(), now, hash, file],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn fail(&self, file: i64, error: &str) -> Result<()> {
        let error: String = error.chars().take(300).collect();
        self.db.execute("UPDATE files SET state = 'failed', error = ? WHERE id = ?", params![error, file])?;
        Ok(())
    }

    /// Leaves a mark that the helper starts on this file. It stays until `done_reading`: a run that dies in the
    /// middle of the file (a decoder that crashes, memory that runs out) leaves it for the next run to find.
    pub fn start_reading(&self, file: i64) -> Result<()> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64());
        self.db
            .execute("INSERT OR REPLACE INTO reading(file, started) VALUES(?, ?)", params![file, now.unwrap_or(0.0)])?;
        Ok(())
    }

    /// The helper is through with this file, whatever came of it.
    pub fn done_reading(&self, file: i64) -> Result<()> {
        self.db.execute("DELETE FROM reading WHERE file = ?", [file])?;
        Ok(())
    }

    /// Marks found at the start of a run are files an earlier run died on: each becomes "could not be read", with the
    /// reason, and is left alone until it changes. Returns the paths and the reason given.
    pub fn settle_unfinished(&self) -> Result<Vec<(String, String)>> {
        let mut select =
            self.db.prepare("SELECT files.id, files.path FROM reading JOIN files ON files.id = reading.file")?;
        let found: Vec<(i64, String)> =
            select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        drop(select);
        let reason = format!(
            "{CRASHED_START} and the program ended in the middle of it, so the file is left out until it changes."
        );
        let mut settled = Vec::new();
        for (id, path) in found {
            self.fail(id, &reason)?;
            settled.push((path, reason.clone()));
        }
        self.db.execute("DELETE FROM reading", [])?;
        Ok(settled)
    }

    /// The same mark for work that comes after the first pass (`what`: "faces", "speech"), for the files it is on.
    pub fn start_extra(&self, what: &str, files: &[i64]) -> Result<()> {
        for file in files {
            self.db.execute("INSERT OR IGNORE INTO reading_extra(what, file) VALUES(?, ?)", params![what, file])?;
        }
        Ok(())
    }

    pub fn done_extra(&self, what: &str, files: &[i64]) -> Result<()> {
        for file in files {
            self.db.execute("DELETE FROM reading_extra WHERE what = ? AND file = ?", params![what, file])?;
        }
        Ok(())
    }

    /// The files an earlier run died on while doing `what`, and the marks are taken away. When one file stands alone
    /// the run was on that file alone; when there are several they went together, and the culprit is not known yet.
    pub fn take_extra(&self, what: &str) -> Result<Vec<i64>> {
        let mut select = self.db.prepare("SELECT file FROM reading_extra WHERE what = ? ORDER BY file")?;
        let files: Vec<i64> = select.query_map([what], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        drop(select);
        self.db.execute("DELETE FROM reading_extra WHERE what = ?", [what])?;
        Ok(files)
    }

    /// Failed files get another go (after an update that may read them).
    pub fn retry_failed(&self) -> Result<usize> {
        // A file the safe reader had to be ended for is not tried again until it changes.
        Ok(self.db.execute(
            "UPDATE files SET state = 'pending', error = NULL WHERE state = 'failed'
             AND coalesce(error, '') NOT LIKE ?1 AND coalesce(error, '') NOT LIKE ?2",
            [format!("{}%", crate::readers::sandbox::UNREADABLE_START), format!("{CRASHED_START}%")],
        )?)
    }

    pub fn counts(&self) -> Result<Counts> {
        let mut counts = Counts::default();
        let mut select = self.db.prepare("SELECT kind, state, COUNT(*) FROM files GROUP BY kind, state")?;
        let rows = select
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))?;
        let mut by_kind = std::collections::BTreeMap::new();
        for row in rows {
            let (kind, state, count) = row?;
            counts.files += count;
            match state.as_str() {
                "pending" => counts.pending += count,
                "partial" => counts.partial += count,
                "failed" => counts.failed += count,
                _ => {}
            }
            *by_kind.entry(kind).or_insert(0) += count;
        }
        counts.by_kind = by_kind.into_iter().collect();
        counts.segments = self.db.query_row("SELECT COUNT(*) FROM segments", [], |row| row.get(0))?;
        counts.vectors =
            self.db.query_row("SELECT COUNT(*) FROM segments WHERE vec IS NOT NULL", [], |row| row.get(0))?;
        Ok(counts)
    }

    pub fn failures(&self, limit: usize) -> Result<Vec<(String, String)>> {
        let mut select =
            self.db.prepare("SELECT path, coalesce(error, '') FROM files WHERE state = 'failed' LIMIT ?")?;
        let rows = select.query_map([limit as i64], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn file_row(row: &rusqlite::Row) -> rusqlite::Result<FileRow> {
    let info: String = row.get(7)?;
    Ok(FileRow {
        id: row.get(0)?,
        path: row.get(1)?,
        kind: FileKind::parse(&row.get::<_, String>(2)?).unwrap_or(FileKind::Doc),
        size: row.get::<_, i64>(3)? as u64,
        modified: row.get(4)?,
        state: row.get(5)?,
        progress: row.get(6)?,
        info: serde_json::from_str(&info).unwrap_or_default(),
    })
}

/// A row whose file is gone, as far as the matching of moves needs it.
struct OldRow {
    id: i64,
    size: i64,
    mtime: f64,
    kind: String,
}

fn alike(old: &OldRow, size: u64, mtime: f64, kind: &str) -> bool {
    old.size as u64 == size && old.mtime.to_bits() == mtime.to_bits() && old.kind == kind
}

/// Which gone row and which new file are the same file moved: alike in size, time and kind, one to one, with nothing
/// else like either of them. In any doubt nothing is paired. Returns (index in `old`, index in `fresh`).
fn pair_moves(old: &[OldRow], fresh: &[&Seen]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let mut taken: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (at, row) in old.iter().enumerate() {
        let old_like_this = old.iter().filter(|other| alike(row, other.size as u64, other.mtime, &other.kind)).count();
        let new_like_this: Vec<usize> = fresh
            .iter()
            .enumerate()
            .filter(|(_, file)| alike(row, file.size, file.modified, file.kind.as_str()))
            .map(|(to, _)| to)
            .collect();
        if old_like_this == 1 && new_like_this.len() == 1 && !taken.contains(&new_like_this[0]) {
            taken.insert(new_like_this[0]);
            pairs.push((at, new_like_this[0]));
        }
    }
    pairs
}

/// The row of a file that moved takes its new place; everything else it holds stays.
fn move_row(transaction: &rusqlite::Transaction, id: i64, file: &Seen) -> Result<()> {
    transaction.execute(
        "UPDATE files SET path = ?, root = ? WHERE id = ?",
        params![file.path.to_string_lossy(), file.root.to_string_lossy(), id],
    )?;
    // The keyword index knows a file by its name and the two folders above it.
    transaction.execute(
        "UPDATE fts SET name = ?, original = ? WHERE rowid IN (SELECT id FROM segments WHERE file = ? AND kind = 'name')",
        params![text::fold(&search_name(&file.path)), search_name(&file.path), id],
    )?;
    Ok(())
}

fn table_exists(db: &Connection, name: &str) -> bool {
    db.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?", [name], |_| Ok(())).is_ok()
}

fn delete_segments(db: &Connection, file: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM fts WHERE rowid IN (SELECT id FROM segments WHERE file = ?)", [file])?;
    db.execute("DELETE FROM segments WHERE file = ?", [file])?;
    Ok(())
}

fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(path: &str, size: u64) -> Seen {
        Seen { path: path.into(), root: "C:\\root".into(), kind: FileKind::Doc, size, modified: 100.0 }
    }

    #[test]
    fn changing_the_model_is_all_or_nothing() {
        for crash_after in 0..3 {
            let folder = tempfile::tempdir().unwrap();
            let mut store = Store::open(&folder.path().join("index.db")).unwrap();
            store.reconcile(&[], &[seen("C:\\root\\a.txt", 5)]).unwrap();
            let row = store.file_by_path("C:\\root\\a.txt").unwrap().unwrap();
            let mut segment = Segment::new(SegmentKind::Chunk, Modality::Text);
            segment.text = Some("harbour tide tables".into());
            store.save(row.id, "a", &[segment], &Default::default(), "done", 0, None, true).unwrap();
            assert!(!store.claim_vector_source("model-one").unwrap());
            let state = |store: &Store| -> (i64, i64, String, Option<String>) {
                (
                    store.db.query_row("SELECT COUNT(*) FROM segments", [], |r| r.get(0)).unwrap(),
                    store.db.query_row("SELECT COUNT(*) FROM files WHERE state = 'done'", [], |r| r.get(0)).unwrap(),
                    store
                        .db
                        .query_row("SELECT COUNT(*) FROM fts WHERE fts MATCH 'harbour'", [], |r| r.get::<_, i64>(0))
                        .unwrap()
                        .to_string(),
                    store.meta("vector_source").unwrap(),
                )
            };
            let before = state(&store);
            assert!(store.claim_vector_source_with("model-two", crash_after).is_err());
            assert_eq!(state(&store), before, "stopped after {crash_after} steps");
            assert!(store.claim_vector_source("model-two").unwrap());
            let after = state(&store);
            assert_eq!((after.0, after.1, after.3.as_deref()), (0, 0, Some("model-two")));
        }
    }

    #[test]
    fn half_precision_round_trips_closely() {
        let vector: Vec<f32> = (0..DIMENSION).map(|i| ((i as f32) * 0.37).sin() * 0.05).collect();
        let back = from_half(&to_half(&vector));
        assert_eq!(back.len(), DIMENSION);
        assert!(vector.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    #[test]
    fn reconcile_adds_changes_and_removes() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("index.db")).unwrap();
        let roots = vec![PathBuf::from("C:\\root")];
        assert_eq!(
            store.reconcile(&roots, &[seen("C:\\root\\a.txt", 10), seen("C:\\root\\b.txt", 20)]).unwrap(),
            (2, 0, 0)
        );
        let a = store.file_by_path("C:\\root\\a.txt").unwrap().unwrap();
        let mut segment = Segment::new(SegmentKind::Chunk, Modality::Text);
        segment.text = Some("the lease allows pets".into());
        segment.vector = Some(vec![0.1; DIMENSION]);
        store
            .save(
                a.id,
                "a.txt",
                &[Segment::new(SegmentKind::Name, Modality::None), segment],
                &Default::default(),
                "done",
                0,
                None,
                true,
            )
            .unwrap();
        assert_eq!(store.counts().unwrap().vectors, 1);
        // b is gone and a changed: a's segments go, and it's pending again.
        let roots: Vec<PathBuf> = vec![];
        assert_eq!(store.reconcile(&roots, &[seen("C:\\root\\a.txt", 11)]).unwrap(), (0, 1, 1));
        let counts = store.counts().unwrap();
        assert_eq!((counts.files, counts.pending, counts.segments), (1, 1, 0));
        let matches: i64 =
            store.db.query_row("SELECT COUNT(*) FROM fts WHERE fts MATCH 'lease'", [], |r| r.get(0)).unwrap();
        assert_eq!(matches, 0);
    }

    #[test]
    fn a_folder_that_cant_be_listed_keeps_its_files() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("index.db")).unwrap();
        // A path that's there but can't be listed as a folder, as a share does when it drops for a moment.
        let root = folder.path().join("root");
        std::fs::write(&root, b"").unwrap();
        let roots = vec![root.clone()];
        let inside = root.join("a.txt").to_string_lossy().into_owned();
        let file = Seen { root: root.clone(), ..seen(&inside, 10) };
        assert_eq!(store.reconcile(&roots, &[file]).unwrap(), (1, 0, 0));
        assert_eq!(store.reconcile(&roots, &[]).unwrap(), (0, 0, 0));
        assert!(store.file_by_path(&inside).unwrap().is_some());
    }

    #[test]
    fn another_model_empties_the_index() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("index.db")).unwrap();
        assert!(!store.claim_vector_source("model-a").unwrap());
        store.reconcile(&[], &[seen("C:\\root\\a.txt", 10)]).unwrap();
        let a = store.file_by_path("C:\\root\\a.txt").unwrap().unwrap();
        store
            .save(
                a.id,
                "a.txt",
                &[Segment::new(SegmentKind::Name, Modality::None)],
                &Default::default(),
                "done",
                0,
                None,
                true,
            )
            .unwrap();
        assert!(!store.claim_vector_source("model-a").unwrap());
        assert!(store.claim_vector_source("model-b").unwrap());
        let counts = store.counts().unwrap();
        assert_eq!((counts.pending, counts.segments), (1, 0));
    }

    #[test]
    fn forgetting_a_folder_takes_its_files() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("index.db")).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        let inside = format!("C:{sep}root{sep}sub{sep}a.txt");
        let beside = format!("C:{sep}root{sep}sub_other.txt");
        store.reconcile(&[], &[seen(&inside, 1), seen(&beside, 1)]).unwrap();
        assert_eq!(store.forget(Path::new(&format!("C:{sep}root{sep}sub"))).unwrap(), 1);
        assert_eq!(store.counts().unwrap().files, 1);
        // One file by its exact path: a folder's path takes nothing with it.
        store.reconcile(&[], &[seen(&inside, 1), seen(&beside, 1)]).unwrap();
        assert!(!store.forget_file(Path::new(&format!("C:{sep}root{sep}sub"))).unwrap());
        assert_eq!(store.counts().unwrap().files, 2);
        assert!(store.forget_file(Path::new(&inside)).unwrap());
        assert_eq!(store.counts().unwrap().files, 1);
    }
}
