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
    bail!("the key can only be protected on Windows")
}

#[cfg(not(windows))]
pub fn unprotect(_blob: &[u8]) -> Result<Vec<u8>> {
    bail!("the key can only be unwrapped on Windows")
}

/// Written whole or not at all, then flushed.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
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

/// The key wrapped in `file`; `None` when there is no such file.
pub fn read_key(file: &Path) -> Result<Option<Key>> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("can't read {}", file.display())),
    };
    let Some(blob) = bytes.strip_prefix(KEY_MAGIC.as_slice()) else { return Err(Lost::Damaged.into()) };
    let raw = unprotect(blob).map_err(|error| Lost::CannotUnwrap(format!("{error:#}")))?;
    let array: [u8; KEY_BYTES] = raw.try_into().map_err(|_| Lost::Damaged)?;
    Ok(Some(Key(array)))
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
    let file = key_file();
    let key = match read_key(&file)? {
        Some(key) => key,
        None => {
            // A locked index without its key must never get a new key: that would read as a damaged index and be
            // replaced by an empty one without a word.
            let index = crate::config::index_file();
            if index.exists()
                && !crate::lock::is_plain(&index)
                && std::fs::metadata(&index).map(|m| m.len() > 0).unwrap_or(false)
            {
                return Err(Lost::Missing.into());
            }
            let key = Key::random()?;
            write_key(&file, &key)?;
            key
        }
    };
    install(key.clone());
    crate::lock::sweep_cache(&crate::config::cache_folder(), std::time::Duration::from_secs(6 * 3600));
    Ok(key)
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
    fn sealed_bytes_do_not_show_their_content() {
        let sealed = seal(b"{\"roots\":[\"C:\\\\Taxes 2025\"]}").unwrap();
        assert!(!sealed.windows(5).any(|window| window == b"Taxes"));
        assert_eq!(unseal(&sealed).unwrap().unwrap(), b"{\"roots\":[\"C:\\\\Taxes 2025\"]}");
        assert!(unseal(b"{\"roots\":[]}").is_none());
    }
}
