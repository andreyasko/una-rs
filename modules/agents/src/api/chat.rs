//! Members' chats with agents, and the webhook that triggers one.

use std::convert::Infallible;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::response::sse::{Event, KeepAlive, Sse};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use una_acl::Acl;
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query};
use una_kernel::{AppState, Enqueue};
use utoipa::ToSchema;

use super::agents::Cursor;
use crate::run::{self, Progress, Trigger};
use crate::{RunAgent, permissions};

#[derive(Debug, Serialize, ToSchema)]
pub struct ChatAgent {
    pub id: Id,
    pub name: String,
    pub description: String,
    pub profile_id: Id,
    pub max_input_chars: i32,
}

/// The agents the viewer may chat with.
#[utoipa::path(get, path = "/agents", tag = "agents", operation_id = "listChatAgents", responses((status = 200, body = Vec<ChatAgent>)))]
pub(super) async fn chat_agents(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ChatAgent>>> {
    let roles: Vec<String> = viewer.roles.iter().map(str::to_owned).collect();
    Ok(Json(
        sqlx::query_as!(
            ChatAgent,
            r#"SELECT a.id AS "id: Id", a.name, a.description, a.profile_id AS "profile_id: Id", a.max_input_chars
               FROM agents a JOIN agent_providers p ON p.id = a.provider_id
               WHERE a.active AND p.active AND a.trigger = 'chat' AND (a.chat_roles && $1 OR $2)
                 AND EXISTS (SELECT 1 FROM profiles w WHERE w.id = a.profile_id AND w.workspace_id = $3
                               AND ($4::bigint IS NULL OR workspace_guest_sees($4, w.id)))
               ORDER BY a.name LIMIT 100"#,
            &roles,
            acl.allows(&viewer.roles, permissions::CHAT_ANY),
            viewer.workspace_id.get(),
            viewer.place().guest.map(Id::get),
        )
        .fetch_all(state.db().ro())
        .await?,
    ))
}

/// One agent the viewer may chat with, for the chat block.
#[utoipa::path(get, path = "/agents/{id}", tag = "agents", operation_id = "getChatAgent", params(("id" = Id, Path)), responses((status = 200, body = ChatAgent), (status = 404, body = Problem, content_type = "application/problem+json")))]
pub(super) async fn chat_agent(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<ChatAgent>> {
    chattable(&state, &viewer, id).await?;
    Ok(Json(
        sqlx::query_as!(
            ChatAgent,
            r#"SELECT id AS "id: Id", name, description, profile_id AS "profile_id: Id", max_input_chars FROM agents WHERE id = $1"#,
            id.get(),
        )
        .fetch_one(state.db().ro())
        .await?,
    ))
}

/// The chat agent `id`, if the viewer may chat with it.
async fn chattable(state: &AppState, viewer: &Viewer, id: Id) -> Result<(i32, i32)> {
    let roles: Vec<String> = viewer.roles.iter().map(str::to_owned).collect();
    let row = sqlx::query!(
        "SELECT a.max_turns, a.max_input_chars FROM agents a JOIN agent_providers p ON p.id = a.provider_id
         WHERE a.id = $1 AND a.active AND p.active AND a.trigger = 'chat' AND (a.chat_roles && $2 OR $3)
           AND EXISTS (SELECT 1 FROM profiles w WHERE w.id = a.profile_id AND w.workspace_id = $4
                         AND ($5::bigint IS NULL OR workspace_guest_sees($5, w.id)))",
        id.get(),
        &roles,
        state.ext::<Acl>().allows(&viewer.roles, permissions::CHAT_ANY),
        viewer.workspace_id.get(),
        viewer.place().guest.map(Id::get),
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("agent"))?;
    Ok((row.max_turns, row.max_input_chars))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ThreadInfo {
    pub id: Id,
    pub title: String,
    pub turns: i32,
    pub updated_at: DateTime<Utc>,
}

/// The viewer's conversations with an agent, newest first.
#[utoipa::path(get, path = "/agents/{id}/threads", tag = "agents", operation_id = "listMyAgentThreads", params(("id" = Id, Path), PageRequest), responses((status = 200, body = Page<ThreadInfo>)))]
pub(super) async fn my_threads(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<ThreadInfo>>> {
    chattable(&state, &viewer, id).await?;
    let before = request.after::<Cursor>()?.map_or(i64::MAX, |c| c.0.get());
    let rows = sqlx::query_as!(
        ThreadInfo,
        r#"SELECT id AS "id: Id", title, turns, updated_at FROM agent_threads
           WHERE agent_id = $1 AND account_id = $2 AND id < $3 ORDER BY id DESC LIMIT $4"#,
        id.get(),
        viewer.account_id.get(),
        before,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |t: &ThreadInfo| Cursor(t.id),
    )))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChatMessage {
    /// `user` or `assistant`.
    pub role: String,
    pub text: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ThreadView {
    pub id: Id,
    pub title: String,
    pub messages: Vec<ChatMessage>,
}

/// One of the viewer's conversations, as text.
#[utoipa::path(get, path = "/agents/{id}/threads/{thread}", tag = "agents", operation_id = "getMyAgentThread", params(("id" = Id, Path), ("thread" = Id, Path)), responses((status = 200, body = ThreadView), (status = 404, body = Problem, content_type = "application/problem+json")))]
pub(super) async fn my_thread(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, thread)): Path<(Id, Id)>,
) -> ApiResult<Json<ThreadView>> {
    chattable(&state, &viewer, id).await?;
    let title = sqlx::query_scalar!(
        "SELECT title FROM agent_threads WHERE id = $1 AND agent_id = $2 AND account_id = $3",
        thread.get(),
        id.get(),
        viewer.account_id.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("thread"))?;
    let rows = sqlx::query!(
        "SELECT role, content, created_at FROM agent_messages WHERE thread_id = $1 ORDER BY id LIMIT 1000",
        thread.get()
    )
    .fetch_all(state.db().ro())
    .await?;
    let messages = rows
        .into_iter()
        .filter_map(|row| {
            Some(ChatMessage {
                text: crate::provider::turn_text(row.content)?,
                role: row.role,
                created_at: row.created_at,
            })
        })
        .collect();
    Ok(Json(ThreadView {
        id: thread,
        title,
        messages,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChatRequest {
    pub message: String,
    /// Continue this conversation; absent: start one.
    pub thread_id: Option<Id>,
}

fn event(value: Value) -> std::result::Result<Event, Infallible> {
    Ok(Event::default().data(value.to_string()))
}

/// Says something to an agent; its answer streams back as AG-UI events
/// (`RUN_STARTED`, `TEXT_MESSAGE_START`, `TEXT_MESSAGE_CONTENT`,
/// `TEXT_MESSAGE_END`, `RUN_FINISHED` or `RUN_ERROR`) over server-sent events.
#[utoipa::path(
    post, path = "/agents/{id}/chat", tag = "agents", operation_id = "chatWithAgent",
    params(("id" = Id, Path)), request_body = ChatRequest,
    responses(
        (status = 200, description = "AG-UI events as server-sent events.", content_type = "text/event-stream"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`thread_full`.", body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(super) async fn chat(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<ChatRequest>,
) -> ApiResult<axum::response::Response> {
    let (max_turns, max_chars) = chattable(&state, &viewer, id).await?;
    crate::governance::ensure_not_stopped(&state)?;
    let message = request.message.trim().to_owned();
    if message.is_empty() || message.chars().count() > max_chars as usize {
        return Err(Error::invalid(
            "message",
            "invalid_message",
            format!("Write 1 to {max_chars} characters."),
        )
        .into());
    }
    // It is kept once the answer has begun, too late to refuse it.
    if message.contains('\0') {
        return Err(Error::invalid(
            "message",
            "invalid_characters",
            "Text can't have a NUL character.",
        )
        .into());
    }
    acl.consume(
        state.db(),
        viewer.account_id,
        &viewer.roles,
        permissions::CHAT,
    )
    .await?;
    let thread = chat_thread(&state, &viewer, id, request.thread_id, max_turns).await?;
    let agent = run::load(&state, id)
        .await?
        .ok_or(Error::not_found("agent"))?;

    let message_id = state.new_id()?.to_string();
    let (sender, receiver) = mpsc::channel::<Value>(64);
    let thread_id = thread.to_string();
    let worker = state.clone();
    tokio::spawn(answer(worker, agent, thread, message, message_id, sender));
    let first = json!({ "type": "RUN_STARTED", "threadId": thread_id });
    let rest = futures::stream::unfold(receiver, |mut r| async move {
        let value = r.recv().await?;
        Some((event(value), r))
    });
    let stream = futures::stream::once(async move { event(first) }).chain(rest);
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

/// The thread a message goes on: the one named, while it has turns left,
/// or a new one.
async fn chat_thread(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
    thread_id: Option<Id>,
    max_turns: i32,
) -> Result<Id> {
    Ok(match thread_id {
        Some(thread) => {
            let turns = sqlx::query_scalar!(
                "SELECT turns FROM agent_threads WHERE id = $1 AND agent_id = $2 AND account_id = $3",
                thread.get(),
                id.get(),
                viewer.account_id.get(),
            )
            .fetch_optional(state.db().rw())
            .await?
            .ok_or(Error::not_found("thread"))?;
            if turns >= max_turns {
                return Err(Error::conflict("thread_full"));
            }
            thread
        }
        None => run::new_thread(state, id, Some(viewer.account_id)).await?,
    })
}

/// Runs the agent on `message`, sending its progress and how it ended as
/// AG-UI events.
async fn answer(
    worker: AppState,
    agent: run::Agent,
    thread: Id,
    message: String,
    message_id: String,
    sender: mpsc::Sender<Value>,
) {
    let (progress, mut heard) = mpsc::channel::<Progress>(256);
    let forward = sender.clone();
    let id = message_id.clone();
    let relay = tokio::spawn(async move {
        let _ = forward
            .send(json!({ "type": "TEXT_MESSAGE_START", "messageId": id, "role": "assistant" }))
            .await;
        while let Some(p) = heard.recv().await {
            let event = match p {
                Progress::Text(delta) => {
                    json!({ "type": "TEXT_MESSAGE_CONTENT", "messageId": id, "delta": delta })
                }
                Progress::Tool(name) => {
                    json!({ "type": "CUSTOM", "name": "tool", "value": name })
                }
            };
            if forward.send(event).await.is_err() {
                break;
            }
        }
        let _ = forward
            .send(json!({ "type": "TEXT_MESSAGE_END", "messageId": id }))
            .await;
    });
    let result = run::run(
        &worker,
        &agent,
        thread,
        Trigger::Chat,
        &message,
        Some(progress),
    )
    .await;
    let _ = relay.await;
    let last = match result {
        Ok(outcome) => {
            json!({ "type": "RUN_FINISHED", "threadId": thread.to_string(), "runId": outcome.run_id.to_string() })
        }
        Err(e) => {
            tracing::warn!(agent = %agent.id, error = %e, "agent chat failed");
            json!({ "type": "RUN_ERROR", "message": "The agent couldn't answer. Try again later.", "code": "agent_failed" })
        }
    };
    let _ = sender.send(last).await;
}

/// Sets off a webhook agent. The caller sends the agent's key as a bearer
/// token; the JSON body is what the agent hears. Runs in the background.
#[utoipa::path(
    post, path = "/agents/{id}/webhook", tag = "agents", operation_id = "callAgentWebhook",
    security(("agentKey" = [])),
    params(("id" = Id, Path)), request_body = Value,
    responses((status = 202), (status = 401, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Id>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let stored = sqlx::query_scalar!(
        "SELECT webhook_key_hash FROM agents WHERE id = $1 AND active AND trigger = 'webhook'",
        id.get()
    )
    .fetch_optional(state.db().rw())
    .await?
    .flatten();
    let hash = Sha256::digest(presented.as_bytes());
    let matches =
        stored.is_some_and(|stored| subtle::ConstantTimeEq::ct_eq(&stored[..], &hash[..]).into());
    if presented.is_empty() || !matches {
        return Err(Error::unauthenticated_because("invalid_token").into());
    }
    crate::governance::ensure_not_stopped(&state)?;
    let text = serde_json::to_string_pretty(&body).unwrap_or_default();
    let input = format!(
        "A webhook was called with:\n\n```json\n{}\n```",
        text.chars().take(20_000).collect::<String>()
    );
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&RunAgent {
        agent_id: id,
        trigger: Trigger::Webhook,
        input,
    })
    .map_err(Error::Internal)?
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}
