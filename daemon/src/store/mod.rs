pub mod crypto;
pub mod models;

use std::path::Path;

use chrono::Utc;
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::store::models::*;

pub use crypto::SecretBox;

fn now() -> String {
    Utc::now().to_rfc3339()
}

#[derive(Debug, Clone)]
pub struct NewPlanStep {
    pub tool_name: String,
    pub title: String,
    pub args_json: String,
    pub risk: String,
    pub preview_json: Option<String>,
}

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    path: std::path::PathBuf,
}

impl Store {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::internal(format!("cannot create data directory: {e}")))?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .map_err(|e| AppError::internal(format!("cannot open database: {e}")))?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|e| AppError::internal(format!("database migration failed: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(Self {
            pool,
            path: path.to_path_buf(),
        })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // ---------------------------------------------------------------- conversations

    pub async fn create_conversation(
        &self,
        title: &str,
        mode: &str,
        model: Option<&str>,
    ) -> AppResult<Conversation> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO conversations (id, title, mode, model, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(title)
        .bind(mode)
        .bind(model)
        .bind(&ts)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        self.get_conversation(&id)
            .await?
            .ok_or(AppError::NotFound)
    }

    pub async fn get_conversation(&self, id: &str) -> AppResult<Option<Conversation>> {
        sqlx::query_as::<_, Conversation>(
            "SELECT id, title, mode, model, created_at, updated_at
             FROM conversations WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn list_conversations(&self) -> AppResult<Vec<Conversation>> {
        sqlx::query_as::<_, Conversation>(
            "SELECT id, title, mode, model, created_at, updated_at
             FROM conversations ORDER BY updated_at DESC LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn update_conversation(
        &self,
        id: &str,
        title: Option<String>,
        mode: Option<String>,
        model: Option<Option<String>>,
    ) -> AppResult<Conversation> {
        let mut conv = self
            .get_conversation(id)
            .await?
            .ok_or(AppError::NotFound)?;
        if let Some(t) = title {
            if !t.trim().is_empty() {
                conv.title = t.trim().chars().take(200).collect();
            }
        }
        if let Some(m) = mode {
            if m != "ask" && m != "configure" {
                return Err(AppError::bad_request("mode must be ask or configure"));
            }
            conv.mode = m;
        }
        if let Some(mdl) = model {
            conv.model = mdl;
        }
        conv.updated_at = now();
        sqlx::query(
            "UPDATE conversations SET title = ?, mode = ?, model = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&conv.title)
        .bind(&conv.mode)
        .bind(&conv.model)
        .bind(&conv.updated_at)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(conv)
    }

    pub async fn touch_conversation(&self, id: &str) -> AppResult<()> {
        sqlx::query("UPDATE conversations SET updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_conversation(&self, id: &str) -> AppResult<()> {
        let mut tx = self.pool.begin().await?;
        // SQLite FKs cascade messages/plans, but artifacts, tool calls and
        // vault/snapshot rows are not FK-bound to conversations; clean them up
        // explicitly so deleting a conversation leaves no retrievable secrets.
        for sql in [
            "DELETE FROM artifacts WHERE conversation_id = ?",
            "DELETE FROM tool_calls WHERE conversation_id = ?",
            "DELETE FROM secret_vault WHERE plan_id IN (SELECT id FROM plans WHERE conversation_id = ?)",
            "DELETE FROM snapshots WHERE plan_id IN (SELECT id FROM plans WHERE conversation_id = ?)",
            "DELETE FROM change_transactions WHERE plan_id IN (SELECT id FROM plans WHERE conversation_id = ?)",
        ] {
            sqlx::query(sql).bind(id).execute(&mut *tx).await?;
        }
        let res = sqlx::query("DELETE FROM conversations WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        tx.commit().await?;
        Ok(())
    }

    // ------------------------------------------------------------------- messages

    pub async fn insert_message(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        parts_json: Option<&str>,
    ) -> AppResult<MessageRow> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO messages (id, conversation_id, role, content, parts_json, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(conversation_id)
        .bind(role)
        .bind(content)
        .bind(parts_json.unwrap_or("[]"))
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        self.touch_conversation(conversation_id).await?;
        Ok(MessageRow {
            id,
            conversation_id: conversation_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            parts_json: parts_json.unwrap_or("[]").to_string(),
            created_at: ts,
        })
    }

    pub async fn list_messages(&self, conversation_id: &str) -> AppResult<Vec<MessageRow>> {
        sqlx::query_as::<_, MessageRow>(
            "SELECT id, conversation_id, role, content, parts_json, created_at
             FROM messages WHERE conversation_id = ? ORDER BY created_at ASC, rowid ASC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    // ------------------------------------------------------------------ memory

    pub async fn insert_memory(
        &self,
        content: &str,
        tags: &str,
        source: &str,
    ) -> AppResult<MemoryRow> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO memories (id, content, tags, source, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(content)
        .bind(tags)
        .bind(source)
        .bind(&ts)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        Ok(MemoryRow {
            id,
            content: content.to_string(),
            tags: tags.to_string(),
            source: source.to_string(),
            created_at: ts.clone(),
            updated_at: ts,
        })
    }

    pub async fn list_memories(&self, limit: i64) -> AppResult<Vec<MemoryRow>> {
        sqlx::query_as::<_, MemoryRow>(
            "SELECT id, content, tags, source, created_at, updated_at
             FROM memories ORDER BY updated_at DESC LIMIT ?",
        )
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn search_memories(&self, query: &str, limit: i64) -> AppResult<Vec<MemoryRow>> {
        let q = query.trim();
        if q.is_empty() {
            return self.list_memories(limit).await;
        }
        // Tokenize so natural-language queries ("set up guest wifi") recall
        // memories containing individual terms instead of requiring the exact
        // whole phrase.
        let tokens: Vec<String> = q
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .map(str::trim)
            .filter(|t| t.len() >= 2)
            .take(8)
            .map(|t| t.to_ascii_lowercase())
            .collect();
        let tokens = if tokens.is_empty() { vec![q.to_ascii_lowercase()] } else { tokens };
        let mut clauses = Vec::with_capacity(tokens.len());
        let mut binds = Vec::with_capacity(tokens.len() * 2);
        for token in tokens {
            let escaped = token
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = format!("%{escaped}%");
            clauses.push("(content LIKE ? ESCAPE '\\' OR tags LIKE ? ESCAPE '\\')");
            binds.push(pattern.clone());
            binds.push(pattern);
        }
        let sql = format!(
            "SELECT id, content, tags, source, created_at, updated_at
             FROM memories WHERE {} ORDER BY updated_at DESC LIMIT ?",
            clauses.join(" OR ")
        );
        let mut query = sqlx::query_as::<_, MemoryRow>(&sql);
        for bind in binds {
            query = query.bind(bind);
        }
        query
            .bind(limit.clamp(1, 50))
            .fetch_all(&self.pool)
            .await
            .map_err(Into::into)
    }

    pub async fn delete_memory(&self, id: &str) -> AppResult<()> {
        let res = sqlx::query("DELETE FROM memories WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    // --------------------------------------------------------------- attachments

    pub async fn insert_attachment(
        &self,
        conversation_id: &str,
        filename: &str,
        mime: &str,
        kind: &str,
        data: &[u8],
        text_content: Option<&str>,
    ) -> AppResult<AttachmentMeta> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        let size = data.len() as i64;
        sqlx::query(
            "INSERT INTO attachments (id, conversation_id, filename, mime, kind, size, data, text_content, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(conversation_id)
        .bind(filename)
        .bind(mime)
        .bind(kind)
        .bind(size)
        .bind(data)
        .bind(text_content)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        Ok(AttachmentMeta {
            id,
            conversation_id: conversation_id.to_string(),
            message_id: None,
            filename: filename.to_string(),
            mime: mime.to_string(),
            kind: kind.to_string(),
            size,
            created_at: ts,
        })
    }

    pub async fn list_attachments_for_conversation(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<AttachmentMeta>> {
        sqlx::query_as::<_, AttachmentMeta>(
            "SELECT id, conversation_id, message_id, filename, mime, kind, size, created_at
             FROM attachments WHERE conversation_id = ? ORDER BY created_at ASC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn list_attachments_for_message(
        &self,
        message_id: &str,
    ) -> AppResult<Vec<AttachmentBlob>> {
        sqlx::query_as::<_, AttachmentBlob>(
            "SELECT id, conversation_id, message_id, filename, mime, kind, size, data, text_content, created_at
             FROM attachments WHERE message_id = ? ORDER BY created_at ASC",
        )
        .bind(message_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn get_attachment(&self, id: &str) -> AppResult<Option<AttachmentBlob>> {
        sqlx::query_as::<_, AttachmentBlob>(
            "SELECT id, conversation_id, message_id, filename, mime, kind, size, data, text_content, created_at
             FROM attachments WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    /// Validate that all attachment ids belong to the conversation and are not
    /// already linked to a message.
    pub async fn validate_attachments(
        &self,
        conversation_id: &str,
        ids: &[String],
    ) -> AppResult<()> {
        let mut seen = std::collections::HashSet::new();
        for id in ids {
            if !seen.insert(id) {
                return Err(AppError::bad_request("duplicate attachment id"));
            }
            let found: Option<(String,)> = sqlx::query_as(
                "SELECT id FROM attachments WHERE id = ? AND conversation_id = ? AND message_id IS NULL",
            )
            .bind(id)
            .bind(conversation_id)
            .fetch_optional(&self.pool)
            .await?;
            if found.is_none() {
                return Err(AppError::bad_request(
                    "attachment is missing, already used, or belongs to another conversation",
                ));
            }
        }
        Ok(())
    }

    pub async fn link_attachments(
        &self,
        conversation_id: &str,
        ids: &[String],
        message_id: &str,
    ) -> AppResult<()> {
        for id in ids {
            let res = sqlx::query(
                "UPDATE attachments SET message_id = ? WHERE id = ? AND conversation_id = ? AND message_id IS NULL",
            )
            .bind(message_id)
            .bind(id)
            .bind(conversation_id)
            .execute(&self.pool)
            .await?;
            if res.rows_affected() == 0 {
                return Err(AppError::bad_request("attachment could not be linked to message"));
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- tool calls

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_tool_call(
        &self,
        conversation_id: &str,
        turn_id: &str,
        tool_name: &str,
        kind: &str,
        args_json: &str,
        status: &str,
        risk: &str,
    ) -> AppResult<String> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO tool_calls (id, conversation_id, turn_id, tool_name, kind, args_json, status, risk, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(conversation_id)
        .bind(turn_id)
        .bind(tool_name)
        .bind(kind)
        .bind(args_json)
        .bind(status)
        .bind(risk)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn finish_tool_call(
        &self,
        id: &str,
        status: &str,
        result_json: Option<&str>,
    ) -> AppResult<()> {
        sqlx::query("UPDATE tool_calls SET status = ?, result_json = ? WHERE id = ?")
            .bind(status)
            .bind(result_json)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ------------------------------------------------------------------- audit

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_audit(
        &self,
        actor: &str,
        action: &str,
        tool_name: Option<&str>,
        plan_id: Option<&str>,
        args_hash: Option<&str>,
        result_summary: Option<&str>,
        metadata: &Value,
    ) -> AppResult<String> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO audit_log (id, ts, actor, action, tool_name, plan_id, args_hash, result_summary, metadata_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(now())
        .bind(actor)
        .bind(action)
        .bind(tool_name)
        .bind(plan_id)
        .bind(args_hash)
        .bind(result_summary)
        .bind(metadata.to_string())
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn list_audit(&self, limit: i64) -> AppResult<Vec<AuditRow>> {
        sqlx::query_as::<_, AuditRow>(
            "SELECT id, ts, actor, action, tool_name, plan_id, args_hash, result_summary, metadata_json
             FROM audit_log ORDER BY ts DESC LIMIT ?",
        )
        .bind(limit.clamp(1, 1000))
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    // ------------------------------------------------------------------- plans

    pub async fn create_plan(
        &self,
        conversation_id: &str,
        title: &str,
        summary: &str,
        risk: &str,
        hash: &str,
        steps: &[NewPlanStep],
    ) -> AppResult<(PlanRow, Vec<PlanStepRow>)> {
        if steps.is_empty() {
            return Err(AppError::bad_request("a plan must contain at least one step"));
        }
        let plan_id = Uuid::new_v4().to_string();
        let ts = now();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO plans (id, conversation_id, title, summary, status, risk, hash, created_at, updated_at)
             VALUES (?, ?, ?, ?, 'pending_approval', ?, ?, ?, ?)",
        )
        .bind(&plan_id)
        .bind(conversation_id)
        .bind(title)
        .bind(summary)
        .bind(risk)
        .bind(hash)
        .bind(&ts)
        .bind(&ts)
        .execute(&mut *tx)
        .await?;
        for (idx, step) in steps.iter().enumerate() {
            sqlx::query(
                "INSERT INTO plan_steps (id, plan_id, seq, tool_name, title, args_json, risk, status, preview_json)
                 VALUES (?, ?, ?, ?, ?, ?, ?, 'pending', ?)",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(&plan_id)
            .bind(idx as i64)
            .bind(&step.tool_name)
            .bind(&step.title)
            .bind(&step.args_json)
            .bind(&step.risk)
            .bind(&step.preview_json)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        self.get_plan(&plan_id).await?.ok_or(AppError::NotFound)
    }

    pub async fn get_plan(&self, plan_id: &str) -> AppResult<Option<(PlanRow, Vec<PlanStepRow>)>> {
        let plan = sqlx::query_as::<_, PlanRow>(
            "SELECT id, conversation_id, title, summary, status, risk, hash, snapshot_id,
                    created_at, updated_at, approved_by, approved_at, auto_revert_at
             FROM plans WHERE id = ?",
        )
        .bind(plan_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(plan) = plan else {
            return Ok(None);
        };
        let steps = sqlx::query_as::<_, PlanStepRow>(
            "SELECT id, plan_id, seq, tool_name, title, args_json, risk, status, preview_json,
                    result_json, error, started_at, finished_at
             FROM plan_steps WHERE plan_id = ? ORDER BY seq ASC",
        )
        .bind(plan_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(Some((plan, steps)))
    }

    pub async fn list_plans_for_conversation(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<PlanRow>> {
        sqlx::query_as::<_, PlanRow>(
            "SELECT id, conversation_id, title, summary, status, risk, hash, snapshot_id,
                    created_at, updated_at, approved_by, approved_at, auto_revert_at
             FROM plans WHERE conversation_id = ? ORDER BY created_at DESC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn set_plan_status(&self, plan_id: &str, status: &str) -> AppResult<PlanRow> {
        let res = sqlx::query("UPDATE plans SET status = ?, updated_at = ? WHERE id = ?")
            .bind(status)
            .bind(now())
            .bind(plan_id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        let (plan, _) = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        Ok(plan)
    }

    /// Atomic approval: only succeeds when the plan is still pending and the
    /// approved hash matches what the executor will run.
    pub async fn approve_plan(
        &self,
        plan_id: &str,
        actor: &str,
        plan_hash: &str,
        auto_revert_at: Option<i64>,
    ) -> AppResult<PlanRow> {
        let ts = now();
        let mut tx = self.pool.begin().await?;
        let current = sqlx::query_as::<_, PlanRow>(
            "SELECT id, conversation_id, title, summary, status, risk, hash, snapshot_id,
                    created_at, updated_at, approved_by, approved_at, auto_revert_at
             FROM plans WHERE id = ?",
        )
        .bind(plan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
        if current.status != "pending_approval" {
            return Err(AppError::conflict(format!(
                "plan is {} and cannot be approved",
                current.status
            )));
        }
        if current.hash != plan_hash {
            return Err(AppError::conflict("plan hash mismatch; refresh and review the plan"));
        }
        sqlx::query(
            "UPDATE plans SET status = 'approved', approved_by = ?, approved_at = ?, updated_at = ?,
                    auto_revert_at = ? WHERE id = ?",
        )
        .bind(actor)
        .bind(&ts)
        .bind(&ts)
        .bind(auto_revert_at)
        .bind(plan_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO approvals (id, plan_id, actor, plan_hash, kind, created_at)
             VALUES (?, ?, ?, ?, 'approve', ?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(plan_id)
        .bind(actor)
        .bind(plan_hash)
        .bind(&ts)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let (plan, _) = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        Ok(plan)
    }

    pub async fn reject_plan(&self, plan_id: &str, actor: &str) -> AppResult<PlanRow> {
        let ts = now();
        let mut tx = self.pool.begin().await?;
        let res = sqlx::query(
            "UPDATE plans SET status = 'rejected', updated_at = ? WHERE id = ? AND status = 'pending_approval'",
        )
        .bind(&ts)
        .bind(plan_id)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::conflict("plan is not pending approval"));
        }
        sqlx::query(
            "INSERT INTO approvals (id, plan_id, actor, plan_hash, kind, created_at)
             VALUES (?, ?, ?, '', 'reject', ?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(plan_id)
        .bind(actor)
        .bind(&ts)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let (plan, _) = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        Ok(plan)
    }

    pub async fn keep_plan(&self, plan_id: &str) -> AppResult<PlanRow> {
        let res = sqlx::query(
            "UPDATE plans SET status = 'completed', auto_revert_at = NULL, updated_at = ?
             WHERE id = ? AND status = 'awaiting_confirmation'",
        )
        .bind(now())
        .bind(plan_id)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::conflict(
                "plan is not awaiting confirmation",
            ));
        }
        let (plan, _) = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        Ok(plan)
    }

    pub async fn set_plan_snapshot(&self, plan_id: &str, snapshot_id: &str) -> AppResult<()> {
        sqlx::query("UPDATE plans SET snapshot_id = ?, updated_at = ? WHERE id = ?")
            .bind(snapshot_id)
            .bind(now())
            .bind(plan_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_step(
        &self,
        step_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> AppResult<()> {
        let ts = now();
        let started_at = if status == "running" { Some(ts.clone()) } else { None };
        let finished_at = if matches!(status, "done" | "failed" | "skipped") {
            Some(ts.clone())
        } else {
            None
        };
        sqlx::query(
            "UPDATE plan_steps
             SET status = ?,
                 result_json = COALESCE(?, result_json),
                 error = COALESCE(?, error),
                 started_at = COALESCE(?, started_at),
                 finished_at = COALESCE(?, finished_at)
             WHERE id = ?",
        )
        .bind(status)
        .bind(result_json)
        .bind(error)
        .bind(started_at)
        .bind(finished_at)
        .bind(step_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // --------------------------------------------------------------- artifacts

    pub async fn create_artifact(
        &self,
        conversation_id: Option<&str>,
        message_id: Option<&str>,
        kind: &str,
        title: &str,
        spec_json: &str,
    ) -> AppResult<ArtifactRow> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO artifacts (id, conversation_id, message_id, kind, title, spec_json, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(conversation_id)
        .bind(message_id)
        .bind(kind)
        .bind(title)
        .bind(spec_json)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        Ok(ArtifactRow {
            id,
            conversation_id: conversation_id.map(str::to_string),
            message_id: message_id.map(str::to_string),
            kind: kind.to_string(),
            title: title.to_string(),
            spec_json: spec_json.to_string(),
            created_at: ts,
        })
    }

    pub async fn get_artifact(&self, id: &str) -> AppResult<Option<ArtifactRow>> {
        sqlx::query_as::<_, ArtifactRow>(
            "SELECT id, conversation_id, message_id, kind, title, spec_json, created_at
             FROM artifacts WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn list_artifacts(&self, conversation_id: &str) -> AppResult<Vec<ArtifactRow>> {
        sqlx::query_as::<_, ArtifactRow>(
            "SELECT id, conversation_id, message_id, kind, title, spec_json, created_at
             FROM artifacts WHERE conversation_id = ? ORDER BY created_at ASC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    // ---------------------------------------------------------------- providers

    pub async fn create_provider(
        &self,
        name: &str,
        transport: &str,
        adapter: Option<&str>,
        base_url: Option<&str>,
        auth_type: &str,
        secret_cipher: Option<&str>,
        config_json: &str,
    ) -> AppResult<ProviderRow> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO providers (id, name, transport, adapter, base_url, auth_type, secret_cipher, config_json, enabled, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(transport)
        .bind(adapter)
        .bind(base_url)
        .bind(auth_type)
        .bind(secret_cipher)
        .bind(config_json)
        .bind(&ts)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        self.get_provider(&id).await?.ok_or(AppError::NotFound)
    }

    pub async fn get_provider(&self, id: &str) -> AppResult<Option<ProviderRow>> {
        sqlx::query_as::<_, ProviderRow>(
            "SELECT id, name, transport, adapter, base_url, auth_type, secret_cipher, config_json,
                    enabled, created_at, updated_at FROM providers WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn list_providers(&self) -> AppResult<Vec<ProviderRow>> {
        sqlx::query_as::<_, ProviderRow>(
            "SELECT id, name, transport, adapter, base_url, auth_type, secret_cipher, config_json,
                    enabled, created_at, updated_at FROM providers ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn set_provider_enabled(&self, id: &str, enabled: bool) -> AppResult<()> {
        let res = sqlx::query("UPDATE providers SET enabled = ?, updated_at = ? WHERE id = ?")
            .bind(if enabled { 1 } else { 0 })
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    pub async fn delete_provider(&self, id: &str) -> AppResult<()> {
        let res = sqlx::query("DELETE FROM providers WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    // ------------------------------------------------------------------ settings

    pub async fn get_setting(&self, key: &str) -> AppResult<Option<Value>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value_json FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        match row {
            Some((json,)) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    pub async fn list_settings(&self) -> AppResult<Vec<(String, Value)>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value_json FROM settings ORDER BY key ASC")
                .fetch_all(&self.pool)
                .await?;
        let mut out = Vec::with_capacity(rows.len());
        for (key, json) in rows {
            out.push((key, serde_json::from_str(&json)?));
        }
        Ok(out)
    }

    pub async fn list_tool_calls(
        &self,
        conversation_id: &str,
        limit: i64,
    ) -> AppResult<Vec<(String, Option<String>, String, String, String, Option<String>, String, String, String)>> {
        let rows: Vec<(String, String, String, String, String, Option<String>, String, String, String)> = sqlx::query_as(
            "SELECT id, COALESCE(turn_id, ''), tool_name, kind, args_json, result_json, status, risk, created_at
             FROM tool_calls WHERE conversation_id = ? ORDER BY created_at ASC, rowid ASC LIMIT ?",
        )
        .bind(conversation_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, turn, tool_name, kind, args, result, status, risk, created_at)| {
                (id, Some(turn), tool_name, kind, args, result, status, risk, created_at)
            })
            .collect())
    }

    pub async fn set_setting(&self, key: &str, value: &Value) -> AppResult<()> {
        let json = value.to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO settings (key, value_json, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(&json)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // --------------------------------------------------------------- router notes

    pub async fn add_note(&self, content: &str) -> AppResult<RouterNoteRow> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query("INSERT INTO router_notes (id, content, updated_at) VALUES (?, ?, ?)")
            .bind(&id)
            .bind(content)
            .bind(&ts)
            .execute(&self.pool)
            .await?;
        Ok(RouterNoteRow {
            id,
            content: content.to_string(),
            updated_at: ts,
        })
    }

    pub async fn list_notes(&self) -> AppResult<Vec<RouterNoteRow>> {
        sqlx::query_as::<_, RouterNoteRow>(
            "SELECT id, content, updated_at FROM router_notes ORDER BY updated_at DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn delete_note(&self, id: &str) -> AppResult<()> {
        let res = sqlx::query("DELETE FROM router_notes WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    // ------------------------------------------------------------- secret vault

    pub async fn put_secret(
        &self,
        key: &str,
        plan_id: Option<&str>,
        label: &str,
        ciphertext: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO secret_vault (key, plan_id, label, ciphertext, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET ciphertext = excluded.ciphertext, label = excluded.label,
                 plan_id = excluded.plan_id, created_at = excluded.created_at",
        )
        .bind(key)
        .bind(plan_id)
        .bind(label)
        .bind(ciphertext)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_secret(&self, key: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM secret_vault WHERE key = ?")
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_secret(&self, key: &str) -> AppResult<Option<VaultRow>> {
        sqlx::query_as::<_, VaultRow>(
            "SELECT key, plan_id, label, ciphertext, created_at FROM secret_vault WHERE key = ?",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn list_secrets_for_plan(&self, plan_id: &str) -> AppResult<Vec<VaultRow>> {
        sqlx::query_as::<_, VaultRow>(
            "SELECT key, plan_id, label, ciphertext, created_at FROM secret_vault WHERE plan_id = ?",
        )
        .bind(plan_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub async fn delete_secrets_for_plan(&self, plan_id: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM secret_vault WHERE plan_id = ?")
            .bind(plan_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---------------------------------------------------------------- snapshots

    pub async fn insert_snapshot(
        &self,
        plan_id: Option<&str>,
        backup_ref: &str,
        config_hash: Option<&str>,
        label: Option<&str>,
    ) -> AppResult<SnapshotRow> {
        let id = Uuid::new_v4().to_string();
        let ts = now();
        sqlx::query(
            "INSERT INTO snapshots (id, plan_id, backup_ref, config_hash, label, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(plan_id)
        .bind(backup_ref)
        .bind(config_hash)
        .bind(label)
        .bind(&ts)
        .execute(&self.pool)
        .await?;
        Ok(SnapshotRow {
            id,
            plan_id: plan_id.map(str::to_string),
            backup_ref: backup_ref.to_string(),
            config_hash: config_hash.map(str::to_string),
            label: label.map(str::to_string),
            created_at: ts,
        })
    }

    pub async fn get_snapshot(&self, id: &str) -> AppResult<Option<SnapshotRow>> {
        sqlx::query_as::<_, SnapshotRow>(
            "SELECT id, plan_id, backup_ref, config_hash, label, created_at FROM snapshots WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    // ----------------------------------------------------- change transactions

    pub async fn start_transaction(
        &self,
        plan_id: &str,
        snapshot_id: Option<&str>,
    ) -> AppResult<String> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO change_transactions (id, plan_id, snapshot_id, status, started_at)
             VALUES (?, ?, ?, 'running', ?)",
        )
        .bind(&id)
        .bind(plan_id)
        .bind(snapshot_id)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn finish_transaction(&self, id: &str, status: &str) -> AppResult<()> {
        sqlx::query("UPDATE change_transactions SET status = ?, finished_at = ? WHERE id = ?")
            .bind(status)
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
