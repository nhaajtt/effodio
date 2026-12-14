//! The optional lock that needs Windows Hello (face, fingerprint or PIN) before the key can be had at all.
//!
//! Off by default. With it on, `key.bin` holds the key locked twice: by Windows for this user (as always), and by a
//! secret that only Hello can make: Windows signs a fixed challenge with a key pair kept by the computer (in its TPM
//! where there is one), asking the person to prove themselves first. The signature is the same every time for the
//! same pair, and it is hashed into the key that wraps ours. So without the person at the computer, the key can't be
//! unwrapped, even by a program running as them while Effodio is closed. While Effodio is open the key is in its
//! memory, and Hello adds nothing against a program that reads that.

use crate::vault::Key;
use anyhow::{anyhow, bail, Result};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};

const CHALLENGE: &[u8] = b"effodio-hello-challenge-v1";
const NONCE: usize = 12;

/// The person closed the Windows Hello prompt: nothing is lost, and asking again is the way on.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Windows Hello was cancelled")
    }
}

impl std::error::Error for Cancelled {}

fn credential_name() -> String {
    // One credential per state folder, so a test copy never touches the real one.
    let home = crate::config::home();
    format!("effodio-{}", &blake3::hash(home.to_string_lossy().to_lowercase().as_bytes()).to_hex()[..16])
}

#[cfg(windows)]
mod windows_hello {
    use super::*;
    use windows::core::HSTRING;
    use windows::Security::Credentials::{KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus};
    use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};

    pub fn supported() -> bool {
        KeyCredentialManager::IsSupportedAsync().and_then(|operation| operation.get()).unwrap_or(false)
    }

    fn buffer(bytes: &[u8]) -> Result<IBuffer> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(bytes)?;
        Ok(writer.DetachBuffer()?)
    }

    fn bytes(buffer: &IBuffer) -> Result<Vec<u8>> {
        let reader = DataReader::FromBuffer(buffer)?;
        let mut out = vec![0u8; buffer.Length()? as usize];
        reader.ReadBytes(&mut out)?;
        Ok(out)
    }

    /// Signs the fixed challenge, asking the person to prove themselves. A new pair is made when `create` is set.
    pub fn sign(create: bool) -> Result<Vec<u8>> {
        let name = HSTRING::from(credential_name());
        let found = if create {
            KeyCredentialManager::RequestCreateAsync(&name, KeyCredentialCreationOption::ReplaceExisting)?.get()?
        } else {
            KeyCredentialManager::OpenAsync(&name)?.get()?
        };
        match found.Status()? {
            KeyCredentialStatus::Success => {}
            KeyCredentialStatus::NotFound => bail!("the Windows Hello key for Effodio is gone from this computer"),
            KeyCredentialStatus::UserCanceled => return Err(Cancelled.into()),
            other => bail!("Windows Hello did not give a key ({other:?})"),
        }
        let signed = found.Credential()?.RequestSignAsync(&buffer(CHALLENGE)?)?.get()?;
        match signed.Status()? {
            KeyCredentialStatus::Success => bytes(&signed.Result()?),
            KeyCredentialStatus::UserCanceled => Err(Cancelled.into()),
            other => bail!("Windows Hello did not sign ({other:?})"),
        }
    }

    pub fn forget() {
        if let Ok(operation) = KeyCredentialManager::DeleteAsync(&HSTRING::from(credential_name())) {
            let _ = operation.get();
        }
    }
}

#[cfg(not(windows))]
mod windows_hello {
    use anyhow::{bail, Result};
    pub fn supported() -> bool {
        false
    }
    pub fn sign(_create: bool) -> Result<Vec<u8>> {
        bail!("Windows Hello is only on Windows")
    }
    pub fn forget() {}
}

/// Whether this computer has Windows Hello set up (a PIN, a face or a fingerprint). Asks nothing of the person.
pub fn supported() -> bool {
    windows_hello::supported()
}

fn wrapping(signature: &[u8]) -> ChaCha20Poly1305 {
    let derived = blake3::derive_key("effodio 1 hello key wrap", signature);
    ChaCha20Poly1305::new((&derived).into())
}

/// The key, wrapped for Hello: `nonce` then the key locked by what the signature makes. `create` makes the pair.
pub fn wrap(key: &Key, create: bool) -> Result<Vec<u8>> {
    let signature = windows_hello::sign(create)?;
    wrap_with(key, &signature)
}

pub(crate) fn wrap_with(key: &Key, signature: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0u8; NONCE];
    getrandom::getrandom(&mut nonce).map_err(|error| anyhow!("no random numbers from the system: {error}"))?;
    let sealed = wrapping(signature)
        .encrypt(Nonce::from_slice(&nonce), key.bytes().as_slice())
        .map_err(|_| anyhow!("could not wrap the key"))?;
    let mut out = nonce.to_vec();
    out.extend(sealed);
    Ok(out)
}

/// The key from what `wrap` made, after Windows Hello has asked the person.
pub fn unwrap(wrapped: &[u8]) -> Result<Key> {
    let signature = windows_hello::sign(false)?;
    unwrap_with(wrapped, &signature)
}

pub(crate) fn unwrap_with(wrapped: &[u8], signature: &[u8]) -> Result<Key> {
    if wrapped.len() < NONCE + 16 {
        bail!("the key file is cut short");
    }
    let (nonce, sealed) = wrapped.split_at(NONCE);
    let raw = wrapping(signature)
        .decrypt(Nonce::from_slice(nonce), sealed)
        .map_err(|_| anyhow!("Windows Hello did not give the key that was used to lock this"))?;
    let array: [u8; crate::vault::KEY_BYTES] = raw.try_into().map_err(|_| anyhow!("the key is the wrong size"))?;
    Ok(Key::from_bytes(array))
}

pub fn forget() {
    windows_hello::forget()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wrapped_key_needs_the_same_signature_to_come_back() {
        let key = Key::random().unwrap();
        let wrapped = wrap_with(&key, b"signature of the pair").unwrap();
        assert!(!wrapped.windows(32).any(|window| window == key.bytes()));
        assert!(unwrap_with(&wrapped, b"signature of the pair").unwrap() == key);
        assert!(unwrap_with(&wrapped, b"another pair's signature").is_err());
    }

    #[test]
    fn asking_whether_hello_is_there_does_not_ask_the_person_anything() {
        // Returns at once either way; never opens a prompt.
        let _ = supported();
    }
}
