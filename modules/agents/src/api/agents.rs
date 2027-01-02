//! Agents: their configuration, webhook keys and runs.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use una_admin::{audit_in, require_admin, require_admin_change};
use una_core::{Error, FieldError, Id, Page, PageRequest, Result};
use una_identity::Viewer;
use una_kernel::digest::hex;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query};
use una_kernel::{AppState, Enqueue};
use utoipa::ToSchema;

use crate::run::Trigger;
use crate::{EventAgents, RunAgent, announce, tools};

#[derive(Debug, Serialize, ToSchema)]
pub struct AgentInfo {
    pub id: Id,
    pub name: String,
    pub description: String,
    pub provider_id: Id,
    /// The profile it acts as.
    pub profile_id: Id,
    pub instructions: String,
    pub trigger: Trigger,
    pub event_type: Option<String>,
    pub schedule: Option<String>,
    pub has_webhook_key: bool,
    pub tools: Vec<String>,
    pub chat_roles: Vec<String>,
    pub max_turns: i32,
    pub max_input_chars: i32,
    pub max_steps: i32,
    pub active: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewAgent {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub provider_id: Id,
    #[serde(default)]
    pub instructions: String,
    #[serde(default = "chat_trigger")]
    #[schema(default = "chat")]
    pub trigger: Trigger,
    pub event_type: Option<String>,
    pub schedule: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default = "members")]
    pub chat_roles: Vec<String>,
    #[serde(default = "thirty")]
    #[schema(default = 30)]
    pub max_turns: i32,
    #[serde(default = "four_thousand")]
    #[schema(default = 4000)]
    pub max_input_chars: i32,
    #[serde(default = "eight")]
    #[schema(default = 8)]
    pub max_steps: i32,
    /// New agents start off until an admin turns them on.
    #[serde(default)]
    pub active: bool,
}

fn chat_trigger() -> Trigger {
    Trigger::Chat
}
fn members() -> Vec<String> {
    vec![una_kernel::roles::MEMBER.to_owned()]
}
fn thirty() -> i32 {
    30
}
fn four_thousand() -> i32 {
    4000
}
fn eight() -> i32 {
    8
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct AgentChanges {
    pub name: Option<String>,
    pub description: Option<String>,
    pub provider_id: Option<Id>,
    pub instructions: Option<String>,
    pub trigger: Option<Trigger>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub event_type: Option<Option<String>>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub schedule: Option<Option<String>>,
    pub tools: Option<Vec<String>>,
    pub chat_roles: Option<Vec<String>>,
    pub max_turns: Option<i32>,
    pub max_input_chars: Option<i32>,
    pub max_steps: Option<i32>,
    pub active: Option<bool>,
}

struct Config {
    name: String,
    description: String,
    provider_id: Id,
    instructions: String,
    trigger: Trigger,
    event_type: Option<String>,
    schedule: Option<String>,
    tools: Vec<String>,
    chat_roles: Vec<String>,
    max_turns: i32,
    max_input_chars: i32,
    max_steps: i32,
}

/// The name, description and instructions are within their lengths.
fn check_text(c: &Config, errors: &mut Vec<FieldError>) {
    if c.name.trim().is_empty() || c.name.chars().count() > 100 {
        errors.push(FieldError::new(
            "name",
            "invalid_name",
            "Use 1 to 100 characters.",
        ));
    }
    if c.description.chars().count() > 1000 {
        errors.push(FieldError::new(
            "description",
            "too_long",
            "Use at most 1000 characters.",
        ));
    }
    if c.instructions.chars().count() > 20_000 {
        errors.push(FieldError::new(
            "instructions",
            "too_long",
            "Use at most 20,000 characters.",
        ));
    }
}

/// An event trigger names an event, and a schedule is a cron expression.
fn check_trigger(c: &Config, errors: &mut Vec<FieldError>) {
    let event_ok = |e: &str| {
        e.len() <= 100
            && e.contains('.')
            && e.bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'.')
    };
    match c.trigger {
        Trigger::Event if !c.event_type.as_deref().is_some_and(event_ok) => {
            errors.push(FieldError::new(
                "event_type",
                "invalid_event",
                "Name an event, such as content.item_published, or one kind of it: content.item_published.post.",
            ));
        }
        Trigger::Schedule
            if !c
                .schedule
                .as_deref()
                .is_some_and(|s| s.parse::<cron::Schedule>().is_ok()) =>
        {
            errors.push(FieldError::new(
                "schedule",
                "invalid_schedule",
                "Use six cron fields, seconds first: 0 0 9 * * *.",
            ));
        }
        _ => {}
    }
}

async fn check_agent(state: &AppState, c: &Config) -> Result<()> {
    let mut errors = Vec::new();
    check_text(c, &mut errors);
    check_trigger(c, &mut errors);
    if let Some(tool) = c.tools.iter().find(|t| !tools::exists(state, t)) {
        errors.push(FieldError::new(
            "tools",
            "unknown_tool",
            format!("There's no tool called {tool}."),
        ));
    }
    if c.tools.len() > 20 || c.chat_roles.len() > 20 {
        errors.push(FieldError::new("tools", "too_many", "At most 20."));
    }
    if !(1..=500).contains(&c.max_turns)
        || !(100..=100_000).contains(&c.max_input_chars)
        || !(1..=50).contains(&c.max_steps)
    {
        errors.push(FieldError::new(
            "max_turns",
            "out_of_range",
            "A limit is out of range.",
        ));
    }
    let provider = sqlx::query_scalar!(
        "SELECT 1 AS \"one!\" FROM agent_providers WHERE id = $1",
        c.provider_id.get()
    )
    .fetch_optional(state.db().rw())
    .await?;
    if provider.is_none() {
        errors.push(FieldError::new(
            "provider_id",
            "unknown_provider",
            "Choose a provider.",
        ));
    }
    let known = sqlx::query_scalar!(
        "SELECT count(*) AS \"n!\" FROM roles WHERE key = ANY($1)",
        &c.chat_roles
    )
    .fetch_one(state.db().rw())
    .await?;
    if known != c.chat_roles.len() as i64 {
        errors.push(FieldError::new(
            "chat_roles",
            "unknown_role",
            "Choose the site's roles.",
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Invalid(errors))
    }
}

async fn agent_info(state: &AppState, id: Id) -> Result<AgentInfo> {
    sqlx::query_as!(
        AgentInfo,
        r#"SELECT id AS "id: Id", name, description, provider_id AS "provider_id: Id", profile_id AS "profile_id: Id",
                  instructions, trigger AS "trigger: Trigger", event_type, schedule,
                  webhook_key_hash IS NOT NULL AS "has_webhook_key!", tools, chat_roles, max_turns, max_input_chars,
                  max_steps, active, last_run_at, created_at
           FROM agents WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("agent"))
}

/// Every agent.
#[utoipa::path(get, path = "/admin/agents", tag = "agents", operation_id = "listAgents", extensions(("x-una-permission" = json!(["studio.configuration"]))), responses((status = 200, body = Vec<AgentInfo>)))]
pub(super) async fn list_agents(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<AgentInfo>>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    Ok(Json(
        sqlx::query_as!(
            AgentInfo,
            r#"SELECT id AS "id: Id", name, description, provider_id AS "provider_id: Id", profile_id AS "profile_id: Id",
                      instructions, trigger AS "trigger: Trigger", event_type, schedule,
                      webhook_key_hash IS NOT NULL AS "has_webhook_key!", tools, chat_roles, max_turns, max_input_chars,
                      max_steps, active, last_run_at, created_at
               FROM agents ORDER BY name LIMIT 500"#
        )
        .fetch_all(state.db().ro())
        .await?,
    ))
}

/// Adds an agent with a profile of its own to act as.
#[utoipa::path(
    post, path = "/admin/agents", tag = "agents", operation_id = "createAgent", extensions(("x-una-permission" = json!(["studio.configuration"]))), request_body = NewAgent,
    responses((status = 201, body = AgentInfo), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn create_agent(
    State(state): State<AppState>,
    Ext(event_agents): Ext<EventAgents>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewAgent>,
) -> ApiResult<(StatusCode, Json<AgentInfo>)> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let config = Config {
        name: input.name.trim().to_owned(),
        description: input.description,
        provider_id: input.provider_id,
        instructions: input.instructions,
        trigger: input.trigger,
        event_type: input.event_type,
        schedule: input.schedule,
        tools: input.tools,
        chat_roles: input.chat_roles,
        max_turns: input.max_turns,
        max_input_chars: input.max_input_chars,
        max_steps: input.max_steps,
    };
    check_agent(&state, &config).await?;
    let service =
        una_identity::create_service_profile(&state, viewer.workspace_id, &config.name).await?;
    let token = una_identity::seal_secret(&state, service.token.as_bytes())?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO agents (id, name, description, provider_id, profile_id, session_token, instructions, trigger,
                             event_type, schedule, tools, chat_roles, max_turns, max_input_chars, max_steps, active)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        id.get(),
        config.name,
        config.description,
        config.provider_id.get(),
        service.profile_id.get(),
        token,
        config.instructions,
        config.trigger as Trigger,
        config.event_type,
        config.schedule,
        &config.tools,
        &config.chat_roles,
        config.max_turns,
        config.max_input_chars,
        config.max_steps,
        input.active,
    )
    .execute(&mut *tx)
    .await?;
    announce(&mut tx).await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.create",
        &id.to_string(),
        json!({ "name": config.name, "trigger": config.trigger }),
    )
    .await?;
    tx.commit().await?;
    // Other nodes hear the announcement; this one reloads now.
    event_agents.reload(&state).await?;
    Ok((StatusCode::CREATED, Json(agent_info(&state, id).await?)))
}

#[utoipa::path(
    patch, path = "/admin/agents/{id}", tag = "agents", operation_id = "updateAgent", extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)), request_body = AgentChanges,
    responses((status = 200, body = AgentInfo), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn update_agent(
    State(state): State<AppState>,
    Ext(event_agents): Ext<EventAgents>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<AgentChanges>,
) -> ApiResult<Json<AgentInfo>> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let current = agent_info(&state, id).await?;
    let config = Config {
        name: changes
            .name
            .clone()
            .map(|n| n.trim().to_owned())
            .unwrap_or(current.name.clone()),
        description: changes.description.clone().unwrap_or(current.description),
        provider_id: changes.provider_id.unwrap_or(current.provider_id),
        instructions: changes.instructions.clone().unwrap_or(current.instructions),
        trigger: changes.trigger.unwrap_or(current.trigger),
        event_type: changes.event_type.clone().unwrap_or(current.event_type),
        schedule: changes.schedule.clone().unwrap_or(current.schedule),
        tools: changes.tools.clone().unwrap_or(current.tools),
        chat_roles: changes.chat_roles.clone().unwrap_or(current.chat_roles),
        max_turns: changes.max_turns.unwrap_or(current.max_turns),
        max_input_chars: changes.max_input_chars.unwrap_or(current.max_input_chars),
        max_steps: changes.max_steps.unwrap_or(current.max_steps),
    };
    check_agent(&state, &config).await?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE agents SET name = $2, description = $3, provider_id = $4, instructions = $5, trigger = $6,
                event_type = $7, schedule = $8, tools = $9, chat_roles = $10, max_turns = $11, max_input_chars = $12,
                max_steps = $13, active = $14, updated_at = now()
         WHERE id = $1",
        id.get(),
        config.name,
        config.description,
        config.provider_id.get(),
        config.instructions,
        config.trigger as Trigger,
        config.event_type,
        config.schedule,
        &config.tools,
        &config.chat_roles,
        config.max_turns,
        config.max_input_chars,
        config.max_steps,
        changes.active.unwrap_or(current.active),
    )
    .execute(&mut *tx)
    .await?;
    announce(&mut tx).await?;
    let details = json!({ "name": changes.name, "trigger": changes.trigger, "tools": changes.tools, "active": changes.active, "instructions_changed": changes.instructions.is_some() });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.update",
        &id.to_string(),
        details,
    )
    .await?;
    tx.commit().await?;
    // Other nodes hear the announcement; this one reloads now.
    event_agents.reload(&state).await?;
    if config.name != current.name {
        una_identity::rename_service_profile(&state, current.profile_id, &config.name).await?;
    }
    Ok(Json(agent_info(&state, id).await?))
}

/// Deletes an agent, its conversations and its profile's sessions.
#[utoipa::path(delete, path = "/admin/agents/{id}", tag = "agents", operation_id = "deleteAgent", extensions(("x-una-permission" = json!(["studio.configuration"]))), params(("id" = Id, Path)), responses((status = 204)))]
pub(super) async fn delete_agent(
    State(state): State<AppState>,
    Ext(event_agents): Ext<EventAgents>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let agent = agent_info(&state, id).await?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!("DELETE FROM agents WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    announce(&mut tx).await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.delete",
        &id.to_string(),
        json!({ "name": agent.name }),
    )
    .await?;
    tx.commit().await?;
    // Other nodes hear the announcement; this one reloads now.
    event_agents.reload(&state).await?;
    una_identity::delete_service_profile(&state, agent.profile_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookKey {
    /// Shown once. Callers send it as `Authorization: Bearer <key>`.
    pub key: String,
    pub url: String,
}

/// Issues a new webhook key, replacing the last one.
#[utoipa::path(post, path = "/admin/agents/{id}/webhook-key", tag = "agents", operation_id = "issueAgentWebhookKey", extensions(("x-una-permission" = json!(["studio.configuration"])), ("x-una-secret" = json!(true))), params(("id" = Id, Path)), responses((status = 200, body = WebhookKey)))]
pub(super) async fn webhook_key(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<WebhookKey>> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    agent_info(&state, id).await?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Internal(anyhow::anyhow!("{e}")))?;
    let key = hex(&bytes);
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE agents SET webhook_key_hash = $2 WHERE id = $1",
        id.get(),
        Sha256::digest(key.as_bytes()).to_vec(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.webhook_key",
        &id.to_string(),
        json!({}),
    )
    .await?;
    tx.commit().await?;
    let base = state
        .config()
        .http
        .public_url
        .trim_end_matches('/')
        .to_owned();
    Ok(Json(WebhookKey {
        key,
        url: format!("{base}/api/v1/agents/{id}/webhook"),
    }))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default)]
pub struct RunRequest {
    /// What the agent hears; empty: "Do your task now."
    pub input: String,
}

/// Runs an agent now, in the background, as its trigger would; for trying it out.
#[utoipa::path(
    post, path = "/admin/agents/{id}/run", tag = "agents", operation_id = "runAgent", extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)), request_body = RunRequest, responses((status = 202), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn run_now(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<RunRequest>,
) -> ApiResult<StatusCode> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    crate::governance::ensure_not_stopped(&state)?;
    let agent = agent_info(&state, id).await?;
    let input = if request.input.trim().is_empty() {
        "Do your task now.".to_owned()
    } else {
        request.input.chars().take(20_000).collect()
    };
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&RunAgent {
        agent_id: agent.id,
        trigger: agent.trigger,
        input,
    })
    .map_err(Error::Internal)?
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RunInfo {
    pub id: Id,
    pub trigger: Trigger,
    /// `running`, `done` or `failed`.
    pub status: String,
    pub input: String,
    pub output: String,
    /// The tools it called, in order, and whether each succeeded.
    pub tool_calls: Value,
    pub error: Option<String>,
    pub input_tokens: i32,
    pub output_tokens: i32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Cursor(pub(super) Id);

/// What an agent did, newest first.
#[utoipa::path(get, path = "/admin/agents/{id}/runs", tag = "agents", operation_id = "listAgentRuns", extensions(("x-una-permission" = json!(["studio.configuration"]))), params(("id" = Id, Path), PageRequest), responses((status = 200, body = Page<RunInfo>)))]
pub(super) async fn agent_runs(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<RunInfo>>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let before = request.after::<Cursor>()?.map_or(i64::MAX, |c| c.0.get());
    let rows = sqlx::query_as!(
        RunInfo,
        r#"SELECT id AS "id: Id", trigger AS "trigger: Trigger", status::text AS "status!", input, output, tool_calls,
                  error, input_tokens, output_tokens, started_at, finished_at
           FROM agent_runs WHERE agent_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3"#,
        id.get(),
        before,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |r: &RunInfo| Cursor(r.id),
    )))
}
