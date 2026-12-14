//! The key that locks what Effodio keeps about the person's files, and where it lives.
//!
//! One random 256-bit key. On disk it is only ever wrapped by Windows (DPAPI, the current user's scope): a copy of the
//! folder on another computer or by another account cannot unwrap it. In memory it is held by the running program and
//! handed to SQLCipher, which encrypts the index, its log and its temporary pages. What this does not do, and the README
//! says so: a program that runs as the same person can ask Windows to unwrap the key too.

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

pub const KEY_BYTES: usize = 32;
const KEY_MAGIC: &[u8; 5] = b"EFFK1";
const HELLO_MAGIC: &[u8; 5] = b"EFFH1";
const SEALED_MAGIC: &[u8; 5] = b"EFFP1";
/// Mixed into every wrapping so a blob made for another purpose does not unwrap as this one.
const ENTROPY: &[u8] = b"effodio-vault-v1";

#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; KEY_BYTES]);

impl Drop for Key {
    fn drop(&mut self) {
        for byte in self.0.iter_mut() {
            // SAFETY: a valid, aligned, exclusive reference; volatile so the write is not optimised away.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Key(..)")
    }
}

impl Key {
    pub fn random() -> Result<Key> {
        let mut bytes = [0u8; KEY_BYTES];
        getrandom::getrandom(&mut bytes).map_err(|error| anyhow!("no random numbers from the system: {error}"))?;
        Ok(Key(bytes))
    }

    pub fn from_bytes(bytes: [u8; KEY_BYTES]) -> Key {
        Key(bytes)
    }

    pub fn bytes(&self) -> &[u8; KEY_BYTES] {
        &self.0
    }

    /// SQLCipher's raw-key form: no passphrase stretching, the key is used as it is.
    pub fn pragma(&self) -> String {
        let hex: String = self.0.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("x'{hex}'")
    }
}

static CURRENT: RwLock<Option<Key>> = RwLock::new(None);

/// The key this program holds, if it has unlocked one. Without it, nothing is encrypted (tests, tools).
pub fn current() -> Option<Key> {
    CURRENT.read().ok().and_then(|slot| slot.clone())
}

pub fn install(key: Key) {
    if let Ok(mut slot) = CURRENT.write() {
        *slot = Some(key);
    }
}

pub fn forget() {
    if let Ok(mut slot) = CURRENT.write() {
        *slot = None;
    }
}

/// The environment variable a program that has the key hands to the helper it starts.
pub const HANDOFF: &str = "EFFODIO_KEY_HANDOFF";

fn parse_hex(text: &str) -> Option<Key> {
    let text = text.trim();
    if text.len() != KEY_BYTES * 2 || !text.is_ascii() {
        return None;
    }
    let mut bytes = [0u8; KEY_BYTES];
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(Key(bytes))
}

impl Key {
    /// For the one helper this program starts when Windows Hello keeps the key, which would ask again otherwise.
    pub fn handoff(&self) -> (&'static str, String) {
        (HANDOFF, self.pragma().trim_start_matches("x'").trim_end_matches('\'').to_string())
    }
}

pub fn key_file() -> PathBuf {
    crate::config::home().join("key.bin")
}

/// Wraps bytes for the current Windows user.
#[cfg(windows)]
pub fn protect(bytes: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the blobs point at live slices for the length given; the output is freed with LocalFree after copying.
    unsafe {
        CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
            .map_err(|error| anyhow!("Windows could not protect the data: {error}"))?;
        let wrapped = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut _));
        Ok(wrapped)
    }
}

#[cfg(windows)]
pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: blob.len() as u32, pbData: blob.as_ptr() as *mut u8 };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).map_err(
            |error| anyhow!("Windows would not unwrap the data (another user, or another computer): {error}"),
        )?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut _));
        Ok(bytes)
    }
}

#[cfg(not(windows))]
pub fn protect(_bytes: &[u8]) -> Result<Vec<u8>> {
    anyhow::bail!("the key can only be protected on Windows")
}

#[cfg(not(windows))]
pub fn unprotect(_blob: &[u8]) -> Result<Vec<u8>> {
    anyhow::bail!("the key can only be unwrapped on Windows")
}

/// Written whole or not at all, then flushed.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // A name of its own, so two programs writing the same file at once never write into one another's temporary file.
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", hex(&Key::random()?.bytes()[..6])));
    let temporary = file.with_file_name(name);
    let mut out = std::fs::File::create(&temporary)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&temporary, file)?;
    Ok(())
}

/// Why the key could not be had.
#[derive(Debug)]
pub enum Lost {
    /// There is a wrapped key but this user cannot unwrap it: the folder came from another account or computer, or the
    /// Windows account's secrets were reset.
    CannotUnwrap(String),
    /// The file is not a key file.
    Damaged,
    /// There is a locked index but no key file at all: the key was deleted, or only part of the folder was copied.
    Missing,
}

impl std::fmt::Display for Lost {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Lost::CannotUnwrap(why) => write!(formatter, "the key to the index cannot be unwrapped: {why}"),
            Lost::Damaged => write!(formatter, "the key file is damaged"),
            Lost::Missing => write!(formatter, "the key file is missing, and an index locked with it is here"),
        }
    }
}

impl std::error::Error for Lost {}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Makes the key file if there is none, and returns the key that is in it afterwards. Several programs start together
/// (the window and its helpers) and each finds no key: exactly one of them puts its key in place, and the others use
/// that one. A second key over a first would make what the first one locked unreadable.
fn create_key(file: &Path) -> Result<Key> {
    let key = Key::random()?;
    let mut bytes = KEY_MAGIC.to_vec();
    bytes.extend(protect(key.bytes())?);
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.new", hex(&Key::random()?.bytes()[..6])));
    let temporary = file.with_file_name(name);
    {
        use std::io::Write;
        let mut out = std::fs::File::create(&temporary)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
    }
    // A hard link is made whole or not at all, and fails when the name is taken.
    let placed = std::fs::hard_link(&temporary, file);
    std::fs::remove_file(&temporary).ok();
    match placed {
        Ok(()) => Ok(key),
        Err(error) if file.exists() => {
            let _ = error;
            read_key(file)?.ok_or_else(|| anyhow!("the key file vanished"))
        }
        Err(error) => Err(error).context("can't write the key file"),
    }
}

/// The key wrapped in `file`; `None` when there is no such file.
pub fn read_key(file: &Path) -> Result<Option<Key>> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("can't read {}", file.display())),
    };
    if let Some(blob) = bytes.strip_prefix(HELLO_MAGIC.as_slice()) {
        // Locked for Windows Hello too: Windows unwraps its layer, then Hello asks the person for the other.
        let inner = unprotect(blob).map_err(|error| Lost::CannotUnwrap(format!("{error:#}")))?;
        return match crate::hello::unwrap(&inner) {
            Ok(key) => Ok(Some(key)),
            Err(error) if error.downcast_ref::<crate::hello::Cancelled>().is_some() => Err(error),
            Err(error) => Err(Lost::CannotUnwrap(format!("{error:#}")).into()),
        };
    }
    let Some(blob) = bytes.strip_prefix(KEY_MAGIC.as_slice()) else { return Err(Lost::Damaged.into()) };
    let raw = unprotect(blob).map_err(|error| Lost::CannotUnwrap(format!("{error:#}")))?;
    let array: [u8; KEY_BYTES] = raw.try_into().map_err(|_| Lost::Damaged)?;
    Ok(Some(Key(array)))
}

/// Whether the key in `file` needs Windows Hello.
pub fn hello_on(file: &Path) -> bool {
    std::fs::read(file).map(|bytes| bytes.starts_with(HELLO_MAGIC)).unwrap_or(false)
}

/// Locks the key in `file` with Windows Hello as well (`on`), or takes that lock off. Asks the person to prove
/// themselves. The key is written again whole or not at all.
pub fn set_hello(file: &Path, key: &Key, on: bool) -> Result<()> {
    if on {
        let wrapped = crate::hello::wrap(key, true)?;
        let mut bytes = HELLO_MAGIC.to_vec();
        bytes.extend(protect(&wrapped)?);
        write_atomic(file, &bytes)?;
    } else {
        write_key(file, key)?;
        crate::hello::forget();
    }
    Ok(())
}

pub fn write_key(file: &Path, key: &Key) -> Result<()> {
    let mut bytes = KEY_MAGIC.to_vec();
    bytes.extend(protect(&key.0)?);
    write_atomic(file, &bytes)
}

/// Unlocks this program: the key in `key.bin`, made now when there is none (first run, or an install that has never had
/// one). Installs it for the opens that follow. A wrapped key that cannot be unwrapped is an error, never a new key:
/// a new key would silently turn the old index into noise.
pub fn ensure() -> Result<Key> {
    if let Some(key) = current() {
        return Ok(key);
    }
    // The app asked the person once (Windows Hello) and hands the key to the helper it starts, so each helper does not
    // ask again. The variable is removed so that nothing this program starts afterwards inherits it.
    if let Some(hex) = std::env::var_os(HANDOFF) {
        std::env::remove_var(HANDOFF);
        if let Some(key) = parse_hex(&hex.to_string_lossy()) {
            install(key.clone());
            return Ok(key);
        }
    }
    let key = ensure_in(&crate::config::home())?;
    install(key.clone());
    Ok(key)
}

/// `ensure` for the state folder `home`, without installing the key.
pub fn ensure_in(home: &Path) -> Result<Key> {
    let file = home.join("key.bin");
    let key = match read_key(&file)? {
        Some(key) => key,
        None => {
            // A locked index without its key must never get a new key: that would read as a damaged index and be
            // replaced by an empty one without a word.
            let index = home.join("index.db");
            let locked =
                !crate::lock::is_plain(&index) && std::fs::metadata(&index).map(|meta| meta.len() > 0).unwrap_or(false);
            if locked {
                return Err(Lost::Missing.into());
            }
            create_key(&file)?
        }
    };
    seal_settings(home)?;
    crate::lock::sweep_cache(&home.join("Cache"), std::time::Duration::from_secs(6 * 3600));
    Ok(key)
}

/// The settings written in the clear by an earlier version (folder names, the door's token) are wrapped for this user
/// where they stand, and so is the copy kept of a damaged one.
fn seal_settings(home: &Path) -> Result<()> {
    let file = home.join("config.json");
    if let Ok(bytes) = std::fs::read(&file) {
        if !bytes.is_empty() && !bytes.starts_with(SEALED_MAGIC) {
            write_atomic(&file, &seal(&bytes)?)?;
        }
    }
    let kept = home.join("config.json.unreadable");
    if let Ok(bytes) = std::fs::read(&kept) {
        if !bytes.is_empty() && !bytes.starts_with(SEALED_MAGIC) {
            write_atomic(&kept, &seal(&bytes)?)?;
        }
    }
    // Half-written by a run that was ended: the settings themselves are in `config.json`.
    let tmp = home.join("config.json.tmp");
    let stale =
        std::fs::metadata(&tmp).and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default().as_secs() > 60);
    if stale.unwrap_or(false) {
        crate::lock::scrub(&tmp).ok();
    }
    Ok(())
}

/// For a key that is lost: everything that was locked with it is moved, whole, into `Locked-<time>` beside it (so
/// nothing is deleted and a key that turns up again can still open it), and a new key starts a new index, which is
/// read from the person's files again. The settings stay where they are when they can still be read. Pictures in the
/// cache were locked with the lost key and can't be shown any more: they are removed, and made again as needed.
pub fn start_over_in(home: &Path) -> Result<PathBuf> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let folder = home.join(format!("Locked-{stamp}"));
    std::fs::create_dir_all(&folder)?;
    let settings_ok = crate::config::Config::read_from(&home.join("config.json")).is_ok();
    let mut names = vec!["index.db", "index.db-wal", "index.db-shm", "key.bin", "Backups"];
    if !settings_ok {
        names.push("config.json");
    }
    for name in names {
        let from = home.join(name);
        if from.exists() {
            std::fs::rename(&from, folder.join(name)).with_context(|| format!("can't move {}", from.display()))?;
        }
    }
    for name in ["thumbs", "faces", "pages", "frames"] {
        std::fs::remove_dir_all(home.join("Cache").join(name)).ok();
    }
    Ok(folder)
}

/// `start_over_in` for this computer's state folder, then the new key is opened.
pub fn start_over() -> Result<PathBuf> {
    forget();
    let folder = start_over_in(&crate::config::home())?;
    ensure()?;
    Ok(folder)
}

/// Protected bytes for a file kept on disk (the settings): a marker, then the Windows-wrapped content.
pub fn seal(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = SEALED_MAGIC.to_vec();
    out.extend(protect(bytes)?);
    Ok(out)
}

/// What `seal` made, or `None` when `bytes` was never sealed (a plain file from before).
pub fn unseal(bytes: &[u8]) -> Option<Result<Vec<u8>>> {
    bytes.strip_prefix(SEALED_MAGIC.as_slice()).map(unprotect)
}

/// Whether this program keeps its files sealed: it has unlocked a key.
pub fn active() -> bool {
    current().is_some()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_wrapped_key_comes_back_and_nothing_else_does() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("key.bin");
        assert!(read_key(&file).unwrap().is_none());
        let key = Key::random().unwrap();
        write_key(&file, &key).unwrap();
        let raw = std::fs::read(&file).unwrap();
        assert!(!raw.windows(KEY_BYTES).any(|window| window == key.bytes()), "the key is on disk in the clear");
        assert!(read_key(&file).unwrap().unwrap() == key);
        std::fs::write(&file, b"EFFK1not a wrapped key").unwrap();
        assert!(matches!(read_key(&file).unwrap_err().downcast_ref::<Lost>(), Some(Lost::CannotUnwrap(_))));
        std::fs::write(&file, b"junk").unwrap();
        assert!(matches!(read_key(&file).unwrap_err().downcast_ref::<Lost>(), Some(Lost::Damaged)));
    }

    #[test]
    fn a_lost_key_is_never_replaced_silently_and_starting_over_keeps_everything() {
        let home = tempfile::tempdir().unwrap();
        let (home, index) = (home.path(), home.path().join("index.db"));
        // First start: a key is made. A plain index from before does not stop that.
        let first = ensure_in(home).unwrap();
        assert!(ensure_in(home).unwrap() == first);
        // A locked index (here: anything that is not a plain SQLite file) whose key file is gone.
        std::fs::write(&index, vec![0x5au8; 8192]).unwrap();
        std::fs::remove_file(home.join("key.bin")).unwrap();
        let error = ensure_in(home).unwrap_err();
        assert!(matches!(error.downcast_ref::<Lost>(), Some(Lost::Missing)), "{error:#}");
        assert!(!home.join("key.bin").exists(), "a new key was made over a locked index");
        // Starting over moves it all aside and starts clean.
        std::fs::create_dir_all(home.join("Backups")).unwrap();
        std::fs::write(home.join("Backups").join("index-1.db"), b"copy").unwrap();
        std::fs::create_dir_all(home.join("Cache").join("thumbs")).unwrap();
        std::fs::write(home.join("Cache").join("thumbs").join("a.png"), b"locked picture").unwrap();
        let kept = start_over_in(home).unwrap();
        assert!(kept.join("index.db").exists() && kept.join("Backups").join("index-1.db").exists());
        assert!(!index.exists() && !home.join("Backups").exists() && !home.join("Cache").join("thumbs").exists());
        let second = ensure_in(home).unwrap();
        assert!(second != first);
    }

    #[test]
    fn programs_that_start_together_end_up_with_one_key() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().to_path_buf();
        let keys: Vec<Key> = (0..8)
            .map(|_| {
                let path = path.clone();
                std::thread::spawn(move || ensure_in(&path).unwrap())
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert!(keys.iter().all(|key| *key == keys[0]), "two different keys were made");
        assert!(read_key(&home.path().join("key.bin")).unwrap().unwrap() == keys[0]);
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1, "stray files were left");
    }

    #[test]
    fn sealed_bytes_do_not_show_their_content() {
        let sealed = seal(b"{\"roots\":[\"C:\\\\Taxes 2025\"]}").unwrap();
        assert!(!sealed.windows(5).any(|window| window == b"Taxes"));
        assert_eq!(unseal(&sealed).unwrap().unwrap(), b"{\"roots\":[\"C:\\\\Taxes 2025\"]}");
        assert!(unseal(b"{\"roots\":[]}").is_none());
    }
}
