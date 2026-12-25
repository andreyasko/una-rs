//! Studio Workflows inspector and digest-bound approval endpoints.
//!
//! Shares `una_kernel::workflow` operator primitives: reads require
//! `studio.configuration` (+ 2FA); mutations require a recent
//! `POST /me/confirm` and record an `admin_audit` row inside their transaction.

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
use una_kernel::workflow::{
    self, ApprovalDecision, ApprovalError, CancelOutcome, WorkflowDetail, WorkflowListFilter,
    WorkflowStatus, WorkflowStepInfo, WorkflowStepStatus, WorkflowSummary,
};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{audit_in, permissions, require_admin, require_admin_change};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_workflows))
        .routes(routes!(workflows_overview))
        .routes(routes!(get_workflow))
        .routes(routes!(cancel_workflow))
        .routes(routes!(approve_workflow))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminWorkflow {
    pub id: Id,
    pub kind: String,
    pub status: WorkflowStatus,
    pub unique_key: Option<String>,
    /// What a waiting workflow waits for (`sleep`, `event`, or `approval`). Also
    /// set on one that failed as its wait ran out, with what it waited for.
    pub wait_kind: Option<String>,
    pub wait_step: Option<String>,
    pub wait_key: Option<String>,
    /// Canonical digest required to decide a pending approval step.
    pub wait_digest: Option<String>,
    pub wake_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl From<WorkflowSummary> for AdminWorkflow {
    fn from(w: WorkflowSummary) -> Self {
        Self {
            id: w.id,
            kind: w.kind,
            status: w.status,
            unique_key: w.unique_key,
            wait_kind: w.wait_kind,
            wait_step: w.wait_step,
            wait_key: w.wait_key,
            wait_digest: w.wait_digest,
            wake_at: w.wake_at,
            error: w.error,
            created_at: w.created_at,
            updated_at: w.updated_at,
            finished_at: w.finished_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminWorkflowStep {
    pub step_key: String,
    pub status: WorkflowStepStatus,
    /// Serialized JSON output cached for this step, when completed.
    pub output_json: Option<String>,
    pub error: Option<String>,
    pub attempts: i32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl From<WorkflowStepInfo> for AdminWorkflowStep {
    fn from(s: WorkflowStepInfo) -> Self {
        Self {
            step_key: s.step_key,
            status: s.status,
            output_json: s.output.map(|v| v.to_string()),
            error: s.error,
            attempts: s.attempts,
            started_at: s.started_at,
            finished_at: s.finished_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminWorkflowDetail {
    pub id: Id,
    pub kind: String,
    pub status: WorkflowStatus,
    /// Serialized JSON input the workflow started with.
    pub input_json: String,
    /// Serialized JSON output once completed.
    pub output_json: Option<String>,
    pub error: Option<String>,
    pub unique_key: Option<String>,
    /// What a waiting workflow waits for (`sleep`, `event`, or `approval`). Also
    /// set on one that failed as its wait ran out, with what it waited for.
    pub wait_kind: Option<String>,
    pub wait_step: Option<String>,
    pub wait_key: Option<String>,
    pub wait_digest: Option<String>,
    /// Serialized JSON payload describing a pending approval request.
    pub wait_payload_json: Option<String>,
    pub wake_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub steps: Vec<AdminWorkflowStep>,
}

impl From<WorkflowDetail> for AdminWorkflowDetail {
    fn from(w: WorkflowDetail) -> Self {
        Self {
            id: w.id,
            kind: w.kind,
            status: w.status,
            input_json: w.input.to_string(),
            output_json: w.output.map(|v| v.to_string()),
            error: w.error,
            unique_key: w.unique_key,
            wait_kind: w.wait_kind,
            wait_step: w.wait_step,
            wait_key: w.wait_key,
            wait_digest: w.wait_digest,
            wait_payload_json: w.wait_payload.map(|v| v.to_string()),
            wake_at: w.wake_at,
            created_at: w.created_at,
            updated_at: w.updated_at,
            finished_at: w.finished_at,
            steps: w.steps.into_iter().map(AdminWorkflowStep::from).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminWorkflowsOverview {
    pub running: i64,
    pub waiting: i64,
    pub pending_approvals: i64,
    pub completed: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub registered_kinds: Vec<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WorkflowsQuery {
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// Filter by lifecycle status (`running`, `waiting`, `completed`, `failed`, `cancelled`).
    pub status: Option<WorkflowStatus>,
    /// Filter by exact workflow kind (for example `agents.plan_run`).
    pub kind: Option<String>,
    /// Only the workflows waiting now, by wait kind (`sleep`, `event`, `approval`).
    pub wait_kind: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

fn valid_kind(kind: &str) -> bool {
    let Some((module, name)) = kind.split_once('.') else {
        return false;
    };
    !module.is_empty()
        && !name.is_empty()
        && kind.len() <= 128
        && kind
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Counts of durable workflows by status, pending approvals, and registered kinds.
#[utoipa::path(
    get, path = "/admin/workflows/overview", tag = "admin", operation_id = "getWorkflowsOverview",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses((status = 200, body = AdminWorkflowsOverview)),
)]
async fn workflows_overview(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<AdminWorkflowsOverview>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let info = workflow::overview(state.db(), state.workflow_kinds().to_vec()).await?;
    Ok(Json(AdminWorkflowsOverview {
        running: info.running,
        waiting: info.waiting,
        pending_approvals: info.pending_approvals,
        completed: info.completed,
        failed: info.failed,
        cancelled: info.cancelled,
        registered_kinds: info.registered_kinds,
    }))
}

/// Durable workflows, newest first, filtered by status, kind, or wait kind.
#[utoipa::path(
    get, path = "/admin/workflows", tag = "admin", operation_id = "listWorkflows",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(WorkflowsQuery),
    responses((status = 200, body = Page<AdminWorkflow>)),
)]
async fn list_workflows(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<WorkflowsQuery>,
) -> ApiResult<Json<Page<AdminWorkflow>>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    if let Some(kind) = &query.kind
        && !valid_kind(kind)
    {
        return Err(Error::invalid("kind", "invalid", "A workflow kind is `module.name`.").into());
    }
    if let Some(wait_kind) = &query.wait_kind
        && !matches!(wait_kind.as_str(), "sleep" | "event" | "approval")
    {
        return Err(
            Error::invalid("wait_kind", "invalid", "Use sleep, event, or approval.").into(),
        );
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let before = request.after::<Cursor>()?.map(|c| c.0);
    let rows = workflow::list(
        state.db(),
        &WorkflowListFilter {
            status: query.status,
            kind: query.kind,
            wait_kind: query.wait_kind,
            before,
            limit: request.fetch_limit(),
        },
    )
    .await?;
    let items: Vec<AdminWorkflow> = rows.into_iter().map(AdminWorkflow::from).collect();
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |w: &AdminWorkflow| Cursor(w.id),
    )))
}

/// One durable workflow with its input, output, wait payload, and checkpointed step timeline.
#[utoipa::path(
    get, path = "/admin/workflows/{id}", tag = "admin", operation_id = "getWorkflow",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = AdminWorkflowDetail),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_workflow(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<AdminWorkflowDetail>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    let detail = workflow::show(state.db(), id)
        .await?
        .ok_or(Error::not_found("workflow"))?;
    Ok(Json(AdminWorkflowDetail::from(detail)))
}

/// Cancels a running or waiting workflow; terminal workflows answer `409 workflow_not_active`.
#[utoipa::path(
    post, path = "/admin/workflows/{id}/cancel", tag = "admin", operation_id = "cancelWorkflow",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`workflow_not_active`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn cancel_workflow(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    match workflow::cancel_in(&mut tx, id).await? {
        CancelOutcome::Cancelled => {
            audit_in(
                &mut tx,
                &state,
                by,
                ip,
                "workflow.cancel",
                &id.to_string(),
                json!({}),
            )
            .await?;
            tx.commit().await?;
            Ok(StatusCode::NO_CONTENT)
        }
        CancelOutcome::NotFound => Err(Error::not_found("workflow").into()),
        CancelOutcome::AlreadyFinished => Err(Error::conflict("workflow_not_active").into()),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ApproveWorkflowRequest {
    /// Step key currently suspended on an approval wait.
    #[schema(example = "approve")]
    pub step: String,
    /// Canonical digest from the waiting workflow (`wait_digest`); must match exactly.
    #[schema(example = "sha256:0000")]
    pub digest: String,
    /// `true` approves the step; `false` rejects it.
    pub approved: bool,
    /// Optional operator note recorded in the step outcome and audit log.
    #[serde(default)]
    pub note: Option<String>,
}

impl Validate for ApproveWorkflowRequest {
    type Checked = Self;

    fn validate(self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.step.trim().is_empty() || self.step.len() > 128,
            "step",
            "invalid",
            "Name the waiting approval step.",
        );
        checks.fail_if(
            self.digest.trim().is_empty() || self.digest.len() > 128,
            "digest",
            "invalid",
            "Provide the step's approval digest.",
        );
        if let Some(note) = &self.note {
            checks.fail_if(
                note.chars().count() > 1000,
                "note",
                "too_long",
                "Use at most 1000 characters.",
            );
        }
        checks.finish(self)
    }
}

/// Decides a pending digest-bound workflow approval step and resumes the workflow.
#[utoipa::path(
    post, path = "/admin/workflows/{id}/approve", tag = "admin", operation_id = "approveWorkflow",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    request_body = ApproveWorkflowRequest,
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`workflow_not_waiting` or `approval_digest_mismatch`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn approve_workflow(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(input): Valid<ApproveWorkflowRequest>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let note = input
        .note
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty());
    let mut tx = state.db().rw().begin().await?;
    let outcome = workflow::decide_approval_in(
        &mut tx,
        &state,
        ApprovalDecision {
            workflow_id: id,
            step_key: input.step.clone(),
            digest: input.digest.clone(),
            approved: input.approved,
            by,
            note: note.clone(),
        },
    )
    .await?;
    match outcome {
        Ok(()) => {
            audit_in(
                &mut tx,
                &state,
                by,
                ip,
                "workflow.approve",
                &id.to_string(),
                json!({
                    "step": input.step,
                    "digest": input.digest,
                    "approved": input.approved,
                    "note": note,
                }),
            )
            .await?;
            tx.commit().await?;
            Ok(StatusCode::NO_CONTENT)
        }
        Err(ApprovalError::NotFound) => Err(Error::not_found("workflow").into()),
        Err(ApprovalError::NotWaiting) => Err(Error::conflict("workflow_not_waiting").into()),
        Err(ApprovalError::DigestMismatch) => {
            Err(Error::conflict("approval_digest_mismatch").into())
        }
    }
}
