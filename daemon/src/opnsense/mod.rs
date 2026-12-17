use std::time::Duration;

use async_trait::async_trait;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::config::OpnsenseConfig;
use crate::providers::install_rustls_provider;

#[derive(Debug, thiserror::Error)]
pub enum OpnsenseError {
    #[error("OPNsense API is not configured")]
    NotConfigured,
    #[error("OPNsense request failed: {0}")]
    Request(String),
    #[error("invalid OPNsense response: {0}")]
    InvalidResponse(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub backup_ref: String,
    pub config_hash: Option<String>,
}

#[async_trait]
pub trait OpnsenseApi: Send + Sync {
    async fn get(&self, endpoint: &str, query: Option<&Value>) -> Result<Value, OpnsenseError>;
    async fn post(&self, endpoint: &str, body: &Value) -> Result<Value, OpnsenseError>;
    async fn snapshot(&self, label: &str) -> Result<SnapshotInfo, OpnsenseError>;
    async fn revert(&self, backup_ref: &str) -> Result<(), OpnsenseError>;
}

/// Thin OPNsense API client built on reqwest + rustls/ring. Only this module
/// talks to the firewall API; all endpoints are chosen by the typed tool
/// registry, never by the model directly.
#[derive(Clone)]
pub struct OpnsenseClient {
    client: Option<reqwest::Client>,
    base_url: String,
    key: String,
    secret: String,
    reason: Option<String>,
}

impl OpnsenseClient {
    pub fn from_config(cfg: &OpnsenseConfig) -> anyhow::Result<Self> {
        install_rustls_provider();
        if cfg.api_key.trim().is_empty() || cfg.api_secret.trim().is_empty() {
            return Ok(Self {
                client: None,
                base_url: cfg.url.clone(),
                key: String::new(),
                secret: String::new(),
                reason: Some("OPNsense API key/secret are not configured".into()),
            });
        }
        let base = cfg.url.trim().trim_end_matches('/').to_string();
        let parsed = url::Url::parse(&base)
            .map_err(|_| anyhow::anyhow!("invalid OPNsense URL {}", cfg.url))?;
        if parsed.scheme() != "https" && parsed.scheme() != "http" {
            return Err(anyhow::anyhow!("OPNsense URL must use http or https"));
        }
        if parsed.scheme() == "http" && !cfg.allow_http {
            return Err(anyhow::anyhow!(
                "OPNsense URL uses plain HTTP but allow_http is false"
            ));
        }
        let mut builder = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(cfg.timeout_secs.clamp(3, 300)));
        if let Some(cert_path) = &cfg.ca_cert {
            let pem = std::fs::read(cert_path)
                .map_err(|e| anyhow::anyhow!("cannot read CA certificate {}: {e}", cert_path.display()))?;
            let cert = reqwest::Certificate::from_pem(&pem)
                .map_err(|e| anyhow::anyhow!("invalid CA certificate {}: {e}", cert_path.display()))?;
            builder = builder.add_root_certificate(cert);
        }
        let client = builder
            .build()
            .map_err(|e| anyhow::anyhow!("cannot build OPNsense HTTP client: {e}"))?;
        Ok(Self {
            client: Some(client),
            base_url: base,
            key: cfg.api_key.trim().to_string(),
            secret: cfg.api_secret.trim().to_string(),
            reason: None,
        })
    }

    pub fn disabled(reason: impl Into<String>) -> Self {
        Self {
            client: None,
            base_url: String::new(),
            key: String::new(),
            secret: String::new(),
            reason: Some(reason.into()),
        }
    }

    fn ready(&self) -> Result<&reqwest::Client, OpnsenseError> {
        self.client.as_ref().ok_or_else(|| OpnsenseError::Request(
            self.reason
                .clone()
                .unwrap_or_else(|| "OPNsense API is not configured".into()),
        ))
    }

    fn url(&self, endpoint: &str) -> String {
        format!("{}/api/{}", self.base_url, endpoint.trim_matches('/'))
    }

    async fn decode(response: reqwest::Response) -> Result<Value, OpnsenseError> {
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| OpnsenseError::Request(format!("cannot read response body: {e}")))?;
        if !status.is_success() {
            let summary: String = text.chars().take(400).collect();
            return Err(OpnsenseError::Request(format!(
                "HTTP {} from OPNsense: {}",
                status.as_u16(),
                summary.replace('\n', " ")
            )));
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| OpnsenseError::InvalidResponse(format!("response was not JSON: {e}")))?;
        if let Some(detail) = semantic_error(&value) {
            return Err(OpnsenseError::Request(detail));
        }
        Ok(value)
    }
}

/// OPNsense controllers often return HTTP 200 with `result/status = failed`
/// and validation details. Treat that as an error so plans stop and display
/// the real reason instead of marking a failed write as done.
pub(crate) fn semantic_error(value: &Value) -> Option<String> {
    let obj = value.as_object()?;
    for key in ["result", "status"] {
        if let Some(state) = obj.get(key).and_then(|v| v.as_str()) {
            if state.eq_ignore_ascii_case("failed") || state.eq_ignore_ascii_case("error") {
                let detail = obj
                    .get("validations")
                    .or_else(|| obj.get("message"))
                    .or_else(|| obj.get("error"))
                    .map(|v| {
                        let s = v.to_string();
                        s.chars().take(400).collect::<String>()
                    })
                    .unwrap_or_default();
                return Some(if detail.is_empty() {
                    format!("OPNsense API reported {key}='{state}'")
                } else {
                    format!("OPNsense API reported {key}='{state}': {detail}")
                });
            }
        }
    }
    None
}

fn validate_backup_ref(backup_ref: &str) -> Result<(), OpnsenseError> {
    if backup_ref.is_empty()
        || backup_ref.len() > 200
        || !backup_ref
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(OpnsenseError::InvalidResponse(
            "backup reference contains unsupported characters".into(),
        ));
    }
    Ok(())
}

#[async_trait]
impl OpnsenseApi for OpnsenseClient {
    async fn get(&self, endpoint: &str, query: Option<&Value>) -> Result<Value, OpnsenseError> {
        let client = self.ready()?;
        let mut request = client
            .get(self.url(endpoint))
            .basic_auth(&self.key, Some(&self.secret))
            .header("Accept", "application/json");
        if let Some(Value::Object(map)) = query {
            let pairs: Vec<(String, String)> = map
                .iter()
                .map(|(k, v)| {
                    let rendered = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    (k.clone(), rendered)
                })
                .collect();
            request = request.query(&pairs);
        }
        let response = request
            .send()
            .await
            .map_err(|e| OpnsenseError::Request(e.to_string()))?;
        Self::decode(response).await
    }

    async fn post(&self, endpoint: &str, body: &Value) -> Result<Value, OpnsenseError> {
        let client = self.ready()?;
        let response = client
            .post(self.url(endpoint))
            .basic_auth(&self.key, Some(&self.secret))
            .header("Accept", "application/json")
            .json(body)
            .send()
            .await
            .map_err(|e| OpnsenseError::Request(e.to_string()))?;
        Self::decode(response).await
    }

    async fn snapshot(&self, _label: &str) -> Result<SnapshotInfo, OpnsenseError> {
        let listing = self.get("core/backup/backups", None).await?;
        let backup_ref = extract_latest_backup(&listing).ok_or_else(|| {
            OpnsenseError::InvalidResponse("no configuration backup revision found".into())
        })?;
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_vec(&listing).unwrap_or_default());
        let config_hash = hex::encode(hasher.finalize());
        Ok(SnapshotInfo {
            backup_ref,
            config_hash: Some(config_hash),
        })
    }

    async fn revert(&self, backup_ref: &str) -> Result<(), OpnsenseError> {
        validate_backup_ref(backup_ref)?;
        let endpoint = format!("core/backup/revert_backup/{backup_ref}");
        self.post(&endpoint, &serde_json::json!({})).await?;
        Ok(())
    }
}

fn extract_latest_backup(value: &Value) -> Option<String> {
    match value {
        Value::Array(items) => items.iter().rev().find_map(extract_backup_entry),
        Value::Object(map) => {
            for key in ["rows", "backups", "items"] {
                if let Some(inner) = map.get(key) {
                    if let Some(found) = extract_latest_backup(inner) {
                        return Some(found);
                    }
                }
            }
            if let Some(found) = extract_backup_entry(value) {
                return Some(found);
            }
            // Some endpoints key the map by backup filename/id.
            let mut keys: Vec<&String> = map
                .keys()
                .filter(|k| k.contains("config") || k.chars().next().is_some_and(|c| c.is_ascii_digit()))
                .collect();
            keys.sort();
            keys.last().map(|k| (*k).clone())
        }
        _ => None,
    }
}

fn extract_backup_entry(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        if !s.is_empty() {
            return Some(s.to_string());
        }
        return None;
    }
    let obj = value.as_object()?;
    for key in ["id", "backup", "filename", "name", "ref", "file"] {
        if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn backup_extraction_handles_common_shapes() {
        assert_eq!(
            extract_latest_backup(&json!({"rows": [{"id": "a"}, {"id": "b"}]})),
            Some("b".into())
        );
        assert_eq!(
            extract_latest_backup(&json!([{"filename": "config-1.xml"}, {"filename": "config-2.xml"}])),
            Some("config-2.xml".into())
        );
        assert_eq!(
            extract_latest_backup(&json!({"config-20260101.xml": {}, "config-20260102.xml": {}})),
            Some("config-20260102.xml".into())
        );
        assert_eq!(extract_latest_backup(&json!({})), None);
    }

    #[test]
    fn unconfigured_client_fails_actionably() {
        let client = OpnsenseClient::disabled("hello");
        assert!(matches!(client.client, None));
        assert!(client.ready().is_err());
    }

    #[test]
    fn rejects_http_without_allow_flag() {
        let cfg = OpnsenseConfig {
            url: "http://127.0.0.1".into(),
            api_key: "k".into(),
            api_secret: "s".into(),
            allow_http: false,
            ..Default::default()
        };
        assert!(OpnsenseClient::from_config(&cfg).is_err());
        let cfg_ok = OpnsenseConfig {
            allow_http: true,
            ..cfg
        };
        assert!(OpnsenseClient::from_config(&cfg_ok).is_ok());
    }

    #[test]
    fn semantic_failures_in_http_200_bodies_are_errors() {
        let failed = json!({"result": "failed", "validations": {"rule": "duplicate"}});
        let err = semantic_error(&failed).expect("semantic error");
        assert!(err.contains("result='failed'"));
        assert!(err.contains("duplicate"));
        assert!(semantic_error(&json!({"status": "failed"})).is_some());
        assert!(semantic_error(&json!({"result": "saved"})).is_none());
        assert!(semantic_error(&json!({"status": "ok", "rows": []})).is_none());
        assert!(semantic_error(&json!([{"id": "rule"}])).is_none());
    }

    #[test]
    fn revert_rejects_unsafe_backup_references() {
        assert!(validate_backup_ref("config-20260102.xml").is_ok());
        assert!(validate_backup_ref("../config.xml").is_err());
        assert!(validate_backup_ref("config/2026").is_err());
        assert!(validate_backup_ref("").is_err());
        assert!(validate_backup_ref("config with spaces.xml").is_err());
    }
}
