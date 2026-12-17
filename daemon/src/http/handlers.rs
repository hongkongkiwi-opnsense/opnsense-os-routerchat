use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::Pin;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::agent::spawn_turn;
use crate::audio::UpdateAudioConfig;
use crate::error::{AppError, AppResult};
use crate::http::{require_scope, AppState};
use crate::mcp::{CreateMcpServerInput, McpApi};
use crate::memory::UpdateMemoryConfig;
use crate::plan::PlanView;
use crate::skills::CustomSkillInput;
use crate::providers::catalog::{provider_templates, CatalogModel};
use crate::providers::oauth::available_connectors;
use crate::providers::CreateProviderInput;
use crate::security::token::{Claims, SCOPE_ASK, SCOPE_CONFIGURE};

type SseStream = Pin<Box<dyn futures_util::Stream<Item = Result<Event, Infallible>> + Send>>;

fn authenticate(state: &AppState, headers: &HeaderMap, scope: Option<&str>) -> AppResult<Claims> {
    let header = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::Unauthorized("missing Authorization bearer token".into()))?;
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))
        .ok_or_else(|| AppError::Unauthorized("Authorization must use Bearer scheme".into()))?
        .trim();
    let claims = state
        .signer
        .verify(token)
        .map_err(AppError::Unauthorized)?;
    if let Some(scope) = scope {
        require_scope(&claims, scope)?;
    }
    Ok(claims)
}

async fn public_health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "routerchat",
        "version": env!("CARGO_PKG_VERSION")
    }))
}

pub fn public_router(state: AppState) -> Router {
    let web_dir = state.config.server.web_dir.clone();
    let index_file = web_dir.join("index.html");
    let static_service = ServeDir::new(&web_dir).fallback(ServeFile::new(index_file));
    Router::new()
        .route("/", get(|| async { Redirect::to("/routerchat/") }))
        .route("/healthz", get(public_health))
        .nest("/api/v1", api_routes())
        .nest("/routerchat-api/api/v1", api_routes())
        .nest_service("/routerchat", static_service)
        // Leave headroom for base64 attachment uploads (JSON wraps raw bytes).
        .layer(DefaultBodyLimit::max(
            state
                .config
                .limits
                .max_attachment_bytes
                .saturating_mul(2)
                .max(1_048_576),
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub fn internal_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(public_health))
        .route("/mint", post(mint_token))
        .with_state(state)
}

fn api_routes() -> Router<AppState> {
    Router::new()
        .route("/me", get(me))
        .route("/conversations", get(list_conversations).post(create_conversation))
        .route(
            "/conversations/{id}",
            get(get_conversation).patch(update_conversation).delete(delete_conversation),
        )
        .route("/conversations/{id}/messages", get(list_messages).post(send_message))
        .route("/conversations/{id}/events", get(conversation_events))
        .route("/conversations/{id}/attachments", post(upload_attachment))
        .route("/attachments/{id}", get(get_attachment_file))
        .route("/plans/{id}", get(get_plan))
        .route("/plans/{id}/secrets", post(set_plan_secrets))
        .route("/plans/{id}/approve", post(approve_plan))
        .route("/plans/{id}/reject", post(reject_plan))
        .route("/plans/{id}/keep", post(keep_plan))
        .route("/plans/{id}/rollback", post(rollback_plan))
        .route("/system/confirmation", get(confirmation_phrase))
        .route("/providers", get(list_providers).post(create_provider))
        .route("/providers/{id}", delete(delete_provider))
        .route("/providers/{id}/enable", post(set_provider_enabled))
        .route("/provider-templates", get(get_provider_templates))
        .route("/catalog", get(get_catalog))
        .route("/catalog/refresh", post(refresh_catalog))
        .route("/oauth/connectors", get(get_oauth_connectors))
        .route("/mcp/servers", get(list_mcp_servers).post(create_mcp_server))
        .route("/mcp/servers/{id}", delete(delete_mcp_server))
        .route("/mcp/servers/{id}/enable", post(set_mcp_enabled))
        .route("/mcp/servers/{id}/test", post(test_mcp_server))
        .route("/skills", get(list_skills).post(save_skill))
        .route("/skills/{name}", delete(delete_skill))
        .route("/memory", get(get_memory_config).put(put_memory_config))
        .route("/memory/items/{id}", delete(delete_memory_item))
        .route("/memory/test", post(test_memory))
        .route("/audio/config", get(get_audio_config).put(put_audio_config))
        .route("/audio/status", get(audio_status))
        .route("/audio/stt", post(transcribe_audio))
        .route("/audio/tts", post(synthesize_audio))
        .route("/jev/test", post(test_jev))
        .route("/settings", get(list_settings))
        .route("/settings/{key}", put(put_setting))
        .route("/notes", get(list_notes).post(add_note))
        .route("/notes/{id}", delete(delete_note))
        .route("/audit", get(list_audit))
        .route("/artifacts/{id}", get(get_artifact))
        .route("/maintenance/stats", get(maintenance_stats))
        .route("/maintenance/prune", post(maintenance_prune))
}

// ------------------------------------------------------------------ auth / meta

async fn me(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_ASK))?;
    Ok(Json(json!({"user": claims.sub, "scopes": claims.scopes})))
}

// -------------------------------------------------------------- conversations

#[derive(Debug, Deserialize)]
struct CreateConversationBody {
    title: Option<String>,
    mode: Option<String>,
    model: Option<String>,
}

async fn list_conversations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let conversations = state.store.list_conversations().await?;
    Ok(Json(json!({ "conversations": conversations })))
}

async fn create_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateConversationBody>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let mode = body.mode.unwrap_or_else(|| "ask".into());
    if mode != "ask" && mode != "configure" {
        return Err(AppError::bad_request("mode must be ask or configure"));
    }
    if mode == "configure" {
        require_scope(&claims, SCOPE_CONFIGURE)?;
    }
    let title = body
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("New chat");
    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    let conv = state
        .store
        .create_conversation(title, &mode, model)
        .await?;
    Ok(Json(json!({ "conversation": conv })))
}

async fn get_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let conv = state
        .store
        .get_conversation(&id)
        .await?
        .ok_or(AppError::NotFound)?;
    let messages = state.store.list_messages(&id).await?;
    let message_views: Vec<Value> = messages
        .into_iter()
        .map(|m| {
            let parts: Value = serde_json::from_str(&m.parts_json).unwrap_or_else(|_| json!([]));
            json!({
                "id": m.id,
                "role": m.role,
                "content": m.content,
                "parts": parts,
                "created_at": m.created_at
            })
        })
        .collect();
    let plan_rows = state.store.list_plans_for_conversation(&id).await?;
    let mut plans: Vec<PlanView> = Vec::new();
    for row in plan_rows {
        if let Some(view) = state.plans.get_plan(&row.id).await? {
            plans.push(view);
        }
    }
    let artifacts = state.store.list_artifacts(&id).await?;
    let artifact_views: Vec<Value> = artifacts
        .into_iter()
        .map(|a| {
            let spec: Value = serde_json::from_str(&a.spec_json).unwrap_or_else(|_| json!({}));
            json!({
                "id": a.id,
                "message_id": a.message_id,
                "kind": a.kind,
                "title": a.title,
                "spec": spec,
                "created_at": a.created_at
            })
        })
        .collect();
    let attachments = state.store.list_attachments_for_conversation(&id).await?;
    let tool_calls = state.store.list_tool_calls(&id, 500).await?;
    let tool_views: Vec<Value> = tool_calls
        .into_iter()
        .map(|(id, turn, tool_name, kind, args, result, status, risk, created_at)| {
            let args: Value = serde_json::from_str(&args).unwrap_or_else(|_| json!({}));
            let result: Option<Value> = result.and_then(|r| serde_json::from_str(&r).ok());
            json!({
                "id": id,
                "turn_id": turn,
                "tool_name": tool_name,
                "kind": kind,
                "args": args,
                "result": result,
                "status": status,
                "risk": risk,
                "created_at": created_at
            })
        })
        .collect();
    Ok(Json(json!({
        "conversation": conv,
        "messages": message_views,
        "plans": plans,
        "artifacts": artifact_views,
        "attachments": attachments,
        "tool_calls": tool_views
    })))
}

#[derive(Debug, Deserialize)]
struct UpdateConversationBody {
    title: Option<String>,
    mode: Option<String>,
    model: Option<String>,
}

async fn update_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateConversationBody>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let conv = state
        .store
        .get_conversation(&id)
        .await?
        .ok_or(AppError::NotFound)?;
    if conv.mode == "configure" || body.mode.as_deref() == Some("configure") {
        require_scope(&claims, SCOPE_CONFIGURE)?;
    }
    if let Some(mode) = body.mode.as_deref() {
        if mode != "ask" && mode != "configure" {
            return Err(AppError::bad_request("mode must be ask or configure"));
        }
    }
    if body.title.is_none() && body.mode.is_none() && body.model.is_none() {
        return Err(AppError::bad_request("nothing to update"));
    }
    let conv = state
        .store
        .update_conversation(&id, body.title, body.mode, body.model.map(Some))
        .await?;
    Ok(Json(json!({ "conversation": conv })))
}

async fn delete_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    state.store.delete_conversation(&id).await?;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "conversation.deleted",
            None,
            None,
            None,
            Some(&id),
            &json!({}),
        )
        .await;
    Ok(Json(json!({"deleted": true})))
}

async fn list_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    if state.store.get_conversation(&id).await?.is_none() {
        return Err(AppError::NotFound);
    }
    let messages = state.store.list_messages(&id).await?;
    let views: Vec<Value> = messages
        .into_iter()
        .map(|m| {
            let parts: Value = serde_json::from_str(&m.parts_json).unwrap_or_else(|_| json!([]));
            json!({
                "id": m.id,
                "role": m.role,
                "content": m.content,
                "parts": parts,
                "created_at": m.created_at
            })
        })
        .collect();
    Ok(Json(json!({ "messages": views })))
}

#[derive(Debug, Deserialize)]
struct UploadAttachmentBody {
    filename: String,
    mime: Option<String>,
    data_base64: String,
}

async fn upload_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UploadAttachmentBody>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let conv = state
        .store
        .get_conversation(&id)
        .await?
        .ok_or(AppError::NotFound)?;
    if conv.mode == "configure" {
        require_scope(&claims, SCOPE_CONFIGURE)?;
    }
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        body.data_base64.trim(),
    )
    .map_err(|_| AppError::bad_request("attachment data is not valid base64"))?;
    if decoded.is_empty() {
        return Err(AppError::bad_request("attachment is empty"));
    }
    if decoded.len() > state.config.limits.max_attachment_bytes {
        return Err(AppError::bad_request(format!(
            "attachment is too large (max {} bytes)",
            state.config.limits.max_attachment_bytes
        )));
    }
    let mime = body.mime.unwrap_or_else(|| "application/octet-stream".into());
    let prep = crate::attachments::prepare(&body.filename, &mime, &decoded);
    let attachment = state
        .store
        .insert_attachment(
            &id,
            &prep.filename,
            &prep.mime,
            &prep.kind,
            &decoded,
            prep.text_content.as_deref(),
        )
        .await?;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "attachment.uploaded",
            None,
            None,
            None,
            Some(&format!("{} ({}, {} bytes)", attachment.filename, attachment.kind, attachment.size)),
            &json!({"attachment_id": attachment.id, "conversation_id": id, "mime": attachment.mime}),
        )
        .await;
    Ok(Json(json!({"attachment": attachment})))
}

async fn get_attachment_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let blob = state
        .store
        .get_attachment(&id)
        .await?
        .ok_or(AppError::NotFound)?;
    let filename = crate::attachments::sanitize_filename(&blob.filename);
    // Never serve SVG/HTML inline: only known raster images and plain text.
    let (content_type, disposition) = if blob.kind == "image"
        && matches!(blob.mime.as_str(), "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif")
    {
        (blob.mime.clone(), "inline")
    } else if blob.kind == "text" {
        ("text/plain; charset=utf-8".to_string(), "inline")
    } else {
        ("application/octet-stream".to_string(), "attachment")
    };
    let mut response = Response::new(Body::from(blob.data));
    *response.status_mut() = StatusCode::OK;
    let h = response.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&content_type) {
        h.insert(CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("{disposition}; filename=\"{filename}\"")) {
        h.insert(CONTENT_DISPOSITION, v);
    }
    h.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    h.insert(HeaderName::from_static("x-content-type-options"), HeaderValue::from_static("nosniff"));
    Ok(response)
}

#[derive(Debug, Deserialize)]
struct SendMessageBody {
    #[serde(default)]
    content: String,
    #[serde(default)]
    attachment_ids: Vec<String>,
}

async fn send_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<SendMessageBody>,
) -> AppResult<Response> {
    let claims = authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let conv = state
        .store
        .get_conversation(&id)
        .await?
        .ok_or(AppError::NotFound)?;
    if conv.mode == "configure" {
        require_scope(&claims, SCOPE_CONFIGURE)?;
    }
    if body.attachment_ids.len() > 10 {
        return Err(AppError::bad_request("at most 10 attachments per message"));
    }
    let content = body.content.trim().to_string();
    if content.is_empty() && body.attachment_ids.is_empty() {
        return Err(AppError::bad_request("message cannot be empty"));
    }
    if content.chars().count() > state.config.limits.max_message_chars {
        return Err(AppError::bad_request(format!(
            "message is too long (limit {} characters)",
            state.config.limits.max_message_chars
        )));
    }
    // Fail fast with an actionable error if no provider/model is configured.
    state
        .providers
        .resolve_display_model(conv.model.as_deref())
        .await?;
    state
        .store
        .validate_attachments(&id, &body.attachment_ids)
        .await?;
    // One active turn per conversation: parallel HTTP sends would race the
    // shared history and queue multiple agent loops.
    let turn_guard = state
        .agent
        .claim_turn(&id)
        .ok_or_else(|| AppError::conflict("a turn is already running in this conversation"))?;
    spawn_turn(
        state.agent.clone(),
        id,
        content,
        claims.sub,
        body.attachment_ids,
        turn_guard,
    );
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"status": "accepted"})),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
struct EventsQuery {
    after: Option<u64>,
}

async fn conversation_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<EventsQuery>,
) -> AppResult<Sse<SseStream>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    if state.store.get_conversation(&id).await?.is_none() {
        return Err(AppError::NotFound);
    }
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .or(query.after);
    let sub = state.events.subscribe(&id, last_event_id);
    let stream: SseStream = Box::pin(async_stream::stream! {
        for env in sub.replay {
            yield Ok(envelope_event(env));
        }
        let mut rx = sub.receiver;
        let mut last_seq = sub.last_seq;
        let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
        heartbeat.tick().await;
        loop {
            tokio::select! {
                msg = rx.recv() => {
                    match msg {
                        Ok(env) => {
                            if env.seq > last_seq {
                                last_seq = env.seq;
                                yield Ok(envelope_event(env));
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = heartbeat.tick() => {
                    yield Ok(Event::default().comment("heartbeat"));
                }
            }
        }
    });
    Ok(Sse::new(stream))
}

fn envelope_event(env: crate::events::EventEnvelope) -> Event {
    Event::default()
        .id(env.seq.to_string())
        .data(serde_json::to_string(&env).unwrap_or_default())
}

// ---------------------------------------------------------------------- plans

async fn get_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let plan = state.plans.get_plan(&id).await?.ok_or(AppError::NotFound)?;
    Ok(Json(serde_json::to_value(plan)?))
}

#[derive(Debug, Deserialize)]
struct PlanSecretsBody {
    secrets: HashMap<String, String>,
}

async fn set_plan_secrets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlanSecretsBody>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let missing = state.plans.set_plan_secrets(&id, body.secrets).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "plan.secrets_set", None, Some(&id), None, Some("stored"), &json!({}))
        .await;
    Ok(Json(json!({"missing": missing})))
}

#[derive(Debug, Deserialize, Default)]
struct ApproveBody {
    typed_confirmation: Option<String>,
}

async fn approve_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<ApproveBody>>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let typed = body.and_then(|b| b.0.typed_confirmation);
    let plan = state
        .plans
        .approve_and_execute(&id, &claims.sub, typed.as_deref())
        .await?;
    Ok(Json(serde_json::to_value(plan)?))
}

async fn reject_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let plan = state.plans.reject_plan(&id, &claims.sub).await?;
    Ok(Json(serde_json::to_value(plan)?))
}

async fn keep_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let plan = state.plans.keep_plan(&id, &claims.sub).await?;
    Ok(Json(serde_json::to_value(plan)?))
}

async fn rollback_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let plan = state.plans.rollback_plan(&id, &claims.sub).await?;
    Ok(Json(serde_json::to_value(plan)?))
}

async fn confirmation_phrase(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    Ok(Json(json!({
        "phrase": state.plans.expected_confirmation().await,
        "auto_revert_secs": state.config.limits.auto_revert_secs
    })))
}

// ------------------------------------------------------------------ providers

async fn list_providers(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let providers = state.providers.list_providers().await?;
    Ok(Json(json!({ "providers": providers })))
}

async fn create_provider(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateProviderInput>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let provider = state.providers.create_provider(input).await?;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "provider.created",
            None,
            None,
            None,
            Some(&provider.name),
            &json!({"provider_id": provider.id, "transport": provider.transport, "adapter": provider.adapter}),
        )
        .await;
    Ok(Json(json!({ "provider": provider })))
}

async fn delete_provider(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    state.providers.delete_provider(&id).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "provider.deleted", None, None, None, Some(&id), &json!({}))
        .await;
    Ok(Json(json!({"deleted": true})))
}

#[derive(Debug, Deserialize)]
struct EnableBody {
    enabled: bool,
}

async fn set_provider_enabled(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<EnableBody>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let provider = state.providers.set_enabled(&id, body.enabled).await?;
    Ok(Json(json!({ "provider": provider })))
}

async fn get_provider_templates(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    Ok(Json(json!({ "templates": provider_templates() })))
}

#[derive(Debug, Deserialize)]
struct CatalogQuery {
    provider: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

async fn get_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CatalogQuery>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);
    let models: Vec<CatalogModel> = state
        .catalog
        .list_models(query.provider.as_deref(), query.q.as_deref(), limit)?;
    Ok(Json(json!({
        "models": models,
        "summary": state.catalog.summary(),
        "templates": provider_templates()
    })))
}

async fn refresh_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let summary = state.catalog.refresh().await?;
    Ok(Json(serde_json::to_value(summary)?))
}

// ------------------------------------------------------------------ mcp

async fn list_mcp_servers(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let servers = state.mcp.list().await?;
    Ok(Json(json!({"servers": servers})))
}

async fn create_mcp_server(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateMcpServerInput>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let server = state.mcp.create(input).await?;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "mcp.server.created",
            None,
            None,
            None,
            Some(&server.name),
            &json!({"mcp_server_id": server.id, "has_token": server.has_token}),
        )
        .await;
    Ok(Json(json!({"server": server})))
}

async fn delete_mcp_server(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    state.mcp.delete(&id).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "mcp.server.deleted", None, None, None, Some(&id), &json!({}))
        .await;
    Ok(Json(json!({"deleted": true})))
}

async fn set_mcp_enabled(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<EnableBody>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let server = state.mcp.set_enabled(&id, body.enabled).await?;
    Ok(Json(json!({"server": server})))
}

async fn test_mcp_server(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let result = state
        .mcp
        .list_tools(Some(&id))
        .await
        .map_err(AppError::Upstream)?;
    Ok(Json(json!({"result": result})))
}

// ------------------------------------------------------------ skills & memory

async fn list_skills(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let skills = crate::skills::list(&state.store).await?;
    Ok(Json(json!({"skills": skills})))
}

async fn save_skill(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CustomSkillInput>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let skill = crate::skills::save(&state.store, input).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "skill.saved", None, None, None, Some(&skill.name), &json!({}))
        .await;
    Ok(Json(json!({"skill": skill})))
}

async fn delete_skill(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    crate::skills::delete(&state.store, &name).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "skill.deleted", None, None, None, Some(&name), &json!({}))
        .await;
    Ok(Json(json!({"deleted": true})))
}

async fn get_memory_config(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let settings = state.memory.load_settings().await?;
    let has_token = state.memory.has_token(&settings.provider).await;
    let items = state.memory.list_local(50).await?;
    Ok(Json(json!({
        "config": settings,
        "has_token": has_token,
        "items": items
    })))
}

async fn put_memory_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<UpdateMemoryConfig>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let settings = state.memory.update_config(input).await?;
    let has_token = state.memory.has_token(&settings.provider).await;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "memory.config_updated",
            None,
            None,
            None,
            Some(&settings.provider),
            &json!({"has_token": has_token, "auto_recall": settings.auto_recall}),
        )
        .await;
    Ok(Json(json!({"config": settings, "has_token": has_token})))
}

async fn delete_memory_item(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    state.memory.delete_local(&id).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "memory.deleted", None, None, None, Some(&id), &json!({}))
        .await;
    Ok(Json(json!({"deleted": true})))
}

#[derive(Debug, Deserialize)]
struct MemoryTestBody {
    query: String,
}

async fn test_memory(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MemoryTestBody>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let query = body.query.trim();
    if query.is_empty() || query.chars().count() > 1000 {
        return Err(AppError::bad_request("query is required (max 1000 chars)"));
    }
    let memories = state
        .memory
        .search_impl(query, 5)
        .await
        .map_err(AppError::Upstream)?;
    Ok(Json(json!({"memories": memories})))
}

async fn audio_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let config = state.audio.load_settings().await?;
    Ok(Json(json!({
        "stt_enabled": config.stt.enabled,
        "tts_enabled": config.tts.enabled
    })))
}

async fn get_audio_config(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let config = state.audio.load_settings().await?;
    Ok(Json(json!({
        "config": config,
        "has_stt_token": state.audio.has_token("stt").await,
        "has_tts_token": state.audio.has_token("tts").await
    })))
}

async fn put_audio_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<UpdateAudioConfig>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let config = state.audio.update_config(input).await?;
    let has_stt_token = state.audio.has_token("stt").await;
    let has_tts_token = state.audio.has_token("tts").await;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "audio.config_updated",
            None,
            None,
            None,
            Some(&format!(
                "stt={} tts={}",
                config.stt.enabled, config.tts.enabled
            )),
            &json!({"has_stt_token": has_stt_token, "has_tts_token": has_tts_token}),
        )
        .await;
    Ok(Json(json!({
        "config": config,
        "has_stt_token": has_stt_token,
        "has_tts_token": has_tts_token
    })))
}

#[derive(Debug, Deserialize)]
struct SttBody {
    data_base64: String,
    filename: Option<String>,
    mime: Option<String>,
    language: Option<String>,
}

async fn transcribe_audio(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SttBody>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let audio = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        body.data_base64.trim(),
    )
    .map_err(|_| AppError::bad_request("audio data is not valid base64"))?;
    if audio.is_empty() {
        return Err(AppError::bad_request("audio recording is empty"));
    }
    if audio.len() > state.config.limits.max_attachment_bytes {
        return Err(AppError::bad_request(format!(
            "audio recording is too large (max {} bytes)",
            state.config.limits.max_attachment_bytes
        )));
    }
    let filename = body.filename.as_deref().unwrap_or("recording.webm");
    let mime = body.mime.as_deref().unwrap_or("audio/webm");
    let text = state
        .audio
        .transcribe(&audio, filename, mime, body.language.as_deref())
        .await
        .map_err(AppError::Upstream)?;
    Ok(Json(json!({"text": text})))
}

#[derive(Debug, Deserialize)]
struct TtsBody {
    text: String,
    voice: Option<String>,
}

async fn synthesize_audio(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TtsBody>,
) -> AppResult<Response> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let (bytes, mime) = state
        .audio
        .synthesize(&body.text, body.voice.as_deref())
        .await
        .map_err(AppError::Upstream)?;
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let h = response.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&mime) {
        h.insert(CONTENT_TYPE, v);
    }
    h.insert(CONTENT_DISPOSITION, HeaderValue::from_static("inline; filename=\"speech\""));
    h.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    h.insert(HeaderName::from_static("x-content-type-options"), HeaderValue::from_static("nosniff"));
    Ok(response)
}

async fn get_oauth_connectors(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    Ok(Json(json!({ "connectors": available_connectors() })))
}

#[derive(Debug, Deserialize)]
struct JevTestBody {
    state: Option<Value>,
    instructions: String,
}

async fn test_jev(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<JevTestBody>,
) -> AppResult<Json<Value>> {
    let _claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let instructions = body.instructions.trim();
    if instructions.is_empty() || instructions.chars().count() > 4000 {
        return Err(AppError::bad_request("instructions is required (max 4000 characters)"));
    }
    if body
        .state
        .as_ref()
        .map(|v| v.to_string().len() > 32_768)
        .unwrap_or(false)
    {
        return Err(AppError::bad_request("state is too large (max 32 KiB)"));
    }
    let providers = state.store.list_providers().await?;
    let row = providers
        .into_iter()
        .find(|p| p.enabled != 0 && p.transport == "jev")
        .ok_or_else(|| AppError::bad_request("add and enable a Jev provider in Settings first"))?;
    let client = crate::providers::jev::JevClient::from_provider(
        &row,
        &state.secrets,
        &state.config.network,
    )
    .map_err(AppError::bad_request)?;
    let eval_state = body
        .state
        .unwrap_or_else(|| json!({ "text": instructions }));
    let started = std::time::Instant::now();
    let probability = client
        .ask_noul(&eval_state, instructions)
        .await
        .map_err(AppError::Upstream)?;
    let latency_ms = started.elapsed().as_millis();
    Ok(Json(json!({
        "probability": probability,
        "latency_ms": latency_ms,
        "model": client.model(),
        "base_url": client.base_url()
    })))
}

// --------------------------------------------------------------- settings/notes

async fn list_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let settings = state.store.list_settings().await?;
    let settings_json: Vec<Value> = settings
        .into_iter()
        .map(|(k, v)| json!({"key": k, "value": v}))
        .collect();
    let notes = state.store.list_notes().await?;
    Ok(Json(json!({
        "settings": settings_json,
        "notes": notes,
        "version": env!("CARGO_PKG_VERSION")
    })))
}

#[derive(Debug, Deserialize)]
struct SettingBody {
    value: Value,
}

async fn put_setting(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Json(body): Json<SettingBody>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    if key.is_empty()
        || key.len() > 64
        || !key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
    {
        return Err(AppError::bad_request("invalid setting key"));
    }
    let encoded = body.value.to_string();
    if encoded.len() > 65_536 {
        return Err(AppError::bad_request("setting value is too large"));
    }
    state.store.set_setting(&key, &body.value).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "setting.updated", None, None, None, Some(&key), &json!({}))
        .await;
    Ok(Json(json!({"key": key, "value": body.value})))
}

async fn list_notes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let notes = state.store.list_notes().await?;
    Ok(Json(json!({ "notes": notes })))
}

#[derive(Debug, Deserialize)]
struct NoteBody {
    content: String,
}

async fn add_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<NoteBody>,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let content = body.content.trim();
    if content.is_empty() {
        return Err(AppError::bad_request("note content cannot be empty"));
    }
    if content.chars().count() > 2000 {
        return Err(AppError::bad_request("note is too long (max 2000 characters)"));
    }
    let note = state.store.add_note(content).await?;
    let _ = state
        .store
        .insert_audit(&claims.sub, "note.added", None, None, None, Some("note"), &json!({"note_id": note.id}))
        .await;
    Ok(Json(json!({ "note": note })))
}

async fn delete_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    state.store.delete_note(&id).await?;
    Ok(Json(json!({"deleted": true})))
}

// ------------------------------------------------------------------ audit/artifacts

#[derive(Debug, Deserialize)]
struct AuditQuery {
    limit: Option<i64>,
}

async fn list_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditQuery>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let rows = state.store.list_audit(query.limit.unwrap_or(200)).await?;
    let views: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let metadata: Value =
                serde_json::from_str(&row.metadata_json).unwrap_or_else(|_| json!({}));
            json!({
                "id": row.id,
                "ts": row.ts,
                "actor": row.actor,
                "action": row.action,
                "tool_name": row.tool_name,
                "plan_id": row.plan_id,
                "args_hash": row.args_hash,
                "result_summary": row.result_summary,
                "metadata": metadata
            })
        })
        .collect();
    Ok(Json(json!({ "audit": views })))
}

// --------------------------------------------------------------- maintenance

async fn maintenance_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let stats = crate::retention::storage_stats(&state.store).await?;
    let settings = crate::retention::load(&state.store).await;
    Ok(Json(json!({
        "stats": stats,
        "settings": settings
    })))
}

async fn maintenance_prune(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let claims = authenticate(&state, &headers, Some(SCOPE_CONFIGURE))?;
    let settings = crate::retention::load(&state.store).await;
    let report = crate::retention::prune(&state.store, &settings).await?;
    let _ = state
        .store
        .insert_audit(
            &claims.sub,
            "maintenance.pruned",
            None,
            None,
            None,
            Some(&format!("{} rows", report.total_deleted())),
            &json!({}),
        )
        .await;
    Ok(Json(json!({"report": report})))
}

async fn get_artifact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    authenticate(&state, &headers, Some(SCOPE_ASK))?;
    let artifact = state
        .store
        .get_artifact(&id)
        .await?
        .ok_or(AppError::NotFound)?;
    let spec: Value = serde_json::from_str(&artifact.spec_json).unwrap_or_else(|_| json!({}));
    Ok(Json(json!({
        "id": artifact.id,
        "conversation_id": artifact.conversation_id,
        "message_id": artifact.message_id,
        "kind": artifact.kind,
        "title": artifact.title,
        "spec": spec,
        "created_at": artifact.created_at
    })))
}

// --------------------------------------------------------------------- internal

#[derive(Debug, Deserialize)]
struct MintRequest {
    #[serde(alias = "user")]
    sub: Option<String>,
    #[serde(alias = "user_name")]
    username: Option<String>,
    scopes: Option<Vec<String>>,
    ttl_secs: Option<u64>,
}

async fn mint_token(
    State(state): State<AppState>,
    Json(body): Json<MintRequest>,
) -> AppResult<Json<Value>> {
    let user = body.sub.or(body.username).unwrap_or_default();
    let user = user.trim();
    if user.is_empty() || user.len() > 128 {
        return Err(AppError::bad_request("user is required (1-128 chars)"));
    }
    let scopes: Vec<String> = body
        .scopes
        .unwrap_or_else(|| vec![SCOPE_ASK.to_string()])
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if scopes.is_empty() {
        return Err(AppError::bad_request("at least one scope is required"));
    }
    for scope in &scopes {
        if scope != SCOPE_ASK && scope != SCOPE_CONFIGURE {
            return Err(AppError::bad_request(format!("unknown scope '{scope}'")));
        }
    }
    let ttl = body
        .ttl_secs
        .unwrap_or(state.signer.ttl_secs())
        .clamp(60, 86_400);
    let token = state
        .signer
        .mint_with_ttl(user, scopes.clone(), ttl)
        .map_err(AppError::internal)?;
    Ok(Json(json!({
        "token": token,
        "user": user,
        "scopes": scopes,
        "ttl_secs": ttl
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn public_health_is_stable_shape() {
        let Json(value) = public_health().await;
        assert_eq!(value["ok"], true);
        assert_eq!(value["service"], "routerchat");
        assert!(value["version"].is_string());
    }
}
