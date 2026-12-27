//! Studio Agent Oversight API: live governance overview, Global Emergency Stop,
//! digest-bound tool approvals queue, and compiled `enforced` vs `advisory` rules.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use una_admin::{audit_in, require_admin, require_admin_change};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, SettingsGroup};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AgentsSettings;
use crate::governance::{
    AgentApprovalStatus, AgentRuleMode, compile_rule, ensure_not_stopped, reserve_high_severity,
};
use crate::run::{self, Agent};
use crate::tools::{self, Approver, ToolSeverity};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_oversight))
        .routes(routes!(set_emergency_stop))
        .routes(routes!(list_approvals))
        .routes(routes!(decide_approval))
        .routes(routes!(list_rules, create_rule))
        .routes(routes!(delete_rule))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AgentsOversight {
    pub emergency_stop: bool,
    pub daily_token_budget: u32,
    pub used_tokens_today: i64,
    pub reserved_tokens_today: i64,
    pub daily_high_severity_limit: u32,
    pub high_severity_today: i32,
    pub pending_approvals: i64,
    pub active_agents: i64,
    pub enforced_rules: i64,
    pub advisory_rules: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EmergencyStopRequest {
    pub stopped: bool,
    pub reason: Option<String>,
}

impl Validate for EmergencyStopRequest {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        self.reason = self
            .reason
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let mut checks = Checks::default();
        checks.fail_if(
            self.reason
                .as_ref()
                .is_some_and(|r| r.chars().count() > 500),
            "reason",
            "too_long",
            "Reason must be 500 characters or fewer.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AgentApprovalInfo {
    pub id: Id,
    pub run_id: Id,
    pub agent_id: Id,
    pub agent_name: String,
    pub tool_name: String,
    pub severity: String,
    pub input_json: String,
    pub rehearsal_summary: String,
    pub digest: String,
    pub status: AgentApprovalStatus,
    pub decided_by: Option<Id>,
    pub decision_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
    /// Why the run the call belongs to failed or was stopped: for an approved
    /// call, what its tool answered.
    pub run_error: Option<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ApprovalsQuery {
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    pub status: Option<AgentApprovalStatus>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DecideAgentApprovalRequest {
    #[schema(example = "0000000000000000000000000000000000000000000000000000000000000000")]
    pub digest: String,
    pub approved: bool,
    pub note: Option<String>,
}

impl Validate for DecideAgentApprovalRequest {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        self.digest = self.digest.trim().to_ascii_lowercase();
        self.note = self
            .note
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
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
            self.note.as_ref().is_some_and(|n| n.chars().count() > 500),
            "note",
            "too_long",
            "Note must be 500 characters or fewer.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AgentRuleInfo {
    pub id: Id,
    pub name: String,
    pub mode: AgentRuleMode,
    pub kind: String,
    pub config_json: String,
    pub guidance: String,
    pub enabled: bool,
    pub created_by: Option<Id>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewAgentRule {
    #[schema(example = "Block feed posts")]
    pub name: String,
    pub mode: AgentRuleMode,
    #[schema(example = "deny_tool")]
    pub kind: String,
    #[schema(example = "{\"tool\":\"post_to_feed\"}")]
    pub config_json: String,
    #[serde(default)]
    pub guidance: String,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl Validate for NewAgentRule {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        self.name = self.name.trim().to_owned();
        self.kind = self.kind.trim().to_owned();
        self.guidance = self.guidance.trim().to_owned();
        let mut checks = Checks::default();
        checks.fail_if(
            self.name.is_empty() || self.name.chars().count() > 120,
            "name",
            "invalid_length",
            "Name must be 1 to 120 characters.",
        );
        let parsed = match serde_json::from_str::<Value>(&self.config_json) {
            Ok(v) if v.is_object() => v,
            _ => {
                checks.fail(
                    "config_json",
                    "malformed",
                    "config_json must be a JSON object.",
                );
                return checks.finish(self);
            }
        };
        if let Err(errors) = compile_rule(self.mode, &self.kind, &parsed, &self.guidance) {
            for e in errors {
                checks.fail(e.field, e.code, e.message);
            }
        }
        checks.finish(self)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

async fn load_oversight(state: &AppState) -> una_core::Result<AgentsOversight> {
    let settings = state.settings().get::<AgentsSettings>();
    let day = state.clock().database_now().date_naive();
    let row = sqlx::query!(
        r#"SELECT
               COALESCE((SELECT used_tokens FROM agent_budget_usage WHERE day = $1), 0)::bigint AS "used!",
               COALESCE((SELECT reserved_tokens FROM agent_budget_usage WHERE day = $1), 0)::bigint AS "reserved!",
               COALESCE((SELECT high_severity_actions FROM agent_budget_usage WHERE day = $1), 0)::int AS "high!",
               (SELECT count(*) FROM agent_approvals WHERE status = 'pending')::bigint AS "pending_approvals!",
               (SELECT count(*) FROM agents WHERE active)::bigint AS "active_agents!",
               (SELECT count(*) FROM agent_rules WHERE enabled AND mode = 'enforced')::bigint AS "enforced_rules!",
               (SELECT count(*) FROM agent_rules WHERE enabled AND mode = 'advisory')::bigint AS "advisory_rules!""#,
        day,
    )
    .fetch_one(state.db().ro())
    .await?;
    Ok(AgentsOversight {
        emergency_stop: settings.emergency_stop,
        daily_token_budget: settings.daily_token_budget,
        used_tokens_today: row.used,
        reserved_tokens_today: row.reserved,
        daily_high_severity_limit: settings.daily_high_severity_limit,
        high_severity_today: row.high,
        pending_approvals: row.pending_approvals,
        active_agents: row.active_agents,
        enforced_rules: row.enforced_rules,
        advisory_rules: row.advisory_rules,
    })
}

/// Live agent governance summary: emergency stop state, budgets, pending approvals, and rules.
#[utoipa::path(
    get, path = "/admin/agents/oversight", tag = "agents", operation_id = "getAgentsOversight",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses((status = 200, body = AgentsOversight)),
)]
pub(super) async fn get_oversight(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<AgentsOversight>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    Ok(Json(load_oversight(&state).await?))
}

/// Engages or releases the Global Emergency Stop for all site agents.
#[utoipa::path(
    post, path = "/admin/agents/emergency-stop", tag = "agents", operation_id = "setAgentsEmergencyStop",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    request_body = EmergencyStopRequest,
    responses((status = 200, body = AgentsOversight)),
)]
pub(super) async fn set_emergency_stop(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(req): Valid<EmergencyStopRequest>,
) -> ApiResult<Json<AgentsOversight>> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let mut updated = (*state.settings().get::<AgentsSettings>()).clone();
    updated.emergency_stop = req.stopped;
    let value = serde_json::to_value(&updated).map_err(anyhow::Error::from)?;
    let mut tx = state.db().rw().begin().await?;
    let written = state
        .settings()
        .write_json(&mut tx, AgentsSettings::KEY, value)
        .await?;
    let mut halted_runs = 0_u64;
    let mut cancelled_approvals = 0_u64;
    let mut dropped_jobs = 0_u64;
    if req.stopped {
        halted_runs = sqlx::query!(
            "UPDATE agent_runs
             SET status = 'stopped', error = 'Halted by global emergency stop.', finished_at = now()
             WHERE status IN ('running', 'awaiting_approval')"
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        cancelled_approvals = sqlx::query!(
            "UPDATE agent_approvals
             SET status = 'cancelled', decided_by = $1, decision_note = $2, decided_at = now()
             WHERE status = 'pending'",
            by.get(),
            req.reason.as_deref().unwrap_or("Global emergency stop"),
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        dropped_jobs =
            sqlx::query!("DELETE FROM jobs WHERE kind = 'agents.run' AND status = 'queued'")
                .execute(&mut *tx)
                .await?
                .rows_affected();
    }
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.emergency_stop",
        "site",
        json!({
            "stopped": req.stopped,
            "reason": req.reason,
            "halted_runs": halted_runs,
            "cancelled_approvals": cancelled_approvals,
            "dropped_jobs": dropped_jobs,
        }),
    )
    .await?;
    una_admin::revisions::announce_change(&mut tx).await?;
    tx.commit().await?;
    written.committed();
    Ok(Json(load_oversight(&state).await?))
}

/// Lists digest-bound agent tool approvals, newest first.
#[utoipa::path(
    get, path = "/admin/agents/approvals", tag = "agents", operation_id = "listAgentApprovals",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(ApprovalsQuery),
    responses((status = 200, body = Page<AgentApprovalInfo>)),
)]
pub(super) async fn list_approvals(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ApprovalsQuery>,
) -> ApiResult<Json<Page<AgentApprovalInfo>>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let page = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after = page.after::<Cursor>()?.map(|c| c.0.get());
    let rows = sqlx::query!(
        r#"SELECT ap.id, ap.run_id, ap.agent_id, a.name AS agent_name,
                  ap.tool_name, ap.severity, ap.input_json, ap.rehearsal_summary,
                  ap.digest, ap.status AS "status: AgentApprovalStatus",
                  ap.decided_by, ap.decision_note, ap.created_at, ap.decided_at,
                  r.error AS run_error
           FROM agent_approvals ap
           JOIN agents a ON a.id = ap.agent_id
           JOIN agent_runs r ON r.id = ap.run_id
           WHERE ($1::agent_approval_status IS NULL OR ap.status = $1)
             AND ap.id < COALESCE($2::bigint, 9223372036854775807)
           ORDER BY ap.id DESC
           LIMIT $3"#,
        query.status as Option<AgentApprovalStatus>,
        after,
        page.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let items: Vec<AgentApprovalInfo> = rows
        .into_iter()
        .map(|r| AgentApprovalInfo {
            id: Id::from_raw(r.id),
            run_id: Id::from_raw(r.run_id),
            agent_id: Id::from_raw(r.agent_id),
            agent_name: r.agent_name,
            tool_name: r.tool_name,
            severity: r.severity,
            input_json: r.input_json,
            rehearsal_summary: r.rehearsal_summary,
            digest: r.digest,
            status: r.status,
            decided_by: r.decided_by.map(Id::from_raw),
            decision_note: r.decision_note,
            created_at: r.created_at,
            decided_at: r.decided_at,
            run_error: r.run_error,
        })
        .collect();
    Ok(Json(Page::from_overfetch(items, page.limit(), |a| {
        Cursor(a.id)
    })))
}

/// Claims a pending approval for `by`, in the caller's transaction: of two
/// decisions at once one gets it, and the other is `409
/// approval_not_pending`. The decision's audit row commits with it.
async fn claim(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    (by, ip): (Id, ClientIp),
    row: &AgentApprovalInfo,
    req: &DecideAgentApprovalRequest,
) -> una_core::Result<()> {
    let status = if req.approved {
        AgentApprovalStatus::Running
    } else {
        AgentApprovalStatus::Rejected
    };
    let claimed = sqlx::query!(
        "UPDATE agent_approvals
         SET status = $2, decided_by = $3, decision_note = $4, decided_at = now()
         WHERE id = $1 AND status = 'pending'",
        row.id.get(),
        status as AgentApprovalStatus,
        by.get(),
        req.note,
    )
    .execute(&mut *tx)
    .await?;
    if claimed.rows_affected() == 0 {
        return Err(Error::conflict("approval_not_pending"));
    }
    audit_in(
        tx,
        state,
        by,
        ip,
        "agents.approval.decide",
        &row.id.to_string(),
        json!({
            "approved": req.approved,
            "tool": row.tool_name,
            "severity": row.severity,
            "digest": row.digest,
            "proposed_by_agent": row.agent_id,
            "note": req.note,
        }),
    )
    .await
}

/// Runs a claimed call and records what came of it. Nothing runs it again:
/// if this process dies meanwhile, `agents.settle_approvals` says so on the
/// run.
async fn run_claimed(
    state: AppState,
    agent: Agent,
    row: AgentApprovalInfo,
    input: Value,
    approver: Approver,
) -> una_core::Result<()> {
    let (out, failed) = tools::run(
        &state,
        &agent,
        &row.tool_name,
        Some(&input),
        Some(&approver),
    )
    .await;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE agent_approvals SET status = 'approved' WHERE id = $1",
        row.id.get()
    )
    .execute(&mut *tx)
    .await?;
    let outcome = if failed {
        RunOutcome::Failed(&out)
    } else {
        RunOutcome::Done(&out)
    };
    finish_run(&mut tx, row.run_id, outcome).await?;
    tx.commit().await?;
    Ok(())
}

enum RunOutcome<'a> {
    Done(&'a str),
    Failed(&'a str),
}

/// Ends the run that was waiting for the decision. A chat's run without its
/// chat was erased with the account it was for (`erase.rs`), so what the tool
/// answered since isn't kept.
async fn finish_run(
    tx: &mut sqlx::PgConnection,
    run: Id,
    outcome: RunOutcome<'_>,
) -> una_core::Result<()> {
    let (status, output, error) = match outcome {
        RunOutcome::Done(out) => ("done", out, None),
        RunOutcome::Failed(why) => ("failed", "", Some(why)),
    };
    sqlx::query!(
        "UPDATE agent_runs
         SET status = $2::text::agent_run_status, finished_at = now(),
             output = CASE WHEN trigger = 'chat' AND thread_id IS NULL THEN '' ELSE $3 END,
             error = CASE WHEN trigger = 'chat' AND thread_id IS NULL THEN NULL ELSE $4 END
         WHERE id = $1",
        run.get(),
        status,
        output.chars().take(4000).collect::<String>(),
        error.map(|e| e.chars().take(500).collect::<String>()),
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// Claims an approval, then runs its tool as the approver. Everything that
/// can refuse the decision is checked before the claim, which leaves it
/// pending for someone who may.
async fn approve(
    state: &AppState,
    viewer: Viewer,
    (by, ip): (Id, ClientIp),
    row: AgentApprovalInfo,
    req: &DecideAgentApprovalRequest,
) -> una_core::Result<()> {
    ensure_not_stopped(state)?;
    let agent = run::load(state, row.agent_id)
        .await?
        .ok_or(Error::not_found("agent"))?;
    let input: Value = serde_json::from_str(&row.input_json).unwrap_or(Value::Null);
    if let Some(permission) = tools::admin_permission(&row.tool_name, &input) {
        require_admin(state, &viewer, permission).await?;
    }
    let mut tx = state.db().rw().begin().await?;
    claim(&mut tx, state, (by, ip), &row, req).await?;
    if ToolSeverity::parse(&row.severity).is_some_and(ToolSeverity::is_high_risk) {
        reserve_high_severity(&mut tx, state).await?;
    }
    tx.commit().await?;
    // On a task of its own: a client that goes away, or a request that times
    // out, drops this handler, and mustn't stop the tool halfway.
    let approver = Approver { viewer, ip };
    tokio::spawn(run_claimed(state.clone(), agent, row, input, approver))
        .await
        .map_err(|e| Error::Internal(e.into()))?
}

/// Approves or rejects a pending digest-bound agent tool call.
///
/// An approved call runs once, before this answers. One that uses the admin
/// API runs with the permissions of whoever approved it, who must hold the
/// one it needs. `run_error` says why the tool failed, if it did.
#[utoipa::path(
    post, path = "/admin/agents/approvals/{id}/decide", tag = "agents", operation_id = "decideAgentApproval",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    request_body = DecideAgentApprovalRequest,
    responses(
        (status = 200, body = AgentApprovalInfo),
        (status = 403, description = "`permission_denied`, also for a permission the tool needs and the viewer lacks.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`approval_not_pending` or `approval_digest_mismatch`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(super) async fn decide_approval(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(req): Valid<DecideAgentApprovalRequest>,
) -> ApiResult<Json<AgentApprovalInfo>> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let row = fetch_approval(&state, id)
        .await?
        .ok_or(Error::not_found("agent approval"))?;
    if row.status != AgentApprovalStatus::Pending {
        return Err(Error::conflict("approval_not_pending").into());
    }
    if row.digest != req.digest {
        return Err(Error::conflict("approval_digest_mismatch").into());
    }
    if req.approved {
        approve(&state, viewer, (by, ip), row, &req).await?;
    } else {
        let mut tx = state.db().rw().begin().await?;
        claim(&mut tx, &state, (by, ip), &row, &req).await?;
        finish_run(
            &mut tx,
            row.run_id,
            RunOutcome::Done("Rejected by operator."),
        )
        .await?;
        tx.commit().await?;
    }
    let info = fetch_approval(&state, id)
        .await?
        .ok_or(Error::not_found("agent approval"))?;
    Ok(Json(info))
}

async fn fetch_approval(state: &AppState, id: Id) -> una_core::Result<Option<AgentApprovalInfo>> {
    let row = sqlx::query!(
        r#"SELECT ap.id, ap.run_id, ap.agent_id, a.name AS agent_name,
                  ap.tool_name, ap.severity, ap.input_json, ap.rehearsal_summary,
                  ap.digest, ap.status AS "status: AgentApprovalStatus",
                  ap.decided_by, ap.decision_note, ap.created_at, ap.decided_at,
                  r.error AS run_error
           FROM agent_approvals ap
           JOIN agents a ON a.id = ap.agent_id
           JOIN agent_runs r ON r.id = ap.run_id
           WHERE ap.id = $1"#,
        id.get(),
    )
    .fetch_optional(state.db().rw())
    .await?;
    Ok(row.map(|r| AgentApprovalInfo {
        id: Id::from_raw(r.id),
        run_id: Id::from_raw(r.run_id),
        agent_id: Id::from_raw(r.agent_id),
        agent_name: r.agent_name,
        tool_name: r.tool_name,
        severity: r.severity,
        input_json: r.input_json,
        rehearsal_summary: r.rehearsal_summary,
        digest: r.digest,
        status: r.status,
        decided_by: r.decided_by.map(Id::from_raw),
        decision_note: r.decision_note,
        created_at: r.created_at,
        decided_at: r.decided_at,
        run_error: r.run_error,
    }))
}

/// Lists compiled enforced and advisory agent governance rules, newest first.
#[utoipa::path(
    get, path = "/admin/agents/rules", tag = "agents", operation_id = "listAgentRules",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(PageRequest),
    responses((status = 200, body = Page<AgentRuleInfo>)),
)]
pub(super) async fn list_rules(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(page): Query<PageRequest>,
) -> ApiResult<Json<Page<AgentRuleInfo>>> {
    require_admin(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let after = page.after::<Cursor>()?.map(|c| c.0.get());
    let rows = sqlx::query!(
        r#"SELECT id, name, mode AS "mode: AgentRuleMode", kind, config, guidance,
                  enabled, created_by, created_at, updated_at
           FROM agent_rules
           WHERE id < COALESCE($1::bigint, 9223372036854775807)
           ORDER BY id DESC
           LIMIT $2"#,
        after,
        page.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let items: Vec<AgentRuleInfo> = rows
        .into_iter()
        .map(|r| AgentRuleInfo {
            id: Id::from_raw(r.id),
            name: r.name,
            mode: r.mode,
            kind: r.kind,
            config_json: r.config.to_string(),
            guidance: r.guidance,
            enabled: r.enabled,
            created_by: r.created_by.map(Id::from_raw),
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(items, page.limit(), |r| {
        Cursor(r.id)
    })))
}

/// Creates a compiled enforced rule or advisory prompt guidance rule.
#[utoipa::path(
    post, path = "/admin/agents/rules", tag = "agents", operation_id = "createAgentRule",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    request_body = NewAgentRule,
    responses(
        (status = 201, body = AgentRuleInfo),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(super) async fn create_rule(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(req): Valid<NewAgentRule>,
) -> ApiResult<(StatusCode, Json<AgentRuleInfo>)> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let config: Value = serde_json::from_str(&req.config_json)
        .map_err(|e| Error::invalid("config_json", "malformed", e.to_string()))?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"INSERT INTO agent_rules (id, name, mode, kind, config, guidance, enabled, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
           RETURNING created_at, updated_at"#,
        id.get(),
        req.name,
        req.mode as AgentRuleMode,
        req.kind,
        config,
        req.guidance,
        req.enabled,
        by.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.rule.create",
        &id.to_string(),
        json!({ "name": req.name, "mode": req.mode, "kind": req.kind, "enabled": req.enabled }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(AgentRuleInfo {
            id,
            name: req.name,
            mode: req.mode,
            kind: req.kind,
            config_json: config.to_string(),
            guidance: req.guidance,
            enabled: req.enabled,
            created_by: Some(by),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }),
    ))
}

/// Deletes an agent governance rule.
#[utoipa::path(
    delete, path = "/admin/agents/rules/{id}", tag = "agents", operation_id = "deleteAgentRule",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn delete_rule(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, una_admin::permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    let deleted = sqlx::query!("DELETE FROM agent_rules WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(Error::not_found("agent rule").into());
    }
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "agents.rule.delete",
        &id.to_string(),
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
