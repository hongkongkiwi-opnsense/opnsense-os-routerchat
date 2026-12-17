use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub mode: String,
    pub model: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct MemoryRow {
    pub id: String,
    pub content: String,
    pub tags: String,
    pub source: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AttachmentMeta {
    pub id: String,
    pub conversation_id: String,
    pub message_id: Option<String>,
    pub filename: String,
    pub mime: String,
    pub kind: String,
    pub size: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct AttachmentBlob {
    pub id: String,
    pub conversation_id: String,
    pub message_id: Option<String>,
    pub filename: String,
    pub mime: String,
    pub kind: String,
    pub size: i64,
    pub data: Vec<u8>,
    pub text_content: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct MessageRow {
    pub id: String,
    pub conversation_id: String,
    pub role: String,
    pub content: String,
    pub parts_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct PlanRow {
    pub id: String,
    pub conversation_id: String,
    pub title: String,
    pub summary: String,
    pub status: String,
    pub risk: String,
    pub hash: String,
    pub snapshot_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub approved_by: Option<String>,
    pub approved_at: Option<String>,
    pub auto_revert_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct PlanStepRow {
    pub id: String,
    pub plan_id: String,
    pub seq: i64,
    pub tool_name: String,
    pub title: String,
    pub args_json: String,
    pub risk: String,
    pub status: String,
    pub preview_json: Option<String>,
    pub result_json: Option<String>,
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ArtifactRow {
    pub id: String,
    pub conversation_id: Option<String>,
    pub message_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub spec_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ProviderRow {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub adapter: Option<String>,
    pub base_url: Option<String>,
    pub auth_type: String,
    #[serde(skip_serializing)]
    pub secret_cipher: Option<String>,
    pub config_json: String,
    pub enabled: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AuditRow {
    pub id: String,
    pub ts: String,
    pub actor: String,
    pub action: String,
    pub tool_name: Option<String>,
    pub plan_id: Option<String>,
    pub args_hash: Option<String>,
    pub result_summary: Option<String>,
    pub metadata_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct SnapshotRow {
    pub id: String,
    pub plan_id: Option<String>,
    pub backup_ref: String,
    pub config_hash: Option<String>,
    pub label: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct RouterNoteRow {
    pub id: String,
    pub content: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct VaultRow {
    pub key: String,
    pub plan_id: Option<String>,
    pub label: String,
    pub ciphertext: String,
    pub created_at: String,
}
