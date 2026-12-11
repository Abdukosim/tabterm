//! Encrypts the sessions file with a master password
//! (Argon2id for the key, XChaCha20-Poly1305 for the data).

use anyhow::{Result, anyhow, bail};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;

/// What is written to disk.
#[derive(Clone, Serialize, Deserialize)]
pub struct Envelope {
    /// Format version; its presence marks the file as encrypted.
    pub tabterm_encrypted: u32,
    memory_kib: u32,
    passes: u32,
    salt: String,
    nonce: String,
    data: String,
}

/// The derived key, kept while the application is unlocked.
pub struct Vault {
    key: Zeroizing<[u8; 32]>,
    salt: [u8; 16],
    memory_kib: u32,
    passes: u32,
}

fn derive(
    password: &str,
    salt: &[u8],
    memory_kib: u32,
    passes: u32,
) -> Result<Zeroizing<[u8; 32]>> {
    // A damaged or hostile file must not make us allocate without limit.
    if memory_kib > 1024 * 1024 || passes > 20 {
        bail!("unreasonable key derivation settings");
    }
    let params = Params::new(memory_kib, passes, 1, Some(32)).map_err(|e| anyhow!("{e}"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| anyhow!("{e}"))?;
    Ok(key)
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    Ok(bytes)
}

impl Vault {
    pub fn create(password: &str) -> Result<Self> {
        let salt = random::<16>()?;
        Ok(Self {
            key: derive(password, &salt, MEMORY_KIB, PASSES)?,
            salt,
            memory_kib: MEMORY_KIB,
            passes: PASSES,
        })
    }

    pub fn matches(&self, password: &str) -> bool {
        derive(password, &self.salt, self.memory_kib, self.passes).is_ok_and(|k| *k == *self.key)
    }

    pub fn encrypt(&self, plain: &[u8]) -> Result<Envelope> {
        // A fresh nonce for every save.
        let nonce = random::<24>()?;
        let cipher = XChaCha20Poly1305::new(&Key::from(*self.key));
        let data = cipher
            .encrypt(&XNonce::from(nonce), plain)
            .map_err(|_| anyhow!("encryption failed"))?;
        Ok(Envelope {
            tabterm_encrypted: 1,
            memory_kib: self.memory_kib,
            passes: self.passes,
            salt: STANDARD.encode(self.salt),
            nonce: STANDARD.encode(nonce),
            data: STANDARD.encode(data),
        })
    }

    pub fn open(envelope: &Envelope, password: &str) -> Result<(Self, Vec<u8>)> {
        if envelope.tabterm_encrypted != 1 {
            bail!("the file was written by a newer version");
        }
        let salt: [u8; 16] = STANDARD
            .decode(&envelope.salt)?
            .try_into()
            .map_err(|_| anyhow!("damaged file"))?;
        let nonce: [u8; 24] = STANDARD
            .decode(&envelope.nonce)?
            .try_into()
            .map_err(|_| anyhow!("damaged file"))?;
        let data = STANDARD.decode(&envelope.data)?;
        let key = derive(password, &salt, envelope.memory_kib, envelope.passes)?;
        let plain = XChaCha20Poly1305::new(&Key::from(*key))
            .decrypt(&XNonce::from(nonce), data.as_slice())
            .map_err(|_| anyhow!("wrong password or damaged file"))?;
        let vault = Self {
            key,
            salt,
            memory_kib: envelope.memory_kib,
            passes: envelope.passes,
        };
        Ok((vault, plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_wrong_password() {
        let vault = Vault::create("correct horse").unwrap();
        let sealed = vault.encrypt(b"secret-host").unwrap();
        assert!(
            !serde_json::to_string(&sealed)
                .unwrap()
                .contains("secret-host")
        );
        let (again, plain) = Vault::open(&sealed, "correct horse").unwrap();
        assert_eq!(plain, b"secret-host");
        assert!(again.matches("correct horse"));
        assert!(!again.matches("wrong"));
        assert!(Vault::open(&sealed, "wrong").is_err());
        assert_ne!(vault.encrypt(b"secret-host").unwrap().data, sealed.data);
    }
}
