//! Memory providers: local SQLite by default, with optional Mem0 and Zep
//! remote adapters. Remote failures fall back to local memory; secrets are
//! encrypted in the shared vault and never returned to clients.

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::NetworkConfig;
use crate::error::{AppError, AppResult};
use crate::providers::build_external_http_client;
use crate::security::redact_text;
use crate::store::models::MemoryRow;
use crate::store::{SecretBox, Store};

pub const SETTINGS_KEY: &str = "memory";

fn default_true() -> bool {
    true
}
fn default_provider() -> String {
    "local".into()
}
fn default_user() -> String {
    "routerchat".into()
}
fn default_top_k() -> usize {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySettings {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_user")]
    pub user_id: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default = "default_true")]
    pub auto_recall: bool,
    #[serde(default = "default_top_k")]
    pub top_k: usize,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            user_id: default_user(),
            base_url: None,
            auto_recall: true,
            top_k: default_top_k(),
        }
    }
}

impl MemorySettings {
    pub fn normalized(mut self) -> Self {
        self.provider = match self.provider.trim().to_ascii_lowercase().as_str() {
            "mem0" => "mem0".into(),
            "zep" => "zep".into(),
            _ => "local".into(),
        };
        let user = self.user_id.trim();
        self.user_id = if !user.is_empty()
            && user.len() <= 128
            && user
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            user.to_string()
        } else {
            default_user()
        };
        self.base_url = self
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string());
        self.top_k = self.top_k.clamp(1, 20);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    pub content: String,
    #[serde(default)]
    pub tags: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateMemoryConfig {
    #[serde(flatten)]
    pub settings: MemorySettings,
    pub token: Option<String>,
}

#[async_trait]
pub trait MemoryApi: Send + Sync {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<MemoryItem>, String>;
    async fn add(&self, content: &str, tags: &str) -> Result<MemoryItem, String>;
    async fn auto_recall(&self, query: &str) -> Vec<MemoryItem>;
}

#[derive(Clone)]
pub struct MemoryService {
    store: Store,
    secrets: SecretBox,
    network: NetworkConfig,
}

fn vault_key(provider: &str) -> String {
    format!("memory:{provider}")
}

impl MemoryService {
    pub fn new(store: Store, secrets: SecretBox, network: NetworkConfig) -> Self {
        Self {
            store,
            secrets,
            network,
        }
    }

    pub async fn load_settings(&self) -> AppResult<MemorySettings> {
        Ok(self
            .store
            .get_setting(SETTINGS_KEY)
            .await?
            .and_then(|v| serde_json::from_value::<MemorySettings>(v).ok())
            .unwrap_or_default()
            .normalized())
    }

    pub async fn has_token(&self, provider: &str) -> bool {
        provider != "local"
            && self
                .store
                .get_secret(&vault_key(provider))
                .await
                .ok()
                .flatten()
                .is_some()
    }

    pub async fn update_config(&self, input: UpdateMemoryConfig) -> AppResult<MemorySettings> {
        let settings = input.settings.normalized();
        if let Some(base) = settings.base_url.as_deref() {
            let parsed = url::Url::parse(base)
                .map_err(|_| AppError::bad_request("memory base_url is invalid"))?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err(AppError::bad_request("memory base_url must use http or https"));
            }
            if !parsed.username().is_empty() || parsed.password().is_some() {
                return Err(AppError::bad_request("put memory credentials in the token field"));
            }
        }
        if settings.provider == "zep"
            && settings
                .user_id
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
        {
            return Err(AppError::bad_request(
                "Zep user_id must be a graph UUID (letters, digits, hyphen or underscore)",
            ));
        }
        if let Some(token) = input.token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if token.len() > 4096 {
                return Err(AppError::bad_request("memory token is too long (max 4096)"));
            }
            let cipher = self.secrets.encrypt(token).map_err(AppError::internal)?;
            self.store
                .put_secret(
                    &vault_key(&settings.provider),
                    None,
                    &format!("Memory {} token", settings.provider),
                    &cipher,
                )
                .await?;
        }
        self.store
            .set_setting(SETTINGS_KEY, &serde_json::to_value(&settings)?)
            .await?;
        Ok(settings)
    }

    async fn token_for(&self, provider: &str) -> Result<Option<String>, String> {
        let Some(row) = self
            .store
            .get_secret(&vault_key(provider))
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        self.secrets
            .decrypt(&row.ciphertext)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    async fn http(&self) -> Result<reqwest::Client, String> {
        build_external_http_client(
            self.network.proxy_for(None),
            Some(&self.network.effective_no_proxy()),
            Duration::from_secs(15),
        )
        .map_err(|e| e.to_string())
    }

    async fn local_search(&self, query: &str, limit: usize) -> Result<Vec<MemoryItem>, String> {
        let rows = self
            .store
            .search_memories(query, limit as i64)
            .await
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| MemoryItem {
                id: r.id,
                content: r.content,
                tags: r.tags,
                source: r.source,
                score: None,
            })
            .collect())
    }

    async fn remote_search(
        &self,
        settings: &MemorySettings,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryItem>, String> {
        let token = self
            .token_for(&settings.provider)
            .await?
            .ok_or_else(|| format!("no encrypted token configured for {}", settings.provider))?;
        let http = self.http().await?;
        let (url, body) = match settings.provider.as_str() {
            "mem0" => {
                let base = settings
                    .base_url
                    .as_deref()
                    .unwrap_or("https://api.mem0.ai");
                (
                    format!("{}/v3/memories/search/", base.trim_end_matches('/')),
                    json!({
                        "query": query,
                        "filters": {"user_id": settings.user_id},
                        "top_k": limit
                    }),
                )
            }
            "zep" => {
                let base = settings
                    .base_url
                    .as_deref()
                    .unwrap_or("https://api.getzep.com");
                (
                    format!(
                        "{}/api/v4/graphs/{}/search/episodes?page_size={}",
                        base.trim_end_matches('/'),
                        settings.user_id,
                        limit
                    ),
                    json!({"query": query}),
                )
            }
            other => return Err(format!("unsupported memory provider '{other}'")),
        };
        let mut req = http.post(&url).json(&body);
        req = if settings.provider == "mem0" {
            req.header("Authorization", format!("Token {token}"))
        } else {
            req.header("Authorization", format!("Api-Key {token}"))
        };
        let response = req.send().await.map_err(|e| format!("memory search failed: {e}"))?;
        let status = response.status();
        let text = response.text().await.map_err(|e| e.to_string())?;
        if text.len() > 2 * 1024 * 1024 {
            return Err("memory response exceeded 2 MiB".into());
        }
        if !status.is_success() {
            return Err(format!(
                "memory provider HTTP {}: {}",
                status.as_u16(),
                text.chars().take(300).collect::<String>()
            ));
        }
        let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let source = settings.provider.clone();
        Ok(extract_memory_items(&value, &source, limit))
    }

    async fn remote_add(
        &self,
        settings: &MemorySettings,
        content: &str,
        tags: &str,
    ) -> Result<MemoryItem, String> {
        let token = self
            .token_for(&settings.provider)
            .await?
            .ok_or_else(|| format!("no encrypted token configured for {}", settings.provider))?;
        let http = self.http().await?;
        let (url, body, auth_header) = match settings.provider.as_str() {
            "mem0" => {
                let base = settings
                    .base_url
                    .as_deref()
                    .unwrap_or("https://api.mem0.ai");
                (
                    format!("{}/v3/memories/add/", base.trim_end_matches('/')),
                    json!({
                        "messages": [{"role": "user", "content": content}],
                        "user_id": settings.user_id,
                        "infer": false,
                        "metadata": if tags.is_empty() { json!({}) } else { json!({"tags": tags}) }
                    }),
                    "Token",
                )
            }
            "zep" => {
                let base = settings
                    .base_url
                    .as_deref()
                    .unwrap_or("https://api.getzep.com");
                (
                    format!(
                        "{}/api/v4/graphs/{}/episodes",
                        base.trim_end_matches('/'),
                        settings.user_id
                    ),
                    json!({
                        "data": content,
                        "type": "text",
                        "metadata": if tags.is_empty() { json!({}) } else { json!({"tags": tags}) }
                    }),
                    "Api-Key",
                )
            }
            other => return Err(format!("unsupported memory provider '{other}'")),
        };
        let req = http
            .post(&url)
            .header("Authorization", format!("{auth_header} {token}"))
            .json(&body);
        let response = req.send().await.map_err(|e| format!("memory add failed: {e}"))?;
        let status = response.status();
        let text = response.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!(
                "memory provider HTTP {}: {}",
                status.as_u16(),
                text.chars().take(300).collect::<String>()
            ));
        }
        let value: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
        let mut item = extract_memory_items(&value, &settings.provider, 1)
            .into_iter()
            .next()
            .unwrap_or_else(|| MemoryItem {
                id: value
                    .get("event_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("remote")
                    .to_string(),
                content: content.to_string(),
                tags: tags.to_string(),
                source: settings.provider.clone(),
                score: None,
            });
        if item.content.trim().is_empty() {
            item.content = content.to_string();
        }
        if item.tags.is_empty() {
            item.tags = tags.to_string();
        }
        Ok(item)
    }

    /// Search the configured provider; remote errors fall back to local memory.
    pub async fn search_impl(&self, query: &str, limit: usize) -> Result<Vec<MemoryItem>, String> {
        let settings = self.load_settings().await.map_err(|e| e.to_string())?;
        let limit = limit.clamp(1, 20);
        if settings.provider == "local" {
            return self.local_search(query, limit).await;
        }
        match self.remote_search(&settings, query, limit).await {
            Ok(items) => Ok(items),
            Err(e) => {
                tracing::debug!(error = %e, provider = %settings.provider, "memory provider failed; using local fallback");
                self.local_search(query, limit).await
            }
        }
    }

    pub async fn add_impl(&self, content: &str, tags: &str) -> Result<MemoryItem, String> {
        let content = content.trim();
        if content.is_empty() || content.chars().count() > 4000 {
            return Err("memory content is required (max 4000 chars)".into());
        }
        let tags = tags.trim();
        if tags.chars().count() > 200 {
            return Err("memory tags are too long (max 200 chars)".into());
        }
        let settings = self.load_settings().await.map_err(|e| e.to_string())?;
        if settings.provider != "local" {
            match self.remote_add(&settings, content, tags).await {
                Ok(item) => {
                    // Cache locally for offline/fallback recall.
                    let _ = self
                        .store
                        .insert_memory(content, tags, &settings.provider)
                        .await;
                    return Ok(item);
                }
                Err(e) => {
                    tracing::debug!(error = %e, provider = %settings.provider, "memory provider add failed; storing locally");
                }
            }
        }
        let row = self
            .store
            .insert_memory(content, tags, "local")
            .await
            .map_err(|e| e.to_string())?;
        Ok(MemoryItem {
            id: row.id,
            content: row.content,
            tags: row.tags,
            source: row.source,
            score: None,
        })
    }

    pub async fn list_local(&self, limit: i64) -> AppResult<Vec<MemoryRow>> {
        self.store.list_memories(limit).await
    }

    pub async fn delete_local(&self, id: &str) -> AppResult<()> {
        self.store.delete_memory(id).await
    }
}

#[async_trait]
impl MemoryApi for MemoryService {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<MemoryItem>, String> {
        self.search_impl(query, limit).await
    }

    async fn add(&self, content: &str, tags: &str) -> Result<MemoryItem, String> {
        self.add_impl(content, tags).await
    }

    async fn auto_recall(&self, query: &str) -> Vec<MemoryItem> {
        let Ok(settings) = self.load_settings().await else {
            return Vec::new();
        };
        if !settings.auto_recall {
            return Vec::new();
        }
        self.search_impl(query, settings.top_k)
            .await
            .unwrap_or_default()
    }
}

/// Extract memory items from Mem0 (`results`/array) and Zep (`items`/array)
/// style responses. Content is redacted defensively.
pub fn extract_memory_items(value: &Value, source: &str, limit: usize) -> Vec<MemoryItem> {
    let arrays: Vec<&Vec<Value>> = value
        .as_array()
        .into_iter()
        .chain(
            ["results", "items", "memories", "data"]
                .iter()
                .filter_map(|k| value.get(*k).and_then(|v| v.as_array())),
        )
        .collect();
    let mut out = Vec::new();
    for arr in arrays {
        for v in arr {
            if out.len() >= limit {
                break;
            }
            let content = v
                .get("memory")
                .or_else(|| v.get("content"))
                .or_else(|| v.get("text"))
                .or_else(|| v.get("data"))
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .trim();
            if content.is_empty() {
                continue;
            }
            let id = v
                .get("id")
                .or_else(|| v.get("uuid"))
                .or_else(|| v.get("memory_id"))
                .and_then(|i| i.as_str())
                .unwrap_or("remote")
                .to_string();
            let tags = v
                .get("metadata")
                .and_then(|m| m.get("tags"))
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string();
            let score = v.get("score").and_then(|s| s.as_f64());
            out.push(MemoryItem {
                id,
                content: redact_text(content),
                tags,
                source: source.to_string(),
                score,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mem0_and_zep_response_shapes() {
        let mem0 = json!({"results":[{"id":"m1","memory":"Guest VLAN is 30","score":0.9,"metadata":{"tags":"vlan"}}]});
        let items = extract_memory_items(&mem0, "mem0", 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "m1");
        assert_eq!(items[0].content, "Guest VLAN is 30");
        assert_eq!(items[0].tags, "vlan");
        let zep = json!({"items":[{"uuid":"z1","content":"Management on 192.168.1.1 password=secret"},{"uuid":"z2","content":"Uses Kea DHCP"}]});
        let items = extract_memory_items(&zep, "zep", 1);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "z1");
        assert!(!items[0].content.contains("secret"));
    }

    #[tokio::test]
    async fn local_memory_crud_search_and_token_encryption() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("mem.db")).await.unwrap();
        let service = MemoryService::new(
            store.clone(),
            SecretBox::new([7u8; 32]),
            NetworkConfig::default(),
        );
        let defaults = service.load_settings().await.unwrap();
        assert_eq!(defaults.provider, "local");
        assert!(defaults.auto_recall);
        let added = service.add_impl("Guest subnet is 192.168.30.0/24 and 100% isolated", "vlan guest").await.unwrap();
        assert_eq!(added.source, "local");
        let found = service.search_impl("guest", 5).await.unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].content.contains("192.168.30.0/24"));
        assert!(service.add_impl("   ", "").await.is_err());

        let updated = service
            .update_config(UpdateMemoryConfig {
                settings: MemorySettings {
                    provider: "mem0".into(),
                    user_id: "ops".into(),
                    base_url: Some("https://api.mem0.ai".into()),
                    auto_recall: true,
                    top_k: 3,
                },
                token: Some("mem0-secret".into()),
            })
            .await
            .unwrap();
        assert_eq!(updated.provider, "mem0");
        assert!(service.has_token("mem0").await);
        let row = store.get_secret(&vault_key("mem0")).await.unwrap().unwrap();
        assert!(!row.ciphertext.contains("mem0-secret"));
        // Remote search fails without network/credential; local fallback still returns cached memory.
        let fallback = service.search_impl("guest", 5).await.unwrap();
        assert!(!fallback.is_empty());
        let all = service.list_local(50).await.unwrap();
        service.delete_local(&all[0].id).await.unwrap();
        assert!(service.list_local(50).await.unwrap().is_empty());
    }
}
