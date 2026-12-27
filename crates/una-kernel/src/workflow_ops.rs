//! Operator inspection, signaling, digest-bound approval decisions, and
//! cancellation over durable workflows (`workflows` + `workflow_steps`).
//!
//! All mutating operations take a `&mut PgConnection` (`*_in`) so callers
//! record their audit row in the exact same transaction as the state transition.
//!
//! The end of the file is what the queue calls when a workflow's job ends,
//! dies, is retried or is forgotten (the rule is in `workflow`'s module doc).
//! Those lock a job's row before its workflow's, and workflows by id.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use una_core::Id;
use una_db::Db;

use crate::jobs::Job;
use crate::state::AppState;
use crate::workflow::{
    ApprovalOutcome, WorkflowRunJob, WorkflowStatus, WorkflowStepStatus, enqueue_run,
};

/// Filter for [`list`].
#[derive(Debug, Clone, Default)]
pub struct WorkflowListFilter {
    pub status: Option<WorkflowStatus>,
    pub kind: Option<String>,
    /// Only those that wait for this now. One that failed while it waited
    /// still has its `wait_kind`, and isn't among them.
    pub wait_kind: Option<String>,
    pub before: Option<Id>,
    pub limit: i64,
}

/// Summary row for one workflow in list views.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowSummary {
    pub id: Id,
    pub kind: String,
    pub status: WorkflowStatus,
    pub unique_key: Option<String>,
    pub wait_kind: Option<String>,
    pub wait_step: Option<String>,
    pub wait_key: Option<String>,
    pub wait_digest: Option<String>,
    pub wake_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// One recorded step inside [`WorkflowDetail`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowStepInfo {
    pub step_key: String,
    pub status: WorkflowStepStatus,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub attempts: i32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// Full details of one workflow including its ordered checkpointed steps.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowDetail {
    pub id: Id,
    pub kind: String,
    pub status: WorkflowStatus,
    pub input: Value,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub unique_key: Option<String>,
    pub wait_kind: Option<String>,
    pub wait_step: Option<String>,
    pub wait_key: Option<String>,
    pub wait_digest: Option<String>,
    pub wait_payload: Option<Value>,
    pub wake_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub steps: Vec<WorkflowStepInfo>,
}

/// Aggregate workflow counts and registered kinds for Studio's overview.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowsOverview {
    pub running: i64,
    pub waiting: i64,
    pub pending_approvals: i64,
    pub completed: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub registered_kinds: Vec<String>,
}

/// Counts of workflows by status plus pending approval pauses.
pub async fn overview(db: &Db, registered_kinds: Vec<String>) -> sqlx::Result<WorkflowsOverview> {
    let counts = sqlx::query!(
        r#"SELECT
               count(*) FILTER (WHERE status = 'running') AS "running!",
               count(*) FILTER (WHERE status = 'waiting') AS "waiting!",
               count(*) FILTER (WHERE status = 'waiting' AND wait_kind = 'approval') AS "pending_approvals!",
               count(*) FILTER (WHERE status = 'completed') AS "completed!",
               count(*) FILTER (WHERE status = 'failed') AS "failed!",
               count(*) FILTER (WHERE status = 'cancelled') AS "cancelled!"
           FROM workflows"#
    )
    .fetch_one(db.ro())
    .await?;
    Ok(WorkflowsOverview {
        running: counts.running,
        waiting: counts.waiting,
        pending_approvals: counts.pending_approvals,
        completed: counts.completed,
        failed: counts.failed,
        cancelled: counts.cancelled,
        registered_kinds,
    })
}

/// Lists workflows matching `filter`, newest first (keyset on `id DESC`).
pub async fn list(db: &Db, filter: &WorkflowListFilter) -> sqlx::Result<Vec<WorkflowSummary>> {
    let limit = filter.limit.clamp(1, 200);
    let before = filter.before.map(Id::get);
    sqlx::query_as!(
        WorkflowSummary,
        r#"SELECT id AS "id: Id", kind, status AS "status: WorkflowStatus",
                  unique_key, wait_kind, wait_step, wait_key, wait_digest,
                  wake_at, error, created_at, updated_at, finished_at
           FROM workflows
           WHERE ($1::workflow_status IS NULL OR status = $1)
             AND ($2::text IS NULL OR kind = $2)
             AND ($3::text IS NULL OR (status = 'waiting' AND wait_kind = $3))
             AND id < COALESCE($4::bigint, 9223372036854775807)
           ORDER BY id DESC
           LIMIT $5"#,
        filter.status as Option<WorkflowStatus>,
        filter.kind.as_deref(),
        filter.wait_kind.as_deref(),
        before,
        limit,
    )
    .fetch_all(db.ro())
    .await
}

/// Reads a single workflow and all of its steps by id.
pub async fn show(db: &Db, id: Id) -> sqlx::Result<Option<WorkflowDetail>> {
    let Some(wf) = sqlx::query!(
        r#"SELECT id AS "id: Id", kind, status AS "status: WorkflowStatus",
                  input, output, error, unique_key, wait_kind, wait_step,
                  wait_key, wait_digest, wait_payload, wake_at,
                  created_at, updated_at, finished_at
           FROM workflows WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(db.ro())
    .await?
    else {
        return Ok(None);
    };
    let steps = sqlx::query_as!(
        WorkflowStepInfo,
        r#"SELECT step_key, status AS "status: WorkflowStepStatus",
                  output, error, attempts, started_at, finished_at
           FROM workflow_steps
           WHERE workflow_id = $1
           ORDER BY started_at, step_key"#,
        id.get(),
    )
    .fetch_all(db.ro())
    .await?;
    Ok(Some(WorkflowDetail {
        id: wf.id,
        kind: wf.kind,
        status: wf.status,
        input: wf.input,
        output: wf.output,
        error: wf.error,
        unique_key: wf.unique_key,
        wait_kind: wf.wait_kind,
        wait_step: wf.wait_step,
        wait_key: wf.wait_key,
        wait_digest: wf.wait_digest,
        wait_payload: wf.wait_payload,
        wake_at: wf.wake_at,
        created_at: wf.created_at,
        updated_at: wf.updated_at,
        finished_at: wf.finished_at,
        steps,
    }))
}

/// Delivers `payload` to every workflow waiting on `event_key`, resuming each
/// in the caller's transaction. Returns how many workflows were resumed.
pub async fn signal_in(
    conn: &mut PgConnection,
    state: &AppState,
    event_key: &str,
    payload: Value,
) -> una_core::Result<u64> {
    let waiting = sqlx::query!(
        r#"SELECT id AS "id: Id", wait_step
           FROM workflows
           WHERE status = 'waiting' AND wait_kind = 'event' AND wait_key = $1
           ORDER BY id
           FOR UPDATE"#,
        event_key,
    )
    .fetch_all(&mut *conn)
    .await?;
    let outcome = json!({ "outcome": "received", "payload": payload });
    let mut resumed = 0;
    for row in waiting {
        let Some(step_key) = row.wait_step else {
            continue;
        };
        sqlx::query!(
            "INSERT INTO workflow_steps (workflow_id, step_key, status, output, attempts, finished_at)
             VALUES ($1, $2, 'completed', $3, 1, now())
             ON CONFLICT (workflow_id, step_key) DO UPDATE SET
                 status = 'completed',
                 output = EXCLUDED.output,
                 error = NULL,
                 finished_at = now()",
            row.id.get(),
            step_key,
            outcome,
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE workflows
             SET status = 'running', wait_kind = NULL, wait_step = NULL,
                 wait_key = NULL, wait_digest = NULL, wait_payload = NULL,
                 wake_at = NULL, updated_at = now()
             WHERE id = $1",
            row.id.get(),
        )
        .execute(&mut *conn)
        .await?;
        enqueue_run(
            conn,
            state,
            row.id,
            None,
            format!("wf:{}:resume:{step_key}", row.id),
        )
        .await?;
        resumed += 1;
    }
    Ok(resumed)
}

/// Parameters for [`decide_approval_in`].
#[derive(Debug, Clone)]
pub struct ApprovalDecision {
    pub workflow_id: Id,
    pub step_key: String,
    pub digest: String,
    pub approved: bool,
    pub by: Id,
    pub note: Option<String>,
}

/// Why [`decide_approval_in`] refused an approval decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalError {
    NotFound,
    NotWaiting,
    DigestMismatch,
}

/// Records a single-use, digest-bound operator approval or rejection for a
/// waiting workflow step and queues its next turn in the caller's transaction.
pub async fn decide_approval_in(
    conn: &mut PgConnection,
    state: &AppState,
    decision: ApprovalDecision,
) -> una_core::Result<Result<(), ApprovalError>> {
    let Some(row) = sqlx::query!(
        r#"SELECT status AS "status: WorkflowStatus", wait_kind, wait_step, wait_digest
           FROM workflows WHERE id = $1 FOR UPDATE"#,
        decision.workflow_id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(Err(ApprovalError::NotFound));
    };
    if row.status != WorkflowStatus::Waiting
        || row.wait_kind.as_deref() != Some("approval")
        || row.wait_step.as_deref() != Some(decision.step_key.as_str())
    {
        return Ok(Err(ApprovalError::NotWaiting));
    }
    if row.wait_digest.as_deref() != Some(decision.digest.as_str()) {
        return Ok(Err(ApprovalError::DigestMismatch));
    }
    let decided_at = state.clock().now();
    let outcome = if decision.approved {
        ApprovalOutcome::Approved {
            by: decision.by,
            note: decision.note,
            decided_at,
        }
    } else {
        ApprovalOutcome::Rejected {
            by: decision.by,
            note: decision.note,
            decided_at,
        }
    };
    let output = serde_json::to_value(&outcome).map_err(|e| {
        una_core::Error::Internal(anyhow::anyhow!("serializing approval outcome: {e}"))
    })?;
    sqlx::query!(
        "INSERT INTO workflow_steps (workflow_id, step_key, status, output, attempts, finished_at)
         VALUES ($1, $2, 'completed', $3, 1, now())
         ON CONFLICT (workflow_id, step_key) DO UPDATE SET
             status = 'completed',
             output = EXCLUDED.output,
             error = NULL,
             finished_at = now()",
        decision.workflow_id.get(),
        decision.step_key,
        output,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE workflows
         SET status = 'running', wait_kind = NULL, wait_step = NULL,
             wait_key = NULL, wait_digest = NULL, wait_payload = NULL,
             wake_at = NULL, updated_at = now()
         WHERE id = $1",
        decision.workflow_id.get(),
    )
    .execute(&mut *conn)
    .await?;
    enqueue_run(
        conn,
        state,
        decision.workflow_id,
        None,
        format!("wf:{}:resume:{}", decision.workflow_id, decision.step_key),
    )
    .await?;
    Ok(Ok(()))
}

/// Outcome of [`cancel_in`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    Cancelled,
    NotFound,
    AlreadyFinished,
}

/// Cancels an active (`running` or `waiting`) workflow in the caller's transaction.
pub async fn cancel_in(conn: &mut PgConnection, id: Id) -> sqlx::Result<CancelOutcome> {
    let Some(status) = sqlx::query_scalar!(
        r#"SELECT status AS "status: WorkflowStatus" FROM workflows WHERE id = $1 FOR UPDATE"#,
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(CancelOutcome::NotFound);
    };
    if status.is_terminal() {
        return Ok(CancelOutcome::AlreadyFinished);
    }
    sqlx::query!(
        "UPDATE workflows
         SET status = 'cancelled', wait_kind = NULL, wait_step = NULL,
             wait_key = NULL, wait_digest = NULL, wait_payload = NULL,
             wake_at = NULL, updated_at = now(), finished_at = now()
         WHERE id = $1",
        id.get(),
    )
    .execute(&mut *conn)
    .await?;
    Ok(CancelOutcome::Cancelled)
}

/// Jobs that run a workflow's turns, each with its workflow: `jobs[i]` is
/// for `workflows[i]`, as `unnest` takes them.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    jobs: Vec<i64>,
    workflows: Vec<i64>,
}

impl Turns {
    /// Reads jobs with the `workflow_id` in their payload as it stands. A
    /// job without a readable one is no workflow's, and must not stop what
    /// is done about the others.
    fn read(jobs: impl Iterator<Item = (i64, Option<String>)>) -> Self {
        let (jobs, workflows) = jobs
            .filter_map(|(job, workflow)| Some((job, workflow?.parse::<Id>().ok()?.get())))
            .unzip();
        Self { jobs, workflows }
    }

    /// Those of the jobs `ids` that are workflows'.
    async fn of(conn: &mut PgConnection, ids: &[Id]) -> sqlx::Result<Self> {
        let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
        let rows = sqlx::query!(
            "SELECT id, payload->>'workflow_id' AS workflow
             FROM jobs WHERE id = ANY($1) AND kind = $2",
            &ids,
            WorkflowRunJob::KIND,
        )
        .fetch_all(conn)
        .await?;
        Ok(Self::read(rows.into_iter().map(|r| (r.id, r.workflow))))
    }

    /// The dead ones that can be retried together, locked. The caller queues
    /// these and no others: one that dies meanwhile has a workflow that
    /// wouldn't be reopened, and one forgotten a workflow left without a job.
    pub(crate) async fn retryable(conn: &mut PgConnection) -> sqlx::Result<Self> {
        let rows = sqlx::query!(
            "SELECT id, payload->>'workflow_id' AS workflow
             FROM jobs
             WHERE status = 'dead' AND kind = $1
               AND (unique_key IS NULL OR NOT EXISTS (
                   SELECT 1 FROM jobs live
                   WHERE live.unique_key = jobs.unique_key AND live.status <> 'dead'
               ))
             ORDER BY id
             FOR UPDATE",
            WorkflowRunJob::KIND,
        )
        .fetch_all(&mut *conn)
        .await?;
        Self::read(rows.into_iter().map(|r| (r.id, r.workflow)))
            .with_free_keys(conn)
            .await
    }

    pub(crate) fn jobs(&self) -> &[i64] {
        &self.jobs
    }

    /// Leaves out those whose failed workflow can't come back beside the
    /// others: an active workflow has its key, or a newer one of these will.
    async fn with_free_keys(mut self, conn: &mut PgConnection) -> sqlx::Result<Self> {
        if self.jobs.is_empty() {
            return Ok(self);
        }
        let held = sqlx::query_scalar!(
            r#"WITH failed AS (
                   SELECT t.workflow, w.kind, w.unique_key,
                          dense_rank() OVER (
                              PARTITION BY w.kind, w.unique_key ORDER BY w.id DESC
                          ) AS turn
                   FROM unnest($1::bigint[]) AS t (workflow)
                   JOIN workflows w ON w.id = t.workflow
                   WHERE w.status = 'failed' AND w.job_died AND w.unique_key IS NOT NULL
               )
               SELECT workflow AS "workflow!" FROM failed
               WHERE turn > 1 OR EXISTS (
                   SELECT 1 FROM workflows active
                   WHERE active.kind = failed.kind
                     AND active.unique_key = failed.unique_key
                     AND active.status IN ('running', 'waiting')
               )"#,
            &self.workflows,
        )
        .fetch_all(conn)
        .await?;
        let held: HashSet<i64> = held.into_iter().collect();
        (self.jobs, self.workflows) = std::iter::zip(self.jobs, self.workflows)
            .filter(|(_, workflow)| !held.contains(workflow))
            .unzip();
        Ok(self)
    }

    /// Those that would have gone on with their workflow and that nothing
    /// replaces, one for each workflow, which is locked.
    ///
    /// A workflow that waits until a time goes on with the job that wakes it,
    /// and one that waits for as long as it takes needs none. A running one
    /// goes on with any job that has begun a turn or may begin one now, which
    /// one left over from a wait that ended early, and not due yet, may not.
    async fn driving(self, conn: &mut PgConnection) -> sqlx::Result<Self> {
        if self.jobs.is_empty() {
            return Ok(self);
        }
        sqlx::query!(
            "SELECT id FROM workflows WHERE id = ANY($1) ORDER BY id FOR UPDATE",
            &self.workflows,
        )
        .fetch_all(&mut *conn)
        .await?;
        // Asked once the workflows are held, not in the statement that
        // waits for them: that one wouldn't see the job a change it waited
        // for has queued. Nor is `now()` late enough: that is when this
        // transaction began, and the job may have been queued since. The
        // other jobs are found by the keys they can have, which are indexed.
        let rows = sqlx::query!(
            r#"SELECT DISTINCT ON (w.id) j.id AS job, w.id AS workflow
               FROM unnest($1::bigint[], $2::bigint[]) AS t (job, workflow)
               JOIN jobs j ON j.id = t.job
               JOIN workflows w ON w.id = t.workflow
               WHERE (w.status = 'waiting' AND w.wake_at IS NOT NULL
                      AND j.unique_key = 'wf:' || w.id || ':wake:' || w.wait_step)
                  OR (w.status = 'running'
                      AND NOT EXISTS (
                          SELECT 1 FROM jobs other
                          WHERE other.status <> 'dead'
                            AND other.id <> ALL ($1)
                            AND (other.attempts > 0 OR other.run_at <= clock_timestamp())
                            AND other.unique_key = ANY (ARRAY(
                                SELECT 'wf:' || w.id || ':start'
                                UNION ALL
                                SELECT 'wf:' || w.id || made_for || s.step_key
                                FROM workflow_steps s
                                CROSS JOIN unnest(ARRAY[':wake:', ':resume:']) AS made_for
                                WHERE s.workflow_id = w.id
                            ))
                      ))
               ORDER BY w.id, j.id DESC"#,
            &self.jobs,
            &self.workflows,
        )
        .fetch_all(conn)
        .await?;
        let (jobs, workflows) = rows.into_iter().map(|r| (r.job, r.workflow)).unzip();
        Ok(Self { jobs, workflows })
    }

    /// Brings the failed workflows of these dead jobs back, now that the
    /// jobs are queued again: to its step, or to its wait if it died before
    /// waking. One that is over for another reason stays over, also if it
    /// failed: a turn can end its workflow for good beside a job that died.
    ///
    /// Fails with a unique violation if another active workflow has the key
    /// of one of them.
    pub(crate) async fn reopen(&self, conn: &mut PgConnection) -> sqlx::Result<()> {
        if self.jobs.is_empty() {
            return Ok(());
        }
        sqlx::query!(
            "SELECT id FROM workflows WHERE id = ANY($1) ORDER BY id FOR UPDATE",
            &self.workflows,
        )
        .fetch_all(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE workflows
             SET status = CASE WHEN wait_kind IS NULL THEN 'running'::workflow_status
                               ELSE 'waiting'::workflow_status END,
                 job_died = false, error = NULL, finished_at = NULL, updated_at = now()
             WHERE id = ANY($1) AND status = 'failed' AND job_died",
            &self.workflows,
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    /// Gives those of these queued jobs that wake a workflow the time it
    /// waits until. Run earlier, the job would find nothing to do and be
    /// gone when the time comes.
    async fn keep_wake_times(&self, conn: &mut PgConnection) -> sqlx::Result<()> {
        if self.jobs.is_empty() {
            return Ok(());
        }
        sqlx::query!(
            "UPDATE jobs j SET run_at = w.wake_at
             FROM unnest($1::bigint[], $2::bigint[]) AS t (job, workflow)
             JOIN workflows w ON w.id = t.workflow
             WHERE j.id = t.job AND w.status = 'waiting' AND w.wake_at > now()
               AND j.unique_key = 'wf:' || w.id || ':wake:' || w.wait_step",
            &self.jobs,
            &self.workflows,
        )
        .execute(conn)
        .await?;
        Ok(())
    }
}

/// Queues the job `id`, whose turn has ended, again if its workflow would go
/// on with it and with no other job: at once, or when the wait is over that
/// the workflow has come to. Returns whether it did; if not, the job is
/// done. The caller has the job's row.
///
/// That can't be known before the turn has ended: until then another job of
/// the workflow can die or be forgotten without ending it, because this one
/// is there.
pub(crate) async fn job_goes_on(conn: &mut PgConnection, id: Id) -> sqlx::Result<bool> {
    let turns = Turns::of(conn, &[id]).await?.driving(conn).await?;
    let Some(&workflow) = turns.workflows.first() else {
        return Ok(false);
    };
    sqlx::query!(
        "UPDATE jobs
         SET status = 'queued', attempts = 0, last_error = NULL,
             run_at = COALESCE((SELECT wake_at FROM workflows WHERE id = $2), now()),
             locked_by = NULL, locked_until = NULL, updated_at = now()
         WHERE id = $1",
        id.get(),
        workflow,
    )
    .execute(conn)
    .await?;
    Ok(true)
}

/// Fails the workflows that the jobs `ids`, dead as of this transaction,
/// would have gone on with. What a workflow waited for stays on it, for
/// [`Turns::reopen`].
pub(crate) async fn jobs_died(conn: &mut PgConnection, ids: &[Id]) -> sqlx::Result<()> {
    let ended = Turns::of(conn, ids).await?.driving(conn).await?;
    if ended.jobs.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE workflows w
         SET status = 'failed', job_died = true, error = j.last_error,
             updated_at = now(), finished_at = now()
         FROM unnest($1::bigint[], $2::bigint[]) AS t (job, workflow)
         JOIN jobs j ON j.id = t.job
         WHERE w.id = t.workflow",
        &ended.jobs,
        &ended.workflows,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Has the workflow of the job `id` go on with it, now that somebody has
/// queued the job again. `dead` is whether it was dead until then. Fails as
/// [`Turns::reopen`] does.
pub(crate) async fn job_retried(conn: &mut PgConnection, id: Id, dead: bool) -> sqlx::Result<()> {
    let turns = Turns::of(conn, &[id]).await?;
    if dead {
        turns.reopen(conn).await
    } else {
        turns.keep_wake_times(conn).await
    }
}

/// Cancels the workflow that the queued job `id`, about to be deleted, would
/// have gone on with, and returns it.
pub(crate) async fn job_forgotten(conn: &mut PgConnection, id: Id) -> sqlx::Result<Option<Id>> {
    let turns = Turns::of(conn, &[id]).await?.driving(conn).await?;
    let Some(workflow) = turns.workflows.first().copied().map(Id::from_raw) else {
        return Ok(None);
    };
    cancel_in(conn, workflow).await?;
    Ok(Some(workflow))
}
