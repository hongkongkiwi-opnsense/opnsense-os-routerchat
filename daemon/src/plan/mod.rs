pub mod hash;
pub mod validators;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::config::LimitsConfig;
use crate::error::{AppError, AppResult};
use crate::events::{EventHub, ServerEvent};
use crate::mcp::McpApi;
use crate::opnsense::OpnsenseApi;
use crate::security::{redact_json_owned, redact_text, RiskTier};
use crate::store::models::{PlanRow, PlanStepRow};
use crate::store::{NewPlanStep, SecretBox, Store};
use crate::tools::executor::{self, default_step_title};
use crate::tools::{ToolKind, ToolRegistry};

use hash::{
    collect_secret_requirements, compute_plan_hash, substitute_secrets, SecretRequirement,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftStep {
    pub id: String,
    pub tool_name: String,
    pub title: String,
    pub args: Value,
    pub preview: Value,
    pub risk: RiskTier,
}

impl DraftStep {
    pub fn new(
        tool_name: impl Into<String>,
        title: impl Into<String>,
        args: Value,
        preview: Value,
        risk: RiskTier,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            tool_name: tool_name.into(),
            title: title.into(),
            args,
            preview,
            risk,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStepView {
    pub id: String,
    pub plan_id: String,
    pub seq: i64,
    pub tool_name: String,
    pub title: String,
    pub args: Value,
    pub risk: String,
    pub status: String,
    pub preview: Option<Value>,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanView {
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
    pub steps: Vec<PlanStepView>,
    pub required_secrets: Vec<SecretRequirement>,
}

fn parse_json_opt(value: &Option<String>) -> Value {
    match value {
        Some(s) if !s.is_empty() => serde_json::from_str(s).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

fn view_from_rows(plan: PlanRow, steps: Vec<PlanStepRow>) -> PlanView {
    let mut required_secrets: Vec<SecretRequirement> = Vec::new();
    let step_views: Vec<PlanStepView> = steps
        .into_iter()
        .map(|step| {
            let args: Value = serde_json::from_str(&step.args_json).unwrap_or(Value::Null);
            if let Ok(reqs) = collect_secret_requirements(&args) {
                for req in reqs {
                    if !required_secrets.iter().any(|r| r.key == req.key) {
                        required_secrets.push(req);
                    }
                }
            }
            let preview = if step.preview_json.is_some() {
                Some(parse_json_opt(&step.preview_json))
            } else {
                None
            };
            let result = if step.result_json.is_some() {
                Some(parse_json_opt(&step.result_json))
            } else {
                None
            };
            PlanStepView {
                id: step.id,
                plan_id: step.plan_id,
                seq: step.seq,
                tool_name: step.tool_name,
                title: step.title,
                args,
                risk: step.risk,
                status: step.status,
                preview,
                result,
                error: step.error,
                started_at: step.started_at,
                finished_at: step.finished_at,
            }
        })
        .collect();

    PlanView {
        id: plan.id,
        conversation_id: plan.conversation_id,
        title: plan.title,
        summary: plan.summary,
        status: plan.status,
        risk: plan.risk,
        hash: plan.hash,
        snapshot_id: plan.snapshot_id,
        created_at: plan.created_at,
        updated_at: plan.updated_at,
        approved_by: plan.approved_by,
        approved_at: plan.approved_at,
        auto_revert_at: plan.auto_revert_at,
        steps: step_views,
        required_secrets,
    }
}

#[derive(Clone)]
pub struct PlanEngine {
    store: Store,
    api: Arc<dyn OpnsenseApi>,
    tools: Arc<ToolRegistry>,
    events: Arc<EventHub>,
    secrets: SecretBox,
    limits: LimitsConfig,
    write_lock: Arc<Mutex<()>>,
    mcp: Option<Arc<dyn McpApi>>,
}

impl PlanEngine {
    pub fn new(
        store: Store,
        api: Arc<dyn OpnsenseApi>,
        tools: Arc<ToolRegistry>,
        events: Arc<EventHub>,
        secrets: SecretBox,
        limits: LimitsConfig,
    ) -> Self {
        Self {
            store,
            api,
            tools,
            events,
            secrets,
            limits,
            write_lock: Arc::new(Mutex::new(())),
            mcp: None,
        }
    }

    pub fn with_mcp(mut self, mcp: Arc<dyn McpApi>) -> Self {
        self.mcp = Some(mcp);
        self
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn events(&self) -> &Arc<EventHub> {
        &self.events
    }

    pub async fn create_plan(
        &self,
        conversation_id: &str,
        title: &str,
        summary: &str,
        mut steps: Vec<DraftStep>,
    ) -> AppResult<PlanView> {
        validators::validate_drafts(&steps)
            .map_err(|e| AppError::bad_request(format!("plan validation failed: {e}")))?;
        for step in &mut steps {
            let spec = self
                .tools
                .get(&step.tool_name)
                .ok_or_else(|| AppError::bad_request(format!("unknown tool {}", step.tool_name)))?;
            if spec.kind != ToolKind::Write {
                return Err(AppError::bad_request(format!(
                    "{} is not a write tool",
                    step.tool_name
                )));
            }
            // The registry's risk tier is a floor; callers may raise a step to
            // high-risk but must never lower it. Connectivity-sensitive tools
            // are escalated automatically for router self-preservation.
            let floor_risk = if step.risk > spec.risk { step.risk } else { spec.risk };
            let effective_risk = crate::security::policy::assess_write_risk(
                &step.tool_name,
                &step.args,
                floor_risk,
            );
            if !effective_risk.requires_approval() {
                return Err(AppError::bad_request(format!(
                    "{} cannot be a plan step at risk {}",
                    step.tool_name,
                    effective_risk.as_str()
                )));
            }
            step.risk = effective_risk;
            executor::validate_write(spec, &step.args)
                .map_err(|e| AppError::bad_request(format!("invalid {} arguments: {e}", step.tool_name)))?;
            collect_secret_requirements(&step.args).map_err(|e| {
                AppError::bad_request(format!("invalid secret placeholder in {}: {e}", step.tool_name))
            })?;
        }
        if title.chars().count() > 200 {
            return Err(AppError::bad_request("plan title is too long (max 200 chars)"));
        }
        if summary.chars().count() > 8_000 {
            return Err(AppError::bad_request("plan summary is too long (max 8000 chars)"));
        }
        let risk = crate::security::policy::plan_risk(steps.iter().map(|s| s.risk));
        let hash = compute_plan_hash(&steps);
        let new_steps: Vec<NewPlanStep> = steps
            .iter()
            .map(|s| NewPlanStep {
                tool_name: s.tool_name.clone(),
                title: s.title.clone(),
                args_json: s.args.to_string(),
                risk: s.risk.as_str().to_string(),
                preview_json: Some(s.preview.to_string()),
            })
            .collect();
        let title = if title.trim().is_empty() {
            "Proposed change plan"
        } else {
            title.trim()
        };
        let (plan, rows) = self
            .store
            .create_plan(conversation_id, title, summary, risk.as_str(), &hash, &new_steps)
            .await?;
        let _ = self
            .store
            .insert_audit(
                "routerchat",
                "plan.created",
                None,
                Some(&plan.id),
                Some(&hash),
                Some(&format!("{} steps", new_steps.len())),
                &serde_json::json!({"title": title, "risk": risk.as_str()}),
            )
            .await;
        Ok(view_from_rows(plan, rows))
    }

    pub async fn get_plan(&self, plan_id: &str) -> AppResult<Option<PlanView>> {
        let Some((plan, rows)) = self.store.get_plan(plan_id).await? else {
            return Ok(None);
        };
        Ok(Some(view_from_rows(plan, rows)))
    }

    pub async fn expected_confirmation(&self) -> String {
        match self.api.get("core/system/status", None).await {
            Ok(value) => extract_hostname(&value).unwrap_or_else(|| "CONFIRM".to_string()),
            Err(_) => "CONFIRM".to_string(),
        }
    }

    /// Store encrypted secret values for `$secret` placeholders in a pending
    /// plan. Returns the keys that are still missing.
    pub async fn set_plan_secrets(
        &self,
        plan_id: &str,
        values: HashMap<String, String>,
    ) -> AppResult<Vec<SecretRequirement>> {
        let plan = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        if !matches!(plan.status.as_str(), "pending_approval" | "approved") {
            return Err(AppError::conflict("plan is not accepting secrets in its current state"));
        }
        let required = &plan.required_secrets;
        for (key, value) in &values {
            if !required.iter().any(|r| &r.key == key) {
                return Err(AppError::bad_request(format!(
                    "secret key '{key}' is not required by this plan"
                )));
            }
            if value.len() > 8192 {
                return Err(AppError::bad_request(format!(
                    "secret '{key}' is too long (max 8192 bytes)"
                )));
            }
            if value.is_empty() {
                return Err(AppError::bad_request(format!("secret '{key}' cannot be empty")));
            }
            let ciphertext = self.secrets.encrypt(value).map_err(AppError::internal)?;
            let label = required
                .iter()
                .find(|r| r.key == *key)
                .map(|r| r.label.as_str())
                .unwrap_or(key);
            self.store
                .put_secret(&vault_key(plan_id, key), Some(plan_id), label, &ciphertext)
                .await?;
        }
        let stored = self.store.list_secrets_for_plan(plan_id).await?;
        let missing: Vec<SecretRequirement> = required
            .iter()
            .filter(|r| {
                let key = vault_key(plan_id, &r.key);
                !stored.iter().any(|s| s.key == key)
            })
            .cloned()
            .collect();
        Ok(missing)
    }

    async fn resolve_secret_values(&self, plan_id: &str, reqs: &[SecretRequirement]) -> AppResult<HashMap<String, String>> {
        let mut values = HashMap::new();
        for req in reqs {
            let key = vault_key(plan_id, &req.key);
            let row = self
                .store
                .get_secret(&key)
                .await?
                .ok_or_else(|| AppError::bad_request(format!("missing secret '{}'", req.key)))?;
            let plain = self.secrets.decrypt(&row.ciphertext).map_err(AppError::internal)?;
            values.insert(req.key.clone(), plain);
        }
        Ok(values)
    }

    /// Approve and execute a plan. Steps run strictly in order; the first
    /// failure stops execution and marks the plan failed. Rollback remains
    /// available from the snapshot taken before the first step.
    pub async fn approve_and_execute(
        &self,
        plan_id: &str,
        actor: &str,
        typed_confirmation: Option<&str>,
    ) -> AppResult<PlanView> {
        let _guard = self.write_lock.lock().await;
        let view = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        if view.status != "pending_approval" {
            return Err(AppError::conflict(format!(
                "plan is {} and cannot be approved",
                view.status
            )));
        }
        if view.risk == "high_risk" {
            let expected = self.expected_confirmation().await;
            if typed_confirmation.map(str::trim) != Some(expected.as_str()) {
                return Err(AppError::bad_request(format!(
                    "high-risk plan requires typing '{expected}' to confirm"
                )));
            }
        }
        let secrets = self.resolve_secret_values(plan_id, &view.required_secrets).await?;
        let auto_revert_at = if view.risk == "high_risk" {
            Some(Utc::now().timestamp() + self.limits.auto_revert_secs as i64)
        } else {
            None
        };
        let plan = self
            .store
            .approve_plan(plan_id, actor, &view.hash, auto_revert_at)
            .await?;
        let conversation_id = plan.conversation_id.clone();
        self.events.publish(
            &conversation_id,
            ServerEvent::PlanApproved {
                conversation_id: conversation_id.clone(),
                plan_id: plan_id.to_string(),
                status: plan.status.clone(),
                approved_by: actor.to_string(),
            },
        );

        // Snapshot before any write. If snapshot fails, do not execute.
        let snapshot = match self.api.snapshot(&format!("before plan {plan_id}")).await {
            Ok(s) => s,
            Err(e) => {
                let _ = self.store.set_plan_status(plan_id, "failed").await;
                let _ = self.store.delete_secrets_for_plan(plan_id).await;
                let safe_error = redact_text(&e.to_string());
                let _ = self
                    .store
                    .insert_audit(actor, "plan.snapshot_failed", None, Some(plan_id), None, Some(&safe_error), &serde_json::json!({}))
                    .await;
                self.publish_plan_status(&conversation_id, plan_id, "failed");
                return Err(AppError::Upstream(format!("snapshot failed: {safe_error}")));
            }
        };
        let snap_row = self
            .store
            .insert_snapshot(Some(plan_id), &snapshot.backup_ref, snapshot.config_hash.as_deref(), Some("pre-plan"))
            .await?;
        self.store.set_plan_snapshot(plan_id, &snap_row.id).await?;
        let txn_id = self.store.start_transaction(plan_id, Some(&snap_row.id)).await?;
        self.store.set_plan_status(plan_id, "executing").await?;
        self.publish_plan_status(&conversation_id, plan_id, "executing");

        let mut failed = false;
        for step in &view.steps {
            self.store.update_step(&step.id, "running", None, None).await?;
            self.publish_step(&conversation_id, plan_id, step, "running", None);
            let Some(spec) = self.tools.get(&step.tool_name) else {
                failed = true;
                let err = redact_text(&format!("unknown tool {}", step.tool_name));
                self.store.update_step(&step.id, "failed", None, Some(&err)).await?;
                self.publish_step(&conversation_id, plan_id, step, "failed", Some(err));
                break;
            };
            let resolved_args = match substitute_secrets(&step.args, &secrets) {
                Ok(a) => a,
                Err(e) => {
                    failed = true;
                    let err = redact_text(&e);
                    self.store.update_step(&step.id, "failed", None, Some(&err)).await?;
                    self.publish_step(&conversation_id, plan_id, step, "failed", Some(err));
                    break;
                }
            };
            let exec_result = if step.tool_name == "mcp.call_tool" {
                match &self.mcp {
                    Some(mcp) => {
                        let server = resolved_args
                            .get("server")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let tool = resolved_args
                            .get("tool")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let arguments = resolved_args
                            .get("arguments")
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({}));
                        mcp.call_tool(server, tool, &arguments)
                            .await
                            .map_err(AppError::Upstream)
                    }
                    None => Err(AppError::bad_request("MCP runtime is not configured")),
                }
            } else {
                executor::execute_write(spec, &resolved_args, self.api.as_ref())
                    .await
                    .map_err(AppError::Upstream)
            };
            match exec_result {
                Ok(result) => {
                    let safe_result = redact_json_owned(result);
                    self.store
                        .update_step(&step.id, "done", Some(&safe_result.to_string()), None)
                        .await?;
                    self.publish_step(&conversation_id, plan_id, step, "done", None);
                    let _ = self
                        .store
                        .insert_audit(
                            actor,
                            "plan.step.executed",
                            Some(&step.tool_name),
                            Some(plan_id),
                            Some(&hash::args_hash(&step.args)),
                            Some("ok"),
                            &serde_json::json!({"step_id": step.id, "title": step.title}),
                        )
                        .await;
                }
                Err(e) => {
                    failed = true;
                    let safe_error = redact_text(&e.to_string());
                    self.store.update_step(&step.id, "failed", None, Some(&safe_error)).await?;
                    self.publish_step(&conversation_id, plan_id, step, "failed", Some(safe_error.clone()));
                    let _ = self
                        .store
                        .insert_audit(
                            actor,
                            "plan.step.failed",
                            Some(&step.tool_name),
                            Some(plan_id),
                            Some(&hash::args_hash(&step.args)),
                            Some(&safe_error),
                            &serde_json::json!({"step_id": step.id, "title": step.title}),
                        )
                        .await;
                    break;
                }
            }
        }

        let final_status = if failed {
            "failed"
        } else if view.risk == "high_risk" {
            "awaiting_confirmation"
        } else {
            "completed"
        };
        self.store.set_plan_status(plan_id, final_status).await?;
        self.store
            .finish_transaction(&txn_id, if failed { "failed" } else { "completed" })
            .await?;
        self.store.delete_secrets_for_plan(plan_id).await?;
        let _ = self
            .store
            .insert_audit(
                actor,
                if failed { "plan.failed" } else { "plan.executed" },
                None,
                Some(plan_id),
                Some(&view.hash),
                Some(final_status),
                &serde_json::json!({"snapshot_id": snap_row.id, "auto_revert_at": auto_revert_at}),
            )
            .await;
        self.publish_plan_status(&conversation_id, plan_id, final_status);

        if !failed && view.risk == "high_risk" {
            self.spawn_auto_revert(plan_id.to_string(), conversation_id.clone());
        }

        self.get_plan(plan_id).await?.ok_or(AppError::NotFound)
    }

    pub async fn reject_plan(&self, plan_id: &str, actor: &str) -> AppResult<PlanView> {
        let view = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        let plan = self.store.reject_plan(plan_id, actor).await?;
        self.store.delete_secrets_for_plan(plan_id).await?;
        let _ = self
            .store
            .insert_audit(actor, "plan.rejected", None, Some(plan_id), Some(&plan.hash), Some("rejected"), &serde_json::json!({}))
            .await;
        self.publish_plan_status(&view.conversation_id, plan_id, "rejected");
        self.get_plan(plan_id).await?.ok_or(AppError::NotFound)
    }

    /// Confirm high-risk changes before the auto-revert timer fires.
    pub async fn keep_plan(&self, plan_id: &str, actor: &str) -> AppResult<PlanView> {
        // Serialize with approval/rollback/auto-revert so the timer cannot
        // observe an old status and roll back a just-kept plan.
        let _guard = self.write_lock.lock().await;
        let view = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        if view.status != "awaiting_confirmation" {
            return Err(AppError::conflict(format!(
                "plan is {} and does not need confirmation",
                view.status
            )));
        }
        self.store.keep_plan(plan_id).await?;
        let _ = self
            .store
            .insert_audit(actor, "plan.kept", None, Some(plan_id), Some(&view.hash), Some("kept"), &serde_json::json!({}))
            .await;
        self.publish_plan_status(&view.conversation_id, plan_id, "completed");
        self.get_plan(plan_id).await?.ok_or(AppError::NotFound)
    }

    pub async fn rollback_plan(&self, plan_id: &str, actor: &str) -> AppResult<PlanView> {
        let _guard = self.write_lock.lock().await;
        self.rollback_locked(plan_id, actor).await
    }

    async fn rollback_locked(&self, plan_id: &str, actor: &str) -> AppResult<PlanView> {
        let view = self.get_plan(plan_id).await?.ok_or(AppError::NotFound)?;
        let snapshot_id = view
            .snapshot_id
            .as_deref()
            .ok_or_else(|| AppError::bad_request("plan has no snapshot to roll back to"))?;
        let snapshot = self
            .store
            .get_snapshot(snapshot_id)
            .await?
            .ok_or(AppError::NotFound)?;
        self.api
            .revert(&snapshot.backup_ref)
            .await
            .map_err(|e| AppError::Upstream(format!("rollback failed: {e}")))?;
        self.store.set_plan_status(plan_id, "rolled_back").await?;
        let _ = self
            .store
            .insert_audit(
                actor,
                "plan.rolled_back",
                None,
                Some(plan_id),
                Some(&view.hash),
                Some("rolled back"),
                &serde_json::json!({"snapshot_id": snapshot_id, "backup_ref": snapshot.backup_ref}),
            )
            .await;
        self.publish_plan_status(&view.conversation_id, plan_id, "rolled_back");
        self.get_plan(plan_id).await?.ok_or(AppError::NotFound)
    }

    fn spawn_auto_revert(&self, plan_id: String, conversation_id: String) {
        let engine = self.clone();
        let delay_secs = engine.limits.auto_revert_secs;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
            let _guard = engine.write_lock.lock().await;
            let still_pending = matches!(
                engine.get_plan(&plan_id).await,
                Ok(Some(ref view)) if view.status == "awaiting_confirmation"
            );
            if still_pending {
                match engine
                    .rollback_locked(&plan_id, "routerchat-auto-revert")
                    .await
                {
                    Ok(_) => {
                        engine.events.publish(
                            &conversation_id,
                            ServerEvent::Notice {
                                conversation_id: conversation_id.clone(),
                                message: "Changes were not confirmed in time and the previous configuration was restored.".into(),
                            },
                        );
                    }
                    Err(e) => {
                        tracing::error!(%plan_id, error = %e, "auto-revert failed");
                        engine.events.publish(
                            &conversation_id,
                            ServerEvent::Notice {
                                conversation_id: conversation_id.clone(),
                                message: format!("Auto-revert failed: {e}. Check the firewall manually."),
                            },
                        );
                    }
                }
            }
        });
    }

    fn publish_plan_status(&self, conversation_id: &str, plan_id: &str, status: &str) {
        self.events.publish(
            conversation_id,
            ServerEvent::PlanUpdated {
                conversation_id: conversation_id.to_string(),
                plan_id: plan_id.to_string(),
                status: status.to_string(),
            },
        );
    }

    fn publish_step(
        &self,
        conversation_id: &str,
        plan_id: &str,
        step: &PlanStepView,
        status: &str,
        error: Option<String>,
    ) {
        self.events.publish(
            conversation_id,
            ServerEvent::StepUpdated {
                conversation_id: conversation_id.to_string(),
                plan_id: plan_id.to_string(),
                step_id: step.id.clone(),
                seq: step.seq,
                status: status.to_string(),
                tool_name: step.tool_name.clone(),
                error,
            },
        );
    }
}

pub fn vault_key(plan_id: &str, secret_key: &str) -> String {
    format!("{plan_id}:{secret_key}")
}

fn extract_hostname(value: &Value) -> Option<String> {
    if let Some(s) = value.get("hostname").and_then(|v| v.as_str()) {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    for key in ["system", "system_status", "status"] {
        if let Some(s) = value.get(key).and_then(|v| v.get("hostname")).and_then(|v| v.as_str()) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

/// Convenience wire payload for the HTTP layer / UI.
pub fn draft_step_from_tool(
    registry: &ToolRegistry,
    tool_name: &str,
    args: Value,
    preview: Value,
) -> AppResult<DraftStep> {
    let spec = registry
        .get(tool_name)
        .ok_or_else(|| AppError::bad_request(format!("unknown tool {tool_name}")))?;
    if spec.kind != ToolKind::Write {
        return Err(AppError::bad_request(format!(
            "{tool_name} is not a write tool"
        )));
    }
    executor::validate_write(spec, &args)
        .map_err(|e| AppError::bad_request(format!("invalid {tool_name} arguments: {e}")))?;
    let title = default_step_title(spec, &args);
    Ok(DraftStep::new(tool_name, title, args, preview, spec.risk))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LimitsConfig;
    use crate::opnsense::{OpnsenseError, SnapshotInfo};
    use crate::security::RiskTier;
    use async_trait::async_trait;
    use serde_json::json;
    use std::sync::Mutex as StdMutex;

    struct MockApi {
        posts: StdMutex<Vec<(String, Value)>>,
        reverted: StdMutex<Vec<String>>,
        hostname: String,
        fail_on: StdMutex<Option<String>>,
        fail_snapshot: StdMutex<bool>,
    }

    impl MockApi {
        fn new() -> Self {
            Self {
                posts: StdMutex::new(Vec::new()),
                reverted: StdMutex::new(Vec::new()),
                hostname: "fw-test".into(),
                fail_on: StdMutex::new(None),
                fail_snapshot: StdMutex::new(false),
            }
        }
    }

    #[async_trait]
    impl OpnsenseApi for MockApi {
        async fn get(&self, endpoint: &str, _query: Option<&Value>) -> Result<Value, OpnsenseError> {
            if endpoint == "core/system/status" {
                Ok(json!({"hostname": self.hostname}))
            } else if endpoint.starts_with("firewall/filter/searchRule") {
                Ok(json!({"rows": []}))
            } else {
                Ok(json!({}))
            }
        }
        async fn post(&self, endpoint: &str, body: &Value) -> Result<Value, OpnsenseError> {
            if self.fail_on.lock().unwrap().as_deref() == Some(endpoint) {
                return Err(OpnsenseError::Request("boom".into()));
            }
            self.posts
                .lock()
                .unwrap()
                .push((endpoint.to_string(), body.clone()));
            Ok(json!({"result": "saved", "uuid": "rule-123"}))
        }
        async fn snapshot(&self, _label: &str) -> Result<SnapshotInfo, OpnsenseError> {
            if *self.fail_snapshot.lock().unwrap() {
                return Err(OpnsenseError::Request(
                    "snapshot boom password=supersecret".into(),
                ));
            }
            Ok(SnapshotInfo {
                backup_ref: "config-backup-1".into(),
                config_hash: Some("hash".into()),
            })
        }
        async fn revert(&self, backup_ref: &str) -> Result<(), OpnsenseError> {
            self.reverted.lock().unwrap().push(backup_ref.to_string());
            Ok(())
        }
    }

    async fn engine_with(api: Arc<MockApi>) -> (PlanEngine, Store, String) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("test.db");
        let store = Store::open(&db).await.unwrap();
        let conv = store.create_conversation("test", "configure", None).await.unwrap();
        let engine = PlanEngine::new(
            store.clone(),
            api,
            Arc::new(ToolRegistry::builtin()),
            Arc::new(EventHub::new()),
            SecretBox::new([4u8; 32]),
            LimitsConfig::default(),
        );
        // Keep tempdir alive for the test duration.
        std::mem::forget(dir);
        (engine, store, conv.id)
    }

    fn rule_step() -> DraftStep {
        DraftStep::new(
            "firewall.rule.create",
            "Create firewall rule",
            json!({
                "description": "Allow guest internet",
                "interface": "opt1",
                "source_net": "192.168.30.0/24",
                "destination_net": "any"
            }),
            json!({"kind": "create"}),
            RiskTier::PlanWrite,
        )
    }

    #[tokio::test]
    async fn plan_requires_approval_then_executes() {
        let api = Arc::new(MockApi::new());
        let (engine, store, conv_id) = engine_with(api.clone()).await;
        let view = engine
            .create_plan(&conv_id, "Guest rule", "Allow guest subnet out", vec![rule_step()])
            .await
            .unwrap();
        assert_eq!(view.status, "pending_approval");
        assert_eq!(view.risk, "plan_write");
        assert_eq!(view.steps.len(), 1);
        assert!(api.posts.lock().unwrap().is_empty(), "planning must not execute");

        let executed = engine.approve_and_execute(&view.id, "alice", None).await.unwrap();
        assert_eq!(executed.status, "completed");
        assert_eq!(executed.approved_by.as_deref(), Some("alice"));
        assert!(executed.snapshot_id.is_some());
        let posts = api.posts.lock().unwrap().clone();
        assert_eq!(posts[0].0, "firewall/filter/addRule");
        assert_eq!(posts[1].0, "firewall/filter/apply");
        let step = &executed.steps[0];
        assert_eq!(step.status, "done");
        assert!(step.result.is_some());

        // Audit records created.
        let audit = store.list_audit(50).await.unwrap();
        assert!(audit.iter().any(|a| a.action == "plan.created"));
        assert!(audit.iter().any(|a| a.action == "plan.executed"));
    }

    #[tokio::test]
    async fn double_approval_is_conflict_and_stale_hash_rejected() {
        let api = Arc::new(MockApi::new());
        let (engine, store, conv_id) = engine_with(api).await;
        let view = engine
            .create_plan(&conv_id, "t", "s", vec![rule_step()])
            .await
            .unwrap();
        engine.approve_and_execute(&view.id, "alice", None).await.unwrap();
        assert!(engine.approve_and_execute(&view.id, "alice", None).await.is_err());

        let view2 = engine
            .create_plan(&conv_id, "t2", "s", vec![rule_step()])
            .await
            .unwrap();
        assert!(store.approve_plan(&view2.id, "bob", "wrong-hash", None).await.is_err());
        assert_eq!(engine.get_plan(&view2.id).await.unwrap().unwrap().status, "pending_approval");
    }

    #[tokio::test]
    async fn reject_and_rollback_paths() {
        let api = Arc::new(MockApi::new());
        let (engine, _store, conv_id) = engine_with(api.clone()).await;
        let view = engine
            .create_plan(&conv_id, "t", "s", vec![rule_step()])
            .await
            .unwrap();
        let rejected = engine.reject_plan(&view.id, "alice").await.unwrap();
        assert_eq!(rejected.status, "rejected");
        assert!(engine.approve_and_execute(&view.id, "alice", None).await.is_err());

        let view2 = engine
            .create_plan(&conv_id, "t", "s", vec![rule_step()])
            .await
            .unwrap();
        let done = engine.approve_and_execute(&view2.id, "alice", None).await.unwrap();
        let rolled = engine.rollback_plan(&view2.id, "alice").await.unwrap();
        assert_eq!(rolled.status, "rolled_back");
        assert_eq!(api.reverted.lock().unwrap().as_slice(), ["config-backup-1"]);
        assert_eq!(done.status, "completed");
    }

    #[tokio::test]
    async fn failed_step_stops_plan_and_leaves_rollback_available() {
        let api = Arc::new(MockApi::new());
        *api.fail_on.lock().unwrap() = Some("firewall/filter/apply".into());
        let (engine, _store, conv_id) = engine_with(api.clone()).await;
        let view = engine
            .create_plan(&conv_id, "t", "s", vec![rule_step()])
            .await
            .unwrap();
        let result = engine.approve_and_execute(&view.id, "alice", None).await.unwrap();
        assert_eq!(result.status, "failed");
        assert_eq!(result.steps[0].status, "failed");
        assert!(result.steps[0].error.as_deref().unwrap().contains("boom"));
        // addRule ran, apply failed.
        assert_eq!(api.posts.lock().unwrap().len(), 1);
        let rolled = engine.rollback_plan(&view.id, "alice").await.unwrap();
        assert_eq!(rolled.status, "rolled_back");
    }

    #[tokio::test]
    async fn high_risk_requires_typed_confirmation_and_auto_reverts() {
        let api = Arc::new(MockApi::new());
        let (mut engine, _store, conv_id) = engine_with(api.clone()).await;
        engine.limits.auto_revert_secs = 1;
        let step = DraftStep::new(
            "interfaces.vlan.create",
            "Create VLAN",
            json!({"parent_interface": "igc1", "tag": 30}),
            json!({}),
            RiskTier::HighRisk,
        );
        let view = engine
            .create_plan(&conv_id, "VLAN", "create vlan", vec![step])
            .await
            .unwrap();
        assert_eq!(view.risk, "high_risk");
        assert!(engine.approve_and_execute(&view.id, "alice", Some("wrong")).await.is_err());
        assert_eq!(engine.get_plan(&view.id).await.unwrap().unwrap().status, "pending_approval");

        let done = engine.approve_and_execute(&view.id, "alice", Some("fw-test")).await.unwrap();
        assert_eq!(done.status, "awaiting_confirmation");
        assert!(done.auto_revert_at.is_some());

        // Wait for the auto-revert task.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let after = engine.get_plan(&view.id).await.unwrap().unwrap();
        assert_eq!(after.status, "rolled_back");
        assert_eq!(api.reverted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn keep_cancels_auto_revert() {
        let api = Arc::new(MockApi::new());
        let (mut engine, _store, conv_id) = engine_with(api.clone()).await;
        engine.limits.auto_revert_secs = 2;
        let step = DraftStep::new(
            "interfaces.vlan.create",
            "Create VLAN",
            json!({"parent_interface": "igc1", "tag": 31}),
            json!({}),
            RiskTier::HighRisk,
        );
        let view = engine
            .create_plan(&conv_id, "VLAN", "create vlan", vec![step])
            .await
            .unwrap();
        let done = engine.approve_and_execute(&view.id, "alice", Some("fw-test")).await.unwrap();
        assert_eq!(done.status, "awaiting_confirmation");
        let kept = engine.keep_plan(&view.id, "alice").await.unwrap();
        assert_eq!(kept.status, "completed");
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let after = engine.get_plan(&view.id).await.unwrap().unwrap();
        assert_eq!(after.status, "completed");
        assert!(api.reverted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn secrets_are_stored_encrypted_and_missing_blocks_execution() {
        let api = Arc::new(MockApi::new());
        let (engine, store, conv_id) = engine_with(api).await;
        let step = DraftStep::new(
            "firewall.alias.create",
            "Create alias",
            json!({
                "name": "guest_secret",
                "content": {"$secret": {"key": "alias_value", "label": "Alias content"}}
            }),
            json!({}),
            RiskTier::PlanWrite,
        );
        let view = engine
            .create_plan(&conv_id, "Secret alias", "hidden", vec![step])
            .await
            .unwrap();
        assert_eq!(view.required_secrets.len(), 1);
        assert_eq!(view.required_secrets[0].key, "alias_value");

        // Approval without the secret is refused and leaves the plan pending.
        assert!(engine.approve_and_execute(&view.id, "alice", None).await.is_err());
        assert_eq!(engine.get_plan(&view.id).await.unwrap().unwrap().status, "pending_approval");

        let mut values = HashMap::new();
        values.insert("alias_value".to_string(), "192.168.30.0/24".to_string());
        let missing = engine.set_plan_secrets(&view.id, values).await.unwrap();
        assert!(missing.is_empty());
        // Stored ciphertext does not contain the plaintext.
        let row = store.get_secret(&vault_key(&view.id, "alias_value")).await.unwrap().unwrap();
        assert!(!row.ciphertext.contains("192.168.30.0/24"));

        let done = engine.approve_and_execute(&view.id, "alice", None).await.unwrap();
        assert_eq!(done.status, "completed");
        // Secrets are purged after execution.
        assert!(store.get_secret(&vault_key(&view.id, "alias_value")).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn snapshot_failure_purges_secrets_stops_execution_and_redacts_error() {
        let api = Arc::new(MockApi::new());
        *api.fail_snapshot.lock().unwrap() = true;
        let (engine, store, conv_id) = engine_with(api.clone()).await;
        let step = DraftStep::new(
            "firewall.alias.create",
            "Create alias",
            json!({
                "name": "guest_secret",
                "content": {"$secret": {"key": "alias_value", "label": "Alias content"}}
            }),
            json!({}),
            RiskTier::PlanWrite,
        );
        let view = engine
            .create_plan(&conv_id, "Secret alias", "hidden", vec![step])
            .await
            .unwrap();
        let mut values = HashMap::new();
        values.insert("alias_value".to_string(), "192.168.30.0/24".to_string());
        engine.set_plan_secrets(&view.id, values).await.unwrap();
        let err = engine.approve_and_execute(&view.id, "alice", None).await.unwrap_err();
        let message = err.to_string();
        assert!(message.contains("snapshot failed"));
        assert!(!message.contains("supersecret"), "snapshot error must be redacted: {message}");
        assert!(api.posts.lock().unwrap().is_empty(), "no write may run after snapshot failure");
        assert!(store
            .get_secret(&vault_key(&view.id, "alias_value"))
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            engine.get_plan(&view.id).await.unwrap().unwrap().status,
            "failed"
        );
    }

    #[tokio::test]
    async fn plan_validation_rejects_bad_placeholders_and_enforces_risk_floor() {
        let api = Arc::new(MockApi::new());
        let (engine, _store, conv_id) = engine_with(api).await;
        let bad = DraftStep::new(
            "firewall.alias.create",
            "Bad alias",
            json!({
                "name": "guest_bad",
                "content": {"$secret": {"key": "bad key!", "label": "x"}}
            }),
            json!({}),
            RiskTier::PlanWrite,
        );
        assert!(engine.create_plan(&conv_id, "bad", "bad", vec![bad]).await.is_err());

        let lowered = DraftStep::new(
            "firewall.alias.create",
            "Alias",
            json!({"name": "guest_low", "content": "192.168.40.0/24"}),
            json!({}),
            RiskTier::Read,
        );
        let view = engine
            .create_plan(&conv_id, "floor", "risk floor", vec![lowered])
            .await
            .unwrap();
        assert_eq!(view.risk, "plan_write");
        assert_eq!(view.steps[0].risk, "plan_write");
    }

    #[tokio::test]
    async fn connectivity_sensitive_plan_auto_escalates_to_high_risk() {
        let api = Arc::new(MockApi::new());
        let (engine, _store, conv_id) = engine_with(api).await;
        let step = DraftStep::new(
            "firewall.rule.create",
            "Create firewall rule",
            json!({
                "description": "Block guest outbound",
                "interface": "lan",
                "source_net": "192.168.30.0/24",
                "destination_net": "any",
                "action": "block"
            }),
            json!({}),
            RiskTier::PlanWrite,
        );
        let view = engine
            .create_plan(&conv_id, "Block guest", "Connectivity-sensitive rule", vec![step])
            .await
            .unwrap();
        assert_eq!(view.risk, "high_risk");
        assert_eq!(view.steps[0].risk, "high_risk");
        // High-risk plans refuse approval without the typed firewall hostname.
        assert!(engine.approve_and_execute(&view.id, "alice", None).await.is_err());
        assert_eq!(engine.get_plan(&view.id).await.unwrap().unwrap().status, "pending_approval");
    }

    #[tokio::test]
    async fn mcp_tool_steps_are_plan_gated_and_execute_via_runtime() {
        struct MockMcp {
            calls: StdMutex<Vec<(String, String, Value)>>,
        }
        #[async_trait]
        impl McpApi for MockMcp {
            async fn list_tools(&self, _server: Option<&str>) -> Result<Value, String> {
                Ok(json!({"servers": []}))
            }
            async fn call_tool(
                &self,
                server_id: &str,
                tool_name: &str,
                arguments: &Value,
            ) -> Result<Value, String> {
                self.calls
                    .lock()
                    .unwrap()
                    .push((server_id.into(), tool_name.into(), arguments.clone()));
                Ok(json!({"content":[{"type":"text","text":"mcp ok"}]}))
            }
        }
        let api = Arc::new(MockApi::new());
        let (engine, _store, conv_id) = engine_with(api.clone()).await;
        let mcp = Arc::new(MockMcp {
            calls: StdMutex::new(Vec::new()),
        });
        let engine = engine.with_mcp(mcp.clone());
        let step = DraftStep::new(
            "mcp.call_tool",
            "Call MCP",
            json!({"server": "unifi", "tool": "list_clients", "arguments": {"site": "default"}}),
            json!({}),
            RiskTier::PlanWrite,
        );
        let view = engine
            .create_plan(&conv_id, "MCP read", "call external MCP tool", vec![step])
            .await
            .unwrap();
        assert!(mcp.calls.lock().unwrap().is_empty(), "planning must not call MCP");
        let done = engine
            .approve_and_execute(&view.id, "alice", None)
            .await
            .unwrap();
        assert_eq!(done.status, "completed");
        assert_eq!(mcp.calls.lock().unwrap().len(), 1);
        assert_eq!(mcp.calls.lock().unwrap()[0].0, "unifi");
        assert!(api.posts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn keep_plan_waits_for_write_lock_and_wins_race() {
        let api = Arc::new(MockApi::new());
        let (mut engine, _store, conv_id) = engine_with(api.clone()).await;
        engine.limits.auto_revert_secs = 1;
        let step = DraftStep::new(
            "interfaces.vlan.create",
            "Create VLAN",
            json!({"parent_interface": "igc1", "tag": 32}),
            json!({}),
            RiskTier::HighRisk,
        );
        let view = engine
            .create_plan(&conv_id, "VLAN", "create vlan", vec![step])
            .await
            .unwrap();
        let done = engine
            .approve_and_execute(&view.id, "alice", Some("fw-test"))
            .await
            .unwrap();
        assert_eq!(done.status, "awaiting_confirmation");

        let guard = engine.write_lock.lock().await;
        let engine2 = engine.clone();
        let plan_id = view.id.clone();
        let keep_handle = tokio::spawn(async move { engine2.keep_plan(&plan_id, "alice").await });
        // Give the keep task time to block on the write lock.
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            engine.get_plan(&view.id).await.unwrap().unwrap().status,
            "awaiting_confirmation"
        );
        drop(guard);
        let kept = keep_handle.await.unwrap().unwrap();
        assert_eq!(kept.status, "completed");
        // Let the auto-revert timer fire after keep; it must observe completed.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let after = engine.get_plan(&view.id).await.unwrap().unwrap();
        assert_eq!(after.status, "completed");
        assert!(api.reverted.lock().unwrap().is_empty());
    }
}
