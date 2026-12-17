use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use std::path::Path;

use crate::security::token::load_or_create_key;

/// Encrypts at-rest values (provider keys, controller credentials, OAuth
/// tokens, pending plan secrets) with ChaCha20-Poly1305.
///
/// Ciphertext format: `v1:<base64 nonce>:<base64 ciphertext>`.
#[derive(Clone)]
pub struct SecretBox {
    key: [u8; 32],
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBox(..)")
    }
}

impl SecretBox {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    pub fn load_or_create(path: &Path) -> anyhow::Result<(Self, bool)> {
        let (key, created) = load_or_create_key(path)?;
        Ok((Self::new(key), created))
    }

    pub fn encrypt(&self, plaintext: &str) -> anyhow::Result<String> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ct = cipher
            .encrypt(&nonce, plaintext.as_bytes())
            .map_err(|_| anyhow::anyhow!("encryption failed"))?;
        Ok(format!(
            "v1:{}:{}",
            URL_SAFE_NO_PAD.encode(nonce),
            URL_SAFE_NO_PAD.encode(ct)
        ))
    }

    pub fn decrypt(&self, envelope: &str) -> anyhow::Result<String> {
        let mut parts = envelope.split(':');
        let version = parts.next().unwrap_or_default();
        if version != "v1" {
            return Err(anyhow::anyhow!("unsupported ciphertext version"));
        }
        let nonce_b64 = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing nonce"))?;
        let ct_b64 = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing ciphertext"))?;
        if parts.next().is_some() {
            return Err(anyhow::anyhow!("malformed ciphertext"));
        }
        let nonce_bytes = URL_SAFE_NO_PAD
            .decode(nonce_b64)
            .map_err(|_| anyhow::anyhow!("malformed nonce"))?;
        if nonce_bytes.len() != 12 {
            return Err(anyhow::anyhow!("invalid nonce length"));
        }
        let ct = URL_SAFE_NO_PAD
            .decode(ct_b64)
            .map_err(|_| anyhow::anyhow!("malformed ciphertext"))?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        let nonce = Nonce::from_slice(&nonce_bytes);
        let pt = cipher
            .decrypt(nonce, ct.as_ref())
            .map_err(|_| anyhow::anyhow!("decryption failed"))?;
        String::from_utf8(pt).map_err(|_| anyhow::anyhow!("decrypted value is not UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let sb = SecretBox::new([9u8; 32]);
        let cipher = sb.encrypt("sk-live-secret").unwrap();
        assert!(!cipher.contains("sk-live-secret"));
        assert!(cipher.starts_with("v1:"));
        assert_eq!(sb.decrypt(&cipher).unwrap(), "sk-live-secret");
        // Randomized nonces: same plaintext yields different ciphertext.
        assert_ne!(sb.encrypt("x").unwrap(), sb.encrypt("x").unwrap());
    }

    #[test]
    fn rejects_tampering_and_wrong_key() {
        let sb = SecretBox::new([1u8; 32]);
        let other = SecretBox::new([2u8; 32]);
        let cipher = sb.encrypt("secret").unwrap();
        assert!(other.decrypt(&cipher).is_err());
        let mut chars: Vec<char> = cipher.chars().collect();
        let last = chars.len() - 1;
        chars[last] = if chars[last] == 'A' { 'B' } else { 'A' };
        let tampered: String = chars.into_iter().collect();
        assert!(sb.decrypt(&tampered).is_err());
        assert!(sb.decrypt("v2:abc:def").is_err());
    }

    #[test]
    fn key_file_created_with_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("master.key");
        let (_sb, created) = SecretBox::load_or_create(&path).unwrap();
        assert!(created);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
