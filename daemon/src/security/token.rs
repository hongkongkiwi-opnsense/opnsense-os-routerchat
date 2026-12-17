use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

pub const SCOPE_ASK: &str = "ask";
pub const SCOPE_CONFIGURE: &str = "configure";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Claims {
    /// OPNsense username passed by the PHP plugin.
    pub sub: String,
    /// Granted scopes: `ask` (read-only UI) and/or `configure` (plan approval).
    pub scopes: Vec<String>,
    pub iat: u64,
    pub exp: u64,
    pub jti: String,
}

impl Claims {
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }
}

#[derive(Debug, Clone)]
pub struct TokenSigner {
    key: [u8; 32],
    ttl_secs: u64,
}

impl TokenSigner {
    pub fn new(key: [u8; 32], ttl_secs: u64) -> Self {
        Self { key, ttl_secs }
    }

    /// Load the token signing key from disk, creating it with mode 0600 if
    /// missing. Returns `(signer, created)`.
    pub fn load_or_create(path: &Path, ttl_secs: u64) -> anyhow::Result<(Self, bool)> {
        let (key, created) = load_or_create_key(path)?;
        Ok((Self::new(key, ttl_secs), created))
    }

    pub fn ttl_secs(&self) -> u64 {
        self.ttl_secs
    }

    pub fn mint(&self, sub: &str, scopes: Vec<String>) -> anyhow::Result<String> {
        self.mint_with_ttl(sub, scopes, self.ttl_secs)
    }

    pub fn mint_with_ttl(
        &self,
        sub: &str,
        scopes: Vec<String>,
        ttl_secs: u64,
    ) -> anyhow::Result<String> {
        let now = now_secs();
        let claims = Claims {
            sub: sub.to_string(),
            scopes,
            iat: now,
            exp: now.saturating_add(ttl_secs),
            jti: uuid::Uuid::new_v4().to_string(),
        };
        self.sign(&claims)
    }

    pub fn sign(&self, claims: &Claims) -> anyhow::Result<String> {
        let payload = serde_json::to_vec(claims)?;
        let payload_b64 = URL_SAFE_NO_PAD.encode(payload);
        let mut mac = HmacSha256::new_from_slice(&self.key)
            .map_err(|e| anyhow::anyhow!("hmac init failed: {e}"))?;
        mac.update(payload_b64.as_bytes());
        let sig = mac.finalize().into_bytes();
        Ok(format!("{payload_b64}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }

    pub fn verify(&self, token: &str) -> Result<Claims, String> {
        let (payload_b64, sig_b64) = token
            .split_once('.')
            .ok_or_else(|| "malformed token".to_string())?;
        if payload_b64.is_empty() || sig_b64.is_empty() {
            return Err("malformed token".into());
        }
        let sig = URL_SAFE_NO_PAD
            .decode(sig_b64)
            .map_err(|_| "malformed token signature".to_string())?;
        let mut mac = HmacSha256::new_from_slice(&self.key).map_err(|_| "token key error")?;
        mac.update(payload_b64.as_bytes());
        mac.verify_slice(&sig)
            .map_err(|_| "invalid token signature".to_string())?;
        let payload = URL_SAFE_NO_PAD
            .decode(payload_b64)
            .map_err(|_| "malformed token payload".to_string())?;
        let claims: Claims =
            serde_json::from_slice(&payload).map_err(|_| "invalid token payload".to_string())?;
        if claims.exp <= now_secs() {
            return Err("token expired".into());
        }
        if claims.sub.trim().is_empty() {
            return Err("token subject missing".into());
        }
        Ok(claims)
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Load a 32-byte hex/base64 key from disk or generate one with 0600 perms.
pub fn load_or_create_key(path: &Path) -> anyhow::Result<([u8; 32], bool)> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let trimmed = text.trim();
        if let Ok(bytes) = hex::decode(trimmed) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                restrict_permissions(path)?;
                return Ok((key, false));
            }
        }
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(trimmed) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                restrict_permissions(path)?;
                return Ok((key, false));
            }
        }
        return Err(anyhow::anyhow!(
            "key file {} is malformed (expected 32 bytes hex or base64)",
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut key = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut key);
    std::fs::write(path, hex::encode(key))?;
    restrict_permissions(path)?;
    Ok((key, true))
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mint_and_verify_roundtrip() {
        let signer = TokenSigner::new([7u8; 32], 60);
        let token = signer.mint("alice", vec!["ask".into(), "configure".into()]).unwrap();
        let claims = signer.verify(&token).unwrap();
        assert_eq!(claims.sub, "alice");
        assert!(claims.has_scope("configure"));
        assert!(!claims.has_scope("admin"));
    }

    #[test]
    fn rejects_tampering() {
        let signer = TokenSigner::new([1u8; 32], 60);
        let token = signer.mint("alice", vec!["ask".into()]).unwrap();
        let mut parts = token.split('.');
        let payload = parts.next().unwrap();
        let sig = parts.next().unwrap();
        let tampered = format!("{payload}.{}", URL_SAFE_NO_PAD.encode(b"nope"));
        assert!(signer.verify(&tampered).is_err());
        // Flipping the payload also invalidates the signature.
        let flipped = format!("{}x.{sig}", &payload[..payload.len() - 1]);
        assert!(signer.verify(&flipped).is_err());
    }

    #[test]
    fn rejects_expired_and_wrong_key() {
        let signer = TokenSigner::new([2u8; 32], 1);
        let token = signer.mint("bob", vec!["ask".into()]).unwrap();
        let other = TokenSigner::new([3u8; 32], 1);
        assert!(other.verify(&token).is_err());
        // Mint directly with past expiry.
        let claims = Claims {
            sub: "bob".into(),
            scopes: vec!["ask".into()],
            iat: 1,
            exp: 2,
            jti: "x".into(),
        };
        let expired = signer.sign(&claims).unwrap();
        assert!(signer.verify(&expired).is_err());
    }

    #[test]
    fn key_file_is_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token.key");
        let (_signer, created) = TokenSigner::load_or_create(&path, 60).unwrap();
        assert!(created);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let (_signer2, created2) = TokenSigner::load_or_create(&path, 60).unwrap();
        assert!(!created2);
    }
}
