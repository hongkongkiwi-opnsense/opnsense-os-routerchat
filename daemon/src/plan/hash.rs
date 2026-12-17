use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use crate::plan::DraftStep;

/// Canonical JSON with object keys sorted recursively. Used for both plan
/// hashes (approval binding) and audit arg hashes.
pub fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut sorted: BTreeMap<&str, &Value> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.as_str(), v);
            }
            let inner: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| format!("{}:{}", serde_json::to_string(k).unwrap_or_default(), canonical_json(v)))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", inner.join(","))
        }
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".into()),
    }
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// Binds approval to the exact ordered tool names and arguments that will run.
/// Previews and titles may be regenerated; execution must not drift.
pub fn compute_plan_hash(steps: &[DraftStep]) -> String {
    let mut material = String::new();
    for step in steps {
        material.push_str(&step.tool_name);
        material.push('|');
        material.push_str(&canonical_json(&step.args));
        material.push('\n');
    }
    sha256_hex(&material)
}

pub fn args_hash(args: &Value) -> String {
    sha256_hex(&canonical_json(args))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SecretRequirement {
    pub key: String,
    pub label: String,
}

/// Walk args for `{"$secret": {"key": "...", "label": "..."}}` placeholders.
pub fn collect_secret_requirements(value: &Value) -> Result<Vec<SecretRequirement>, String> {
    let mut found = Vec::new();
    collect_inner(value, &mut found)?;
    Ok(found)
}

fn collect_inner(value: &Value, found: &mut Vec<SecretRequirement>) -> Result<(), String> {
    match value {
        Value::Object(map) => {
            if let Some(secret) = map.get("$secret") {
                if map.len() != 1 {
                    return Err("$secret placeholder cannot have sibling fields".into());
                }
                let key = secret
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "$secret requires a key".to_string())?;
                if !is_valid_secret_key(key) {
                    return Err(format!("invalid secret key '{key}'"));
                }
                let label = secret
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or(key)
                    .to_string();
                if !found.iter().any(|r| r.key == key) {
                    found.push(SecretRequirement {
                        key: key.to_string(),
                        label,
                    });
                }
                Ok(())
            } else {
                for v in map.values() {
                    collect_inner(v, found)?;
                }
                Ok(())
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_inner(item, found)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub fn is_valid_secret_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
}

/// Replace placeholders with runtime secret values immediately before a step
/// executes. Never call this on values that will be logged.
pub fn substitute_secrets(
    value: &Value,
    values: &std::collections::HashMap<String, String>,
) -> Result<Value, String> {
    match value {
        Value::Object(map) => {
            if let Some(secret) = map.get("$secret") {
                if map.len() != 1 {
                    return Err("$secret placeholder cannot have sibling fields".into());
                }
                let key = secret
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "$secret requires a key".to_string())?;
                let val = values
                    .get(key)
                    .ok_or_else(|| format!("missing secret value for '{key}'"))?;
                return Ok(Value::String(val.clone()));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k.clone(), substitute_secrets(v, values)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(substitute_secrets(item, values)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::DraftStep;
    use crate::security::RiskTier;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn canonical_json_sorts_keys_recursively() {
        let a = json!({"b": 1, "a": {"z": true, "y": [1, {"n": 2, "m": 3}]}});
        let b = json!({"a": {"y": [1, {"m": 3, "n": 2}], "z": true}, "b": 1});
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_ne!(canonical_json(&a), canonical_json(&json!({"b": 2})));
    }

    #[test]
    fn plan_hash_changes_with_args_and_order() {
        let s1 = DraftStep::new(
            "interfaces.vlan.create",
            "Create VLAN 30",
            json!({"parent_interface": "igc1", "tag": 30}),
            json!({}),
            RiskTier::PlanWrite,
        );
        let s2 = DraftStep::new(
            "firewall.rule.create",
            "Create rule",
            json!({"description": "guest", "interface": "opt1", "source_net": "any", "destination_net": "any"}),
            json!({}),
            RiskTier::PlanWrite,
        );
        let h1 = compute_plan_hash(&[s1.clone(), s2.clone()]);
        let h2 = compute_plan_hash(&[s2.clone(), s1.clone()]);
        assert_ne!(h1, h2);
        let mut changed = s1.clone();
        changed.args = json!({"parent_interface": "igc1", "tag": 31});
        assert_ne!(compute_plan_hash(&[s1, s2.clone()]), compute_plan_hash(&[changed, s2]));
    }

    #[test]
    fn collects_and_substitutes_secrets() {
        let args = json!({
            "ssid": "Guest",
            "passphrase": {"$secret": {"key": "guest_psk", "label": "Guest WiFi password"}},
            "nested": [{"$secret": {"key": "other_key"}}]
        });
        let reqs = collect_secret_requirements(&args).unwrap();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].key, "guest_psk");
        assert_eq!(reqs[0].label, "Guest WiFi password");
        assert_eq!(reqs[1].label, "other_key");

        let mut values = HashMap::new();
        values.insert("guest_psk".to_string(), "hunter2".to_string());
        values.insert("other_key".to_string(), "v2".to_string());
        let resolved = substitute_secrets(&args, &values).unwrap();
        assert_eq!(resolved["passphrase"], "hunter2");
        assert_eq!(resolved["nested"][0], "v2");
        assert_eq!(resolved["ssid"], "Guest");

        let mut partial = HashMap::new();
        partial.insert("guest_psk".to_string(), "x".to_string());
        assert!(substitute_secrets(&args, &partial).is_err());
    }

    #[test]
    fn rejects_bad_secret_keys() {
        let bad = json!({"$secret": {"key": "Bad Key!"}});
        assert!(collect_secret_requirements(&bad).is_err());
        let sibling = json!({"$secret": {"key": "ok"}, "x": 1});
        assert!(collect_secret_requirements(&sibling).is_err());
    }
}
