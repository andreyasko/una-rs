//! Durable multi-step workflows on Postgres (`workflows` + `workflow_steps`).
//!
//! A workflow runs inside a single built-in job kind (`kernel.workflow_run`) on
//! the existing `jobs` queue. Completed steps are checkpointed in
//! `workflow_steps` so retries and resumptions replay cached outputs without
//! re-executing side effects. Sleeps (`wait_until`), external events
//! (`wait_for_event`), and digest-bound approvals (`wait_for_approval`) suspend
//! the workflow into `status = 'waiting'` and release the worker thread
//! immediately; delayed wakeups or external signals enqueue the next
//! `kernel.workflow_run` job cleanly.
//!
//! A workflow that is running, or that waits until a time, has a live job to
//! go on with. Whatever ends that job for good ends the workflow in the same
//! transaction: it is failed when the job dies, and cancelled when an admin
//! forgets the job. Retrying the dead job brings the failed workflow back,
//! with its completed steps, to where it stopped.
//!
//! Turns can overlap, as any job's runs can. The first result recorded for a
//! step stands. A turn that comes to wait for what has already arrived ends
//! there, and leaves the workflow to the turn that arrival queued. When a
//! turn ends and there is no other to go on, as that one may be gone by then,
//! its own job is queued again.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use una_core::Id;

use crate::jobs::{Enqueue, Job};
use crate::state::AppState;
use crate::trace::Span;

pub use crate::workflow_ops::{
    ApprovalDecision, ApprovalError, CancelOutcome, WorkflowDetail, WorkflowListFilter,
    WorkflowStepInfo, WorkflowSummary, WorkflowsOverview, cancel_in, decide_approval_in, list,
    overview, show, signal_in,
};

const MAX_ERROR_LEN: usize = 4_000;

/// Lifecycle state of a durable workflow.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, utoipa::ToSchema,
)]
#[sqlx(type_name = "workflow_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum WorkflowStatus {
    Running,
    Waiting,
    Completed,
    Failed,
    Cancelled,
}

impl WorkflowStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Lifecycle state of a single checkpointed workflow step.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, utoipa::ToSchema,
)]
#[sqlx(type_name = "workflow_step_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum WorkflowStepStatus {
    Completed,
    Waiting,
    Failed,
}

/// Outcome returned by [`WorkflowContext::wait_for_event`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum WaitOutcome<T> {
    Received { payload: T },
    TimedOut,
}

/// Outcome returned by [`WorkflowContext::wait_for_approval`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ApprovalOutcome {
    Approved {
        by: Id,
        note: Option<String>,
        decided_at: DateTime<Utc>,
    },
    Rejected {
        by: Id,
        note: Option<String>,
        decided_at: DateTime<Utc>,
    },
    TimedOut,
}

/// Reason a workflow turn paused without finishing.
#[derive(Debug, Clone)]
pub enum Suspension {
    Sleep {
        step_key: String,
        wake_at: DateTime<Utc>,
    },
    Event {
        step_key: String,
        event_key: String,
        wake_at: Option<DateTime<Utc>>,
    },
    Approval {
        step_key: String,
        digest: String,
        payload: Value,
        wake_at: Option<DateTime<Utc>>,
    },
}

impl Suspension {
    fn kind(&self) -> &'static str {
        match self {
            Self::Sleep { .. } => "sleep",
            Self::Event { .. } => "event",
            Self::Approval { .. } => "approval",
        }
    }

    fn step_key(&self) -> &str {
        match self {
            Self::Sleep { step_key, .. }
            | Self::Event { step_key, .. }
            | Self::Approval { step_key, .. } => step_key,
        }
    }

    fn wake_at(&self) -> Option<DateTime<Utc>> {
        match self {
            Self::Sleep { wake_at, .. } => Some(*wake_at),
            Self::Event { wake_at, .. } | Self::Approval { wake_at, .. } => *wake_at,
        }
    }
}

/// Error or suspension returned by a workflow turn.
#[derive(Debug)]
pub enum WorkflowError {
    /// Clean non-blocking pause (sleep, event, or approval).
    Suspend(Box<Suspension>),
    /// Transient failure: retried by the `jobs` queue with exponential backoff.
    Retryable(anyhow::Error),
    /// Permanent failure: immediately transitions the workflow to `failed`.
    Terminal(anyhow::Error),
}

impl WorkflowError {
    pub fn fail(err: impl Into<anyhow::Error>) -> Self {
        Self::Terminal(err.into())
    }
}

impl From<anyhow::Error> for WorkflowError {
    fn from(err: anyhow::Error) -> Self {
        Self::Retryable(err)
    }
}

impl From<sqlx::Error> for WorkflowError {
    fn from(err: sqlx::Error) -> Self {
        Self::Retryable(err.into())
    }
}

impl From<serde_json::Error> for WorkflowError {
    fn from(err: serde_json::Error) -> Self {
        Self::Terminal(err.into())
    }
}

impl From<una_core::Error> for WorkflowError {
    fn from(err: una_core::Error) -> Self {
        Self::Retryable(err.into())
    }
}

pub type WorkflowResult<T> = Result<T, WorkflowError>;

/// A compiled, registered durable workflow.
pub trait Workflow: Serialize + DeserializeOwned + Send + 'static {
    /// Stable, namespaced workflow kind prefixed with the module name (`agents.plan_run`).
    const KIND: &'static str;

    fn run(self, ctx: &mut WorkflowContext) -> impl Future<Output = WorkflowResult<Value>> + Send;
}

pub(crate) type WorkflowHandler = Arc<
    dyn for<'a> Fn(Value, &'a mut WorkflowContext) -> BoxFuture<'a, WorkflowResult<Value>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub(crate) struct WorkflowEntry {
    pub(crate) handler: WorkflowHandler,
}

impl WorkflowEntry {
    pub(crate) fn of<W: Workflow>() -> Self {
        Self {
            handler: Arc::new(|input, ctx| {
                Box::pin(async move {
                    let wf: W = serde_json::from_value(input)
                        .context("decoding workflow input")
                        .map_err(WorkflowError::Terminal)?;
                    wf.run(ctx).await
                })
            }),
        }
    }
}

/// Execution handle passed into [`Workflow::run`].
pub struct WorkflowContext {
    id: Id,
    kind: String,
    state: AppState,
    completed: HashMap<String, Value>,
}

impl WorkflowContext {
    pub fn id(&self) -> Id {
        self.id
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Runs `f` once and checkpoints its serialized result under `step_key`.
    /// Subsequent replays return the stored value without calling `f`.
    ///
    /// Two runs of a turn can overlap (delivery is at least once), and both
    /// may run `f`. The result recorded first stands, and the other run is
    /// given that one instead of its own.
    ///
    /// Anything put in the key at run time goes after a `:`, as in
    /// `notify:123`: traces name the step by what comes before it.
    pub async fn step<T, F, Fut>(&mut self, step_key: &str, f: F) -> WorkflowResult<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce(AppState) -> Fut,
        Fut: Future<Output = anyhow::Result<T>>,
    {
        if let Some(cached) = self.completed.get(step_key) {
            return serde_json::from_value(cached.clone()).map_err(WorkflowError::from);
        }
        let span = Span::step(&self.kind, step_key);
        match span.run(f(self.state.clone())).await {
            Ok(value) => {
                let json_value = serde_json::to_value(&value)?;
                if let Some(kept) = self.record_completed(step_key, &json_value).await? {
                    self.completed.insert(step_key.to_owned(), kept.clone());
                    return Ok(serde_json::from_value(kept)?);
                }
                self.completed.insert(step_key.to_owned(), json_value);
                Ok(value)
            }
            Err(err) => {
                span.failed("step_failed");
                let message = truncate_error(&format!("{err:#}"));
                sqlx::query!(
                    "INSERT INTO workflow_steps (workflow_id, step_key, status, error, attempts)
                     VALUES ($1, $2, 'failed', $3, 1)
                     ON CONFLICT (workflow_id, step_key) DO UPDATE SET
                         status = 'failed',
                         error = EXCLUDED.error,
                         attempts = workflow_steps.attempts + 1
                     WHERE workflow_steps.status <> 'completed'",
                    self.id.get(),
                    step_key,
                    message,
                )
                .execute(self.state.db().rw())
                .await?;
                Err(WorkflowError::Retryable(err))
            }
        }
    }

    /// Non-blocking durable sleep for `duration` from now.
    pub async fn sleep(&mut self, step_key: &str, duration: Duration) -> WorkflowResult<()> {
        let delta = chrono::Duration::from_std(duration).unwrap_or(chrono::Duration::zero());
        let wake_at = self.state.clock().database_now() + delta;
        self.wait_until(step_key, wake_at).await
    }

    /// Suspends the workflow until `wake_at` without holding a worker thread.
    pub async fn wait_until(
        &mut self,
        step_key: &str,
        wake_at: DateTime<Utc>,
    ) -> WorkflowResult<()> {
        if self.completed.contains_key(step_key) {
            return Ok(());
        }
        if self.state.clock().database_now() >= wake_at {
            let value = json!({ "woke_at": wake_at });
            self.record_completed(step_key, &value).await?;
            self.completed.insert(step_key.to_owned(), value);
            return Ok(());
        }
        Err(WorkflowError::Suspend(Box::new(Suspension::Sleep {
            step_key: step_key.to_owned(),
            wake_at,
        })))
    }

    /// Suspends the workflow until [`signal_in`] delivers `event_key` or `timeout` elapses.
    pub async fn wait_for_event<T: DeserializeOwned>(
        &mut self,
        step_key: &str,
        event_key: &str,
        timeout: Option<Duration>,
    ) -> WorkflowResult<WaitOutcome<T>> {
        if let Some(cached) = self.completed.get(step_key) {
            return serde_json::from_value(cached.clone()).map_err(WorkflowError::from);
        }
        Err(WorkflowError::Suspend(Box::new(Suspension::Event {
            step_key: step_key.to_owned(),
            event_key: event_key.to_owned(),
            wake_at: timeout.map(|d| self.deadline(d)),
        })))
    }

    /// Suspends the workflow until an operator decides a digest-bound approval
    /// via [`decide_approval_in`] or `timeout` elapses.
    pub async fn wait_for_approval(
        &mut self,
        step_key: &str,
        digest: &str,
        payload: Value,
        timeout: Option<Duration>,
    ) -> WorkflowResult<ApprovalOutcome> {
        if let Some(cached) = self.completed.get(step_key) {
            return serde_json::from_value(cached.clone()).map_err(WorkflowError::from);
        }
        Err(WorkflowError::Suspend(Box::new(Suspension::Approval {
            step_key: step_key.to_owned(),
            digest: digest.to_owned(),
            payload,
            wake_at: timeout.map(|d| self.deadline(d)),
        })))
    }

    fn deadline(&self, timeout: Duration) -> DateTime<Utc> {
        let delta = chrono::Duration::from_std(timeout).unwrap_or(chrono::Duration::zero());
        self.state.clock().database_now() + delta
    }

    /// Records what a step came to. Returns the output recorded before, if
    /// another run of the turn has completed the step, and leaves that one.
    async fn record_completed(
        &self,
        step_key: &str,
        output: &Value,
    ) -> sqlx::Result<Option<Value>> {
        let recorded = sqlx::query!(
            "INSERT INTO workflow_steps (workflow_id, step_key, status, output, attempts, finished_at)
             VALUES ($1, $2, 'completed', $3, 1, now())
             ON CONFLICT (workflow_id, step_key) DO UPDATE SET
                 status = 'completed',
                 output = EXCLUDED.output,
                 error = NULL,
                 attempts = workflow_steps.attempts + 1,
                 finished_at = now()
             WHERE workflow_steps.status <> 'completed'",
            self.id.get(),
            step_key,
            output,
        )
        .execute(self.state.db().rw())
        .await?
        .rows_affected();
        if recorded > 0 {
            return Ok(None);
        }
        let kept = sqlx::query_scalar!(
            "SELECT output FROM workflow_steps WHERE workflow_id = $1 AND step_key = $2",
            self.id.get(),
            step_key,
        )
        .fetch_one(self.state.db().rw())
        .await?;
        Ok(Some(kept.unwrap_or(Value::Null)))
    }
}

/// Builder to start a durable workflow inside a transaction or directly on `Db`.
#[derive(Debug, Clone)]
pub struct StartWorkflow {
    kind: &'static str,
    input: Value,
    unique_key: Option<String>,
}

impl StartWorkflow {
    pub fn new<W: Workflow>(workflow: &W) -> anyhow::Result<Self> {
        Ok(Self {
            kind: W::KIND,
            input: serde_json::to_value(workflow)?,
            unique_key: None,
        })
    }

    /// Deduplicates against an already-active (`running` or `waiting`) workflow
    /// of the same kind and key, returning `Ok(None)` when one is active.
    pub fn unique_key(mut self, key: impl Into<String>) -> Self {
        self.unique_key = Some(key.into());
        self
    }

    /// Inserts the workflow and queues its initial `kernel.workflow_run` job
    /// atomically on `conn`.
    pub async fn send(
        self,
        conn: &mut PgConnection,
        state: &AppState,
    ) -> una_core::Result<Option<Id>> {
        let id = crate::node::patient_id(state.ids()).await?;
        let inserted = sqlx::query_scalar!(
            r#"INSERT INTO workflows (id, kind, status, input, unique_key)
               VALUES ($1, $2, 'running', $3, $4)
               ON CONFLICT (kind, unique_key)
               WHERE unique_key IS NOT NULL AND status IN ('running', 'waiting')
               DO NOTHING
               RETURNING id AS "id: Id""#,
            id.get(),
            self.kind,
            self.input,
            self.unique_key,
        )
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(wf_id) = inserted {
            enqueue_run(conn, state, wf_id, None, format!("wf:{wf_id}:start")).await?;
        }
        Ok(inserted)
    }
}

/// Convenience helper: starts a workflow in its own transaction and returns its id.
pub async fn start<W: Workflow>(state: &AppState, workflow: &W) -> una_core::Result<Id> {
    let builder = StartWorkflow::new(workflow)?;
    let mut tx = state.db().rw().begin().await?;
    let id = builder.send(&mut tx, state).await?.ok_or_else(|| {
        una_core::Error::Internal(anyhow!("new workflow conflicted without unique_key"))
    })?;
    tx.commit().await?;
    Ok(id)
}

pub(crate) async fn enqueue_run(
    conn: &mut PgConnection,
    state: &AppState,
    workflow_id: Id,
    run_at: Option<DateTime<Utc>>,
    unique_key: String,
) -> una_core::Result<()> {
    let mut job = Enqueue::new(&WorkflowRunJob { workflow_id })?.unique_key(unique_key);
    if let Some(at) = run_at {
        job = job.run_at(at);
    }
    job.send(conn, state.ids()).await?;
    Ok(())
}

/// Built-in job driving durable workflow turns on the shared `jobs` queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WorkflowRunJob {
    pub(crate) workflow_id: Id,
}

impl Job for WorkflowRunJob {
    const KIND: &'static str = "kernel.workflow_run";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let Some(turn) = prepare_turn(&state, self.workflow_id).await? else {
            return Ok(());
        };
        let Some(entry) = state.workflow_entry(&turn.kind) else {
            mark_failed(
                &state,
                self.workflow_id,
                &format!("unknown workflow kind `{}`", turn.kind),
            )
            .await?;
            return Ok(());
        };
        let mut ctx = WorkflowContext {
            id: self.workflow_id,
            kind: turn.kind,
            state: state.clone(),
            completed: turn.completed,
        };
        match (entry.handler)(turn.input, &mut ctx).await {
            Ok(output) => finish_completed(&state, self.workflow_id, output).await?,
            Err(WorkflowError::Suspend(suspension)) => {
                finish_suspended(&state, self.workflow_id, *suspension).await?;
            }
            Err(WorkflowError::Terminal(err)) => {
                mark_failed(&state, self.workflow_id, &format!("{err:#}")).await?;
            }
            Err(WorkflowError::Retryable(err)) => {
                return Err(err);
            }
        }
        Ok(())
    }
}

struct PreparedTurn {
    kind: String,
    input: Value,
    completed: HashMap<String, Value>,
}

async fn prepare_turn(state: &AppState, id: Id) -> anyhow::Result<Option<PreparedTurn>> {
    let mut tx = state.db().rw().begin().await?;
    let Some(row) = sqlx::query!(
        r#"SELECT kind, status AS "status: WorkflowStatus", input, wait_kind, wait_step,
                  wake_at, (wake_at IS NOT NULL AND wake_at <= now()) AS "wake_due!"
           FROM workflows WHERE id = $1 FOR UPDATE"#,
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    if row.status.is_terminal() {
        return Ok(None);
    }
    if row.status == WorkflowStatus::Waiting {
        let ready = row.wake_due
            || row
                .wake_at
                .is_some_and(|at| state.clock().database_now() >= at);
        if !ready {
            // Still waiting on a future sleep, event, or approval: no-op (keeps redelivery idempotent).
            return Ok(None);
        }
        if let Some(step_key) = &row.wait_step {
            // How the wait ended is recorded with its end: a turn that is
            // interrupted from here on doesn't wait again.
            let output = if row.wait_kind.as_deref() == Some("sleep") {
                json!({ "woke_at": row.wake_at })
            } else {
                json!({ "outcome": "timed_out" })
            };
            sqlx::query!(
                "INSERT INTO workflow_steps (workflow_id, step_key, status, output, attempts, finished_at)
                 VALUES ($1, $2, 'completed', $3, 1, now())
                 ON CONFLICT (workflow_id, step_key) DO UPDATE SET
                     status = 'completed',
                     output = EXCLUDED.output,
                     error = NULL,
                     finished_at = now()",
                id.get(),
                step_key,
                output,
            )
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query!(
            "UPDATE workflows
             SET status = 'running', wait_kind = NULL, wait_step = NULL,
                 wait_key = NULL, wait_digest = NULL, wait_payload = NULL,
                 wake_at = NULL, updated_at = now()
             WHERE id = $1",
            id.get(),
        )
        .execute(&mut *tx)
        .await?;
    }
    let steps = sqlx::query!(
        "SELECT step_key, output FROM workflow_steps
         WHERE workflow_id = $1 AND status = 'completed'",
        id.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let completed = steps
        .into_iter()
        .map(|s| (s.step_key, s.output.unwrap_or(Value::Null)))
        .collect();
    Ok(Some(PreparedTurn {
        kind: row.kind,
        input: row.input,
        completed,
    }))
}

async fn finish_completed(state: &AppState, id: Id, output: Value) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE workflows
         SET status = 'completed', output = $2, error = NULL,
             wait_kind = NULL, wait_step = NULL, wait_key = NULL,
             wait_digest = NULL, wait_payload = NULL, wake_at = NULL,
             updated_at = now(), finished_at = now()
         WHERE id = $1 AND status IN ('running', 'waiting')",
        id.get(),
        output,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

async fn finish_suspended(state: &AppState, id: Id, suspension: Suspension) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let status = sqlx::query_scalar!(
        r#"SELECT status AS "status: WorkflowStatus" FROM workflows WHERE id = $1 FOR UPDATE"#,
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if !matches!(status, Some(WorkflowStatus::Running)) {
        return Ok(());
    }
    let wait_kind = suspension.kind();
    let step_key = suspension.step_key().to_owned();
    let wake_at = suspension.wake_at();
    let (wait_key, wait_digest, wait_payload) = match &suspension {
        Suspension::Sleep { .. } => (None, None, None),
        Suspension::Event { event_key, .. } => (Some(event_key.as_str()), None, None),
        Suspension::Approval {
            digest, payload, ..
        } => (None, Some(digest.as_str()), Some(payload.clone())),
    };
    let waits = sqlx::query!(
        "INSERT INTO workflow_steps (workflow_id, step_key, status, attempts)
         VALUES ($1, $2, 'waiting', 1)
         ON CONFLICT (workflow_id, step_key) DO UPDATE SET
             status = 'waiting',
             error = NULL
         WHERE workflow_steps.status <> 'completed'",
        id.get(),
        step_key,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if waits == 0 {
        // What this turn came to wait for has arrived since it began. The
        // job its arrival queued goes on from there, or this one if that is
        // gone.
        return Ok(());
    }
    sqlx::query!(
        "UPDATE workflows
         SET status = 'waiting',
             wait_kind = $2,
             wait_step = $3,
             wait_key = $4,
             wait_digest = $5,
             wait_payload = $6,
             wake_at = $7,
             updated_at = now()
         WHERE id = $1",
        id.get(),
        wait_kind,
        step_key,
        wait_key,
        wait_digest,
        wait_payload,
        wake_at,
    )
    .execute(&mut *tx)
    .await?;
    if let Some(at) = wake_at {
        // Queues nothing when the job of this very turn has the key: one of
        // an older server that woke the workflow, was interrupted and has
        // found it at the same wait. That job is queued again as it ends.
        enqueue_run(
            &mut tx,
            state,
            id,
            Some(at),
            format!("wf:{id}:wake:{step_key}"),
        )
        .await
        .map_err(|e| anyhow!("{e}"))?;
    }
    tx.commit().await?;
    Ok(())
}

async fn mark_failed(state: &AppState, id: Id, err: &str) -> anyhow::Result<()> {
    let message = truncate_error(err);
    sqlx::query!(
        "UPDATE workflows
         SET status = 'failed', error = $2,
             wait_kind = NULL, wait_step = NULL, wait_key = NULL,
             wait_digest = NULL, wait_payload = NULL, wake_at = NULL,
             updated_at = now(), finished_at = now()
         WHERE id = $1 AND status IN ('running', 'waiting')",
        id.get(),
        message,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

fn truncate_error(msg: &str) -> String {
    if msg.len() <= MAX_ERROR_LEN {
        return msg.to_owned();
    }
    let mut end = MAX_ERROR_LEN;
    while !msg.is_char_boundary(end) {
        end -= 1;
    }
    msg[..end].to_owned()
}
