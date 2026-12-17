//! OAuth / subscription provider foundations.
//!
//! Headless routers make subscription sign-in flows provider-specific. This
//! module owns the reusable pieces (PKCE, state, device-flow polling shape and
//! encrypted account records); connector implementations live behind the
//! `OAuthConnector` trait and are added per provider once their flow is
//! verified.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
    pub method: String,
}

/// Generate an RFC 7636 S256 PKCE verifier/challenge pair.
pub fn pkce_s256() -> PkcePair {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);
    PkcePair {
        verifier,
        challenge,
        method: "S256".into(),
    }
}

pub fn random_state() -> String {
    let mut bytes = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthTokenSet {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OAuthFlowKind {
    /// RFC 8628 device authorization grant (best for headless routers).
    DeviceCode,
    /// Authorization code + PKCE (browser redirect, localhost tunnel or paste).
    PkceLoopback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthConnectorInfo {
    pub id: String,
    pub display_name: String,
    pub flow: OAuthFlowKind,
    /// True once a provider-specific connector implementation is wired in.
    /// The settings UI hides unimplemented connectors rather than offering
    /// buttons that fail.
    pub implemented: bool,
    pub notes: String,
}

/// Connector registry shown by the settings UI. Subscription connectors are
/// deliberately marked unimplemented until each provider flow is verified and
/// tested; API-key providers remain the first-class path.
pub fn available_connectors() -> Vec<OAuthConnectorInfo> {
    vec![
        OAuthConnectorInfo {
            id: "github_copilot".into(),
            display_name: "GitHub Copilot".into(),
            flow: OAuthFlowKind::DeviceCode,
            implemented: false,
            notes: "Device flow fits a headless router; genai already speaks the Copilot adapter, only token acquisition/persistence is pending.".into(),
        },
        OAuthConnectorInfo {
            id: "chatgpt".into(),
            display_name: "ChatGPT plan".into(),
            flow: OAuthFlowKind::PkceLoopback,
            implemented: false,
            notes: "PKCE loopback flow needs an SSH tunnel or router callback route; pending provider verification.".into(),
        },
        OAuthConnectorInfo {
            id: "claude".into(),
            display_name: "Claude subscription".into(),
            flow: OAuthFlowKind::PkceLoopback,
            implemented: false,
            notes: "Pending provider verification and request/header mapping.".into(),
        },
        OAuthConnectorInfo {
            id: "google_gemini_plan".into(),
            display_name: "Google AI Ultra plan".into(),
            flow: OAuthFlowKind::PkceLoopback,
            implemented: false,
            notes: "Pending provider verification.".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_pair_is_s256_and_unique() {
        let a = pkce_s256();
        let b = pkce_s256();
        assert_ne!(a.verifier, b.verifier);
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(a.verifier.as_bytes()));
        assert_eq!(a.challenge, expected);
        assert_eq!(a.method, "S256");
        assert!(a.verifier.len() >= 43);
    }

    #[test]
    fn states_are_random_and_url_safe() {
        let a = random_state();
        let b = random_state();
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn connectors_registry_has_unique_ids() {
        let list = available_connectors();
        let mut ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        let before = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), before);
    }
}
