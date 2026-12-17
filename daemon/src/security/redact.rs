use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const MASK: &str = "[REDACTED]";

fn private_key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
            .expect("private key regex")
    })
}

fn bearer_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:Bearer|Basic)\s+[A-Za-z0-9\-._~+/]+=*").expect("bearer regex")
    })
}

fn sensitive_kv_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)("?(?:password|passwd|secret|api[_-]?key|access[_-]?token|refresh[_-]?token|token|psk|privkey|private[_-]?key|wpa[_-]?psk|pre[_-]?shared[_-]?key|preshared[_-]?key|passphrase|client[_-]?secret|otp[_-]?seed|authorization|cookie)"?\s*[:=]\s*)("[^"]*"|'[^']*'|[^"',\s}\]]+)"#,
        )
        .expect("key/value regex")
    })
}

/// Redact obvious credentials from free text before it reaches a model, log or
/// audit summary.
pub fn redact_text(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let out = private_key_re().replace_all(input, MASK);
    let out = bearer_re().replace_all(&out, MASK);
    let out = sensitive_kv_re().replace_all(&out, |caps: &regex::Captures| {
        let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        format!("{prefix}{MASK}")
    });
    out.into_owned()
}

fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['-', ' '], "_");
    const EXACT: &[&str] = &[
        "password",
        "passwd",
        "pass",
        "secret",
        "apikey",
        "api_key",
        "access_token",
        "refresh_token",
        "id_token",
        "token",
        "psk",
        "wpa_psk",
        "privkey",
        "private_key",
        "privatekey",
        "pre_shared_key",
        "preshared_key",
        "passphrase",
        "client_secret",
        "otp_seed",
        "authorization",
        "cookie",
    ];
    if EXACT.contains(&k.as_str()) {
        return true;
    }
    k.ends_with("_password")
        || k.ends_with("_passwd")
        || k.ends_with("_secret")
        || k.ends_with("_psk")
        || k.ends_with("_privkey")
        || k.ends_with("_api_key")
        || k.ends_with("_token")
        || k.ends_with("_private_key")
        || k.ends_with("_pre_shared_key")
        || k.ends_with("_preshared_key")
        || k.ends_with("_passphrase")
        || k.ends_with("_client_secret")
        || k.ends_with("_authorization")
        || k.ends_with("_cookie")
}

/// Recursively redact a JSON value. Sensitive keys become `[REDACTED]`; all
/// other strings pass through `redact_text`.
pub fn redact_json(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                if is_sensitive_key(key) {
                    *val = Value::String(MASK.to_string());
                } else {
                    redact_json(val);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_json(item);
            }
        }
        Value::String(s) => {
            let redacted = redact_text(s);
            if redacted != *s {
                *s = redacted;
            }
        }
        _ => {}
    }
}

pub fn redact_json_owned(mut value: Value) -> Value {
    redact_json(&mut value);
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_common_patterns() {
        let text = r#"password=hunter2 api_key="sk-abc123" Authorization: Bearer eyJhbGciOi.junk.sig"#;
        let out = redact_text(text);
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("sk-abc123"));
        assert!(!out.contains("eyJhbGciOi"));
        assert!(out.contains(MASK));
    }

    #[test]
    fn redacts_private_key_block() {
        let text = "before\n-----BEGIN OPENSSH PRIVATE KEY-----\nabcdef\n-----END OPENSSH PRIVATE KEY-----\nafter";
        let out = redact_text(text);
        assert_eq!(out, format!("before\n{MASK}\nafter"));
    }

    #[test]
    fn redacts_quoted_values_with_spaces_and_wireguard_keys() {
        let text = r#"{"password": "hunter two", "privkey": "abcdef", "psk": "shared-secret", "description": "keep me"}"#;
        let out = redact_text(text);
        assert!(!out.contains("hunter two"));
        assert!(!out.contains("abcdef"));
        assert!(!out.contains("shared-secret"));
        assert!(out.contains("keep me"));
        assert!(out.contains(MASK));

        let log = "Authorization: Basic dXNlcjpwYXNz";
        let out = redact_text(log);
        assert!(!out.contains("dXNlcjpwYXNz"));
        assert!(out.contains(MASK));
    }

    #[test]
    fn redacts_json_keys_recursively() {
        let mut v = json!({
            "description": "allow lan",
            "settings": {
                "password": "secret-value",
                "wpa_psk": "wifi-pass",
                "note": "token=abc123"
            },
            "nested": [{"api_key": "k-1"}, {"name": "keep"}]
        });
        redact_json(&mut v);
        assert_eq!(v["settings"]["password"], MASK);
        assert_eq!(v["settings"]["wpa_psk"], MASK);
        assert_eq!(v["nested"][0]["api_key"], MASK);
        assert_eq!(v["description"], "allow lan");
        assert_eq!(v["nested"][1]["name"], "keep");
        assert!(v["settings"]["note"].as_str().unwrap().contains(MASK));
    }

    #[test]
    fn leaves_benign_text_alone() {
        let text = "LAN interface igc0, subnet 192.168.1.0/24, gateway 10.0.0.1";
        assert_eq!(redact_text(text), text);
    }
}
