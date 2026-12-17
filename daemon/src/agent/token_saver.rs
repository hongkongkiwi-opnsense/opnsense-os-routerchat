use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::AppResult;
use crate::providers::LlmMessage;
use crate::security::redact_text;
use crate::store::models::MessageRow;
use crate::store::Store;

pub const SETTINGS_KEY: &str = "token_savers";

fn default_caveman() -> String {
    "lite".into()
}
fn default_true() -> bool {
    true
}
fn default_tool_chars() -> usize {
    8_000
}
fn default_history_chars() -> usize {
    120_000
}
fn default_keep_messages() -> usize {
    24
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenSaverSettings {
    /// off | lite | full | ultra — response-style prompt mode (Antigravity
    /// token-saver compatible).
    #[serde(default = "default_caveman")]
    pub caveman: String,
    /// Shorter tool-result budget with artifact recovery.
    #[serde(default = "default_true")]
    pub compact_tool_results: bool,
    /// RTK-style structural compaction: drop null fields, compact JSON.
    #[serde(default = "default_true")]
    pub rtk_style: bool,
    /// Trim older conversation messages beyond the history budget.
    #[serde(default = "default_true")]
    pub compact_history: bool,
    #[serde(default = "default_tool_chars")]
    pub tool_output_chars: usize,
    #[serde(default = "default_history_chars")]
    pub history_budget_chars: usize,
    #[serde(default = "default_keep_messages")]
    pub keep_messages: usize,
}

impl Default for TokenSaverSettings {
    fn default() -> Self {
        Self {
            caveman: default_caveman(),
            compact_tool_results: true,
            rtk_style: true,
            compact_history: true,
            tool_output_chars: default_tool_chars(),
            history_budget_chars: default_history_chars(),
            keep_messages: default_keep_messages(),
        }
    }
}

impl TokenSaverSettings {
    pub fn normalized(mut self) -> Self {
        self.caveman = normalize_caveman(&self.caveman);
        self.tool_output_chars = self.tool_output_chars.clamp(1_500, 60_000);
        self.history_budget_chars = self.history_budget_chars.clamp(8_000, 2_000_000);
        self.keep_messages = self.keep_messages.clamp(4, 200);
        self
    }

    pub fn caveman_prompt(&self) -> Option<&'static str> {
        match self.caveman.as_str() {
            "lite" => Some(
                "Answer first. No greeting, preamble, recap, or offers of further help. Short sentences in normal grammar. Keep every technical detail, path, number and error exact.",
            ),
            "full" => Some(
                "Respond like smart caveman. Cut all filler, keep technical substance. Drop articles (a, an, the), filler (just, really, basically, actually), pleasantries (sure, certainly, happy to), hedging. Fragments fine. Technical terms stay exact. Code blocks unchanged. Pattern: [thing] [action] [reason]. [next step].",
            ),
            "ultra" => Some(
                "Telegraphic. Answer first, then reason, then next step. Drop articles, connectives and pleasantries. One point per line; lists over prose. No text between routine tool calls. Never drop not/never/no/only. Code, paths, numbers and errors stay verbatim.",
            ),
            _ => None,
        }
    }

    /// Context-adjusted caveman suffix appended to the system prompt.
    pub fn prompt_block(&self) -> String {
        let Some(style) = self.caveman_prompt() else {
            return String::new();
        };
        format!(
            "Response style (token saver, caveman={}): {style}\n\
Token-saver exceptions: use plain full sentences for security warnings, irreversible or high-risk actions, ordered approval steps, questions to the operator, and anything written to files, commits or docs. \
Minimal code: reuse existing helpers/stdlib/deps before writing new code; never skip validation, error handling, auth, secrets or migrations.",
            self.caveman
        )
    }
}

pub fn normalize_caveman(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "0" | "false" => "off".into(),
        "lite" => "lite".into(),
        "full" => "full".into(),
        "ultra" | "ultracave" => "ultra".into(),
        _ => "lite".into(),
    }
}

pub fn parse_from_value(value: Option<Value>) -> TokenSaverSettings {
    value
        .and_then(|v| serde_json::from_value::<TokenSaverSettings>(v).ok())
        .unwrap_or_default()
        .normalized()
}

pub async fn load(store: &Store) -> TokenSaverSettings {
    let value = store.get_setting(SETTINGS_KEY).await.ok().flatten();
    parse_from_value(value)
}

pub async fn save(store: &Store, settings: &TokenSaverSettings) -> AppResult<()> {
    let normalized = settings.clone().normalized();
    let value = serde_json::to_value(&normalized)?;
    store.set_setting(SETTINGS_KEY, &value).await
}

/// Drop null-valued object fields (RTK-style structural compaction). Keeps
/// arrays intact so evidence is not silently reordered or removed; oversized
/// results are still recovered from artifacts by the caller.
pub fn compact_json(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, v| !v.is_null());
            for v in map.values_mut() {
                compact_json(v);
            }
        }
        Value::Array(items) => {
            for item in items {
                compact_json(item);
            }
        }
        _ => {}
    }
}

/// Build the provider history from persisted user/assistant messages.
/// Returns `(messages, trimmed_count)`. Deterministic, newest-first budget:
/// keeps up to `keep_messages` and `history_budget_chars`, always retaining the
/// newest message so the current turn is never dropped.
pub fn build_history(
    rows: &[MessageRow],
    settings: &TokenSaverSettings,
) -> (Vec<LlmMessage>, usize) {
    let (messages, trimmed, _) = build_history_with_summary(rows, settings);
    (messages, trimmed)
}

/// Like `build_history` but also returns a bounded, redacted summary of the
/// trimmed older turns so the model keeps continuity after compaction.
pub fn build_history_with_summary(
    rows: &[MessageRow],
    settings: &TokenSaverSettings,
) -> (Vec<LlmMessage>, usize, String) {
    let relevant: Vec<&MessageRow> = rows
        .iter()
        .filter(|m| m.role == "user" || m.role == "assistant")
        .collect();
    if !settings.compact_history {
        return (map_history(&relevant), 0, String::new());
    }
    if relevant.len() <= settings.keep_messages {
        let total: usize = relevant.iter().map(|m| m.content.chars().count()).sum();
        if total <= settings.history_budget_chars {
            return (map_history(&relevant), 0, String::new());
        }
    }

    let mut kept: Vec<&MessageRow> = Vec::new();
    let mut chars = 0usize;
    for row in relevant.iter().rev() {
        if kept.len() >= settings.keep_messages {
            break;
        }
        let len = row.content.chars().count();
        if !kept.is_empty() && chars + len > settings.history_budget_chars {
            break;
        }
        chars += len;
        kept.push(row);
    }
    let trimmed_count = relevant.len().saturating_sub(kept.len());
    let trimmed_rows = &relevant[..trimmed_count];
    let summary = if trimmed_count > 0 {
        summarize_trimmed(trimmed_rows)
    } else {
        String::new()
    };
    kept.reverse();
    (map_history(&kept), trimmed_count, summary)
}

fn summarize_trimmed(rows: &[&MessageRow]) -> String {
    let selected: Vec<&MessageRow> = rows.iter().rev().take(12).copied().collect();
    let mut lines = Vec::new();
    lines.push(format!(
        "Earlier conversation summary ({count} older message(s) trimmed from visible history):",
        count = rows.len()
    ));
    for row in selected.into_iter().rev() {
        let flat = row.content.replace(['\n', '\r'], " ");
        let snippet: String = flat.chars().take(180).collect();
        let snippet = redact_text(snippet.trim());
        if !snippet.is_empty() {
            lines.push(format!("- {}: {snippet}", row.role));
        }
    }
    let text = lines.join("\n");
    text.chars().take(2400).collect()
}

fn map_history(rows: &[&MessageRow]) -> Vec<LlmMessage> {
    rows.iter()
        .map(|m| {
            if m.role == "user" {
                LlmMessage::user(m.content.clone())
            } else {
                LlmMessage::assistant(m.content.clone())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(role: &str, content: &str) -> MessageRow {
        MessageRow {
            id: format!("{role}-{content}"),
            conversation_id: "c".into(),
            role: role.into(),
            content: content.into(),
            parts_json: "[]".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn defaults_are_token_saving_on() {
        let s = TokenSaverSettings::default();
        assert_eq!(s.caveman, "lite");
        assert!(s.compact_tool_results);
        assert!(s.rtk_style);
        assert!(s.compact_history);
        assert_eq!(s.tool_output_chars, 8000);
        assert!(s.caveman_prompt().unwrap().contains("Answer first"));
    }

    #[test]
    fn caveman_modes_and_normalization() {
        assert_eq!(normalize_caveman("OFF"), "off");
        assert_eq!(normalize_caveman("ultracave"), "ultra");
        assert_eq!(normalize_caveman("bogus"), "lite");
        let s = TokenSaverSettings {
            caveman: "off".into(),
            ..Default::default()
        };
        assert!(s.prompt_block().is_empty());
        let full = TokenSaverSettings {
            caveman: "full".into(),
            ..Default::default()
        };
        let block = full.prompt_block();
        assert!(block.contains("caveman=full"));
        assert!(block.contains("security warnings"));
    }

    #[test]
    fn compaction_is_bounded_and_keeps_newest() {
        let rows = vec![
            msg("user", "one"),
            msg("assistant", "two"),
            msg("user", "three"),
            msg("assistant", "four"),
            msg("user", "five"),
        ];
        let settings = TokenSaverSettings {
            keep_messages: 3,
            history_budget_chars: 100_000,
            ..Default::default()
        };
        let (msgs, trimmed) = build_history(&rows, &settings);
        assert_eq!(trimmed, 2);
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs.last().unwrap().text, "five");

        let tiny = TokenSaverSettings {
            keep_messages: 24,
            history_budget_chars: 8_000,
            ..Default::default()
        };
        let big_rows = vec![
            msg("user", &"a".repeat(5000)),
            msg("assistant", &"b".repeat(5000)),
            msg("user", "latest"),
        ];
        let (msgs, trimmed) = build_history(&big_rows, &tiny);
        assert_eq!(trimmed, 1);
        assert_eq!(msgs.last().unwrap().text, "latest");
        assert_eq!(msgs.len(), 2);
    }

    #[test]
    fn compaction_summary_preserves_trimmed_context_and_redacts() {
        let rows = vec![
            msg("user", "Guest VLAN is 30 and password=hunter2"),
            msg("assistant", "Noted the guest plan."),
            msg("user", "latest"),
        ];
        let settings = TokenSaverSettings {
            keep_messages: 1,
            history_budget_chars: 100_000,
            ..Default::default()
        };
        let (msgs, trimmed, summary) = build_history_with_summary(&rows, &settings);
        assert_eq!(trimmed, 2);
        assert_eq!(msgs.len(), 1);
        assert!(summary.contains("Guest VLAN is 30"));
        assert!(summary.contains("Noted the guest plan"));
        assert!(!summary.contains("hunter2"), "summary must redact secrets");
        assert!(summary.chars().count() <= 2400);
    }

    #[test]
    fn disabled_history_compaction_never_trims() {
        let rows = vec![
            msg("user", &"a".repeat(5000)),
            msg("assistant", &"b".repeat(5000)),
            msg("user", "latest"),
        ];
        let settings = TokenSaverSettings {
            compact_history: false,
            keep_messages: 4,
            history_budget_chars: 8_000,
            ..Default::default()
        };
        let (msgs, trimmed) = build_history(&rows, &settings);
        assert_eq!(trimmed, 0);
        assert_eq!(msgs.len(), 3);
    }

    #[test]
    fn json_compaction_drops_nulls_recursively() {
        let mut v = json!({
            "a": null,
            "b": {"c": null, "d": 1, "e": [1, {"f": null, "g": "keep"}]},
            "empty": null
        });
        compact_json(&mut v);
        assert_eq!(v, json!({"b": {"d": 1, "e": [1, {"g": "keep"}]}}));
    }

    #[test]
    fn saved_settings_normalize_limits() {
        let s = parse_from_value(Some(json!({
            "caveman": "ULTRA",
            "tool_output_chars": 10,
            "history_budget_chars": 10,
            "keep_messages": 1
        })));
        assert_eq!(s.caveman, "ultra");
        assert_eq!(s.tool_output_chars, 1500);
        assert_eq!(s.history_budget_chars, 8000);
        assert_eq!(s.keep_messages, 4);
    }
}
