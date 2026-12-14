//! Files that hold the person's content and must not sit on the disk in the clear: pictures cut from their files,
//! the settings, and the export of what they made by hand.
//!
//! One format for the files kept under the key (`EFFC1`): a marker, a random 96-bit nonce, then ChaCha20-Poly1305 over
//! the content, bound to the file's name so a copy moved over another file is refused. The passphrase export
//! (`EFFX1`) uses the same cipher with a key from Argon2id and a random salt.

use crate::vault::{self, Key};
use anyhow::{anyhow, bail, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use std::path::Path;

const FILE_MAGIC: &[u8; 5] = b"EFFC1";
const EXPORT_MAGIC: &[u8; 5] = b"EFFX1";
const NONCE: usize = 12;
const SALT: usize = 16;

fn cipher_for(key: &Key) -> ChaCha20Poly1305 {
    // A key of its own for files, so the database key is never used for two things.
    let derived = blake3::derive_key("effodio 1 private files", key.bytes());
    ChaCha20Poly1305::new((&derived).into())
}

fn random_nonce() -> Result<[u8; NONCE]> {
    let mut nonce = [0u8; NONCE];
    getrandom::getrandom(&mut nonce).map_err(|error| anyhow!("no random numbers from the system: {error}"))?;
    Ok(nonce)
}

fn label(file: &Path) -> Vec<u8> {
    file.file_name().map(|name| name.to_string_lossy().to_lowercase().into_bytes()).unwrap_or_default()
}

/// `bytes` locked under `key`, for the file called `name`'s last part.
pub fn lock_bytes(key: &Key, file: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    let nonce = random_nonce()?;
    let sealed = cipher_for(key)
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: bytes, aad: &label(file) })
        .map_err(|_| anyhow!("could not lock the file"))?;
    let mut out = FILE_MAGIC.to_vec();
    out.extend(nonce);
    out.extend(sealed);
    Ok(out)
}

/// What `lock_bytes` made; `None` when `bytes` is not one of ours (a plain file from before).
pub fn unlock_bytes(key: &Key, file: &Path, bytes: &[u8]) -> Option<Result<Vec<u8>>> {
    let rest = bytes.strip_prefix(FILE_MAGIC.as_slice())?;
    if rest.len() < NONCE + 16 {
        return Some(Err(anyhow!("the file is cut short")));
    }
    let (nonce, sealed) = rest.split_at(NONCE);
    Some(
        cipher_for(key)
            .decrypt(Nonce::from_slice(nonce), Payload { msg: sealed, aad: &label(file) })
            .map_err(|_| anyhow!("the file is damaged, or it belongs to another key")),
    )
}

/// Written whole or not at all. Locked when this program has a key, plain otherwise (tests, tools).
pub fn write_file(file: &Path, bytes: &[u8]) -> Result<()> {
    match vault::current() {
        Some(key) => vault::write_atomic(file, &lock_bytes(&key, file, bytes)?),
        None => vault::write_atomic(file, bytes),
    }
}

/// The content of a file written by `write_file`. A plain file from before is read as it is.
pub fn read_file(file: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(file)?;
    match vault::current() {
        Some(key) => match unlock_bytes(&key, file, &bytes) {
            Some(opened) => opened,
            None => Ok(bytes),
        },
        None => Ok(bytes),
    }
}

/// Locks a plain file where it stands. Returns false when it was locked already.
pub fn lock_in_place(file: &Path) -> Result<bool> {
    let Some(key) = vault::current() else { bail!("there is no key to lock with") };
    let bytes = std::fs::read(file)?;
    if bytes.starts_with(FILE_MAGIC) {
        return Ok(false);
    }
    vault::write_atomic(file, &lock_bytes(&key, file, &bytes)?)?;
    Ok(true)
}

fn passphrase_key(passphrase: &str, salt: &[u8]) -> Result<[u8; 32]> {
    // 64 MiB, three passes: about a quarter of a second here, and a stolen export is slow to guess at.
    let params = argon2::Params::new(64 * 1024, 3, 1, Some(32)).map_err(|error| anyhow!("{error}"))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = [0u8; 32];
    argon.hash_password_into(passphrase.as_bytes(), salt, &mut out).map_err(|error| anyhow!("{error}"))?;
    Ok(out)
}

/// `bytes` locked by a passphrase alone: opens on any computer, by anyone who knows it.
pub fn lock_with_passphrase(passphrase: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    if passphrase.chars().count() < 8 {
        bail!("the passphrase needs at least 8 characters");
    }
    let mut salt = [0u8; SALT];
    getrandom::getrandom(&mut salt).map_err(|error| anyhow!("no random numbers from the system: {error}"))?;
    let key = passphrase_key(passphrase, &salt)?;
    let nonce = random_nonce()?;
    let sealed = ChaCha20Poly1305::new((&key).into())
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: bytes, aad: EXPORT_MAGIC })
        .map_err(|_| anyhow!("could not lock the export"))?;
    let mut out = EXPORT_MAGIC.to_vec();
    out.extend(salt);
    out.extend(nonce);
    out.extend(sealed);
    Ok(out)
}

/// Whether `bytes` begin like an export made by [`lock_with_passphrase`].
pub fn is_export(bytes: &[u8]) -> bool {
    bytes.starts_with(EXPORT_MAGIC)
}

pub fn unlock_with_passphrase(passphrase: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let Some(rest) = bytes.strip_prefix(EXPORT_MAGIC.as_slice()) else { bail!("this is not an Effodio export") };
    if rest.len() < SALT + NONCE + 16 {
        bail!("the export is cut short");
    }
    let (salt, rest) = rest.split_at(SALT);
    let (nonce, sealed) = rest.split_at(NONCE);
    let key = passphrase_key(passphrase, salt)?;
    ChaCha20Poly1305::new((&key).into())
        .decrypt(Nonce::from_slice(nonce), Payload { msg: sealed, aad: EXPORT_MAGIC })
        .map_err(|_| anyhow!("wrong passphrase, or the export is damaged"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_bytes_come_back_only_for_their_key_and_name() {
        let (key, other) = (Key::random().unwrap(), Key::random().unwrap());
        let file = Path::new("C:/x/face-1.jpg");
        let locked = lock_bytes(&key, file, b"planted-string-7731").unwrap();
        assert!(!locked.windows(10).any(|window| window == b"planted-st"));
        assert_eq!(unlock_bytes(&key, file, &locked).unwrap().unwrap(), b"planted-string-7731");
        assert!(unlock_bytes(&other, file, &locked).unwrap().is_err());
        assert!(unlock_bytes(&key, Path::new("face-2.jpg"), &locked).unwrap().is_err());
        assert!(unlock_bytes(&key, file, b"\xff\xd8 plain jpeg").is_none());
        let mut flipped = locked.clone();
        *flipped.last_mut().unwrap() ^= 1;
        assert!(unlock_bytes(&key, file, &flipped).unwrap().is_err());
    }

    #[test]
    fn an_export_needs_its_passphrase() {
        let locked = lock_with_passphrase("correct horse battery", b"{\"people\":[\"Ana\"]}").unwrap();
        assert!(!locked.windows(3).any(|window| window == b"Ana"));
        assert_eq!(unlock_with_passphrase("correct horse battery", &locked).unwrap(), b"{\"people\":[\"Ana\"]}");
        assert!(unlock_with_passphrase("wrong horse battery", &locked).is_err());
        assert!(lock_with_passphrase("short", b"x").is_err());
        assert!(unlock_with_passphrase("correct horse battery", b"{}").is_err());
    }
}
