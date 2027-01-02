//! Studio Jobs & Dead-Letter Queue (DLQ) endpoints.
//!
//! Shares the exact `una_kernel::jobs` operator services used by `una jobs`.
//! Reads require `studio.configuration` (+ 2FA); every mutation requires a
//! recent `POST /me/confirm` and writes an audit row inside its transaction.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use una_kernel::jobs::{self, ForgetOne, JobDetail, JobStatus, RetryOne};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{audit_in, permissions, require_admin, require_admin_change};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_jobs))
        .routes(routes!(jobs_overview))
        .routes(routes!(get_job, forget_job))
        .routes(routes!(retry_job))
        .routes(routes!(retry_dead_jobs))
        .routes(routes!(forget_dead_jobs))
        .routes(routes!(pause_job_kind, resume_job_kind))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminJob {
    pub id: Id,
    pub kind: String,
    pub status: JobStatus,
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_at: DateTime<Utc>,
    pub debounce_run_at: Option<DateTime<Utc>>,
    pub unique_key: Option<String>,
    pub locked_by: Option<String>,
    pub locked_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminJobDetail {
    pub id: Id,
    pub kind: String,
    pub status: JobStatus,
    /// Serialized JSON payload passed to the job handler.
    pub payload_json: String,
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_at: DateTime<Utc>,
    pub debounce_run_at: Option<DateTime<Utc>>,
    pub unique_key: Option<String>,
    pub locked_by: Option<String>,
    pub locked_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<JobDetail> for AdminJobDetail {
    fn from(j: JobDetail) -> Self {
        Self {
            id: j.id,
            kind: j.kind,
            status: j.status,
            payload_json: j.payload.to_string(),
            attempts: j.attempts,
            max_attempts: j.max_attempts,
            run_at: j.run_at,
            debounce_run_at: j.debounce_run_at,
            unique_key: j.unique_key,
            locked_by: j.locked_by,
            locked_until: j.locked_until,
            last_error: j.last_error,
            created_at: j.created_at,
            updated_at: j.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PausedJobKind {
    pub kind: String,
    pub paused_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JobsOverview {
    pub queued: i64,
    pub running: i64,
    pub dead: i64,
    pub paused_kinds: Vec<PausedJobKind>,
    pub registered_kinds: Vec<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct JobsQuery {
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// Filter by status (`queued`, `running`, `dead`).
    pub status: Option<JobStatus>,
    /// Filter by exact job kind (for example `mail.send`).
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default)]
pub struct BulkJobsRequest {
    /// Optional exact job kind to narrow the operation; omitted targets all dead jobs.
    pub kind: Option<String>,
}

impl Validate for BulkJobsRequest {
    type Checked = Self;

    fn validate(self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if let Some(kind) = &self.kind
            && !valid_kind(kind)
        {
            checks.fail("kind", "invalid", "A job kind is `module.name`.");
        }
        checks.finish(self)
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BulkRetryResponse {
    pub retried: u64,
    pub skipped_conflict: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BulkForgetResponse {
    pub deleted: u64,
}

fn valid_kind(kind: &str) -> bool {
    (1..=120).contains(&kind.len())
        && kind
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

/// Paginated list of background jobs, newest first, filterable by status and kind.
#[utoipa::path(
    get, path = "/admin/jobs", tag = "admin", operation_id = "listJobs",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(JobsQuery),
    responses(
        (status = 200, body = Page<AdminJob>),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn list_jobs(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<JobsQuery>,
) -> ApiResult<Json<Page<AdminJob>>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    if let Some(kind) = &query.kind
        && !valid_kind(kind)
    {
        return Err(Error::invalid("kind", "invalid", "A job kind is `module.name`.").into());
    }
    let request = PageRequest {
        cursor: query.cursor.clone(),
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let upper = after.as_ref().map_or(i64::MAX, |c| c.0.get());
    let rows = sqlx::query_as!(
        AdminJob,
        r#"SELECT id AS "id: Id", kind, status AS "status: JobStatus",
                  attempts, max_attempts, run_at, debounce_run_at, unique_key,
                  locked_by, locked_until, last_error, created_at, updated_at
           FROM jobs
           WHERE ($1::job_status IS NULL OR status = $1)
             AND ($2::text IS NULL OR kind = $2)
             AND id < $3
           ORDER BY id DESC
           LIMIT $4"#,
        query.status as Option<JobStatus>,
        query.kind.as_deref(),
        upper,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |j: &AdminJob| Cursor(j.id),
    )))
}

/// Queue totals by status, paused job kinds, and registered job kinds.
#[utoipa::path(
    get, path = "/admin/jobs/overview", tag = "admin", operation_id = "getJobsOverview",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses((status = 200, body = JobsOverview)),
)]
pub(crate) async fn jobs_overview(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<JobsOverview>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let db = state.db().ro();
    let counts = sqlx::query!(
        r#"SELECT
             count(*) FILTER (WHERE status = 'queued') AS "queued!",
             count(*) FILTER (WHERE status = 'running') AS "running!",
             count(*) FILTER (WHERE status = 'dead') AS "dead!"
           FROM jobs"#
    )
    .fetch_one(db)
    .await?;
    let paused_kinds = jobs::paused_kinds(state.db())
        .await?
        .into_iter()
        .map(|p| PausedJobKind {
            kind: p.kind,
            paused_at: p.paused_at,
        })
        .collect();
    Ok(Json(JobsOverview {
        queued: counts.queued,
        running: counts.running,
        dead: counts.dead,
        paused_kinds,
        registered_kinds: state.job_kinds().to_vec(),
    }))
}

/// Full metadata, `last_error` and JSON payload for one job.
#[utoipa::path(
    get, path = "/admin/jobs/{id}", tag = "admin", operation_id = "getJob",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path, description = "Job id.")),
    responses(
        (status = 200, body = AdminJobDetail),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_job(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<AdminJobDetail>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let job = jobs::show(state.db(), id)
        .await?
        .ok_or_else(|| Error::not_found("job"))?;
    Ok(Json(job.into()))
}

/// Requeues a single dead or waiting job immediately, resetting attempts and error.
///
/// A workflow that failed when this job died goes on from the step it had come
/// to; that is `409` `job_unique_key_taken` while another workflow is active
/// under its key. A job that wakes a waiting workflow keeps its time.
#[utoipa::path(
    post, path = "/admin/jobs/{id}/retry", tag = "admin", operation_id = "retryJob",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path, description = "Job id.")),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`job_running` or `job_unique_key_taken`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn retry_job(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    match jobs::retry_one_in(&mut tx, id).await? {
        RetryOne::Retried => {
            audit_in(
                &mut tx,
                &state,
                account,
                ip,
                "jobs.retry",
                &id.to_string(),
                json!({ "scope": "one" }),
            )
            .await?;
            tx.commit().await?;
            Ok(StatusCode::NO_CONTENT)
        }
        RetryOne::NotFound => Err(Error::not_found("job").into()),
        RetryOne::Running => Err(Error::conflict("job_running").into()),
        RetryOne::UniqueKeyTaken => Err(Error::conflict("job_unique_key_taken").into()),
    }
}

/// Requeues all dead jobs (optionally limited to one kind), skipping unique-key conflicts.
///
/// The workflows that failed when these jobs died go on, as with `retryJob`.
/// Of several that failed under one key, only the newest does.
#[utoipa::path(
    post, path = "/admin/jobs/retry-dead", tag = "admin", operation_id = "retryDeadJobs",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    request_body = BulkJobsRequest,
    responses((status = 200, body = BulkRetryResponse)),
)]
pub(crate) async fn retry_dead_jobs(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(body): Valid<BulkJobsRequest>,
) -> ApiResult<Json<BulkRetryResponse>> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    let outcome = jobs::retry_dead_in(&mut tx, body.kind.as_deref()).await?;
    if outcome.retried > 0 {
        let (target, scope) = match body.kind.as_deref() {
            Some(k) => (k, "kind"),
            None => ("all_dead", "all_dead"),
        };
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "jobs.retry",
            target,
            json!({
                "scope": scope,
                "retried": outcome.retried,
                "skipped_conflict": outcome.skipped_conflict,
            }),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(BulkRetryResponse {
        retried: outcome.retried,
        skipped_conflict: outcome.skipped_conflict,
    }))
}

/// Deletes a single dead or queued job; refuses a running job.
///
/// The workflow a queued job would have gone on with is cancelled. One whose
/// job is dead has failed already, and can't be resumed without that job.
#[utoipa::path(
    delete, path = "/admin/jobs/{id}", tag = "admin", operation_id = "forgetJob",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path, description = "Job id.")),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`job_running`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn forget_job(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    match jobs::forget_one_in(&mut tx, id).await? {
        ForgetOne::Deleted { cancelled_workflow } => {
            let mut details = json!({ "scope": "one" });
            if let Some(workflow) = cancelled_workflow {
                details["workflow_cancelled"] = json!(workflow);
            }
            audit_in(
                &mut tx,
                &state,
                account,
                ip,
                "jobs.forget",
                &id.to_string(),
                details,
            )
            .await?;
            tx.commit().await?;
            Ok(StatusCode::NO_CONTENT)
        }
        ForgetOne::NotFound => Err(Error::not_found("job").into()),
        ForgetOne::Running => Err(Error::conflict("job_running").into()),
    }
}

/// Deletes all dead jobs (optionally limited to one kind).
#[utoipa::path(
    post, path = "/admin/jobs/forget-dead", tag = "admin", operation_id = "forgetDeadJobs",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    request_body = BulkJobsRequest,
    responses((status = 200, body = BulkForgetResponse)),
)]
pub(crate) async fn forget_dead_jobs(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(body): Valid<BulkJobsRequest>,
) -> ApiResult<Json<BulkForgetResponse>> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    let deleted = jobs::forget_dead_in(&mut tx, body.kind.as_deref()).await?;
    if deleted > 0 {
        let (target, scope) = match body.kind.as_deref() {
            Some(k) => (k, "kind"),
            None => ("all_dead", "all_dead"),
        };
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "jobs.forget",
            target,
            json!({ "scope": scope, "deleted": deleted }),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(BulkForgetResponse { deleted }))
}

/// Pauses a registered job kind in Postgres so every worker skips it until resumed.
#[utoipa::path(
    put, path = "/admin/jobs/paused/{kind}", tag = "admin", operation_id = "pauseJobKind",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("kind" = String, Path, description = "Registered job kind (for example `mail.send`).")),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn pause_job_kind(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(kind): Path<String>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    if !state.has_job_kind(&kind) {
        return Err(Error::not_found("job_kind").into());
    }
    let mut tx = state.db().rw().begin().await?;
    if jobs::pause_kind_in(&mut tx, &kind).await? {
        audit_in(&mut tx, &state, account, ip, "jobs.pause", &kind, json!({})).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Resumes a paused job kind and wakes workers to drain its queued jobs.
#[utoipa::path(
    delete, path = "/admin/jobs/paused/{kind}", tag = "admin", operation_id = "resumeJobKind",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("kind" = String, Path, description = "Job kind to resume.")),
    responses((status = 204)),
)]
pub(crate) async fn resume_job_kind(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(kind): Path<String>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    if jobs::resume_kind_in(&mut tx, &kind).await? {
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "jobs.resume",
            &kind,
            json!({}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
