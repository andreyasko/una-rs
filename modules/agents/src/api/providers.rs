//! Model providers and the tools agents may use: an admin's configuration.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_admin::{audit_in, require_admin, require_admin_change};
use una_core::{Error, FieldError, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use utoipa::ToSchema;

use crate::provider::{ProviderKind, check_url};
use crate::tools::{self, ToolSeverity};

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
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub base_url: Option<Option<String>>,
    pub model: Option<String>,
    /// A new key; an empty string removes the stored one.
    pub api_key: Option<String>,
    #[serde(default, deserialize_with = "una_core::nullable")]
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
#[utoipa::path(get, path = "/admin/agents/providers", tag = "agents", operation_id = "listAgentProviders", extensions(("x-una-permission" = json!(["studio.configuration"]))), responses((status = 200, body = Vec<ProviderInfo>)))]
pub(super) async fn list_providers(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ProviderInfo>>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    Ok(Json(
        sqlx::query_as!(
            ProviderInfo,
            r#"SELECT p.id AS "id: Id", p.name, p.kind AS "kind: ProviderKind", p.base_url, p.model, p.effort, p.max_tokens,
                      p.active, p.api_key IS NOT NULL AS "has_key!",
                      (SELECT count(*) FROM agents a WHERE a.provider_id = p.id) AS "agents!"
               FROM agent_providers p ORDER BY p.name"#
        )
        .fetch_all(state.db().ro())
        .await?,
    ))
}

/// Adds a model provider. Its key is sealed with the server secret.
#[utoipa::path(
    post, path = "/admin/agents/providers", tag = "agents", operation_id = "createAgentProvider", extensions(("x-una-permission" = json!(["studio.configuration"])), ("x-una-secret" = json!(true))), request_body = NewProvider,
    responses((status = 201, body = ProviderInfo), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn create_provider(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewProvider>,
) -> ApiResult<(StatusCode, Json<ProviderInfo>)> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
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
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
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
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.provider.create",
        &id.to_string(),
        json!({ "name": input.name, "model": input.model }),
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(provider_info(&state, id).await?)))
}

#[utoipa::path(
    patch, path = "/admin/agents/providers/{id}", tag = "agents", operation_id = "updateAgentProvider", extensions(("x-una-permission" = json!(["studio.configuration"])), ("x-una-secret" = json!(true))),
    params(("id" = Id, Path)), request_body = ProviderChanges,
    responses((status = 200, body = ProviderInfo), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn update_provider(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<ProviderChanges>,
) -> ApiResult<Json<ProviderInfo>> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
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
    let mut tx = state.db().rw().begin().await?;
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
    .await?;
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
        .await?;
    }
    let details = json!({ "name": changes.name, "model": changes.model, "key_changed": changes.api_key.is_some(), "active": changes.active });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.provider.update",
        &id.to_string(),
        details,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(provider_info(&state, id).await?))
}

/// Deletes a provider no agent uses.
#[utoipa::path(
    delete, path = "/admin/agents/providers/{id}", tag = "agents", operation_id = "deleteAgentProvider", extensions(("x-una-permission" = json!(["studio.configuration"]))), params(("id" = Id, Path)),
    responses((status = 204), (status = 409, description = "`provider_in_use`.", body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn delete_provider(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    if provider_info(&state, id).await?.agents > 0 {
        return Err(Error::conflict("provider_in_use").into());
    }
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!("DELETE FROM agent_providers WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.provider.delete",
        &id.to_string(),
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ToolInfo {
    pub name: &'static str,
    pub description: &'static str,
    /// Fixed-at-registration severity; models cannot downgrade it.
    pub severity: ToolSeverity,
    /// Whether this tool reads personal data.
    pub personal_data: bool,
}

/// The tools agents can be given.
#[utoipa::path(get, path = "/admin/agents/tools", tag = "agents", operation_id = "listAgentTools", extensions(("x-una-permission" = json!(["studio.configuration"]))), responses((status = 200, body = Vec<ToolInfo>)))]
pub(super) async fn list_tools(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ToolInfo>>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    Ok(Json(
        tools::catalog(&state)
            .into_iter()
            .map(|t| ToolInfo {
                name: t.name,
                description: t.description,
                severity: t.severity,
                personal_data: t.personal_data,
            })
            .collect(),
    ))
}
