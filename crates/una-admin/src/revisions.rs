//! Unified Site Configuration Revisions: draft -> rehearse & typed diff ->
//! digest-bound publish (emitting `config.changed`) -> one-click rollback.
//!
//! Every actor (Studio UI, CLI, governed agents, external MCP) shares these
//! typed operations and permission boundaries (`studio.configuration`, plus
//! `studio.apps` for module toggles and `owner` for owner-only settings).

use std::collections::{BTreeMap, HashMap};

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::digest::{canonical_value, hex};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{
    OWNERS_ONLY, SettingsChecks, audit_in, i18n, is_owner, permissions, require_admin,
    require_admin_change, sign_in,
};

const MAX_TITLE_LEN: usize = 120;
const MAX_SUMMARY_LEN: usize = 500;
const MAX_OPERATIONS: usize = 32;
const ADVISORY_LOCK_KEY: &str = "una.config_revisions";
pub const CONFIG_CHANGED_EVENT: &str = "config.changed";

/// Tells every open client, once `conn`'s transaction commits, that the
/// site's configuration changed without a new revision. It names none: the
/// phone apps skip a revision they already have. Whatever writes a settings
/// group, a module's switch or what a role may do outside a revision calls
/// it.
pub async fn announce_change(conn: &mut PgConnection) -> Result<()> {
    una_realtime::broadcast(conn, CONFIG_CHANGED_EVENT, json!({})).await
}
pub(crate) const CHANGE_TOPIC: &str = "admin.revisions";

pub(crate) async fn current_revision(state: &AppState) -> Result<i32> {
    current_revision_in(state.db().ro()).await
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(revisions_overview))
        .routes(routes!(list_revisions, create_revision))
        .routes(routes!(get_revision))
        .routes(routes!(publish_revision))
        .routes(routes!(rollback_revision))
        .routes(routes!(discard_revision))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "config_revision_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ConfigRevisionStatus {
    Draft,
    Published,
    Discarded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConfigOperation {
    /// Replace a typed settings group with the JSON object in `value_json`.
    SetSetting {
        #[schema(example = "feature_switches")]
        group: String,
        #[schema(example = "{\"comments_enabled\":false}")]
        value_json: String,
    },
    /// Enable or disable an optional module.
    SetModule {
        #[schema(example = "events")]
        name: String,
        enabled: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConfigDiffEntry {
    /// `"setting"` or `"module"`.
    pub kind: String,
    /// Settings group key or module name.
    pub target: String,
    /// Field name within the settings group, or `"enabled"` for a module.
    pub field: Option<String>,
    pub before_json: String,
    pub after_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConfigRehearsal {
    pub valid: bool,
    pub stale: bool,
    pub current_revision: i32,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ConfigRevisionSummary {
    pub id: Id,
    pub revision: Option<i32>,
    pub base_revision: i32,
    pub status: ConfigRevisionStatus,
    pub title: String,
    pub summary: String,
    pub digest: String,
    pub operation_count: i32,
    pub created_by: Option<Id>,
    pub published_by: Option<Id>,
    pub rolled_back_from: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ConfigRevisionDetail {
    pub id: Id,
    pub revision: Option<i32>,
    pub base_revision: i32,
    pub status: ConfigRevisionStatus,
    pub title: String,
    pub summary: String,
    pub digest: String,
    pub operations: Vec<ConfigOperation>,
    pub diff: Vec<ConfigDiffEntry>,
    pub rehearsal: ConfigRehearsal,
    pub created_by: Option<Id>,
    pub published_by: Option<Id>,
    pub rolled_back_from: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ConfigRevisionsOverview {
    pub current_revision: i32,
    pub drafts: i64,
    pub published: i64,
    pub discarded: i64,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RevisionsQuery {
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// Filter by lifecycle status (`draft`, `published`, `discarded`).
    pub status: Option<ConfigRevisionStatus>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateRevisionRequest {
    #[schema(example = "Pause comments")]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    /// Optimistic concurrency base revision; defaults to the latest published revision.
    pub base_revision: Option<i32>,
    #[schema(min_items = 1, max_items = 32)]
    pub operations: Vec<ConfigOperation>,
}

impl Validate for CreateRevisionRequest {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        self.title = self.title.trim().to_owned();
        self.summary = self.summary.trim().to_owned();
        let mut checks = Checks::default();
        checks.fail_if(
            self.title.is_empty() || self.title.chars().count() > MAX_TITLE_LEN,
            "title",
            "invalid_length",
            "Title must be between 1 and 120 characters.",
        );
        checks.fail_if(
            self.summary.chars().count() > MAX_SUMMARY_LEN,
            "summary",
            "too_long",
            "Summary must be 500 characters or fewer.",
        );
        checks.fail_if(
            self.base_revision.is_some_and(|r| r < 0),
            "base_revision",
            "invalid_revision",
            "Base revision cannot be negative.",
        );
        checks.fail_if(
            self.operations.is_empty() || self.operations.len() > MAX_OPERATIONS,
            "operations",
            "invalid_operations",
            "Include between 1 and 32 configuration operations.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublishRevisionRequest {
    /// Canonical SHA-256 hex digest from the draft revision being approved and published.
    #[schema(example = "0000000000000000000000000000000000000000000000000000000000000000")]
    pub digest: String,
    /// Expected current published revision; defaults to the draft's `base_revision`.
    pub expected_revision: Option<i32>,
}

impl Validate for PublishRevisionRequest {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        self.digest = self.digest.trim().to_ascii_lowercase();
        let mut checks = Checks::default();
        let valid_hex =
            self.digest.len() == 64 && self.digest.bytes().all(|b| b.is_ascii_hexdigit());
        checks.fail_if(
            !valid_hex,
            "digest",
            "invalid_digest",
            "Digest must be a 64-character SHA-256 hex string.",
        );
        checks.fail_if(
            self.expected_revision.is_some_and(|r| r < 0),
            "expected_revision",
            "invalid_revision",
            "Expected revision cannot be negative.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ConfigSnapshot {
    settings: BTreeMap<String, Value>,
    modules: BTreeMap<String, bool>,
}

struct RevisionRow {
    id: Id,
    revision: Option<i32>,
    base_revision: i32,
    status: ConfigRevisionStatus,
    title: String,
    summary: String,
    operations: Value,
    before_snapshot: Option<Value>,
    after_snapshot: Option<Value>,
    digest: String,
    created_by: Option<Id>,
    published_by: Option<Id>,
    rolled_back_from: Option<i32>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    published_at: Option<DateTime<Utc>>,
}

/// Summary counts and current published revision number for Studio.
#[utoipa::path(
    get, path = "/admin/revisions/overview", tag = "admin", operation_id = "getConfigRevisionsOverview",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses(
        (status = 200, body = ConfigRevisionsOverview),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn revisions_overview(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<ConfigRevisionsOverview>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let row = sqlx::query!(
        r#"SELECT
               COALESCE(MAX(revision), 0)::int AS "current_revision!",
               COUNT(*) FILTER (WHERE status = 'draft')::bigint AS "drafts!",
               COUNT(*) FILTER (WHERE status = 'published')::bigint AS "published!",
               COUNT(*) FILTER (WHERE status = 'discarded')::bigint AS "discarded!"
           FROM config_revisions"#,
    )
    .fetch_one(state.db().ro())
    .await?;
    Ok(Json(ConfigRevisionsOverview {
        current_revision: row.current_revision,
        drafts: row.drafts,
        published: row.published,
        discarded: row.discarded,
    }))
}

/// Lists configuration revisions, newest first, optionally filtered by status.
#[utoipa::path(
    get, path = "/admin/revisions", tag = "admin", operation_id = "listConfigRevisions",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(RevisionsQuery),
    responses(
        (status = 200, body = Page<ConfigRevisionSummary>),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_revisions(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<RevisionsQuery>,
) -> ApiResult<Json<Page<ConfigRevisionSummary>>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let page = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit();
    let after: Option<Cursor> = page.after()?;
    let after_id = after.map(|c| c.0.get());
    let rows = sqlx::query!(
        r#"SELECT id, revision, base_revision,
                  status AS "status: ConfigRevisionStatus",
                  title, summary, digest,
                  jsonb_array_length(operations)::int AS "operation_count!",
                  created_by, published_by, rolled_back_from,
                  created_at, updated_at, published_at
           FROM config_revisions
           WHERE ($1::config_revision_status IS NULL OR status = $1)
             AND id < COALESCE($2::bigint, 9223372036854775807)
           ORDER BY id DESC
           LIMIT $3"#,
        query.status as Option<ConfigRevisionStatus>,
        after_id,
        i64::from(limit) + 1,
    )
    .fetch_all(state.db().ro())
    .await?;
    let items: Vec<ConfigRevisionSummary> = rows
        .into_iter()
        .map(|r| ConfigRevisionSummary {
            id: Id::from_raw(r.id),
            revision: r.revision,
            base_revision: r.base_revision,
            status: r.status,
            title: r.title,
            summary: r.summary,
            digest: r.digest,
            operation_count: r.operation_count,
            created_by: r.created_by.map(Id::from_raw),
            published_by: r.published_by.map(Id::from_raw),
            rolled_back_from: r.rolled_back_from,
            created_at: r.created_at,
            updated_at: r.updated_at,
            published_at: r.published_at,
        })
        .collect();
    let page = Page::from_overfetch(items, limit, |item| Cursor(item.id));
    Ok(Json(page))
}

/// Inspects one configuration revision with its typed diff and live rehearsal status.
#[utoipa::path(
    get, path = "/admin/revisions/{id}", tag = "admin", operation_id = "getConfigRevision",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = ConfigRevisionDetail),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_revision(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<ConfigRevisionDetail>> {
    let account = require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let row = fetch_row(state.db().ro(), id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    let current_rev = current_revision_in(state.db().ro()).await?;
    let detail = build_detail(&state, &viewer, account, row, current_rev).await?;
    Ok(Json(detail))
}

/// Stages a validated draft configuration revision and returns its typed diff and SHA-256 digest.
#[utoipa::path(
    post, path = "/admin/revisions", tag = "admin", operation_id = "createConfigRevision",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    request_body = CreateRevisionRequest,
    responses(
        (status = 201, body = ConfigRevisionDetail),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`core_module`, `required_by` or `missing_dependency`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_revision(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(req): Valid<CreateRevisionRequest>,
) -> ApiResult<(StatusCode, Json<ConfigRevisionDetail>)> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let detail = create_draft(&state, &viewer, account, ip, req).await?;
    Ok((StatusCode::CREATED, Json(detail)))
}

/// Atomically validates and publishes a draft revision by canonical digest, broadcasting `config.changed`.
#[utoipa::path(
    post, path = "/admin/revisions/{id}/publish", tag = "admin", operation_id = "publishConfigRevision",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    request_body = PublishRevisionRequest,
    responses(
        (status = 200, body = ConfigRevisionDetail),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`revision_not_draft`, `revision_digest_mismatch`, `revision_conflict`, `core_module`, `required_by`, or `missing_dependency`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn publish_revision(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(req): Valid<PublishRevisionRequest>,
) -> ApiResult<Json<ConfigRevisionDetail>> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let detail = publish(&state, &viewer, account, ip, id, req).await?;
    Ok(Json(detail))
}

/// Rolls back a published revision by appending and publishing a new revision that restores its prior snapshot.
#[utoipa::path(
    post, path = "/admin/revisions/{id}/rollback", tag = "admin", operation_id = "rollbackConfigRevision",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 201, body = ConfigRevisionDetail),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`revision_not_published`, `revision_conflict` (another revision was published meanwhile: try again), `core_module`, `required_by`, or `missing_dependency`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn rollback_revision(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<(StatusCode, Json<ConfigRevisionDetail>)> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let detail = rollback(&state, &viewer, account, ip, id).await?;
    Ok((StatusCode::CREATED, Json(detail)))
}

/// Discards an unpublished draft revision.
#[utoipa::path(
    post, path = "/admin/revisions/{id}/discard", tag = "admin", operation_id = "discardConfigRevision",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = ConfigRevisionSummary),
        (status = 403, description = crate::NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`revision_not_draft`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn discard_revision(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<ConfigRevisionSummary>> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    // A draft being published is waited for, and then is none.
    lock_revisions(&mut tx).await?;
    let row = fetch_row(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    if row.status != ConfigRevisionStatus::Draft {
        return Err(Error::conflict("revision_not_draft").into());
    }
    let updated_at = sqlx::query_scalar!(
        "UPDATE config_revisions
         SET status = 'discarded', updated_at = now()
         WHERE id = $1
         RETURNING updated_at",
        id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "config_revision.discard",
        &id.to_string(),
        json!({ "title": row.title, "digest": row.digest }),
    )
    .await?;
    tx.commit().await?;
    let ops = decode_ops(&row.operations)?;
    Ok(Json(ConfigRevisionSummary {
        id: row.id,
        revision: row.revision,
        base_revision: row.base_revision,
        status: ConfigRevisionStatus::Discarded,
        title: row.title,
        summary: row.summary,
        digest: row.digest,
        operation_count: i32::try_from(ops.len()).unwrap_or(i32::MAX),
        created_by: row.created_by,
        published_by: row.published_by,
        rolled_back_from: row.rolled_back_from,
        created_at: row.created_at,
        updated_at,
        published_at: row.published_at,
    }))
}

/// Shared service entry point for staging a validated draft revision.
pub async fn create_draft(
    state: &AppState,
    viewer: &Viewer,
    account: Id,
    ip: ClientIp,
    req: CreateRevisionRequest,
) -> Result<ConfigRevisionDetail> {
    check_op_permissions(state, viewer, &req.operations).await?;
    check_settings(state, account, &req.operations).await?;
    let normalized = normalize_operations(state, &req.operations)?;
    let current_rev = current_revision_in(state.db().rw()).await?;
    let base_revision = req.base_revision.unwrap_or(current_rev);
    let digest = compute_digest(base_revision, &normalized);
    let ops_value = serde_json::to_value(&normalized).map_err(anyhow::Error::from)?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO config_revisions
             (id, base_revision, status, title, summary, operations, digest, created_by)
         VALUES ($1, $2, 'draft', $3, $4, $5, $6, $7)",
        id.get(),
        base_revision,
        req.title,
        req.summary,
        ops_value,
        digest,
        account.get(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        state,
        account,
        ip,
        "config_revision.create",
        &id.to_string(),
        json!({
            "title": req.title,
            "base_revision": base_revision,
            "digest": digest,
            "operation_count": normalized.len(),
        }),
    )
    .await?;
    let row = fetch_row(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    tx.commit().await?;
    build_detail(state, viewer, account, row, current_rev).await
}

/// The draft `req` publishes and the revision the site is at, or why it
/// can't be.
async fn publishable(
    conn: &mut PgConnection,
    id: Id,
    req: &PublishRevisionRequest,
) -> Result<(RevisionRow, i32)> {
    let row = fetch_row(&mut *conn, id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    if row.status != ConfigRevisionStatus::Draft {
        return Err(Error::conflict("revision_not_draft"));
    }
    if row.digest != req.digest {
        return Err(Error::conflict("revision_digest_mismatch"));
    }
    let current_rev = current_revision_in(&mut *conn).await?;
    if current_rev != req.expected_revision.unwrap_or(row.base_revision) {
        return Err(Error::conflict("revision_conflict"));
    }
    Ok((row, current_rev))
}

/// A published revision, its number, and what puts back what it changed.
async fn restorable(
    conn: &mut PgConnection,
    id: Id,
) -> Result<(RevisionRow, i32, Vec<ConfigOperation>)> {
    let target = fetch_row(&mut *conn, id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    let unpublished = || Error::conflict("revision_not_published");
    if target.status != ConfigRevisionStatus::Published {
        return Err(unpublished());
    }
    let revision = target.revision.ok_or_else(unpublished)?;
    let prior = target.before_snapshot.clone().ok_or_else(unpublished)?;
    let prior: ConfigSnapshot = serde_json::from_value(prior).map_err(anyhow::Error::from)?;
    let ops = snapshot_to_operations(&prior)?;
    Ok((target, revision, ops))
}

/// Shared service entry point for publishing a draft revision atomically.
pub async fn publish(
    state: &AppState,
    viewer: &Viewer,
    account: Id,
    ip: ClientIp,
    id: Id,
    req: PublishRevisionRequest,
) -> Result<ConfigRevisionDetail> {
    // What it changes is checked with no connection held, since the checks
    // take their own; the digest says these are the operations published.
    let (row, _) = publishable(&mut *state.db().rw().acquire().await?, id, &req).await?;
    let ops = decode_ops(&row.operations)?;
    check_op_permissions(state, viewer, &ops).await?;
    check_settings(state, account, &ops).await?;
    let mut tx = state.db().rw().begin().await?;
    lock_revisions(&mut tx).await?;
    let (row, current_rev) = publishable(&mut tx, id, &req).await?;
    let normalized = normalize_operations(state, &ops)?;
    let next_rev = current_rev + 1;
    let applied = apply_operations(&mut tx, state, account, ip, &normalized).await?;
    let before_val = serde_json::to_value(&applied.before).map_err(anyhow::Error::from)?;
    let after_val = serde_json::to_value(&applied.after).map_err(anyhow::Error::from)?;
    sqlx::query!(
        "UPDATE config_revisions
         SET status = 'published',
             revision = $2,
             before_snapshot = $3,
             after_snapshot = $4,
             published_by = $5,
             published_at = now(),
             updated_at = now()
         WHERE id = $1",
        id.get(),
        next_rev,
        before_val,
        after_val,
        account.get(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        state,
        account,
        ip,
        "config_revision.publish",
        &format!("r{next_rev}"),
        json!({
            "id": id,
            "revision": next_rev,
            "digest": row.digest,
            "title": row.title,
            "operation_count": normalized.len(),
        }),
    )
    .await?;
    una_kernel::notify(&mut tx, CHANGE_TOPIC).await?;
    una_realtime::broadcast(
        &mut tx,
        CONFIG_CHANGED_EVENT,
        json!({ "revision": next_rev }),
    )
    .await?;
    let updated = fetch_row(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    tx.commit().await?;
    if let Some(cfg) = state.try_ext::<una_kernel::ClientConfigInfo>() {
        cfg.set_revision(next_rev);
    }
    finish_apply(state, applied).await?;
    build_detail(state, viewer, account, updated, next_rev).await
}

/// Shared service entry point for rolling back a published revision.
pub async fn rollback(
    state: &AppState,
    viewer: &Viewer,
    account: Id,
    ip: ClientIp,
    target_id: Id,
) -> Result<ConfigRevisionDetail> {
    // Checked with no connection held, as `publish` does. A published
    // revision's snapshots never change, but the checks depend on how the
    // site is set up, which another revision may change meanwhile.
    let mut conn = state.db().rw().acquire().await?;
    let checked_at = current_revision_in(&mut *conn).await?;
    let (_, _, ops) = restorable(&mut conn, target_id).await?;
    drop(conn);
    check_op_permissions(state, viewer, &ops).await?;
    check_settings(state, account, &ops).await?;
    let mut tx = state.db().rw().begin().await?;
    lock_revisions(&mut tx).await?;
    let (target, target_rev, _) = restorable(&mut tx, target_id).await?;
    let current_rev = current_revision_in(&mut *tx).await?;
    if current_rev != checked_at {
        return Err(Error::conflict("revision_conflict"));
    }
    let normalized = normalize_operations(state, &ops)?;
    let next_rev = current_rev + 1;
    let applied = apply_operations(&mut tx, state, account, ip, &normalized).await?;
    let id = state.new_id()?;
    let title = rollback_title(target_rev, &target.title);
    let summary = format!("Restored configuration to state before r{target_rev}.");
    let digest = compute_digest(current_rev, &normalized);
    let ops_val = serde_json::to_value(&normalized).map_err(anyhow::Error::from)?;
    let before_val = serde_json::to_value(&applied.before).map_err(anyhow::Error::from)?;
    let after_val = serde_json::to_value(&applied.after).map_err(anyhow::Error::from)?;
    sqlx::query!(
        "INSERT INTO config_revisions
             (id, revision, base_revision, status, title, summary, operations,
              before_snapshot, after_snapshot, digest, created_by, published_by,
              rolled_back_from, published_at)
         VALUES ($1, $2, $3, 'published', $4, $5, $6, $7, $8, $9, $10, $10, $11, now())",
        id.get(),
        next_rev,
        current_rev,
        title,
        summary,
        ops_val,
        before_val,
        after_val,
        digest,
        account.get(),
        target_rev,
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        state,
        account,
        ip,
        "config_revision.rollback",
        &format!("r{next_rev}"),
        json!({
            "id": id,
            "revision": next_rev,
            "rolled_back_from": target_rev,
            "target_id": target_id,
            "digest": digest,
        }),
    )
    .await?;
    una_kernel::notify(&mut tx, CHANGE_TOPIC).await?;
    una_realtime::broadcast(
        &mut tx,
        CONFIG_CHANGED_EVENT,
        json!({ "revision": next_rev }),
    )
    .await?;
    let created = fetch_row(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("config revision"))?;
    tx.commit().await?;
    if let Some(cfg) = state.try_ext::<una_kernel::ClientConfigInfo>() {
        cfg.set_revision(next_rev);
    }
    finish_apply(state, applied).await?;
    build_detail(state, viewer, account, created, next_rev).await
}

struct AppliedOps {
    before: ConfigSnapshot,
    after: ConfigSnapshot,
    written_settings: Vec<una_kernel::WrittenSettings>,
    took_language: bool,
    changed_modules: bool,
}

async fn apply_operations(
    tx: &mut PgConnection,
    state: &AppState,
    account: Id,
    ip: ClientIp,
    ops: &[ConfigOperation],
) -> Result<AppliedOps> {
    let mut before = ConfigSnapshot::default();
    let mut after = ConfigSnapshot::default();
    let mut written_settings = Vec::new();
    let mut took_language = false;
    let mut changed_modules = false;
    let current_settings: HashMap<&'static str, Value> = state
        .settings()
        .groups()
        .into_iter()
        .map(|g| (g.key, g.value))
        .collect();

    for op in ops {
        match op {
            ConfigOperation::SetSetting { group, value_json } => {
                if !before.settings.contains_key(group)
                    && let Some(prev) = current_settings.get(group.as_str())
                {
                    before.settings.insert(group.clone(), prev.clone());
                }
                let parsed: Value = serde_json::from_str(value_json)
                    .map_err(|e| Error::invalid("value_json", "malformed", e.to_string()))?;
                let (checked, taken) = i18n::check_site_settings(state, group, parsed)?;
                let written = state.settings().write_json(tx, group, checked).await?;
                after
                    .settings
                    .insert(group.clone(), written.value().clone());
                if let Some(language) = &taken {
                    i18n::take_language(tx, state, account, ip, language).await?;
                    took_language = true;
                }
                written_settings.push(written);
            }
            ConfigOperation::SetModule { name, enabled } => {
                if !before.modules.contains_key(name) {
                    before
                        .modules
                        .insert(name.clone(), state.modules().is_enabled(name));
                }
                state.modules().set_enabled_in(tx, name, *enabled).await?;
                after.modules.insert(name.clone(), *enabled);
                changed_modules = true;
            }
        }
    }

    Ok(AppliedOps {
        before,
        after,
        written_settings,
        took_language,
        changed_modules,
    })
}

async fn finish_apply(state: &AppState, applied: AppliedOps) -> Result<()> {
    for written in applied.written_settings {
        written.committed();
    }
    if applied.took_language {
        i18n::reread_languages(state).await;
    }
    if applied.changed_modules {
        state.modules().reloaded(state.db()).await?;
    }
    Ok(())
}

async fn check_op_permissions(
    state: &AppState,
    viewer: &Viewer,
    ops: &[ConfigOperation],
) -> Result<()> {
    let mut needs_apps = false;
    for op in ops {
        match op {
            ConfigOperation::SetSetting { group, .. } => {
                if OWNERS_ONLY.contains(&group.as_str()) && !is_owner(viewer) {
                    return Err(Error::forbidden("owners_only"));
                }
            }
            ConfigOperation::SetModule { .. } => needs_apps = true,
        }
    }
    if needs_apps {
        require_admin(state, viewer, permissions::APPS).await?;
    }
    Ok(())
}

/// Checks the settings `ops` would save as saving them does. The checks
/// read the database, so the caller holds no connection.
async fn check_settings(state: &AppState, account: Id, ops: &[ConfigOperation]) -> Result<()> {
    for op in ops {
        if let ConfigOperation::SetSetting { group, value_json } = op {
            let value = site_settings(state, group, value_json)?;
            sign_in::check_settings(state, account, group, &value).await?;
            state
                .ext::<SettingsChecks>()
                .check(state, group, &value)
                .await?;
        }
    }
    Ok(())
}

fn site_settings(state: &AppState, group: &str, value_json: &str) -> Result<Value> {
    let parsed: Value = serde_json::from_str(value_json)
        .map_err(|e| Error::invalid("value_json", "malformed", e.to_string()))?;
    Ok(i18n::check_site_settings(state, group, parsed)?.0)
}

/// `ops` as they are saved, or why the site they would leave can't be.
/// [`check_settings`] asks the rest.
fn normalize_operations(state: &AppState, ops: &[ConfigOperation]) -> Result<Vec<ConfigOperation>> {
    let mut normalized = Vec::with_capacity(ops.len());
    let mut desired_modules: HashMap<&'static str, bool> = state
        .modules()
        .manifests()
        .iter()
        .map(|m| (m.name, state.modules().is_enabled(m.name)))
        .collect();

    for op in ops {
        match op {
            ConfigOperation::SetSetting { group, value_json } => {
                let value = site_settings(state, group, value_json)?;
                let norm = state.settings().normalize(group, value)?;
                let canonical = canonical_json_string(&norm);
                normalized.push(ConfigOperation::SetSetting {
                    group: group.clone(),
                    value_json: canonical,
                });
            }
            ConfigOperation::SetModule { name, enabled } => {
                let manifest = state
                    .modules()
                    .manifests()
                    .iter()
                    .find(|m| m.name == name)
                    .ok_or(Error::not_found("module"))?;
                if manifest.core && !enabled {
                    return Err(Error::conflict("core_module"));
                }
                desired_modules.insert(manifest.name, *enabled);
                normalized.push(ConfigOperation::SetModule {
                    name: name.clone(),
                    enabled: *enabled,
                });
            }
        }
    }

    // Verify module dependency invariants across the resulting state of the batch.
    for manifest in state.modules().manifests() {
        let on = desired_modules.get(manifest.name).copied().unwrap_or(false);
        if on {
            if manifest
                .depends_on
                .iter()
                .any(|dep| !desired_modules.get(dep).copied().unwrap_or(false))
            {
                return Err(Error::conflict("missing_dependency"));
            }
        } else if !manifest.core
            && state.modules().manifests().iter().any(|other| {
                other.depends_on.contains(&manifest.name)
                    && desired_modules.get(other.name).copied().unwrap_or(false)
            })
        {
            return Err(Error::conflict("required_by"));
        }
    }

    Ok(normalized)
}

async fn build_detail(
    state: &AppState,
    viewer: &Viewer,
    account: Id,
    row: RevisionRow,
    current_rev: i32,
) -> Result<ConfigRevisionDetail> {
    let operations = decode_ops(&row.operations)?;
    let (diff, rehearsal) = match row.status {
        ConfigRevisionStatus::Published => {
            let before: ConfigSnapshot = row
                .before_snapshot
                .as_ref()
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let after: ConfigSnapshot = row
                .after_snapshot
                .as_ref()
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            (
                diff_snapshots(&before, &after),
                ConfigRehearsal {
                    valid: true,
                    stale: false,
                    current_revision: current_rev,
                    issues: Vec::new(),
                },
            )
        }
        ConfigRevisionStatus::Draft => {
            let diff = diff_live(state, &operations);
            let mut issues = Vec::new();
            if let Err(err) = check_op_permissions(state, viewer, &operations).await {
                issues.push(err.to_string());
            } else if let Err(err) = check_settings(state, account, &operations)
                .await
                .and_then(|()| normalize_operations(state, &operations))
            {
                issues.push(err.to_string());
            }
            let stale = current_rev != row.base_revision;
            if stale {
                issues.push(format!(
                    "Base revision r{} is behind current revision r{}.",
                    row.base_revision, current_rev
                ));
            }
            (
                diff,
                ConfigRehearsal {
                    valid: issues.is_empty(),
                    stale,
                    current_revision: current_rev,
                    issues,
                },
            )
        }
        ConfigRevisionStatus::Discarded => (
            diff_live(state, &operations),
            ConfigRehearsal {
                valid: false,
                stale: current_rev != row.base_revision,
                current_revision: current_rev,
                issues: Vec::new(),
            },
        ),
    };
    Ok(ConfigRevisionDetail {
        id: row.id,
        revision: row.revision,
        base_revision: row.base_revision,
        status: row.status,
        title: row.title,
        summary: row.summary,
        digest: row.digest,
        operations,
        diff,
        rehearsal,
        created_by: row.created_by,
        published_by: row.published_by,
        rolled_back_from: row.rolled_back_from,
        created_at: row.created_at,
        updated_at: row.updated_at,
        published_at: row.published_at,
    })
}

fn diff_live(state: &AppState, ops: &[ConfigOperation]) -> Vec<ConfigDiffEntry> {
    let current_settings: HashMap<&'static str, Value> = state
        .settings()
        .groups()
        .into_iter()
        .map(|g| (g.key, g.value))
        .collect();
    let mut before = ConfigSnapshot::default();
    let mut after = ConfigSnapshot::default();
    for op in ops {
        match op {
            ConfigOperation::SetSetting { group, value_json } => {
                if !before.settings.contains_key(group) {
                    before.settings.insert(
                        group.clone(),
                        current_settings
                            .get(group.as_str())
                            .cloned()
                            .unwrap_or(Value::Null),
                    );
                }
                let parsed = serde_json::from_str::<Value>(value_json).unwrap_or(Value::Null);
                let norm = state
                    .settings()
                    .normalize(group, parsed.clone())
                    .unwrap_or(parsed);
                after.settings.insert(group.clone(), norm);
            }
            ConfigOperation::SetModule { name, enabled } => {
                if !before.modules.contains_key(name) {
                    before
                        .modules
                        .insert(name.clone(), state.modules().is_enabled(name));
                }
                after.modules.insert(name.clone(), *enabled);
            }
        }
    }
    diff_snapshots(&before, &after)
}

fn diff_snapshots(before: &ConfigSnapshot, after: &ConfigSnapshot) -> Vec<ConfigDiffEntry> {
    let mut entries = Vec::new();
    for (group, after_val) in &after.settings {
        let before_val = before.settings.get(group).unwrap_or(&Value::Null);
        match (before_val, after_val) {
            (Value::Object(b), Value::Object(a)) => {
                let mut keys: Vec<&String> = b.keys().chain(a.keys()).collect();
                keys.sort();
                keys.dedup();
                for key in keys {
                    let bv = b.get(key).unwrap_or(&Value::Null);
                    let av = a.get(key).unwrap_or(&Value::Null);
                    if bv != av {
                        entries.push(ConfigDiffEntry {
                            kind: "setting".to_owned(),
                            target: group.clone(),
                            field: Some(key.clone()),
                            before_json: canonical_json_string(bv),
                            after_json: canonical_json_string(av),
                        });
                    }
                }
            }
            _ if before_val != after_val => {
                entries.push(ConfigDiffEntry {
                    kind: "setting".to_owned(),
                    target: group.clone(),
                    field: None,
                    before_json: canonical_json_string(before_val),
                    after_json: canonical_json_string(after_val),
                });
            }
            _ => {}
        }
    }
    for (name, after_on) in &after.modules {
        let before_on = before.modules.get(name).copied().unwrap_or(false);
        if before_on != *after_on {
            entries.push(ConfigDiffEntry {
                kind: "module".to_owned(),
                target: name.clone(),
                field: Some("enabled".to_owned()),
                before_json: before_on.to_string(),
                after_json: after_on.to_string(),
            });
        }
    }
    entries
}

fn snapshot_to_operations(snapshot: &ConfigSnapshot) -> Result<Vec<ConfigOperation>> {
    let mut ops = Vec::new();
    for (group, value) in &snapshot.settings {
        let mut value = value.clone();
        crate::moved_switches::forget(group, &mut value);
        ops.push(ConfigOperation::SetSetting {
            group: group.clone(),
            value_json: canonical_json_string(&value),
        });
    }
    for (name, enabled) in &snapshot.modules {
        ops.push(ConfigOperation::SetModule {
            name: name.clone(),
            enabled: *enabled,
        });
    }
    if ops.is_empty() {
        return Err(Error::conflict("revision_not_published"));
    }
    Ok(ops)
}

fn rollback_title(target_rev: i32, original: &str) -> String {
    let prefix = format!("Rollback r{target_rev}: ");
    let budget = MAX_TITLE_LEN.saturating_sub(prefix.chars().count());
    let rest: String = original.chars().take(budget).collect();
    format!("{prefix}{rest}")
}

fn decode_ops(raw: &Value) -> Result<Vec<ConfigOperation>> {
    serde_json::from_value(raw.clone()).map_err(|e| Error::Internal(e.into()))
}

fn compute_digest(base_revision: i32, ops: &[ConfigOperation]) -> String {
    let payload = json!({
        "base_revision": base_revision,
        "operations": ops,
    });
    let canonical = canonical_json_string(&payload);
    hex(&Sha256::digest(canonical.as_bytes()))
}

fn canonical_json_string(value: &Value) -> String {
    serde_json::to_string(&canonical_value(value)).unwrap_or_else(|_| value.to_string())
}

async fn lock_revisions(tx: &mut PgConnection) -> Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext($1))",
        ADVISORY_LOCK_KEY
    )
    .execute(tx)
    .await?;
    Ok(())
}

async fn current_revision_in<'e, E>(executor: E) -> Result<i32>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let rev = sqlx::query_scalar!(
        r#"SELECT COALESCE(MAX(revision), 0)::int AS "rev!" FROM config_revisions"#
    )
    .fetch_one(executor)
    .await?;
    Ok(rev)
}

async fn fetch_row<'e, E>(executor: E, id: Id) -> Result<Option<RevisionRow>>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let row = sqlx::query!(
        r#"SELECT id, revision, base_revision,
                  status AS "status: ConfigRevisionStatus",
                  title, summary, operations,
                  before_snapshot, after_snapshot, digest,
                  created_by, published_by, rolled_back_from,
                  created_at, updated_at, published_at
           FROM config_revisions
           WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(executor)
    .await?;
    Ok(row.map(|r| RevisionRow {
        id: Id::from_raw(r.id),
        revision: r.revision,
        base_revision: r.base_revision,
        status: r.status,
        title: r.title,
        summary: r.summary,
        operations: r.operations,
        before_snapshot: r.before_snapshot,
        after_snapshot: r.after_snapshot,
        digest: r.digest,
        created_by: r.created_by.map(Id::from_raw),
        published_by: r.published_by.map(Id::from_raw),
        rolled_back_from: r.rolled_back_from,
        created_at: r.created_at,
        updated_at: r.updated_at,
        published_at: r.published_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Digests are stored with their revisions and compared with new ones:
    /// what one is made from can't change, its keys' order included.
    #[test]
    fn a_revisions_digest_is_what_it_was() {
        let ops = [
            ConfigOperation::SetSetting {
                group: "site".into(),
                value_json: r#"{"name":"Ünа","about":{"z":1,"a":[2]}}"#.into(),
            },
            ConfigOperation::SetModule {
                name: "events".into(),
                enabled: false,
            },
        ];
        assert_eq!(
            compute_digest(7, &ops),
            "271e5a23e54f0d7f702edc36f7c497ba09cd951806c926e9697578132f674009"
        );
    }
}
