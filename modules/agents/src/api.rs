use std::convert::Infallible;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::response::sse::{Event, KeepAlive, Sse};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use una_acl::Acl;
use una_admin::{audit, require_admin, require_admin_change};
use una_core::{Error, FieldError, Id, Page, PageRequest, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query};
use una_kernel::{AppState, Enqueue};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::provider::{ProviderKind, check_url, text_of};
use crate::run::{self, Progress, Trigger};
use crate::{EventAgents, RunAgent, announce, permissions, tools};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_providers, create_provider))
        .routes(routes!(update_provider, delete_provider))
        .routes(routes!(list_tools))
        .routes(routes!(list_agents, create_agent))
        .routes(routes!(update_agent, delete_agent))
        .routes(routes!(webhook_key))
        .routes(routes!(run_now))
        .routes(routes!(agent_runs))
        .routes(routes!(chat_agents))
        .routes(routes!(chat_agent))
        .routes(routes!(my_threads))
        .routes(routes!(my_thread))
        .routes(routes!(chat))
        .routes(routes!(webhook))
}

fn some<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

// ---------------------------------------------------------------------------
// Providers
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AgentProvider)]
pub struct ProviderInfo {
    pub id: Id,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: Option<String>,
    pub model: String,
    pub effort: Option<String>,
    pub max_tokens: i32,
    pub active: bool,
    /// Whether a key is stored; keys are never sent back.
    pub has_key: bool,
    /// Agents using it.
    pub agents: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewProvider {
    pub name: String,
    pub kind: ProviderKind,
    /// For OpenAI-compatible servers; absent: the provider's own API.
    pub base_url: Option<String>,
    /// For Claude, `claude-opus-5-5` unless you choose another.
    pub model: String,
    pub api_key: Option<String>,
    /// `low`, `medium`, `high`, `xhigh` or `max`, for Claude.
    pub effort: Option<String>,
    #[serde(default = "default_max_tokens")]
    #[schema(default = 16000)]
    pub max_tokens: i32,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub active: bool,
}

fn default_max_tokens() -> i32 {
    16000
}

fn yes() -> bool {
    true
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct ProviderChanges {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "some")]
    #[schema(value_type = Option<String>)]
    pub base_url: Option<Option<String>>,
    pub model: Option<String>,
    /// A new key; an empty string removes the stored one.
    pub api_key: Option<String>,
    #[serde(default, deserialize_with = "some")]
    #[schema(value_type = Option<String>)]
    pub effort: Option<Option<String>>,
    pub max_tokens: Option<i32>,
    pub active: Option<bool>,
}

fn check_provider(
    state: &AppState,
    name: &str,
    base_url: Option<&str>,
    model: &str,
    effort: Option<&str>,
    max_tokens: i32,
) -> Result<()> {
    let mut errors = Vec::new();
    if name.trim().is_empty() || name.chars().count() > 100 {
        errors.push(FieldError::new(
            "name",
            "invalid_name",
            "Use 1 to 100 characters.",
        ));
    }
    let allow_private = state
        .config()
        .section::<crate::AgentsConfig>("agents")
        .map(|c| c.allow_private_networks)
        .unwrap_or(false);
    if let Some(url) = base_url
        && check_url(url, allow_private).is_err()
    {
        errors.push(FieldError::new(
            "base_url",
            "invalid_url",
            "Use an http or https URL on the public internet.",
        ));
    }
    if model.trim().is_empty() || model.chars().count() > 100 {
        errors.push(FieldError::new("model", "invalid_model", "Name a model."));
    }
    if effort.is_some_and(|e| !["low", "medium", "high", "xhigh", "max"].contains(&e)) {
        errors.push(FieldError::new(
            "effort",
            "invalid_effort",
            "Use low, medium, high, xhigh or max.",
        ));
    }
    if !(256..=128_000).contains(&max_tokens) {
        errors.push(FieldError::new(
            "max_tokens",
            "out_of_range",
            "Must be 256 to 128000.",
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Invalid(errors))
    }
}

async fn provider_info(state: &AppState, id: Id) -> Result<ProviderInfo> {
    sqlx::query_as!(
        ProviderInfo,
        r#"SELECT p.id AS "id: Id", p.name, p.kind AS "kind: ProviderKind", p.base_url, p.model, p.effort, p.max_tokens,
                  p.active, p.api_key IS NOT NULL AS "has_key!",
                  (SELECT count(*) FROM agents a WHERE a.provider_id = p.id) AS "agents!"
           FROM agent_providers p WHERE p.id = $1"#,
        id.get(),
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("provider"))
}

/// The model providers agents can use. Keys are never sent back.
#[utoipa::path(get, path = "/admin/agents/providers", tag = "agents", operation_id = "listAgentProviders", responses((status = 200, body = Vec<ProviderInfo>)))]
async fn list_providers(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ProviderInfo>>> {
    require_admin(&state, &viewer).await?;
    Ok(Json(
        sqlx::query_as!(
            ProviderInfo,
            r#"SELECT p.id AS "id: Id", p.name, p.kind AS "kind: ProviderKind", p.base_url, p.model, p.effort, p.max_tokens,
                      p.active, p.api_key IS NOT NULL AS "has_key!",
                      (SELECT count(*) FROM agents a WHERE a.provider_id = p.id) AS "agents!"
               FROM agent_providers p ORDER BY p.name"#
        )
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?,
    ))
}

/// Adds a model provider. Its key is sealed with the server secret.
#[utoipa::path(
    post, path = "/admin/agents/providers", tag = "agents", operation_id = "createAgentProvider", request_body = NewProvider,
    responses((status = 201, body = ProviderInfo), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
async fn create_provider(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewProvider>,
) -> ApiResult<(StatusCode, Json<ProviderInfo>)> {
    let by = require_admin_change(&state, &viewer).await?;
    check_provider(
        &state,
        &input.name,
        input.base_url.as_deref(),
        &input.model,
        input.effort.as_deref(),
        input.max_tokens,
    )?;
    let key = match input.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
        Some(key) => Some(una_identity::seal_secret(&state, key.trim().as_bytes())?),
        None => None,
    };
    let id = state.new_id();
    sqlx::query!(
        "INSERT INTO agent_providers (id, name, kind, base_url, model, api_key, effort, max_tokens, active)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        id.get(),
        input.name.trim(),
        input.kind as ProviderKind,
        input.base_url,
        input.model.trim(),
        key,
        input.effort,
        input.max_tokens,
        input.active,
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    audit(
        &state,
        by,
        ip,
        "agents.provider.create",
        &id.to_string(),
        json!({ "name": input.name, "model": input.model }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(provider_info(&state, id).await?)))
}

#[utoipa::path(
    patch, path = "/admin/agents/providers/{id}", tag = "agents", operation_id = "updateAgentProvider",
    params(("id" = Id, Path)), request_body = ProviderChanges,
    responses((status = 200, body = ProviderInfo), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_provider(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<ProviderChanges>,
) -> ApiResult<Json<ProviderInfo>> {
    let by = require_admin_change(&state, &viewer).await?;
    let current = provider_info(&state, id).await?;
    let name = changes.name.clone().unwrap_or(current.name);
    let base_url = changes.base_url.clone().unwrap_or(current.base_url);
    let model = changes.model.clone().unwrap_or(current.model);
    let effort = changes.effort.clone().unwrap_or(current.effort);
    let max_tokens = changes.max_tokens.unwrap_or(current.max_tokens);
    check_provider(
        &state,
        &name,
        base_url.as_deref(),
        &model,
        effort.as_deref(),
        max_tokens,
    )?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    sqlx::query!(
        "UPDATE agent_providers SET name = $2, base_url = $3, model = $4, effort = $5, max_tokens = $6,
                active = $7, updated_at = now() WHERE id = $1",
        id.get(),
        name.trim(),
        base_url,
        model.trim(),
        effort,
        max_tokens,
        changes.active.unwrap_or(current.active),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if let Some(key) = &changes.api_key {
        let sealed = if key.trim().is_empty() {
            None
        } else {
            Some(una_identity::seal_secret(&state, key.trim().as_bytes())?)
        };
        sqlx::query!(
            "UPDATE agent_providers SET api_key = $2 WHERE id = $1",
            id.get(),
            sealed
        )
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
    }
    tx.commit().await.map_err(Error::from)?;
    let details = json!({ "name": changes.name, "model": changes.model, "key_changed": changes.api_key.is_some(), "active": changes.active });
    audit(
        &state,
        by,
        ip,
        "agents.provider.update",
        &id.to_string(),
        details,
    )
    .await?;
    Ok(Json(provider_info(&state, id).await?))
}

/// Deletes a provider no agent uses.
#[utoipa::path(
    delete, path = "/admin/agents/providers/{id}", tag = "agents", operation_id = "deleteAgentProvider", params(("id" = Id, Path)),
    responses((status = 204), (status = 409, description = "`provider_in_use`.", body = Problem, content_type = "application/problem+json")),
)]
async fn delete_provider(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer).await?;
    if provider_info(&state, id).await?.agents > 0 {
        return Err(Error::conflict("provider_in_use").into());
    }
    sqlx::query!("DELETE FROM agent_providers WHERE id = $1", id.get())
        .execute(state.db().rw())
        .await
        .map_err(Error::from)?;
    audit(
        &state,
        by,
        ip,
        "agents.provider.delete",
        &id.to_string(),
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ToolInfo {
    pub name: &'static str,
    pub description: &'static str,
}

/// The tools agents can be given.
#[utoipa::path(get, path = "/admin/agents/tools", tag = "agents", operation_id = "listAgentTools", responses((status = 200, body = Vec<ToolInfo>)))]
async fn list_tools(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ToolInfo>>> {
    require_admin(&state, &viewer).await?;
    Ok(Json(
        tools::catalog()
            .into_iter()
            .map(|t| ToolInfo {
                name: t.name,
                description: t.description,
            })
            .collect(),
    ))
}

// ---------------------------------------------------------------------------
// Agents
// ---------------------------------------------------------------------------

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
    #[serde(default, deserialize_with = "some")]
    #[schema(value_type = Option<String>)]
    pub event_type: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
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

async fn check_agent(state: &AppState, c: &Config) -> Result<()> {
    let mut errors = Vec::new();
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
                "Name an event, such as posts.published.",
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
    if let Some(tool) = c.tools.iter().find(|t| !tools::exists(t)) {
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
#[utoipa::path(get, path = "/admin/agents", tag = "agents", operation_id = "listAgents", responses((status = 200, body = Vec<AgentInfo>)))]
async fn list_agents(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<AgentInfo>>> {
    require_admin(&state, &viewer).await?;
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
        .await
        .map_err(Error::from)?,
    ))
}

/// Adds an agent with a profile of its own to act as.
#[utoipa::path(
    post, path = "/admin/agents", tag = "agents", operation_id = "createAgent", request_body = NewAgent,
    responses((status = 201, body = AgentInfo), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
async fn create_agent(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewAgent>,
) -> ApiResult<(StatusCode, Json<AgentInfo>)> {
    let by = require_admin_change(&state, &viewer).await?;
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
    let service = una_identity::create_service_profile(&state, &config.name).await?;
    let token = una_identity::seal_secret(&state, service.token.as_bytes())?;
    let id = state.new_id();
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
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
    .await
    .map_err(Error::from)?;
    announce(&mut tx).await?;
    tx.commit().await.map_err(Error::from)?;
    // Other nodes hear the announcement; this one reloads now.
    state.ext::<EventAgents>().reload(&state).await?;
    audit(
        &state,
        by,
        ip,
        "agents.create",
        &id.to_string(),
        json!({ "name": config.name, "trigger": config.trigger }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(agent_info(&state, id).await?)))
}

#[utoipa::path(
    patch, path = "/admin/agents/{id}", tag = "agents", operation_id = "updateAgent",
    params(("id" = Id, Path)), request_body = AgentChanges,
    responses((status = 200, body = AgentInfo), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_agent(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<AgentChanges>,
) -> ApiResult<Json<AgentInfo>> {
    let by = require_admin_change(&state, &viewer).await?;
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
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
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
    .await
    .map_err(Error::from)?;
    announce(&mut tx).await?;
    tx.commit().await.map_err(Error::from)?;
    // Other nodes hear the announcement; this one reloads now.
    state.ext::<EventAgents>().reload(&state).await?;
    if config.name != current.name {
        una_identity::rename_service_profile(&state, current.profile_id, &config.name).await?;
    }
    let details = json!({ "name": changes.name, "trigger": changes.trigger, "tools": changes.tools, "active": changes.active, "instructions_changed": changes.instructions.is_some() });
    audit(&state, by, ip, "agents.update", &id.to_string(), details).await?;
    Ok(Json(agent_info(&state, id).await?))
}

/// Deletes an agent, its conversations and its profile's sessions.
#[utoipa::path(delete, path = "/admin/agents/{id}", tag = "agents", operation_id = "deleteAgent", params(("id" = Id, Path)), responses((status = 204)))]
async fn delete_agent(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer).await?;
    let agent = agent_info(&state, id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    sqlx::query!("DELETE FROM agents WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
    announce(&mut tx).await?;
    tx.commit().await.map_err(Error::from)?;
    // Other nodes hear the announcement; this one reloads now.
    state.ext::<EventAgents>().reload(&state).await?;
    una_identity::delete_service_profile(&state, agent.profile_id).await?;
    audit(
        &state,
        by,
        ip,
        "agents.delete",
        &id.to_string(),
        json!({ "name": agent.name }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookKey {
    /// Shown once. Callers send it as `Authorization: Bearer <key>`.
    pub key: String,
    pub url: String,
}

/// Issues a new webhook key, replacing the last one.
#[utoipa::path(post, path = "/admin/agents/{id}/webhook-key", tag = "agents", operation_id = "issueAgentWebhookKey", params(("id" = Id, Path)), responses((status = 200, body = WebhookKey)))]
async fn webhook_key(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<WebhookKey>> {
    let by = require_admin_change(&state, &viewer).await?;
    agent_info(&state, id).await?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Internal(anyhow::anyhow!("{e}")))?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    sqlx::query!(
        "UPDATE agents SET webhook_key_hash = $2 WHERE id = $1",
        id.get(),
        Sha256::digest(key.as_bytes()).to_vec(),
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    audit(
        &state,
        by,
        ip,
        "agents.webhook_key",
        &id.to_string(),
        json!({}),
    )
    .await?;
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
    post, path = "/admin/agents/{id}/run", tag = "agents", operation_id = "runAgent",
    params(("id" = Id, Path)), request_body = RunRequest, responses((status = 202), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn run_now(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<RunRequest>,
) -> ApiResult<StatusCode> {
    require_admin(&state, &viewer).await?;
    let agent = agent_info(&state, id).await?;
    let input = if request.input.trim().is_empty() {
        "Do your task now.".to_owned()
    } else {
        request.input.chars().take(20_000).collect()
    };
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    Enqueue::new(&RunAgent {
        agent_id: agent.id,
        trigger: agent.trigger,
        input,
    })
    .map_err(Error::Internal)?
    .send(&mut tx, state.ids())
    .await
    .map_err(Error::from)?;
    tx.commit().await.map_err(Error::from)?;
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
struct Cursor(Id);

/// What an agent did, newest first.
#[utoipa::path(get, path = "/admin/agents/{id}/runs", tag = "agents", operation_id = "listAgentRuns", params(("id" = Id, Path), PageRequest), responses((status = 200, body = Page<RunInfo>)))]
async fn agent_runs(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<RunInfo>>> {
    require_admin(&state, &viewer).await?;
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
    .await
    .map_err(Error::from)?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |r: &RunInfo| Cursor(r.id),
    )))
}

// ---------------------------------------------------------------------------
// Chats
// ---------------------------------------------------------------------------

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
async fn chat_agents(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ChatAgent>>> {
    let roles: Vec<String> = viewer.roles.iter().map(str::to_owned).collect();
    Ok(Json(
        sqlx::query_as!(
            ChatAgent,
            r#"SELECT a.id AS "id: Id", a.name, a.description, a.profile_id AS "profile_id: Id", a.max_input_chars
               FROM agents a JOIN agent_providers p ON p.id = a.provider_id
               WHERE a.active AND p.active AND a.trigger = 'chat' AND (a.chat_roles && $1 OR $2)
               ORDER BY a.name LIMIT 100"#,
            &roles,
            viewer.roles.is_admin(),
        )
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?,
    ))
}

/// One agent the viewer may chat with, for the chat block.
#[utoipa::path(get, path = "/agents/{id}", tag = "agents", operation_id = "getChatAgent", params(("id" = Id, Path)), responses((status = 200, body = ChatAgent), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn chat_agent(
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
        .await
        .map_err(Error::from)?,
    ))
}

/// The chat agent `id`, if the viewer may chat with it.
async fn chattable(state: &AppState, viewer: &Viewer, id: Id) -> Result<(i32, i32)> {
    let roles: Vec<String> = viewer.roles.iter().map(str::to_owned).collect();
    let row = sqlx::query!(
        "SELECT a.max_turns, a.max_input_chars FROM agents a JOIN agent_providers p ON p.id = a.provider_id
         WHERE a.id = $1 AND a.active AND p.active AND a.trigger = 'chat' AND (a.chat_roles && $2 OR $3)",
        id.get(),
        &roles,
        viewer.roles.is_admin(),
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
async fn my_threads(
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
    .await
    .map_err(Error::from)?;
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
async fn my_thread(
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
    .await
    .map_err(Error::from)?
    .ok_or(Error::not_found("thread"))?;
    let rows = sqlx::query!(
        "SELECT role, content, created_at FROM agent_messages WHERE thread_id = $1 ORDER BY id LIMIT 1000",
        thread.get()
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    let messages = rows
        .into_iter()
        .filter_map(|row| {
            let turn: crate::provider::Turn = serde_json::from_value(row.content).ok()?;
            let text: String = turn
                .messages
                .iter()
                .map(text_of)
                .collect::<Vec<_>>()
                .join("");
            (!text.trim().is_empty()).then_some(ChatMessage {
                role: row.role,
                text,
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
async fn chat(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<ChatRequest>,
) -> ApiResult<axum::response::Response> {
    let (max_turns, max_chars) = chattable(&state, &viewer, id).await?;
    let message = request.message.trim().to_owned();
    if message.is_empty() || message.chars().count() > max_chars as usize {
        return Err(Error::invalid(
            "message",
            "invalid_message",
            format!("Write 1 to {max_chars} characters."),
        )
        .into());
    }
    state
        .ext::<Acl>()
        .consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::CHAT,
        )
        .await?;
    let thread = match request.thread_id {
        Some(thread) => {
            let turns = sqlx::query_scalar!(
                "SELECT turns FROM agent_threads WHERE id = $1 AND agent_id = $2 AND account_id = $3",
                thread.get(),
                id.get(),
                viewer.account_id.get(),
            )
            .fetch_optional(state.db().rw())
            .await
            .map_err(Error::from)?
            .ok_or(Error::not_found("thread"))?;
            if turns >= max_turns {
                return Err(Error::conflict("thread_full").into());
            }
            thread
        }
        None => run::new_thread(&state, id, Some(viewer.account_id)).await?,
    };
    let agent = run::load(&state, id)
        .await?
        .ok_or(Error::not_found("agent"))?;

    let message_id = state.new_id().to_string();
    let (sender, receiver) = mpsc::channel::<Value>(64);
    let thread_id = thread.to_string();
    let worker = state.clone();
    tokio::spawn(async move {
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
    });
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

/// Sets off a webhook agent. The caller sends the agent's key as a bearer
/// token; the JSON body is what the agent hears. Runs in the background.
#[utoipa::path(
    post, path = "/agents/{id}/webhook", tag = "agents", operation_id = "callAgentWebhook",
    params(("id" = Id, Path)), request_body = Value,
    responses((status = 202), (status = 401, body = Problem, content_type = "application/problem+json")),
)]
async fn webhook(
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
    .await
    .map_err(Error::from)?
    .flatten();
    let hash = Sha256::digest(presented.as_bytes());
    let matches =
        stored.is_some_and(|stored| subtle::ConstantTimeEq::ct_eq(&stored[..], &hash[..]).into());
    if presented.is_empty() || !matches {
        return Err(Error::unauthenticated_because("invalid_token").into());
    }
    let text = serde_json::to_string_pretty(&body).unwrap_or_default();
    let input = format!(
        "A webhook was called with:\n\n```json\n{}\n```",
        text.chars().take(20_000).collect::<String>()
    );
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    Enqueue::new(&RunAgent {
        agent_id: id,
        trigger: Trigger::Webhook,
        input,
    })
    .map_err(Error::Internal)?
    .send(&mut tx, state.ids())
    .await
    .map_err(Error::from)?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::ACCEPTED)
}
