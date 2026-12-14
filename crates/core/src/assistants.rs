//! Assistants: other programs (an AI assistant, a script) that the person lets read some of their files through a local
//! MCP server. Nothing is on until the person adds one. Each assistant has its own random secret (only a hash of it is
//! kept), its own folders, an end date, and can be switched off at any moment; the switch is read before every request.
//! This module holds the list, the check of a path against the folders at the moment of reading, the rate limit, and the
//! log of what was asked and given.
//!
//! What this does not do: a program that runs as the person can read their disk without asking anybody. The grant limits
//! what an assistant can get by asking this server, nothing more.

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection};
use std::path::{Component, Path, PathBuf};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS assistant_log(
    id INTEGER PRIMARY KEY,
    at REAL NOT NULL,
    assistant TEXT NOT NULL,
    tool TEXT NOT NULL,
    asked TEXT NOT NULL,
    files TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);
";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct Assistant {
    pub id: String,
    pub name: String,
    /// blake3 of the secret, hex. The secret itself is shown once and never kept.
    pub secret_hash: String,
    /// The real paths of the folders given, as they were when they were given.
    pub folders: Vec<String>,
    /// Seconds since 1970; after this nothing is given.
    pub expires: u64,
    pub enabled: bool,
    pub created: u64,
    /// Most requests in a minute.
    #[serde(default = "default_rate")]
    pub per_minute: u32,
}

fn default_rate() -> u32 {
    30
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn registry_file(home: &Path) -> PathBuf {
    home.join("assistants.json")
}

pub fn load(home: &Path) -> Result<Vec<Assistant>> {
    let file = registry_file(home);
    if !file.exists() {
        return Ok(Vec::new());
    }
    let bytes = crate::private::read_file(&file)?;
    serde_json::from_slice(&bytes).context("the list of assistants is damaged")
}

pub fn save(home: &Path, list: &[Assistant]) -> Result<()> {
    crate::private::write_file(&registry_file(home), &serde_json::to_vec_pretty(list)?)
}

pub fn hash_secret(secret: &str) -> String {
    blake3::hash(secret.as_bytes()).to_hex().to_string()
}

/// Whether `secret` is this assistant's. The comparison takes the same time whatever differs.
pub fn secret_fits(assistant: &Assistant, secret: &str) -> bool {
    let Ok(stored) = blake3::Hash::from_hex(&assistant.secret_hash) else { return false };
    blake3::hash(secret.as_bytes()) == stored
}

/// On and not past its end.
pub fn usable(assistant: &Assistant, now: u64) -> bool {
    assistant.enabled && now < assistant.expires
}

/// A folder may be given only if it is a real folder and not a place that would be "everything": a drive, a share's root,
/// the person's whole profile, or the system's folder.
pub fn grantable(folder: &Path) -> Result<PathBuf> {
    let real = std::fs::canonicalize(folder).with_context(|| format!("{} is not a folder", folder.display()))?;
    if !real.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    let depth = real.components().filter(|c| matches!(c, Component::Normal(_))).count();
    let low = plain(&real).to_lowercase();
    let profile =
        std::env::var("USERPROFILE").ok().map(|p| plain(&std::fs::canonicalize(p).unwrap_or_default()).to_lowercase());
    if depth == 0
        || low.starts_with("\\\\unc\\") && depth <= 2
        || profile.as_deref() == Some(low.as_str())
        || low.starts_with("c:\\windows")
    {
        bail!("that folder is too wide to give to an assistant; choose the folder for one subject");
    }
    Ok(real)
}

/// Adds an assistant. Returns it with the secret, which exists only in this return value.
pub fn add(home: &Path, name: &str, folders: &[PathBuf], days: u32, per_minute: u32) -> Result<(Assistant, String)> {
    if name.trim().is_empty() || name.len() > 60 {
        bail!("an assistant needs a name of up to 60 letters");
    }
    if folders.is_empty() {
        bail!("an assistant needs at least one folder; there is no \"everything\"");
    }
    if per_minute == 0 || per_minute > 600 {
        bail!("an assistant may make 1 to 600 requests a minute");
    }
    if days == 0 || days > 365 {
        bail!("an assistant is given for 1 to 365 days");
    }
    let mut real = Vec::new();
    for folder in folders {
        real.push(plain(&grantable(folder)?));
    }
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut id = [0u8; 4];
    getrandom::getrandom(&mut id).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    let now = now_secs();
    let assistant = Assistant {
        id: id.iter().map(|b| format!("{b:02x}")).collect(),
        name: name.trim().to_string(),
        secret_hash: hash_secret(&secret),
        folders: real,
        expires: now + days as u64 * 86400,
        enabled: true,
        created: now,
        per_minute,
    };
    let mut list = load(home)?;
    list.push(assistant.clone());
    save(home, &list)?;
    Ok((assistant, secret))
}

/// Switches an assistant on or off (or removes it with `None`). Takes effect at its next request.
pub fn set(home: &Path, id: &str, enabled: Option<bool>) -> Result<bool> {
    let mut list = load(home)?;
    let before = list.len();
    match enabled {
        Some(on) => list.iter_mut().filter(|a| a.id == id).for_each(|a| a.enabled = on),
        None => list.retain(|a| a.id != id),
    }
    let found = enabled.is_some() && list.iter().any(|a| a.id == id) || list.len() != before;
    save(home, &list)?;
    Ok(found)
}

// ------------------------------------------------------------------------------------------------- paths

/// A path as text without Windows' `\\?\` prefix, so real paths compare like ordinary ones.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\UNC\\{rest}")
    } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        text.into_owned()
    }
}

const DEVICE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "CONIN$", "CONOUT$",
];

/// The path an assistant named, if it is only a plain, absolute, ordinary path: no device or share forms, no `..`, no
/// alternate streams, no wildcards, no names Windows treats as devices. This is a first screen; the grant is judged on the
/// real path afterwards.
pub fn ordinary(requested: &str) -> Option<PathBuf> {
    if requested.is_empty() || requested.len() > 1024 || requested.contains(['\0', '*', '?', '<', '>', '|', '"']) {
        return None;
    }
    if requested.starts_with("\\\\") || requested.starts_with("//") {
        return None;
    }
    let bytes = requested.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !drive || requested[2..].contains(':') {
        return None;
    }
    for part in requested[3..].split(['\\', '/']) {
        let stem = part.split('.').next().unwrap_or("").trim_end().to_uppercase();
        if part == ".." || part == "." || DEVICE_NAMES.contains(&stem.as_str()) {
            return None;
        }
    }
    Some(PathBuf::from(requested))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Denied;

/// Judges `requested` against the assistant's folders on the real path, now. `Ok` holds the real path of an ordinary file
/// (or folder) that lies inside one of the folders. Every refusal is the same `Denied`: nothing tells a missing file from
/// one outside the grant.
pub fn judge(requested: &str, assistant: &Assistant, want_folder: bool) -> std::result::Result<PathBuf, Denied> {
    let path = ordinary(requested).ok_or(Denied)?;
    let real = std::fs::canonicalize(&path).map_err(|_| Denied)?;
    let meta = std::fs::metadata(&real).map_err(|_| Denied)?;
    if want_folder != meta.is_dir() || (!want_folder && !meta.is_file()) {
        return Err(Denied);
    }
    // A file with another name elsewhere is the same bytes: it is not given from here.
    if !want_folder && links(&real) != Some(1) {
        return Err(Denied);
    }
    let inside = assistant.folders.iter().any(|folder| {
        // The grant must still be the folder it was when it was given: a folder swapped for a junction gives nothing.
        let Ok(now) = std::fs::canonicalize(folder) else { return false };
        plain(&now) == *folder && under(&real, &now)
    });
    if inside {
        Ok(real)
    } else {
        Err(Denied)
    }
}

/// Whether `real` is `folder` or lies below it, by whole names (so `C:\a` does not hold `C:\ab`).
fn under(real: &Path, folder: &Path) -> bool {
    let (mut a, mut b) = (real.components(), folder.components());
    loop {
        match (b.next(), a.next()) {
            (None, _) => return true,
            (Some(x), Some(y)) if x == y => {}
            _ => return false,
        }
    }
}

#[cfg(windows)]
fn links(path: &Path) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let file = std::fs::File::open(path).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the whole call and `info` is a local the call fills.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info).ok()? };
    Some(info.nNumberOfLinks)
}

#[cfg(not(windows))]
fn links(path: &Path) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.nlink() as u32)
}

// ------------------------------------------------------------------------------------------ rate and log

/// At most `per_minute` requests in any minute.
pub struct Rate {
    seen: std::collections::VecDeque<std::time::Instant>,
    per_minute: usize,
}

impl Rate {
    pub fn new(per_minute: usize) -> Rate {
        Rate { seen: Default::default(), per_minute }
    }
    pub fn allow(&mut self) -> bool {
        let now = std::time::Instant::now();
        while self.seen.front().is_some_and(|t| now.duration_since(*t).as_secs() >= 60) {
            self.seen.pop_front();
        }
        if self.seen.len() >= self.per_minute {
            return false;
        }
        self.seen.push_back(now);
        true
    }
}

/// One line of the log: who, when, which tool, what was asked, which files were given.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Entry {
    pub id: i64,
    pub at: f64,
    pub assistant: String,
    pub tool: String,
    pub asked: String,
    pub files: Vec<String>,
    pub note: String,
}

pub fn log(db: &Connection, assistant: &str, tool: &str, asked: &str, files: &[String], note: &str) -> Result<()> {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    db.execute(
        "INSERT INTO assistant_log(at, assistant, tool, asked, files, note) VALUES(?, ?, ?, ?, ?, ?)",
        params![at, assistant, tool, asked.chars().take(300).collect::<String>(), serde_json::to_string(files)?, note],
    )?;
    Ok(())
}

pub fn read_log(db: &Connection, limit: i64) -> Result<Vec<Entry>> {
    let mut select =
        db.prepare("SELECT id, at, assistant, tool, asked, files, note FROM assistant_log ORDER BY id DESC LIMIT ?")?;
    let rows = select
        .query_map([limit], |row| {
            let files: String = row.get(5)?;
            Ok(Entry {
                id: row.get(0)?,
                at: row.get(1)?,
                assistant: row.get(2)?,
                tool: row.get(3)?,
                asked: row.get(4)?,
                files: serde_json::from_str(&files).unwrap_or_default(),
                note: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn clear_log(db: &Connection) -> Result<()> {
    db.execute_batch("DELETE FROM assistant_log;")?;
    Ok(())
}
