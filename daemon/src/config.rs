use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Bootstrap configuration, rendered by OPNsense into
/// `/usr/local/etc/routerchat/config.toml` (mode 0600).
///
/// Provider credentials, conversations, plans and settings live in the
/// encrypted SQLite data directory, not in this file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server: ServerConfig,
    pub opnsense: OpnsenseConfig,
    pub limits: LimitsConfig,
    pub network: NetworkConfig,
}

/// Outbound proxy for external calls (LLM providers, models.dev catalog, Jev).
/// The OPNsense API client talks to the local firewall directly and is never
/// routed through this proxy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub proxy: Option<String>,
    pub no_proxy: Option<String>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            no_proxy: Some("localhost,127.0.0.1,::1".into()),
        }
    }
}

impl NetworkConfig {
    pub fn proxy_for<'a>(&'a self, override_proxy: Option<&'a str>) -> Option<&'a str> {
        override_proxy
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.proxy.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    }

    /// Always exclude loopback so local providers (Ollama etc.) and local
    /// Jev/gateway endpoints on 127.0.0.1 don't get sent through the proxy.
    pub fn effective_no_proxy(&self) -> String {
        let mut items: Vec<String> = vec![
            "localhost".into(),
            "127.0.0.1".into(),
            "::1".into(),
        ];
        if let Some(extra) = &self.no_proxy {
            for item in extra.split(',') {
                let item = item.trim();
                if !item.is_empty() && !items.iter().any(|i| i == item) {
                    items.push(item.to_string());
                }
            }
        }
        items.join(",")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub public_socket: PathBuf,
    pub internal_socket: PathBuf,
    /// Development-only TCP listener overriding `public_socket` when set.
    pub listen: Option<String>,
    /// Development-only TCP listener overriding `internal_socket` when set.
    pub internal_listen: Option<String>,
    pub log_file: Option<PathBuf>,
    /// Rotate the log file once it exceeds this size (default 5 MiB).
    pub log_max_bytes: u64,
    pub token_ttl_secs: u64,
    pub max_parallel_turns: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("/var/db/routerchat"),
            web_dir: PathBuf::from("/usr/local/share/routerchat/web"),
            public_socket: PathBuf::from("/var/run/routerchat/routerchat.sock"),
            internal_socket: PathBuf::from("/var/run/routerchat/routerchat-internal.sock"),
            listen: None,
            internal_listen: None,
            log_file: None,
            log_max_bytes: 5 * 1024 * 1024,
            token_ttl_secs: 3600,
            max_parallel_turns: 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OpnsenseConfig {
    pub url: String,
    pub api_key: String,
    pub api_secret: String,
    pub ca_cert: Option<PathBuf>,
    pub allow_http: bool,
    pub timeout_secs: u64,
}

impl Default for OpnsenseConfig {
    fn default() -> Self {
        Self {
            url: "https://127.0.0.1".into(),
            api_key: String::new(),
            api_secret: String::new(),
            ca_cert: None,
            allow_http: false,
            timeout_secs: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitsConfig {
    pub max_agent_steps: usize,
    pub max_tool_output_chars: usize,
    pub max_message_chars: usize,
    pub auto_revert_secs: u64,
    pub max_attachment_bytes: usize,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_agent_steps: 8,
            max_tool_output_chars: 12_000,
            max_message_chars: 32_000,
            auto_revert_secs: 120,
            max_attachment_bytes: 16 * 1024 * 1024,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("cannot read config {}: {e}", path.display()))?;
        let mut cfg: Config = toml::from_str(&text)?;
        cfg.apply_env_overrides();
        Ok(cfg)
    }

    /// OPNsense renders secrets into `/etc/rc.conf.d/routerchat` (mode 0600)
    /// and its rc.d script exports them before dropping privileges, so the
    /// non-root daemon never needs to read a secret-bearing config file.
    pub fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("ROUTERCHAT_OPNSENSE_URL") {
            self.opnsense.url = v.trim().to_string();
        }
        if let Ok(v) = std::env::var("ROUTERCHAT_OPNSENSE_API_KEY") {
            self.opnsense.api_key = v.trim().to_string();
        }
        if let Ok(v) = std::env::var("ROUTERCHAT_OPNSENSE_API_SECRET") {
            self.opnsense.api_secret = v.trim().to_string();
        }
        if let Ok(v) = std::env::var("ROUTERCHAT_OPNSENSE_CA_CERT") {
            let v = v.trim();
            self.opnsense.ca_cert = if v.is_empty() {
                None
            } else {
                Some(PathBuf::from(v))
            };
        }
        if let Ok(v) = std::env::var("ROUTERCHAT_OPNSENSE_ALLOW_HTTP") {
            let v = v.trim().to_ascii_lowercase();
            if matches!(v.as_str(), "1" | "true" | "yes" | "on") {
                self.opnsense.allow_http = true;
            } else if matches!(v.as_str(), "0" | "false" | "no" | "off") {
                self.opnsense.allow_http = false;
            }
        }
        if let Ok(v) = std::env::var("ROUTERCHAT_PROXY") {
            let v = v.trim();
            self.network.proxy = if v.is_empty() { None } else { Some(v.to_string()) };
        } else if self.network.proxy.is_none() {
            for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
                if let Ok(v) = std::env::var(key) {
                    let v = v.trim();
                    if !v.is_empty() {
                        self.network.proxy = Some(v.to_string());
                        break;
                    }
                }
            }
        }
        if let Ok(v) = std::env::var("ROUTERCHAT_NO_PROXY") {
            self.network.no_proxy = Some(v);
        } else if let Ok(v) = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")) {
            if !v.trim().is_empty() {
                self.network.no_proxy = Some(v);
            }
        }
    }

    pub fn from_toml_str(text: &str) -> anyhow::Result<Self> {
        Ok(toml::from_str(text)?)
    }

    pub fn db_path(&self) -> PathBuf {
        self.server.data_dir.join("routerchat.db")
    }

    pub fn master_key_path(&self) -> PathBuf {
        self.server.data_dir.join("master.key")
    }

    pub fn token_key_path(&self) -> PathBuf {
        self.server.data_dir.join("token.key")
    }

    pub fn secrets_vault_configured(&self) -> bool {
        !self.opnsense.api_key.is_empty() && !self.opnsense.api_secret.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_router_appropriate() {
        let cfg = Config::from_toml_str("").unwrap();
        assert_eq!(cfg.server.data_dir, PathBuf::from("/var/db/routerchat"));
        assert!(cfg.server.listen.is_none());
        assert_eq!(cfg.limits.max_agent_steps, 8);
        assert_eq!(cfg.server.token_ttl_secs, 3600);
    }

    #[test]
    fn parses_partial_toml() {
        let cfg = Config::from_toml_str(
            r#"
[server]
data_dir = "/tmp/rc"
listen = "127.0.0.1:8787"
token_ttl_secs = 900

[opnsense]
url = "http://127.0.0.1"
api_key = "k"
api_secret = "s"
allow_http = true
"#,
        )
        .unwrap();
        assert_eq!(cfg.server.data_dir, PathBuf::from("/tmp/rc"));
        assert_eq!(cfg.server.listen.as_deref(), Some("127.0.0.1:8787"));
        assert!(cfg.opnsense.allow_http);
        assert!(cfg.secrets_vault_configured());
        // Unspecified fields keep their defaults.
        assert_eq!(cfg.server.web_dir, PathBuf::from("/usr/local/share/routerchat/web"));
        assert!(cfg.network.proxy.is_none());
        assert_eq!(cfg.network.effective_no_proxy(), "localhost,127.0.0.1,::1");
    }

    #[test]
    fn proxy_config_and_loopback_exclusion() {
        let cfg = Config::from_toml_str(
            r#"
[network]
proxy = "http://proxy.lan:3128"
no_proxy = "example.lan, 127.0.0.1"
"#,
        )
        .unwrap();
        assert_eq!(cfg.network.proxy.as_deref(), Some("http://proxy.lan:3128"));
        assert_eq!(cfg.network.proxy_for(None), Some("http://proxy.lan:3128"));
        assert_eq!(cfg.network.proxy_for(Some("http://other:8080")), Some("http://other:8080"));
        assert_eq!(
            cfg.network.effective_no_proxy(),
            "localhost,127.0.0.1,::1,example.lan"
        );
    }
}
