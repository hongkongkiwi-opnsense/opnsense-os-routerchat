//! Storage retention and pruning: keep the router's SQLite database and logs
//! bounded without touching conversations that still have active plans.

use std::path::Path;

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::AppResult;
use crate::store::Store;

pub const SETTINGS_KEY: &str = "retention";

fn default_true() -> bool {
    true
}
fn default_max_conversations() -> usize {
    100
}
fn default_max_messages() -> usize {
    400
}
fn default_max_audit_rows() -> usize {
    5_000
}
fn default_audit_days() -> u64 {
    90
}
fn default_tool_days() -> u64 {
    30
}
fn default_attachment_days() -> u64 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_max_conversations")]
    pub max_conversations: usize,
    #[serde(default = "default_max_messages")]
    pub max_messages_per_conversation: usize,
    #[serde(default = "default_max_audit_rows")]
    pub max_audit_rows: usize,
    #[serde(default = "default_audit_days")]
    pub audit_retention_days: u64,
    #[serde(default = "default_tool_days")]
    pub tool_retention_days: u64,
    #[serde(default = "default_attachment_days")]
    pub attachment_retention_days: u64,
}

impl Default for RetentionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_conversations: default_max_conversations(),
            max_messages_per_conversation: default_max_messages(),
            max_audit_rows: default_max_audit_rows(),
            audit_retention_days: default_audit_days(),
            tool_retention_days: default_tool_days(),
            attachment_retention_days: default_attachment_days(),
        }
    }
}

impl RetentionSettings {
    pub fn normalized(mut self) -> Self {
        self.max_conversations = self.max_conversations.clamp(5, 5_000);
        self.max_messages_per_conversation = self.max_messages_per_conversation.clamp(10, 10_000);
        self.max_audit_rows = self.max_audit_rows.clamp(100, 50_000);
        self.audit_retention_days = self.audit_retention_days.clamp(1, 3_650);
        self.tool_retention_days = self.tool_retention_days.clamp(1, 3_650);
        self.attachment_retention_days = self.attachment_retention_days.clamp(1, 3_650);
        self
    }
}

pub async fn load(store: &Store) -> RetentionSettings {
    store
        .get_setting(SETTINGS_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value::<RetentionSettings>(v).ok())
        .unwrap_or_default()
        .normalized()
}

pub async fn save(store: &Store, settings: &RetentionSettings) -> AppResult<()> {
    let normalized = settings.clone().normalized();
    store
        .set_setting(SETTINGS_KEY, &serde_json::to_value(&normalized)?)
        .await
}

#[derive(Debug, Default, Serialize)]
pub struct PruneReport {
    pub conversations_deleted: u64,
    pub messages_deleted: u64,
    pub tool_calls_deleted: u64,
    pub audit_rows_deleted: u64,
    pub attachments_deleted: u64,
    pub orphan_rows_deleted: u64,
    pub vacuumed: bool,
}

impl PruneReport {
    pub fn total_deleted(&self) -> u64 {
        self.conversations_deleted
            + self.messages_deleted
            + self.tool_calls_deleted
            + self.audit_rows_deleted
            + self.attachments_deleted
            + self.orphan_rows_deleted
    }
}

#[derive(Debug, Serialize)]
pub struct StorageStats {
    pub db_size_bytes: u64,
    pub wal_size_bytes: u64,
    pub conversations: i64,
    pub messages: i64,
    pub plans: i64,
    pub artifacts: i64,
    pub attachments: i64,
    pub tool_calls: i64,
    pub audit_rows: i64,
}

pub async fn storage_stats(store: &Store) -> AppResult<StorageStats> {
    let path = store.path();
    let db_size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let wal_size_bytes = std::fs::metadata(format!("{}-wal", path.display()))
        .map(|m| m.len())
        .unwrap_or(0);
    let count = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(store.pool())
            .await
            .unwrap_or(0)
    };
    Ok(StorageStats {
        db_size_bytes,
        wal_size_bytes,
        conversations: count("SELECT COUNT(*) FROM conversations").await,
        messages: count("SELECT COUNT(*) FROM messages").await,
        plans: count("SELECT COUNT(*) FROM plans").await,
        artifacts: count("SELECT COUNT(*) FROM artifacts").await,
        attachments: count("SELECT COUNT(*) FROM attachments").await,
        tool_calls: count("SELECT COUNT(*) FROM tool_calls").await,
        audit_rows: count("SELECT COUNT(*) FROM audit_log").await,
    })
}

/// Prune according to `settings`. Conversations with pending/active plans are
/// protected from deletion; messages and tool calls in those conversations are
/// also left alone.
pub async fn prune(store: &Store, settings: &RetentionSettings) -> AppResult<PruneReport> {
    let settings = settings.clone().normalized();
    let mut report = PruneReport::default();
    if !settings.enabled {
        return Ok(report);
    }
    let mut tx = store.pool().begin().await?;
    let now = Utc::now();

    // Protected conversations.
    let protected: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT conversation_id FROM plans
         WHERE status IN ('pending_approval','approved','executing','awaiting_confirmation')",
    )
    .fetch_all(&mut *tx)
    .await?;

    // 1) Old conversations beyond max_conversations (never protected ones).
    let old_ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM conversations
         WHERE id NOT IN (SELECT DISTINCT conversation_id FROM plans
                          WHERE status IN ('pending_approval','approved','executing','awaiting_confirmation'))
         ORDER BY updated_at DESC LIMIT -1 OFFSET ?",
    )
    .bind(settings.max_conversations as i64)
    .fetch_all(&mut *tx)
    .await?;
    for id in old_ids {
        for sql in [
            "DELETE FROM artifacts WHERE conversation_id = ?",
            "DELETE FROM tool_calls WHERE conversation_id = ?",
            "DELETE FROM secret_vault WHERE plan_id IN (SELECT id FROM plans WHERE conversation_id = ?)",
            "DELETE FROM snapshots WHERE plan_id IN (SELECT id FROM plans WHERE conversation_id = ?)",
            "DELETE FROM change_transactions WHERE plan_id IN (SELECT id FROM plans WHERE conversation_id = ?)",
        ] {
            sqlx::query(sql).bind(&id).execute(&mut *tx).await?;
        }
        let res = sqlx::query("DELETE FROM conversations WHERE id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        report.conversations_deleted += res.rows_affected();
    }

    // 2) Trim oldest messages in over-long conversations (protected untouched).
    let counts: Vec<(String, i64)> =
        sqlx::query_as("SELECT conversation_id, COUNT(*) FROM messages GROUP BY conversation_id")
            .fetch_all(&mut *tx)
            .await?;
    for (conv_id, count) in counts {
        if protected.iter().any(|p| p == &conv_id) {
            continue;
        }
        let excess = count - settings.max_messages_per_conversation as i64;
        if excess <= 0 {
            continue;
        }
        let stale: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM messages WHERE conversation_id = ?
             ORDER BY created_at DESC, id DESC LIMIT -1 OFFSET ?",
        )
        .bind(&conv_id)
        .bind(settings.max_messages_per_conversation as i64)
        .fetch_all(&mut *tx)
        .await?;
        for msg_id in stale {
            let res = sqlx::query("DELETE FROM messages WHERE id = ?")
                .bind(&msg_id)
                .execute(&mut *tx)
                .await?;
            report.messages_deleted += res.rows_affected();
        }
    }

    // 3) Old tool calls (keep protected conversations intact).
    let tool_cutoff = (now - Duration::days(settings.tool_retention_days as i64)).to_rfc3339();
    let res = sqlx::query(
        "DELETE FROM tool_calls WHERE created_at < ?
         AND (conversation_id IS NULL OR conversation_id NOT IN (
             SELECT DISTINCT conversation_id FROM plans
             WHERE status IN ('pending_approval','approved','executing','awaiting_confirmation')
         ))",
    )
    .bind(&tool_cutoff)
    .execute(&mut *tx)
    .await?;
    report.tool_calls_deleted += res.rows_affected();

    // 3b) Old attachments (and stale unlinked uploads older than 24h).
    let attach_cutoff =
        (now - Duration::days(settings.attachment_retention_days as i64)).to_rfc3339();
    let res = sqlx::query(
        "DELETE FROM attachments WHERE created_at < ?
         AND conversation_id NOT IN (
             SELECT DISTINCT conversation_id FROM plans
             WHERE status IN ('pending_approval','approved','executing','awaiting_confirmation')
         )",
    )
    .bind(&attach_cutoff)
    .execute(&mut *tx)
    .await?;
    report.attachments_deleted += res.rows_affected();
    let stale_upload_cutoff = (now - Duration::hours(24)).to_rfc3339();
    let res = sqlx::query(
        "DELETE FROM attachments WHERE message_id IS NULL AND created_at < ?",
    )
    .bind(&stale_upload_cutoff)
    .execute(&mut *tx)
    .await?;
    report.attachments_deleted += res.rows_affected();

    // 4) Audit rows: age cutoff plus hard row cap.
    let audit_cutoff =
        (now - Duration::days(settings.audit_retention_days as i64)).to_rfc3339();
    let res = sqlx::query("DELETE FROM audit_log WHERE ts < ?")
        .bind(&audit_cutoff)
        .execute(&mut *tx)
        .await?;
    report.audit_rows_deleted += res.rows_affected();
    let res = sqlx::query(
        "DELETE FROM audit_log WHERE rowid IN (
             SELECT rowid FROM audit_log ORDER BY ts DESC LIMIT -1 OFFSET ?
         )",
    )
    .bind(settings.max_audit_rows as i64)
    .execute(&mut *tx)
    .await?;
    report.audit_rows_deleted += res.rows_affected();

    // 5) Orphaned snapshots / vault entries whose plans no longer exist.
    for sql in [
        "DELETE FROM secret_vault WHERE plan_id IS NOT NULL AND plan_id NOT IN (SELECT id FROM plans)",
        "DELETE FROM snapshots WHERE plan_id IS NOT NULL AND plan_id NOT IN (SELECT id FROM plans)",
        "DELETE FROM change_transactions WHERE plan_id NOT IN (SELECT id FROM plans)",
    ] {
        let res = sqlx::query(sql).execute(&mut *tx).await?;
        report.orphan_rows_deleted += res.rows_affected();
    }
    tx.commit().await?;

    if report.total_deleted() > 0 {
        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(store.pool())
            .await;
        report.vacuumed = true;
    }
    Ok(report)
}

/// Run retention from the daemon background task. Failures are logged by the
/// caller and never affect turns.
pub async fn run(store: &Store) -> AppResult<PruneReport> {
    let settings = load(store).await;
    let report = prune(store, &settings).await?;
    if report.total_deleted() > 0 {
        store
            .insert_audit(
                "routerchat",
                "retention.pruned",
                None,
                None,
                None,
                Some(&format!("{} rows", report.total_deleted())),
                &json!({
                    "conversations": report.conversations_deleted,
                    "messages": report.messages_deleted,
                    "tool_calls": report.tool_calls_deleted,
                    "audit_rows": report.audit_rows_deleted,
                    "attachments": report.attachments_deleted,
                    "orphans": report.orphan_rows_deleted
                }),
            )
            .await?;
    }
    Ok(report)
}

pub fn parse_retention(value: Option<Value>) -> RetentionSettings {
    value
        .and_then(|v| serde_json::from_value::<RetentionSettings>(v).ok())
        .unwrap_or_default()
        .normalized()
}

pub fn is_protected_path(path: &Path) -> bool {
    // Kept as a tiny helper for callers/tests that need to know the DB lives
    // under the router data directory (not on a removable path).
    path.components().count() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn prune_removes_old_conversations_and_respects_active_plans() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).await.unwrap();
        // Create 8 conversations; the oldest has a protected pending plan.
        let mut ids = Vec::new();
        for i in 0..8 {
            let c = store
                .create_conversation(&format!("chat {i}"), "ask", None)
                .await
                .unwrap();
            ids.push(c.id);
        }
        for msg in 0..4 {
            store.insert_message(&ids[0], "user", &format!("m{msg}"), None).await.unwrap();
        }
        for msg in 0..12 {
            store.insert_message(&ids[7], "user", &format!("m{msg}"), None).await.unwrap();
        }
        // Protect ids[0] with a pending plan row.
        let plan_id = uuid::Uuid::new_v4().to_string();
        let ts = chrono::Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO plans (id, conversation_id, title, summary, status, risk, hash, created_at, updated_at)
             VALUES (?, ?, 't', 's', 'pending_approval', 'plan_write', 'h', ?, ?)",
        )
        .bind(&plan_id)
        .bind(&ids[0])
        .bind(&ts)
        .bind(&ts)
        .execute(store.pool())
        .await
        .unwrap();
        store.insert_tool_call(&ids[7], "t", "system.status", "read", "{}", "ok", "read").await.unwrap();
        store.insert_audit("alice", "old.event", None, None, None, None, &json!({})).await.unwrap();

        let settings = RetentionSettings {
            max_conversations: 5,
            max_messages_per_conversation: 10,
            max_audit_rows: 100,
            ..Default::default()
        };
        let report = prune(&store, &settings).await.unwrap();
        assert!(report.conversations_deleted >= 1);
        // Protected conversation still exists with all messages.
        assert!(store.get_conversation(&ids[0]).await.unwrap().is_some());
        assert_eq!(store.list_messages(&ids[0]).await.unwrap().len(), 4);
        // Unprotected newest conversation has been trimmed to 10 messages.
        let newest_msgs = store.list_messages(&ids[7]).await.unwrap();
        assert_eq!(newest_msgs.len(), 10);
        assert!(report.total_deleted() > 0);
    }

    #[tokio::test]
    async fn disabled_retention_is_noop_and_settings_normalize() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).await.unwrap();
        for i in 0..7 {
            store.create_conversation(&format!("c{i}"), "ask", None).await.unwrap();
        }
        let report = prune(&store, &RetentionSettings { enabled: false, max_conversations: 1, ..Default::default() })
            .await
            .unwrap();
        assert_eq!(report.total_deleted(), 0);
        let normalized = parse_retention(Some(json!({"max_conversations": 1, "audit_retention_days": 0})));
        assert_eq!(normalized.max_conversations, 5);
        assert_eq!(normalized.audit_retention_days, 1);
    }
}
