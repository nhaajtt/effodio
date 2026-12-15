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
use std::path::{Path, PathBuf};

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

/// What no folder given to an assistant may be, or contain. Made from the machine's own places, so that a person's
/// ordinary folders (Documents with umlauts and spaces, a OneDrive folder, a second drive) stay possible.
#[derive(Clone, Debug, Default)]
pub struct Guard {
    /// The person's profile: no folder may be it or hold it.
    pub profile: Vec<String>,
    /// Folders that are closed with everything below them: Windows, the program folders, ProgramData, AppData.
    pub closed: Vec<String>,
    /// Effodio's own home: closed, and so is everything above it.
    pub own: Vec<String>,
}

/// Folder names that hold secrets, wherever they stand.
const SECRET_NAMES: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".gpg",
    ".aws",
    ".kube",
    ".azure",
    ".gcloud",
    ".password-store",
    "1password",
    "bitwarden",
    "keepass",
    "keepassxc",
    "lastpass",
    "dashlane",
    "nordpass",
    "enpass",
];

pub const TOO_WIDE: &str = "that folder is too wide to give to an assistant; choose the folder for one subject";
pub const A_SHARE: &str = "a folder on another computer (a network share) cannot be given to an assistant; copy what it may read into a folder on this computer";
pub const A_SECRET: &str =
    "that folder holds secrets (keys, passwords or this program's own data) and cannot be given to an assistant";

fn parts(text: &str) -> Vec<String> {
    text.split(['\\', '/']).filter(|p| !p.is_empty()).map(|p| p.to_lowercase()).collect()
}

fn holds(outer: &[String], inner: &[String]) -> bool {
    inner.len() >= outer.len() && inner[..outer.len()] == *outer
}

fn real_text(path: &Path) -> String {
    plain(&std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

impl Guard {
    /// From the environment now: USERPROFILE, SystemRoot, the program folders, ProgramData, AppData, Effodio's home.
    pub fn current() -> Guard {
        let var = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from);
        let mut guard = Guard::default();
        if let Some(profile) = var("USERPROFILE") {
            guard.profile.push(real_text(&profile));
            guard.closed.push(real_text(&profile.join("AppData")));
        }
        for name in [
            "SystemRoot",
            "windir",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "APPDATA",
            "LOCALAPPDATA",
        ] {
            if let Some(path) = var(name) {
                guard.closed.push(real_text(&path));
            }
        }
        guard.own.push(real_text(&crate::config::home()));
        guard
    }

    /// Why `real` (a real path) may not be given, or `None`.
    pub fn refusal(&self, real: &Path) -> Option<&'static str> {
        let text = plain(real);
        let low = text.to_lowercase();
        if low.starts_with("\\\\unc\\") || low.starts_with("\\\\") {
            return Some(A_SHARE);
        }
        let names = parts(&text);
        // A drive, or when nothing is known about the person's profile: nothing is certain, so nothing is given.
        if names.len() <= 1 || self.profile.is_empty() {
            return Some(TOO_WIDE);
        }
        if self.profile.iter().any(|p| holds(&names, &parts(p)))
            || self.closed.iter().any(|c| holds(&parts(c), &names) || holds(&names, &parts(c)))
        {
            return Some(TOO_WIDE);
        }
        if self.own.iter().any(|h| holds(&names, &parts(h)) || holds(&parts(h), &names))
            || names.iter().any(|n| SECRET_NAMES.contains(&n.as_str()))
        {
            return Some(A_SECRET);
        }
        None
    }

    /// Whether a name that holds secrets stands anywhere in the real path of a file or folder below a grant.
    pub fn secret_in(&self, real: &Path) -> bool {
        parts(&plain(real)).iter().any(|n| SECRET_NAMES.contains(&n.as_str()))
    }
}

/// A folder may be given only if it is a real folder on this computer and not a place that would be "everything" or that
/// holds secrets: a drive, a share, the person's whole profile or anything above it, Windows, the program folders,
/// ProgramData, AppData, Effodio's own home, key and password folders.
pub fn grantable(folder: &Path) -> Result<PathBuf> {
    grantable_with(folder, &Guard::current())
}

pub fn grantable_with(folder: &Path, guard: &Guard) -> Result<PathBuf> {
    let real = std::fs::canonicalize(folder).with_context(|| format!("{} is not a folder", folder.display()))?;
    if !real.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    if let Some(why) = guard.refusal(&real) {
        bail!("{why}");
    }
    Ok(real)
}

/// Adds an assistant. Returns it with the secret, which exists only in this return value.
pub fn add(home: &Path, name: &str, folders: &[PathBuf], days: u32, per_minute: u32) -> Result<(Assistant, String)> {
    if name.trim().is_empty() || name.len() > 60 {
        bail!("an assistant needs a name of up to 60 letters");
    }
    if name.trim().starts_with('-') {
        bail!("an assistant's name cannot start with a dash");
    }
    if load(home)?.iter().any(|a| a.name.to_lowercase() == name.trim().to_lowercase()) {
        bail!("an assistant with that name exists; choose another, so that the record can tell them apart");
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
    judge_with(requested, assistant, want_folder, &Guard::current())
}

pub fn judge_with(
    requested: &str, assistant: &Assistant, want_folder: bool, guard: &Guard,
) -> std::result::Result<PathBuf, Denied> {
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
    if inside(&real, assistant, guard) {
        Ok(real)
    } else {
        Err(Denied)
    }
}

/// Whether `real` lies in a folder of the assistant that is still the folder it was when it was given and may still be
/// given (judged again now, not only when it was added).
fn inside(real: &Path, assistant: &Assistant, guard: &Guard) -> bool {
    assistant.folders.iter().any(|folder| {
        let Ok(now) = std::fs::canonicalize(folder) else { return false };
        plain(&now) == *folder && guard.refusal(&now).is_none() && under(real, &now) && !guard.secret_in(real)
    })
}

/// A file opened once for reading, in a way that lets nobody rename, delete or replace it, or the folders above it, while it
/// is held. `real` and the link count come from the open handle itself, so there is no moment between judging and reading
/// in which a folder can be swapped for a junction.
pub struct Held {
    pub real: PathBuf,
    _file: std::fs::File,
}

#[cfg(windows)]
pub fn hold(requested: &str, assistant: &Assistant, guard: &Guard) -> std::result::Result<Held, Denied> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION, FILE_NAME_NORMALIZED,
    };
    let path = ordinary(requested).ok_or(Denied)?;
    // Share mode 1 is "others may read": nobody may write, rename or delete while it is open.
    let file = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).map_err(|_| Denied)?;
    if !file.metadata().map_err(|_| Denied)?.is_file() {
        return Err(Denied);
    }
    let handle = HANDLE(file.as_raw_handle());
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the whole call and `info` is a local the call fills.
    unsafe { GetFileInformationByHandle(handle, &mut info).map_err(|_| Denied)? };
    if info.nNumberOfLinks != 1 {
        return Err(Denied);
    }
    let mut buffer = vec![0u16; 4096];
    // SAFETY: the handle is open and the buffer is a local slice the call fills.
    let length = unsafe { GetFinalPathNameByHandleW(handle, &mut buffer, FILE_NAME_NORMALIZED) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(Denied);
    }
    let real = PathBuf::from(String::from_utf16(&buffer[..length]).map_err(|_| Denied)?);
    if inside(&real, assistant, guard) {
        Ok(Held { real, _file: file })
    } else {
        Err(Denied)
    }
}

#[cfg(not(windows))]
pub fn hold(requested: &str, assistant: &Assistant, guard: &Guard) -> std::result::Result<Held, Denied> {
    let real = judge_with(requested, assistant, false, guard)?;
    let file = std::fs::File::open(&real).map_err(|_| Denied)?;
    Ok(Held { real, _file: file })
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

/// How many requests of this assistant the log holds for the last minute. A request that was refused for coming too
/// often is not counted, so that an assistant that keeps asking is let in again a minute after it stops. The log is kept
/// whatever happens to the program that answers, so starting that program again does not start the count again.
pub fn requests_in_the_last_minute(db: &Connection, assistant: &str) -> usize {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    db.query_row(
        "SELECT COUNT(*) FROM assistant_log WHERE assistant = ? AND at > ? AND note != 'too many requests'",
        params![assistant, now - 60.0],
        |row| row.get::<_, i64>(0),
    )
    .unwrap_or(0) as usize
}

/// At most `per_minute` requests in any minute, counted in this process only (see `requests_in_the_last_minute` for the
/// count that holds over restarts).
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

/// The most lines the log keeps; the oldest go first, so the newest 20,000 stay (never fewer than 10,000).
pub const LOG_KEEP: i64 = 20_000;

pub fn log(db: &Connection, assistant: &str, tool: &str, asked: &str, files: &[String], note: &str) -> Result<()> {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    db.execute(
        "INSERT INTO assistant_log(at, assistant, tool, asked, files, note) VALUES(?, ?, ?, ?, ?, ?)",
        params![at, assistant, tool, asked.chars().take(300).collect::<String>(), serde_json::to_string(files)?, note],
    )?;
    db.execute("DELETE FROM assistant_log WHERE id <= (SELECT MAX(id) FROM assistant_log) - ?", [LOG_KEEP])?;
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
