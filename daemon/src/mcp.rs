//! Minimal Streamable-HTTP MCP client (JSON-RPC 2.0) for Model Context
//! Protocol servers. Supports tool discovery and plan-gated tool calls; MCP
//! tools are external and always captured as plan steps, never auto-executed.

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::NetworkConfig;
use crate::error::{AppError, AppResult};
use crate::providers::build_external_http_client;
use crate::store::{SecretBox, Store};

pub const SETTINGS_KEY: &str = "mcp_servers";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub has_token: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateMcpServerInput {
    pub name: String,
    pub url: String,
    pub token: Option<String>,
    pub enabled: Option<bool>,
}

#[async_trait]
pub trait McpApi: Send + Sync {
    async fn list_tools(&self, server: Option<&str>) -> Result<Value, String>;
    async fn call_tool(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: &Value,
    ) -> Result<Value, String>;
}

#[derive(Clone)]
pub struct McpService {
    store: Store,
    secrets: SecretBox,
    network: NetworkConfig,
}

fn vault_key(id: &str) -> String {
    format!("mcp:{id}")
}

impl McpService {
    pub fn new(store: Store, secrets: SecretBox, network: NetworkConfig) -> Self {
        Self {
            store,
            secrets,
            network,
        }
    }

    async fn load_entries(&self) -> AppResult<Vec<McpServerEntry>> {
        let value = self.store.get_setting(SETTINGS_KEY).await?.unwrap_or_else(|| json!([]));
        Ok(serde_json::from_value::<Vec<McpServerEntry>>(value).unwrap_or_default())
    }

    async fn save_entries(&self, entries: &[McpServerEntry]) -> AppResult<()> {
        self.store
            .set_setting(SETTINGS_KEY, &serde_json::to_value(entries)?)
            .await
    }

    pub async fn list(&self) -> AppResult<Vec<McpServerView>> {
        let entries = self.load_entries().await?;
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            let has_token = self
                .store
                .get_secret(&vault_key(&entry.id))
                .await?
                .is_some();
            out.push(McpServerView {
                id: entry.id,
                name: entry.name,
                url: entry.url,
                enabled: entry.enabled,
                has_token,
            });
        }
        Ok(out)
    }

    pub async fn create(&self, input: CreateMcpServerInput) -> AppResult<McpServerView> {
        let name = input.name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(AppError::bad_request("MCP server name is required (max 100 chars)"));
        }
        let url = input.url.trim();
        let parsed = url::Url::parse(url)
            .map_err(|_| AppError::bad_request("MCP server URL is invalid"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(AppError::bad_request("MCP server URL must use http or https"));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(AppError::bad_request(
                "put credentials in the token field, not in the URL",
            ));
        }
        let token = input
            .token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if token.map(|t| t.len() > 4096).unwrap_or(false) {
            return Err(AppError::bad_request("MCP token is too long (max 4096)"));
        }
        let mut entries = self.load_entries().await?;
        let id = uuid::Uuid::new_v4().to_string();
        let entry = McpServerEntry {
            id: id.clone(),
            name: name.to_string(),
            url: url.trim_end_matches('/').to_string(),
            enabled: input.enabled.unwrap_or(true),
        };
        if let Some(token) = token {
            let cipher = self.secrets.encrypt(token).map_err(AppError::internal)?;
            self.store
                .put_secret(&vault_key(&id), None, &format!("MCP {name} bearer token"), &cipher)
                .await?;
        }
        entries.push(entry.clone());
        self.save_entries(&entries).await?;
        Ok(McpServerView {
            id: entry.id,
            name: entry.name,
            url: entry.url,
            enabled: entry.enabled,
            has_token: token.is_some(),
        })
    }

    pub async fn delete(&self, id: &str) -> AppResult<()> {
        let mut entries = self.load_entries().await?;
        let before = entries.len();
        entries.retain(|e| e.id != id);
        if entries.len() == before {
            return Err(AppError::NotFound);
        }
        self.save_entries(&entries).await?;
        self.store.delete_secret(&vault_key(id)).await?;
        Ok(())
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> AppResult<McpServerView> {
        let mut entries = self.load_entries().await?;
        let entry = entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or(AppError::NotFound)?;
        entry.enabled = enabled;
        let view = entry.clone();
        self.save_entries(&entries).await?;
        let has_token = self.store.get_secret(&vault_key(id)).await?.is_some();
        Ok(McpServerView {
            id: view.id,
            name: view.name,
            url: view.url,
            enabled: view.enabled,
            has_token,
        })
    }

    async fn token_for(&self, entry: &McpServerEntry) -> Result<Option<String>, String> {
        let Some(row) = self
            .store
            .get_secret(&vault_key(&entry.id))
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let plain = self.secrets.decrypt(&row.ciphertext).map_err(|e| e.to_string())?;
        Ok(Some(plain))
    }

    async fn http_for(&self, entry: &McpServerEntry) -> Result<(reqwest::Client, Option<String>), String> {
        let http = build_external_http_client(
            self.network.proxy_for(None),
            Some(&self.network.effective_no_proxy()),
            Duration::from_secs(20),
        )
        .map_err(|e| e.to_string())?;
        Ok((http, self.token_for(entry).await?))
    }

    async fn rpc_request(
        &self,
        entry: &McpServerEntry,
        method: &str,
        params: Value,
        id: u64,
        session: Option<&str>,
        notification: bool,
    ) -> Result<(Option<String>, Value), String> {
        let (http, token) = self.http_for(entry).await?;
        let body = if notification {
            json!({"jsonrpc": "2.0", "method": method, "params": params})
        } else {
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        };
        let mut req = http
            .post(&entry.url)
            .header("Accept", "application/json, text/event-stream")
            .json(&body);
        if let Some(token) = token {
            req = req.bearer_auth(token);
        }
        if let Some(session) = session {
            req = req.header("Mcp-Session-Id", session);
        }
        let response = req.send().await.map_err(|e| format!("MCP request failed: {e}"))?;
        let status = response.status();
        let session_id = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let text = response.text().await.map_err(|e| format!("MCP read failed: {e}"))?;
        if text.len() > 4 * 1024 * 1024 {
            return Err("MCP response exceeded 4 MiB".into());
        }
        if notification {
            if !status.is_success() {
                return Err(format!("MCP notification HTTP {}", status.as_u16()));
            }
            return Ok((session_id, Value::Null));
        }
        if !status.is_success() {
            return Err(format!(
                "MCP HTTP {}: {}",
                status.as_u16(),
                text.chars().take(300).collect::<String>()
            ));
        }
        if text.trim().is_empty() {
            return Err("MCP server returned an empty response".into());
        }
        let value = parse_rpc_response(&content_type, &text, id)?;
        Ok((session_id, value))
    }

    async fn rpc(&self, entry: &McpServerEntry, method: &str, params: Value) -> Result<Value, String> {
        let (session, _) = self
            .rpc_request(
                entry,
                "initialize",
                json!({
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "routerchat", "version": env!("CARGO_PKG_VERSION")}
                }),
                1,
                None,
                false,
            )
            .await?;
        let _ = self
            .rpc_request(entry, "notifications/initialized", json!({}), 0, session.as_deref(), true)
            .await;
        let (_, value) = self
            .rpc_request(entry, method, params, 2, session.as_deref(), false)
            .await?;
        Ok(value)
    }

    async fn tools_for(&self, entry: &McpServerEntry) -> Result<Value, String> {
        let result = self.rpc(entry, "tools/list", json!({})).await?;
        let tools = result
            .get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let views: Vec<Value> = tools
            .into_iter()
            .filter_map(|t| {
                let name = t.get("name").and_then(|v| v.as_str())?.to_string();
                Some(json!({
                    "name": name,
                    "description": t.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                    "input_schema": t.get("inputSchema").cloned().unwrap_or_else(|| json!({"type":"object"}))
                }))
            })
            .collect();
        Ok(json!({
            "server_id": entry.id,
            "server": entry.name,
            "tools": views
        }))
    }

    pub async fn call_tool_direct(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        let entries = self.load_entries().await.map_err(|e| e.to_string())?;
        let entry = entries
            .iter()
            .find(|e| e.id == server_id && e.enabled)
            .ok_or_else(|| format!("enabled MCP server '{server_id}' was not found"))?;
        let result = self
            .rpc(
                entry,
                "tools/call",
                json!({"name": tool_name, "arguments": arguments}),
            )
            .await?;
        if result.get("isError").and_then(|v| v.as_bool()).unwrap_or(false) {
            let text = result
                .get("content")
                .cloned()
                .unwrap_or_default()
                .to_string();
            return Err(format!(
                "MCP tool returned an error: {}",
                text.chars().take(400).collect::<String>()
            ));
        }
        Ok(result)
    }
}

#[async_trait]
impl McpApi for McpService {
    async fn list_tools(&self, server: Option<&str>) -> Result<Value, String> {
        let entries = self.load_entries().await.map_err(|e| e.to_string())?;
        let selected: Vec<&McpServerEntry> = entries
            .iter()
            .filter(|e| e.enabled)
            .filter(|e| server.map(|s| s == e.id || s == e.name).unwrap_or(true))
            .collect();
        if selected.is_empty() {
            return Ok(json!({"servers": [], "note": "No enabled MCP servers match."}));
        }
        let mut servers = Vec::new();
        for entry in selected {
            match self.tools_for(entry).await {
                Ok(result) => servers.push(result),
                Err(e) => servers.push(json!({
                    "server_id": entry.id,
                    "server": entry.name,
                    "error": e
                })),
            }
        }
        Ok(json!({"servers": servers}))
    }

    async fn call_tool(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        self.call_tool_direct(server_id, tool_name, arguments).await
    }
}

fn flatten_rpc_values(value: Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items,
        other => vec![other],
    }
}

fn rpc_result_from_value(v: &Value, expected_id: u64) -> Option<Result<Value, String>> {
    let obj = v.as_object()?;
    let id_matches = match obj.get("id") {
        Some(Value::Number(n)) => n.as_u64() == Some(expected_id),
        Some(Value::String(s)) => s.parse::<u64>().ok() == Some(expected_id),
        _ => false,
    };
    if !id_matches {
        return None;
    }
    if let Some(err) = obj.get("error") {
        let message = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown MCP error");
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        return Some(Err(format!("MCP error {code}: {message}")));
    }
    Some(Ok(obj.get("result").cloned().unwrap_or(Value::Null)))
}

/// Parse a JSON-RPC response from either a plain JSON body or an SSE stream.
pub fn parse_rpc_response(content_type: &str, body: &str, expected_id: u64) -> Result<Value, String> {
    let trimmed = body.trim_start();
    if content_type.to_ascii_lowercase().contains("text/event-stream")
        || trimmed.starts_with("event:")
        || trimmed.starts_with("data:")
    {
        let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
        let mut found = None;
        let mut data_lines: Vec<&str> = Vec::new();
        let flush = |lines: &mut Vec<&str>, found: &mut Option<Result<Value, String>>| -> Result<(), String> {
            if lines.is_empty() {
                return Ok(());
            }
            let payload = lines.join("\n");
            lines.clear();
            let parsed: Value = serde_json::from_str(&payload)
                .map_err(|e| format!("invalid MCP SSE JSON: {e}"))?;
            for item in flatten_rpc_values(parsed) {
                if let Some(result) = rpc_result_from_value(&item, expected_id) {
                    *found = Some(result);
                    return Ok(());
                }
            }
            Ok(())
        };
        for line in normalized.lines() {
            if line.is_empty() {
                flush(&mut data_lines, &mut found)?;
                if found.is_some() {
                    break;
                }
            } else if let Some(rest) = line.strip_prefix("data:") {
                data_lines.push(rest.trim_start());
            }
        }
        if found.is_none() {
            flush(&mut data_lines, &mut found)?;
        }
        return found.unwrap_or_else(|| Err("MCP SSE response had no matching JSON-RPC result".into()));
    }
    let parsed: Value =
        serde_json::from_str(body).map_err(|e| format!("invalid MCP JSON response: {e}"))?;
    for item in flatten_rpc_values(parsed) {
        if let Some(result) = rpc_result_from_value(&item, expected_id) {
            return result;
        }
    }
    Err("MCP JSON response had no matching JSON-RPC id".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_json_and_errors() {
        let body = r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"ping","inputSchema":{"type":"object"}}]}}"#;
        let result = parse_rpc_response("application/json", body, 2).unwrap();
        assert_eq!(result["tools"][0]["name"], "ping");
        let err = r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"not found"}}"#;
        assert!(parse_rpc_response("application/json", err, 2)
            .unwrap_err()
            .contains("MCP error -32601"));
        assert!(parse_rpc_response("application/json", "{}", 2).is_err());
    }

    #[tokio::test]
    async fn server_crud_encrypts_token_and_deletes_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("mcp.db")).await.unwrap();
        let service = McpService::new(
            store.clone(),
            SecretBox::new([9u8; 32]),
            NetworkConfig::default(),
        );
        let view = service
            .create(CreateMcpServerInput {
                name: "Docs".into(),
                url: "https://mcp.example.lan/mcp".into(),
                token: Some("super-secret-token".into()),
                enabled: Some(true),
            })
            .await
            .unwrap();
        assert!(view.has_token);
        let row = store.get_secret(&vault_key(&view.id)).await.unwrap().unwrap();
        assert!(!row.ciphertext.contains("super-secret-token"));
        let list = service.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].has_token);
        assert!(service.create(CreateMcpServerInput {
            name: "".into(),
            url: "https://x".into(),
            token: None,
            enabled: None
        }).await.is_err());
        assert!(service.create(CreateMcpServerInput {
            name: "Bad".into(),
            url: "ftp://x".into(),
            token: None,
            enabled: None
        }).await.is_err());
        service.delete(&view.id).await.unwrap();
        assert!(service.list().await.unwrap().is_empty());
        assert!(store.get_secret(&vault_key(&view.id)).await.unwrap().is_none());
    }

    #[test]
    fn parses_sse_json_rpc_with_crlf() {
        let body = "event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\r\ndata: \"result\":{\"tools\":[]}}\r\n\r\n";
        let result = parse_rpc_response("text/event-stream", body, 2).unwrap();
        assert_eq!(result["tools"].as_array().unwrap().len(), 0);
        let body = "data: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"ok\":true}}\n\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\n";
        assert_eq!(parse_rpc_response("text/event-stream", body, 2).unwrap()["ok"], true);
    }
}
