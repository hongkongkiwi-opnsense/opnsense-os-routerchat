//! models.dev catalog cache (same metadata source OpenCode uses).
//!
//! The catalog is a few megabytes, so we cache it under the data directory and
//! expose compact, filtered views to the UI instead of streaming the whole
//! document into the browser on every settings page load.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};

const CATALOG_URL: &str = "https://models.dev/api.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogModel {
    pub provider: String,
    pub provider_name: String,
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    pub tool_call: bool,
    pub attachment: bool,
    pub reasoning: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_input: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_output: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSummary {
    pub refreshed_at: String,
    pub providers: usize,
    pub models: usize,
}

#[derive(Clone)]
pub struct CatalogService {
    http: reqwest::Client,
    cache_path: PathBuf,
}

impl CatalogService {
    pub fn new(data_dir: &std::path::Path, network: &crate::config::NetworkConfig) -> AppResult<Self> {
        let http = super::build_external_http_client(
            network.proxy_for(None),
            Some(&network.effective_no_proxy()),
            Duration::from_secs(30),
        )
        .map_err(|e| AppError::internal(format!("catalog HTTP client: {e}")))?;
        Ok(Self {
            http,
            cache_path: data_dir.join("models.dev.json"),
        })
    }

    pub fn cache_path(&self) -> &PathBuf {
        &self.cache_path
    }

    /// Download and replace the cached models.dev catalog.
    pub async fn refresh(&self) -> AppResult<CatalogSummary> {
        let response = self
            .http
            .get(CATALOG_URL)
            .send()
            .await
            .map_err(|e| AppError::Upstream(format!("models.dev unavailable: {e}")))?;
        if !response.status().is_success() {
            return Err(AppError::Upstream(format!(
                "models.dev returned HTTP {}",
                response.status().as_u16()
            )));
        }
        let value: Value = response
            .json()
            .await
            .map_err(|e| AppError::Upstream(format!("models.dev returned invalid JSON: {e}")))?;
        if !value.is_object() {
            return Err(AppError::Upstream("models.dev returned an unexpected shape".into()));
        }
        if let Some(parent) = self.cache_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::internal(format!("catalog cache dir: {e}")))?;
        }
        std::fs::write(
            &self.cache_path,
            serde_json::to_vec(&value).unwrap_or_default(),
        )
        .map_err(|e| AppError::internal(format!("cannot write catalog cache: {e}")))?;
        let summary = summarize(&value);
        Ok(summary)
    }

    pub fn cached(&self) -> Option<Value> {
        let bytes = std::fs::read(&self.cache_path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn summary(&self) -> Option<CatalogSummary> {
        self.cached().map(|v| summarize(&v))
    }

    pub fn list_models(
        &self,
        provider: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<CatalogModel>> {
        let Some(value) = self.cached() else {
            return Ok(Vec::new());
        };
        Ok(filter_models(&value, provider, query, limit))
    }
}

pub fn summarize(value: &Value) -> CatalogSummary {
    let providers = value.as_object().map(|m| m.len()).unwrap_or(0);
    let models = value
        .as_object()
        .map(|m| {
            m.values()
                .filter_map(|p| p.get("models").and_then(|mm| mm.as_object()).map(|mm| mm.len()))
                .sum()
        })
        .unwrap_or(0);
    CatalogSummary {
        refreshed_at: chrono::Utc::now().to_rfc3339(),
        providers,
        models,
    }
}

pub fn filter_models(
    value: &Value,
    provider_filter: Option<&str>,
    query: Option<&str>,
    limit: usize,
) -> Vec<CatalogModel> {
    let limit = limit.clamp(1, 1000);
    let Some(providers) = value.as_object() else {
        return Vec::new();
    };
    let query_lower = query.map(|q| q.to_ascii_lowercase());
    let mut out = Vec::new();
    for (pid, provider) in providers {
        if let Some(filter) = provider_filter {
            if pid != filter && provider.get("id").and_then(|v| v.as_str()) != Some(filter) {
                continue;
            }
        }
        let pname = provider
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(pid)
            .to_string();
        let Some(models) = provider.get("models").and_then(|v| v.as_object()) else {
            continue;
        };
        for (mid, model) in models {
            let name = model.get("name").and_then(|v| v.as_str()).unwrap_or(mid).to_string();
            if let Some(q) = &query_lower {
                if !mid.to_ascii_lowercase().contains(q)
                    && !name.to_ascii_lowercase().contains(q)
                    && !pid.to_ascii_lowercase().contains(q)
                    && !pname.to_ascii_lowercase().contains(q)
                {
                    continue;
                }
            }
            out.push(CatalogModel {
                provider: pid.clone(),
                provider_name: pname.clone(),
                id: mid.clone(),
                name,
                context: model.get("limit").and_then(|l| l.get("context")).and_then(|v| v.as_u64()),
                output: model.get("limit").and_then(|l| l.get("output")).and_then(|v| v.as_u64()),
                tool_call: model.get("tool_call").and_then(|v| v.as_bool()).unwrap_or(false),
                attachment: model.get("attachment").and_then(|v| v.as_bool()).unwrap_or(false),
                reasoning: model.get("reasoning").and_then(|v| v.as_bool()).unwrap_or(false),
                cost_input: model.get("cost").and_then(|c| c.get("input")).and_then(|v| v.as_f64()),
                cost_output: model.get("cost").and_then(|c| c.get("output")).and_then(|v| v.as_f64()),
            });
            if out.len() >= limit {
                return out;
            }
        }
    }
    out
}

/// Compact list of provider templates shown in the settings wizard.
pub fn provider_templates() -> Value {
    json!([
        {"adapter": "openai", "name": "OpenAI", "base_url": null, "auth": "api_key", "default_model": "gpt-5.2"},
        {"adapter": "anthropic", "name": "Anthropic", "base_url": null, "auth": "api_key", "default_model": "claude-sonnet-4-6"},
        {"adapter": "gemini", "name": "Google Gemini", "base_url": null, "auth": "api_key", "default_model": "gemini-2.5-flash"},
        {"adapter": "xai", "name": "xAI", "base_url": null, "auth": "api_key", "default_model": "grok-4.3"},
        {"adapter": "deepseek", "name": "DeepSeek", "base_url": null, "auth": "api_key", "default_model": "deepseek-chat"},
        {"adapter": "groq", "name": "Groq", "base_url": null, "auth": "api_key", "default_model": "llama-3.3-70b-versatile"},
        {"adapter": "mistral", "name": "Mistral AI", "base_url": null, "auth": "api_key", "default_model": "mistral-large-latest"},
        {"adapter": "open_router", "name": "OpenRouter", "base_url": null, "auth": "api_key", "default_model": "openai/gpt-4o-mini"},
        {"adapter": "ollama", "name": "Ollama (local)", "base_url": "http://127.0.0.1:11434", "auth": "none", "default_model": ""},
        {"adapter": "openai", "name": "OpenAI-compatible endpoint", "base_url": "", "auth": "api_key", "default_model": ""}
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_catalog_models() {
        let catalog = json!({
            "openai": {
                "id": "openai",
                "name": "OpenAI",
                "models": {
                    "gpt-5.2": {"name": "GPT-5.2", "tool_call": true, "attachment": true, "reasoning": true, "limit": {"context": 400000, "output": 128000}, "cost": {"input": 1.25, "output": 10}},
                    "gpt-4o-mini": {"name": "GPT-4o mini", "tool_call": true}
                }
            },
            "anthropic": {
                "id": "anthropic",
                "name": "Anthropic",
                "models": {
                    "claude-sonnet-4-6": {"name": "Claude Sonnet 4.6", "tool_call": true}
                }
            }
        });
        let all = filter_models(&catalog, None, None, 50);
        assert_eq!(all.len(), 3);
        let anthropic = filter_models(&catalog, Some("anthropic"), None, 50);
        assert_eq!(anthropic.len(), 1);
        assert_eq!(anthropic[0].provider_name, "Anthropic");
        let query = filter_models(&catalog, None, Some("gpt"), 50);
        assert_eq!(query.len(), 2);
        let limited = filter_models(&catalog, None, None, 1);
        assert_eq!(limited.len(), 1);
        let sonnet = filter_models(&catalog, Some("anthropic"), None, 50);
        assert_eq!(sonnet[0].context, None);
        let gpt = filter_models(&catalog, Some("openai"), Some("5.2"), 5);
        assert_eq!(gpt[0].context, Some(400000));
        assert!(gpt[0].tool_call);
    }

    #[test]
    fn summarizes_counts() {
        let catalog = json!({"a": {"models": {"m1": {}, "m2": {}}}, "b": {"models": {"m3": {}}}});
        let s = summarize(&catalog);
        assert_eq!(s.providers, 2);
        assert_eq!(s.models, 3);
    }
}
