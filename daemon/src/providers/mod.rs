pub mod catalog;
pub mod jev;
pub mod oauth;

use async_trait::async_trait;
use genai::chat::{
    ChatMessage, ChatOptions, ChatRequest, ChatRole, ContentPart, MessageContent, Tool,
    ToolResponse,
};
use genai::resolver::{AuthData, AuthResolver, Endpoint, ServiceTargetResolver};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::{AppError, AppResult};
use crate::store::models::ProviderRow;
use crate::store::{SecretBox, Store};

#[allow(deprecated)]
pub fn install_rustls_provider() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[derive(Debug, Clone)]
pub struct LlmToolSpec {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone)]
pub struct LlmToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone)]
pub enum LlmRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone)]
pub struct LlmAttachment {
    pub mime: String,
    pub name: String,
    pub data_base64: String,
}

#[derive(Debug, Clone)]
pub struct LlmMessage {
    pub role: LlmRole,
    pub text: String,
    pub tool_calls: Vec<LlmToolCall>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub attachments: Vec<LlmAttachment>,
}

impl LlmMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self { role: LlmRole::System, text: text.into(), tool_calls: Vec::new(), tool_call_id: None, tool_name: None, attachments: Vec::new() }
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self { role: LlmRole::User, text: text.into(), tool_calls: Vec::new(), tool_call_id: None, tool_name: None, attachments: Vec::new() }
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self { role: LlmRole::Assistant, text: text.into(), tool_calls: Vec::new(), tool_call_id: None, tool_name: None, attachments: Vec::new() }
    }
    pub fn assistant_with_tools(text: impl Into<String>, tool_calls: Vec<LlmToolCall>) -> Self {
        Self { role: LlmRole::Assistant, text: text.into(), tool_calls, tool_call_id: None, tool_name: None, attachments: Vec::new() }
    }
    pub fn tool_result(call_id: impl Into<String>, name: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::Tool,
            text: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(call_id.into()),
            tool_name: Some(name.into()),
            attachments: Vec::new(),
        }
    }
    pub fn with_attachments(mut self, attachments: Vec<LlmAttachment>) -> Self {
        self.attachments = attachments;
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct LlmRequest {
    /// `provider_id::model` or just a model name. `None` uses the default provider.
    pub model: Option<String>,
    pub system: Option<String>,
    pub messages: Vec<LlmMessage>,
    pub tools: Vec<LlmToolSpec>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LlmUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub text: String,
    pub reasoning: Option<String>,
    pub tool_calls: Vec<LlmToolCall>,
    pub usage: LlmUsage,
    pub stop_reason: Option<String>,
}

#[async_trait]
pub trait LlmBackend: Send + Sync {
    async fn complete(&self, request: LlmRequest) -> AppResult<LlmResponse>;
    async fn resolve_display_model(&self, hint: Option<&str>) -> AppResult<String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderView {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub adapter: Option<String>,
    pub base_url: Option<String>,
    pub auth_type: String,
    pub has_secret: bool,
    pub enabled: bool,
    pub config: Value,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateProviderInput {
    pub name: String,
    #[serde(default)]
    pub transport: Option<String>,
    #[serde(default)]
    pub adapter: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default = "default_auth_type")]
    pub auth_type: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub config: Option<Value>,
}

fn default_auth_type() -> String {
    "api_key".into()
}

/// Build an outbound HTTP client. `proxy` is optional (e.g. global network
/// config or per-provider override); `no_proxy` is always combined with
/// loopback exclusions by `NetworkConfig::effective_no_proxy`.
pub fn build_external_http_client(
    proxy: Option<&str>,
    no_proxy: Option<&str>,
    timeout: Duration,
) -> anyhow::Result<reqwest::Client> {
    install_rustls_provider();
    let mut builder = reqwest::Client::builder().timeout(timeout);
    if let Some(proxy_url) = proxy.map(str::trim).filter(|s| !s.is_empty()) {
        let mut proxy = reqwest::Proxy::all(proxy_url)
            .map_err(|e| anyhow::anyhow!("invalid proxy URL '{proxy_url}': {e}"))?;
        if let Some(no) = no_proxy
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(reqwest::NoProxy::from_string)
        {
            proxy = proxy.no_proxy(Some(no));
        }
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| anyhow::anyhow!("cannot build HTTP client: {e}"))
}

#[derive(Clone)]
pub struct ProviderService {
    store: Store,
    secrets: SecretBox,
    http: reqwest::Client,
    network: crate::config::NetworkConfig,
}

impl ProviderService {
    pub fn new(
        store: Store,
        secrets: SecretBox,
        network: &crate::config::NetworkConfig,
    ) -> anyhow::Result<Self> {
        let http = build_external_http_client(
            network.proxy_for(None),
            Some(&network.effective_no_proxy()),
            Duration::from_secs(120),
        )?;
        Ok(Self {
            store,
            secrets,
            http,
            network: network.clone(),
        })
    }

    fn http_for_provider(&self, provider: &ProviderRow) -> AppResult<reqwest::Client> {
        let config: Value = serde_json::from_str(&provider.config_json).unwrap_or_else(|_| json!({}));
        let override_proxy = config.get("proxy").and_then(|v| v.as_str());
        if override_proxy.map(str::trim).filter(|s| !s.is_empty()).is_none() {
            return Ok(self.http.clone());
        }
        build_external_http_client(
            self.network.proxy_for(override_proxy),
            Some(&self.network.effective_no_proxy()),
            Duration::from_secs(120),
        )
        .map_err(|e| AppError::internal(format!("provider HTTP client: {e}")))
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn secrets(&self) -> &SecretBox {
        &self.secrets
    }

    pub fn view_from_row(row: &ProviderRow) -> ProviderView {
        ProviderView {
            id: row.id.clone(),
            name: row.name.clone(),
            transport: row.transport.clone(),
            adapter: row.adapter.clone(),
            base_url: row.base_url.clone(),
            auth_type: row.auth_type.clone(),
            has_secret: row.secret_cipher.as_ref().is_some_and(|s| !s.is_empty()),
            enabled: row.enabled != 0,
            config: serde_json::from_str(&row.config_json).unwrap_or_else(|_| json!({})),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }

    pub async fn list_providers(&self) -> AppResult<Vec<ProviderView>> {
        Ok(self
            .store
            .list_providers()
            .await?
            .iter()
            .map(Self::view_from_row)
            .collect())
    }

    pub async fn create_provider(&self, input: CreateProviderInput) -> AppResult<ProviderView> {
        let name = input.name.trim();
        if name.is_empty() || name.len() > 80 {
            return Err(AppError::bad_request("provider name is required (1-80 chars)"));
        }
        let transport = input
            .transport
            .as_deref()
            .unwrap_or("genai")
            .trim()
            .to_ascii_lowercase();
        if transport != "genai" && transport != "jev" {
            return Err(AppError::bad_request("transport must be 'genai' or 'jev'"));
        }
        let auth_type = input.auth_type.trim().to_ascii_lowercase();
        if !["api_key", "none", "oauth", "iam"].contains(&auth_type.as_str()) {
            return Err(AppError::bad_request("auth_type must be api_key, none, oauth or iam"));
        }
        if transport == "genai" && auth_type != "api_key" && auth_type != "none" {
            return Err(AppError::bad_request(
                "only api_key and none provider auth is implemented so far; OAuth/IAM connectors are pending",
            ));
        }
        let adapter = input
            .adapter
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        if transport == "genai" && adapter.is_none() {
            return Err(AppError::bad_request(
                "adapter is required for genai providers (e.g. openai, anthropic, gemini, groq, open_router, ollama)",
            ));
        }
        if let Some(url) = input.base_url.as_deref() {
            let parsed = url::Url::parse(url)
                .map_err(|_| AppError::bad_request("base_url must be a valid URL"))?;
            if parsed.scheme() != "https" && parsed.scheme() != "http" {
                return Err(AppError::bad_request("base_url must use http or https"));
            }
        }
        let secret_cipher = match input.api_key.as_deref() {
            Some(key) if !key.trim().is_empty() => {
                Some(self.secrets.encrypt(key.trim()).map_err(AppError::internal)?)
            }
            _ => None,
        };
        if auth_type == "api_key" && secret_cipher.is_none() {
            return Err(AppError::bad_request("api_key is required for api_key auth"));
        }
        let mut config = input.config.unwrap_or_else(|| json!({}));
        if !config.is_object() {
            return Err(AppError::bad_request("config must be a JSON object"));
        }
        if let Some(model) = input.default_model.as_deref() {
            let model = model.trim();
            if !model.is_empty() {
                if let Some(obj) = config.as_object_mut() {
                    obj.insert("default_model".into(), json!(model));
                }
            }
        }
        if transport == "jev" {
            if let Some(obj) = config.as_object_mut() {
                obj.entry("base_url").or_insert_with(|| json!("https://api.typesafe.ai"));
                obj.entry("model").or_insert_with(|| json!("jev-latest"));
                obj.entry("enabled").or_insert_with(|| json!(true));
            }
        }
        let row = self
            .store
            .create_provider(
                name,
                &transport,
                adapter.as_deref(),
                input.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                &auth_type,
                secret_cipher.as_deref(),
                &config.to_string(),
            )
            .await?;
        Ok(Self::view_from_row(&row))
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> AppResult<ProviderView> {
        self.store.set_provider_enabled(id, enabled).await?;
        let row = self.store.get_provider(id).await?.ok_or(AppError::NotFound)?;
        Ok(Self::view_from_row(&row))
    }

    pub async fn delete_provider(&self, id: &str) -> AppResult<()> {
        self.store.delete_provider(id).await
    }

    async fn resolve_provider_model(&self, hint: Option<&str>) -> AppResult<(ProviderRow, String)> {
        let providers = self.store.list_providers().await?;
        let enabled: Vec<&ProviderRow> = providers
            .iter()
            .filter(|p| p.enabled != 0 && p.transport == "genai")
            .collect();
        if enabled.is_empty() {
            return Err(AppError::bad_request(
                "no LLM provider is configured. Add one in Settings before chatting.",
            ));
        }
        if let Some(hint) = hint.map(str::trim).filter(|h| !h.is_empty()) {
            if let Some((pid, model)) = hint.split_once("::") {
                if let Some(p) = enabled.iter().find(|p| p.id == pid) {
                    return Ok(((*p).clone(), model.to_string()));
                }
            }
            if let Some(p) = enabled.iter().find(|p| p.id == hint) {
                let default = p
                    .config_json
                    .parse::<Value>()
                    .ok()
                    .and_then(|v| v.get("default_model").and_then(|m| m.as_str()).map(str::to_string))
                    .ok_or_else(|| AppError::bad_request("provider has no default_model configured"))?;
                return Ok(((*p).clone(), default));
            }
            if let Some(p) = enabled.iter().find(|p| {
                p.config_json
                    .parse::<Value>()
                    .ok()
                    .and_then(|v| v.get("default_model").and_then(|m| m.as_str()).map(str::to_string))
                    .is_some()
            }) {
                return Ok(((*p).clone(), hint.to_string()));
            }
        }
        let p = enabled
            .iter()
            .find(|p| {
                p.config_json
                    .parse::<Value>()
                    .ok()
                    .and_then(|v| v.get("default_model").and_then(|m| m.as_str()).map(|s| !s.trim().is_empty()))
                    .unwrap_or(false)
            })
            .or_else(|| enabled.first())
            .ok_or_else(|| AppError::bad_request("no LLM provider is configured"))?;
        let default = p
            .config_json
            .parse::<Value>()
            .ok()
            .and_then(|v| v.get("default_model").and_then(|m| m.as_str()).map(str::to_string))
            .ok_or_else(|| AppError::bad_request("default provider has no default_model configured"))?;
        Ok(((*p).clone(), default))
    }

    pub fn provider_model_string(row: &ProviderRow, model: &str) -> String {
        let adapter = row
            .adapter
            .clone()
            .filter(|a| !a.trim().is_empty())
            .unwrap_or_else(|| "openai".into());
        format!("{adapter}::{}", model.trim())
    }

    fn build_client(&self, provider: &ProviderRow) -> AppResult<(genai::Client, String)> {
        let secret = match provider.auth_type.as_str() {
            "api_key" => {
                let cipher = provider
                    .secret_cipher
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| AppError::bad_request("provider is missing its API key"))?;
                let key = self.secrets.decrypt(cipher).map_err(AppError::internal)?;
                AuthData::Key(key)
            }
            "none" => AuthData::None,
            other => {
                return Err(AppError::bad_request(format!(
                    "provider auth type '{other}' is not implemented yet; use api_key or none"
                )))
            }
        };
        let base_url = provider
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_base_url);
        let auth_for_resolver = secret;
        let auth_resolver = AuthResolver::from_resolver_fn(
            move |_model: genai::ModelIden| -> genai::resolver::Result<Option<AuthData>> {
                Ok(Some(auth_for_resolver.clone()))
            },
        );
        let target_resolver = ServiceTargetResolver::from_resolver_fn(
            move |mut target: genai::ServiceTarget| -> genai::resolver::Result<genai::ServiceTarget> {
                if let Some(url) = &base_url {
                    target.endpoint = Endpoint::from_owned(url.clone());
                }
                Ok(target)
            },
        );
        let http = self.http_for_provider(provider)?;
        let client = genai::Client::builder()
            .with_reqwest(http)
            .with_auth_resolver(auth_resolver)
            .with_service_target_resolver(target_resolver)
            .build()
            .map_err(|e| AppError::internal(format!("cannot build provider client: {e}")))?;
        Ok((client, provider.adapter.clone().unwrap_or_else(|| "openai".into())))
    }

    pub async fn complete(&self, request: LlmRequest) -> AppResult<LlmResponse> {
        let (provider, model_name) = self.resolve_provider_model(request.model.as_deref()).await?;
        let (client, adapter) = self.build_client(&provider)?;
        let model_spec = format!("{adapter}::{}", model_name.trim());

        let mut messages = Vec::with_capacity(request.messages.len() + 1);
        if let Some(system) = &request.system {
            messages.push(ChatMessage::system(system.clone()));
        }
        for msg in &request.messages {
            match msg.role {
                LlmRole::System => messages.push(ChatMessage::system(msg.text.clone())),
                LlmRole::User => {
                    if msg.attachments.is_empty() {
                        messages.push(ChatMessage::user(msg.text.clone()));
                    } else {
                        let mut parts = Vec::new();
                        if !msg.text.trim().is_empty() {
                            parts.push(ContentPart::Text(msg.text.clone()));
                        }
                        for attachment in &msg.attachments {
                            parts.push(ContentPart::Binary(genai::chat::Binary::from_base64(
                                attachment.mime.clone(),
                                attachment.data_base64.as_str(),
                                Some(attachment.name.clone()),
                            )));
                        }
                        messages.push(ChatMessage::new(
                            ChatRole::User,
                            MessageContent::from_parts(parts),
                        ));
                    }
                }
                LlmRole::Assistant => {
                    if msg.tool_calls.is_empty() {
                        messages.push(ChatMessage::assistant(msg.text.clone()));
                    } else {
                        let mut parts = Vec::new();
                        if !msg.text.trim().is_empty() {
                            parts.push(ContentPart::Text(msg.text.clone()));
                        }
                        for call in &msg.tool_calls {
                            parts.push(ContentPart::ToolCall(genai::chat::ToolCall {
                                call_id: call.call_id.clone(),
                                fn_name: call.name.clone(),
                                fn_arguments: call.arguments.clone(),
                                thought_signatures: None,
                            }));
                        }
                        messages.push(ChatMessage::new(
                            ChatRole::Assistant,
                            MessageContent::from_parts(parts),
                        ));
                    }
                }
                LlmRole::Tool => {
                    let response = ToolResponse::new(
                        msg.tool_call_id.clone().unwrap_or_default(),
                        msg.text.clone(),
                    )
                    .with_fn_name(msg.tool_name.clone().unwrap_or_default());
                    messages.push(ChatMessage::from(response));
                }
            }
        }

        let mut chat_request = ChatRequest::new(messages);
        if !request.tools.is_empty() {
            let tools: Vec<Tool> = request
                .tools
                .iter()
                .map(|t| {
                    Tool::new(t.name.clone())
                        .with_description(t.description.clone())
                        .with_schema(t.schema.clone())
                })
                .collect();
            chat_request = chat_request.with_tools(tools);
        }
        let mut options = ChatOptions::default();
        let mut has_options = false;
        if let Some(temp) = request.temperature {
            options = options.with_temperature(temp);
            has_options = true;
        }
        if let Some(max) = request.max_tokens {
            options = options.with_max_tokens(max);
            has_options = true;
        }
        let opts = if has_options { Some(&options) } else { None };
        let response = client
            .exec_chat(model_spec.as_str(), chat_request, opts)
            .await
            .map_err(|e| AppError::Upstream(format!("provider request failed: {e}")))?;

        let text = response.texts().join("\n");
        let reasoning = response.reasoning_content.clone();
        let usage = LlmUsage {
            prompt_tokens: response.usage.prompt_tokens.unwrap_or(0).max(0) as u32,
            completion_tokens: response.usage.completion_tokens.unwrap_or(0).max(0) as u32,
            total_tokens: response.usage.total_tokens.unwrap_or(0).max(0) as u32,
        };
        let tool_calls: Vec<LlmToolCall> = response
            .tool_calls()
            .into_iter()
            .map(|call| LlmToolCall {
                call_id: call.call_id.clone(),
                name: call.fn_name.clone(),
                arguments: call.fn_arguments.clone(),
            })
            .collect();
        Ok(LlmResponse {
            text,
            reasoning,
            tool_calls,
            usage,
            stop_reason: None,
        })
    }

    pub async fn resolve_display_model(&self, hint: Option<&str>) -> AppResult<String> {
        let (provider, model) = self.resolve_provider_model(hint).await?;
        Ok(format!("{}::{}", provider.id, model))
    }
}

#[async_trait]
impl LlmBackend for ProviderService {
    async fn complete(&self, request: LlmRequest) -> AppResult<LlmResponse> {
        ProviderService::complete(self, request).await
    }

    async fn resolve_display_model(&self, hint: Option<&str>) -> AppResult<String> {
        ProviderService::resolve_display_model(self, hint).await
    }
}

fn normalize_base_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.ends_with('/') {
        trimmed.to_string()
    } else {
        format!("{trimmed}/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_urls() {
        assert_eq!(normalize_base_url("http://x/v1"), "http://x/v1/");
        assert_eq!(normalize_base_url("http://x/v1/"), "http://x/v1/");
    }

    #[tokio::test]
    async fn provider_create_encrypts_key_and_hides_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).await.unwrap();
        let service = ProviderService::new(
            store.clone(),
            SecretBox::new([6u8; 32]),
            &crate::config::NetworkConfig::default(),
        )
        .unwrap();
        let view = service
            .create_provider(CreateProviderInput {
                name: "OpenAI".into(),
                transport: None,
                adapter: Some("openai".into()),
                base_url: None,
                auth_type: "api_key".into(),
                api_key: Some("sk-test-secret".into()),
                default_model: Some("gpt-4o-mini".into()),
                config: None,
            })
            .await
            .unwrap();
        assert!(view.has_secret);
        assert_eq!(view.config["default_model"], "gpt-4o-mini");
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("sk-test-secret"));
        let row = store.get_provider(&view.id).await.unwrap().unwrap();
        assert!(row.secret_cipher.as_deref().unwrap().starts_with("v1:"));
        assert!(!row.secret_cipher.as_deref().unwrap().contains("sk-test-secret"));

        let list = service.list_providers().await.unwrap();
        assert_eq!(list.len(), 1);
        assert!(!serde_json::to_string(&list).unwrap().contains("sk-test-secret"));
    }

    #[tokio::test]
    async fn rejects_incomplete_or_unimplemented_providers() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).await.unwrap();
        let service = ProviderService::new(
            store,
            SecretBox::new([6u8; 32]),
            &crate::config::NetworkConfig::default(),
        )
        .unwrap();

        let missing_key = service
            .create_provider(CreateProviderInput {
                name: "x".into(),
                transport: None,
                adapter: Some("openai".into()),
                base_url: None,
                auth_type: "api_key".into(),
                api_key: None,
                default_model: None,
                config: None,
            })
            .await;
        assert!(missing_key.is_err());

        let oauth = service
            .create_provider(CreateProviderInput {
                name: "x".into(),
                transport: None,
                adapter: Some("openai".into()),
                base_url: None,
                auth_type: "oauth".into(),
                api_key: None,
                default_model: None,
                config: None,
            })
            .await;
        assert!(oauth.is_err());

        let no_adapter = service
            .create_provider(CreateProviderInput {
                name: "x".into(),
                transport: None,
                adapter: None,
                base_url: None,
                auth_type: "none".into(),
                api_key: None,
                default_model: None,
                config: None,
            })
            .await;
        assert!(no_adapter.is_err());
    }

    #[tokio::test]
    async fn resolve_default_model_and_provider_hint() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).await.unwrap();
        let service = ProviderService::new(
            store,
            SecretBox::new([6u8; 32]),
            &crate::config::NetworkConfig::default(),
        )
        .unwrap();
        // No providers yet.
        assert!(service.resolve_provider_model(None).await.is_err());
        let p = service
            .create_provider(CreateProviderInput {
                name: "Local".into(),
                transport: None,
                adapter: Some("ollama".into()),
                base_url: Some("http://127.0.0.1:11434".into()),
                auth_type: "none".into(),
                api_key: None,
                default_model: Some("llama3.1".into()),
                config: None,
            })
            .await
            .unwrap();
        let (row, model) = service.resolve_provider_model(None).await.unwrap();
        assert_eq!(row.id, p.id);
        assert_eq!(model, "llama3.1");
        let (row2, model2) = service
            .resolve_provider_model(Some(&format!("{}::other-model", p.id)))
            .await
            .unwrap();
        assert_eq!(row2.id, p.id);
        assert_eq!(model2, "other-model");
    }
}
