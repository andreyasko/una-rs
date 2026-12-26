//! Budgeted Declared Signals (`studio.structure`):
//!
//! Declarative, allowlisted event reactions with strict per-day execution
//! ceilings (`daily_budget` 1..=10000) and zero arbitrary code execution.
//! Signals fire transactionally when matching domain events occur (for example
//! `types.item_created`) and atomically track `fired_today` per UTC day.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_admin::{audit_in, permissions, require_admin, require_admin_change};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::schema::valid_key;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_signals, create_signal))
        .routes(routes!(set_signal_enabled))
        .routes(routes!(delete_signal))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeclaredSignalInfo {
    pub id: Id,
    pub signal_key: String,
    pub pack_key: Option<String>,
    pub label_en: String,
    pub label_ru: String,
    pub event_type: String,
    pub filter_type_key: Option<String>,
    pub action_kind: String,
    /// JSON object of action parameters, serialized as a string.
    pub action_config_json: String,
    pub daily_budget: i32,
    pub fired_today: i32,
    pub enabled: bool,
    pub created_by: Option<Id>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewDeclaredSignal {
    #[schema(example = "job_listing_audit")]
    pub signal_key: String,
    #[schema(example = "Audit new job listings")]
    pub label_en: String,
    #[schema(example = "Аудит новых вакансий")]
    pub label_ru: String,
    /// Allowlisted event type: `types.item_created` or `config.changed`.
    #[schema(example = "types.item_created")]
    pub event_type: String,
    /// Optional runtime type key filter (e.g. `job_listing`).
    #[serde(default)]
    pub filter_type_key: Option<String>,
    /// Allowlisted safe action: `audit_event` or `log_metric`.
    #[schema(example = "audit_event")]
    pub action_kind: String,
    #[serde(default = "empty_obj")]
    #[schema(example = "{}")]
    pub action_config_json: String,
    #[serde(default = "default_budget")]
    #[schema(minimum = 1, maximum = 10000, example = 100)]
    pub daily_budget: i32,
}

fn empty_obj() -> String {
    "{}".to_owned()
}
fn default_budget() -> i32 {
    100
}

pub(crate) fn validate_signal_fields(s: &NewDeclaredSignal, prefix: &str, checks: &mut Checks) {
    let field = |name: &str| {
        if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}.{name}")
        }
    };
    checks.fail_if(
        !valid_key(&s.signal_key, 2),
        field("signal_key"),
        "invalid_key",
        "Use 2 to 48 lowercase letters, digits and underscores starting with a letter.",
    );
    checks.fail_if(
        s.label_en.trim().is_empty() || s.label_en.chars().count() > 80,
        field("label_en"),
        "invalid_length",
        "Use 1 to 80 characters.",
    );
    checks.fail_if(
        s.label_ru.trim().is_empty() || s.label_ru.chars().count() > 80,
        field("label_ru"),
        "invalid_length",
        "Use 1 to 80 characters.",
    );
    checks.fail_if(
        !matches!(
            s.event_type.as_str(),
            "types.item_created" | "config.changed"
        ),
        field("event_type"),
        "invalid_choice",
        "Use `types.item_created` or `config.changed`.",
    );
    if let Some(fk) = s.filter_type_key.as_deref().filter(|v| !v.is_empty()) {
        checks.fail_if(
            !valid_key(fk, 2),
            field("filter_type_key"),
            "invalid_key",
            "Use a valid snake_case type key.",
        );
    }
    checks.fail_if(
        !matches!(s.action_kind.as_str(), "audit_event" | "log_metric"),
        field("action_kind"),
        "invalid_choice",
        "Use `audit_event` or `log_metric`.",
    );
    checks.fail_if(
        !(1..=10_000).contains(&s.daily_budget),
        field("daily_budget"),
        "out_of_range",
        "Daily budget must be between 1 and 10000.",
    );
    let parsed = serde_json::from_str::<serde_json::Value>(&s.action_config_json);
    checks.fail_if(
        !matches!(parsed, Ok(serde_json::Value::Object(_))),
        field("action_config_json"),
        "malformed",
        "Action config must be a JSON object.",
    );
}

impl Validate for NewDeclaredSignal {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        self.signal_key = self.signal_key.trim().to_owned();
        self.label_en = self.label_en.trim().to_owned();
        self.label_ru = self.label_ru.trim().to_owned();
        self.event_type = self.event_type.trim().to_owned();
        self.action_kind = self.action_kind.trim().to_owned();
        self.filter_type_key = self
            .filter_type_key
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let mut checks = Checks::default();
        validate_signal_fields(&self, "", &mut checks);
        checks.finish(self)
    }
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SignalsQuery {
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    pub event_type: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetSignalEnabledRequest {
    pub enabled: bool,
}

#[derive(Serialize, Deserialize)]
struct Cursor(Id);

/// Lists declared budgeted signals, newest first.
#[utoipa::path(
    get, path = "/admin/signals", tag = "types", operation_id = "listDeclaredSignals",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(SignalsQuery),
    responses((status = 200, body = Page<DeclaredSignalInfo>)),
)]
async fn list_signals(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<SignalsQuery>,
) -> ApiResult<Json<Page<DeclaredSignalInfo>>> {
    require_admin(&state, &viewer, permissions::STRUCTURE).await?;
    let page = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after = page.after::<Cursor>()?.map(|c| c.0.get());
    let rows = sqlx::query!(
        r#"SELECT id, signal_key, pack_key, label_en, label_ru, event_type,
                  filter_type_key, action_kind, action_config, daily_budget,
                  CASE WHEN budget_day = CURRENT_DATE THEN fired_today ELSE 0 END AS "fired_today!",
                  enabled, created_by, created_at, updated_at
           FROM declared_signals
           WHERE ($1::text IS NULL OR event_type = $1)
             AND id < COALESCE($2::bigint, 9223372036854775807)
           ORDER BY id DESC
           LIMIT $3"#,
        query.event_type.as_deref(),
        after,
        page.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let items: Vec<DeclaredSignalInfo> = rows
        .into_iter()
        .map(|r| DeclaredSignalInfo {
            id: Id::from_raw(r.id),
            signal_key: r.signal_key,
            pack_key: r.pack_key,
            label_en: r.label_en,
            label_ru: r.label_ru,
            event_type: r.event_type,
            filter_type_key: r.filter_type_key,
            action_kind: r.action_kind,
            action_config_json: r.action_config.to_string(),
            daily_budget: r.daily_budget,
            fired_today: r.fired_today,
            enabled: r.enabled,
            created_by: r.created_by.map(Id::from_raw),
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(items, page.limit(), |s| {
        Cursor(s.id)
    })))
}

/// Registers a new budgeted declared signal.
#[utoipa::path(
    post, path = "/admin/signals", tag = "types", operation_id = "createDeclaredSignal",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = NewDeclaredSignal,
    responses(
        (status = 201, body = DeclaredSignalInfo),
        (status = 409, description = "`signal_key_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_signal(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(req): Valid<NewDeclaredSignal>,
) -> ApiResult<(StatusCode, Json<DeclaredSignalInfo>)> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let config_val: serde_json::Value =
        serde_json::from_str(&req.action_config_json).unwrap_or_else(|_| json!({}));
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        "INSERT INTO declared_signals
             (id, signal_key, label_en, label_ru, event_type, filter_type_key,
              action_kind, action_config, daily_budget, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING created_at, updated_at",
        id.get(),
        req.signal_key,
        req.label_en,
        req.label_ru,
        req.event_type,
        req.filter_type_key.as_deref(),
        req.action_kind,
        config_val,
        req.daily_budget,
        by.get(),
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "signal_key_taken"))?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "signals.create",
        &req.signal_key,
        json!({ "id": id, "event_type": req.event_type, "action_kind": req.action_kind, "daily_budget": req.daily_budget }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(DeclaredSignalInfo {
            id,
            signal_key: req.signal_key,
            pack_key: None,
            label_en: req.label_en,
            label_ru: req.label_ru,
            event_type: req.event_type,
            filter_type_key: req.filter_type_key,
            action_kind: req.action_kind,
            action_config_json: config_val.to_string(),
            daily_budget: req.daily_budget,
            fired_today: 0,
            enabled: true,
            created_by: Some(by),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }),
    ))
}

/// Enables or pauses a declared signal.
#[utoipa::path(
    put, path = "/admin/signals/{id}/enabled", tag = "types", operation_id = "setDeclaredSignalEnabled",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    request_body = SetSignalEnabledRequest,
    responses(
        (status = 200, body = DeclaredSignalInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_signal_enabled(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(req): Json<SetSignalEnabledRequest>,
) -> ApiResult<Json<DeclaredSignalInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"UPDATE declared_signals
           SET enabled = $2, updated_at = now()
           WHERE id = $1
           RETURNING id, signal_key, pack_key, label_en, label_ru, event_type,
                     filter_type_key, action_kind, action_config, daily_budget,
                     CASE WHEN budget_day = CURRENT_DATE THEN fired_today ELSE 0 END AS "fired_today!",
                     enabled, created_by, created_at, updated_at"#,
        id.get(),
        req.enabled,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("declared signal"))?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "signals.set_enabled",
        &row.signal_key,
        json!({ "id": id, "enabled": req.enabled }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(DeclaredSignalInfo {
        id: Id::from_raw(row.id),
        signal_key: row.signal_key,
        pack_key: row.pack_key,
        label_en: row.label_en,
        label_ru: row.label_ru,
        event_type: row.event_type,
        filter_type_key: row.filter_type_key,
        action_kind: row.action_kind,
        action_config_json: row.action_config.to_string(),
        daily_budget: row.daily_budget,
        fired_today: row.fired_today,
        enabled: row.enabled,
        created_by: row.created_by.map(Id::from_raw),
        created_at: row.created_at,
        updated_at: row.updated_at,
    }))
}

/// Removes a declared signal.
#[utoipa::path(
    delete, path = "/admin/signals/{id}", tag = "types", operation_id = "deleteDeclaredSignal",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_signal(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let key = sqlx::query_scalar!(
        "DELETE FROM declared_signals WHERE id = $1 RETURNING signal_key",
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("declared signal"))?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "signals.delete",
        &key,
        json!({ "id": id }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Upserts a signal owned by an App Pack inside the pack install transaction.
pub(crate) async fn upsert_pack_signal_in_tx(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    pack_key: &str,
    by: Id,
    sig: &NewDeclaredSignal,
) -> una_core::Result<()> {
    let config_val: serde_json::Value =
        serde_json::from_str(&sig.action_config_json).unwrap_or_else(|_| json!({}));
    let id = state.new_id()?;
    sqlx::query!(
        "INSERT INTO declared_signals
             (id, signal_key, pack_key, label_en, label_ru, event_type, filter_type_key,
              action_kind, action_config, daily_budget, enabled, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, true, $11)
         ON CONFLICT (signal_key) DO UPDATE SET
             pack_key = EXCLUDED.pack_key,
             label_en = EXCLUDED.label_en,
             label_ru = EXCLUDED.label_ru,
             event_type = EXCLUDED.event_type,
             filter_type_key = EXCLUDED.filter_type_key,
             action_kind = EXCLUDED.action_kind,
             action_config = EXCLUDED.action_config,
             daily_budget = EXCLUDED.daily_budget,
             enabled = true,
             updated_at = now()",
        id.get(),
        sig.signal_key,
        pack_key,
        sig.label_en,
        sig.label_ru,
        sig.event_type,
        sig.filter_type_key.as_deref(),
        sig.action_kind,
        config_val,
        sig.daily_budget,
        by.get(),
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Fires all enabled budgeted signals matching `types.item_created` for `type_key`,
/// respecting each signal's `daily_budget` ceiling atomically inside `tx`.
pub(crate) async fn fire_item_created(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    type_key: &str,
    item_id: Id,
    author_id: Id,
) -> una_core::Result<usize> {
    let fired = sqlx::query!(
        "UPDATE declared_signals
         SET fired_today = CASE WHEN budget_day = CURRENT_DATE THEN fired_today + 1 ELSE 1 END,
             budget_day = CURRENT_DATE,
             updated_at = now()
         WHERE enabled
           AND event_type = 'types.item_created'
           AND (filter_type_key IS NULL OR filter_type_key = $1)
           AND (budget_day < CURRENT_DATE OR fired_today < daily_budget)
         RETURNING signal_key, action_kind",
        type_key,
    )
    .fetch_all(&mut *tx)
    .await?;
    for row in &fired {
        if row.action_kind == "audit_event" {
            una_acl::Record {
                action: "signals.fired",
                target: row.signal_key.clone(),
                details: json!({ "type_key": type_key, "item_id": item_id }),
                account: None,
                profile: Some(author_id),
                ip: None,
                subject: una_acl::Subject::item(item_id, Some(author_id)),
                elevation: None,
            }
            .write_in(&mut *tx, state.ids())
            .await?;
        }
    }
    Ok(fired.len())
}
