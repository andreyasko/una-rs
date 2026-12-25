//! Durable background jobs on Postgres.
//!
//! Workers claim ready jobs with `FOR UPDATE SKIP LOCKED` and lease them for
//! `worker.lease_secs`, renewing the lease while a job runs, so the jobs of a
//! crashed worker return to the queue once the lease expires. Failures back
//! off exponentially with jitter; after `max_attempts` a job is marked dead
//! and kept for inspection. Successful jobs are deleted.
//!
//! Delivery is at least once: handlers must be idempotent.

use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use futures::FutureExt;
use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use una_core::{Id, IdGenerator};
use una_db::Db;

use crate::state::AppState;
use crate::trace::Span;

pub use crate::jobs_ops::{
    BulkRetry, ForgetOne, JobDetail, JobSummary, ListFilter, PausedKind, RetryOne, forget_dead_in,
    forget_one_in, list, pause_kind_in, paused_kinds, resume_kind_in, retry_dead_in, retry_one_in,
    show,
};

const REAP_INTERVAL: Duration = Duration::from_secs(30);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(30);
const MAX_ERROR_LEN: i32 = 4_000;

pub trait Job: Serialize + DeserializeOwned + Send + 'static {
    /// Unique, stable name, prefixed with the module name: `posts.publish_scheduled`.
    const KIND: &'static str;
    const MAX_ATTEMPTS: i32 = 10;
    /// A job that holds a lot of memory or CPU for a long time, such as a
    /// video transcode. A worker runs at most `worker.heavy_concurrency` of
    /// these at once, so they can't crowd out the quick jobs behind them.
    const HEAVY: bool = false;

    fn run(self, state: AppState) -> impl Future<Output = anyhow::Result<()>> + Send;
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, utoipa::ToSchema,
)]
#[sqlx(type_name = "job_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Dead,
}

impl std::fmt::Display for JobStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Dead => "dead",
        })
    }
}

/// Runs `batch` again and again until it reports fewer than `size` rows or
/// `budget` has passed, and returns the rows it handled. For jobs that
/// delete or rewrite old rows: many short statements instead of one that
/// holds its locks and snapshot for as long as the table is big. What's
/// left waits for the job's next run.
pub async fn in_batches<F, Fut>(size: u64, budget: Duration, mut batch: F) -> anyhow::Result<u64>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = sqlx::Result<u64>>,
{
    let started = Instant::now();
    let mut total = 0;
    loop {
        let rows = batch().await?;
        total += rows;
        if rows < size || started.elapsed() >= budget {
            return Ok(total);
        }
    }
}

pub(crate) type Handler =
    Arc<dyn Fn(AppState, Value) -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct JobEntry {
    pub(crate) handler: Handler,
    pub(crate) max_attempts: i32,
    pub(crate) heavy: bool,
}

impl JobEntry {
    pub(crate) fn of<J: Job>() -> Self {
        Self {
            max_attempts: J::MAX_ATTEMPTS,
            heavy: J::HEAVY,
            handler: Arc::new(|state, payload| {
                Box::pin(async move {
                    let job: J = serde_json::from_value(payload).context("decoding job payload")?;
                    job.run(state).await
                })
            }),
        }
    }
}

/// A job about to be queued.
#[derive(Debug, Clone)]
pub struct Enqueue {
    kind: Cow<'static, str>,
    payload: Value,
    run_at: Option<DateTime<Utc>>,
    max_attempts: i32,
    unique_key: Option<String>,
    debounce: Option<Duration>,
    /// The span the job is made in, which its runs' spans hang from.
    trace: Option<String>,
}

impl Enqueue {
    pub fn new<J: Job>(job: &J) -> anyhow::Result<Self> {
        Ok(Self::raw(
            J::KIND,
            serde_json::to_value(job)?,
            J::MAX_ATTEMPTS,
        ))
    }

    pub(crate) fn raw(
        kind: impl Into<Cow<'static, str>>,
        payload: Value,
        max_attempts: i32,
    ) -> Self {
        Self {
            kind: kind.into(),
            payload,
            run_at: None,
            max_attempts,
            unique_key: None,
            debounce: None,
            trace: crate::trace::current(),
        }
    }

    /// Puts the job in the trace its event was published in, not the one
    /// that hands the event out.
    pub(crate) fn queued_in(mut self, trace: Option<String>) -> Self {
        self.trace = trace;
        self
    }

    /// Delays the job until `at`.
    pub fn run_at(mut self, at: DateTime<Utc>) -> Self {
        self.run_at = Some(at);
        self
    }

    /// While a queued or running job has this key, enqueueing another is a no-op.
    pub fn unique_key(mut self, key: impl Into<String>) -> Self {
        self.unique_key = Some(key.into());
        self
    }

    /// Coalesces repeated enqueues under `key` into one run once `key` has
    /// been quiet for `wait`: each call pushes the scheduled run to
    /// `now() + wait` and keeps the latest payload. If a run for `key` is
    /// already in flight, another run is scheduled for `now() + wait` once it
    /// finishes so changes written mid-run are not missed.
    pub fn debounce(mut self, key: impl Into<String>, wait: Duration) -> Self {
        self.unique_key = Some(key.into());
        self.debounce = Some(wait);
        self
    }

    /// Queues the job on `conn`, normally inside the transaction whose
    /// changes the job acts on. Returns `None` if a non-debounced unique key
    /// was already taken.
    pub async fn send(
        self,
        conn: &mut PgConnection,
        ids: &IdGenerator,
    ) -> una_core::Result<Option<Id>> {
        let new_id = crate::node::patient_id(ids).await?;
        if let Some(wait) = self.debounce {
            return self.send_debounced(conn, new_id, wait).await;
        }
        let id = sqlx::query_scalar!(
            r#"INSERT INTO jobs (id, kind, payload, run_at, max_attempts, unique_key, trace)
               VALUES ($1, $2, $3, COALESCE($4, now()), $5, $6, $7)
               ON CONFLICT (unique_key) WHERE unique_key IS NOT NULL AND status <> 'dead'
               DO NOTHING
               RETURNING id AS "id: Id""#,
            new_id.get(),
            &*self.kind,
            self.payload,
            self.run_at,
            self.max_attempts,
            self.unique_key,
            self.trace,
        )
        .fetch_optional(&mut *conn)
        .await?;
        if id.is_some() {
            sqlx::query("SELECT pg_notify('una_jobs', '')")
                .execute(&mut *conn)
                .await?;
        }
        Ok(id)
    }

    async fn send_debounced(
        self,
        conn: &mut PgConnection,
        new_id: Id,
        wait: Duration,
    ) -> una_core::Result<Option<Id>> {
        let row = sqlx::query!(
            r#"INSERT INTO jobs (id, kind, payload, run_at, max_attempts, unique_key, trace)
               VALUES ($1, $2, $3, now() + make_interval(secs => $4), $5, $6, $7)
               ON CONFLICT (unique_key) WHERE unique_key IS NOT NULL AND status <> 'dead'
               DO UPDATE SET
                   payload = EXCLUDED.payload,
                   max_attempts = EXCLUDED.max_attempts,
                   trace = EXCLUDED.trace,
                   run_at = CASE
                       WHEN jobs.status = 'queued' THEN
                           CASE WHEN jobs.attempts > 0
                                THEN GREATEST(jobs.run_at, EXCLUDED.run_at)
                                ELSE EXCLUDED.run_at
                           END
                       ELSE jobs.run_at
                   END,
                   debounce_run_at = CASE
                       WHEN jobs.status = 'running' THEN EXCLUDED.run_at
                       ELSE NULL
                   END,
                   updated_at = now()
               RETURNING id AS "id: Id", status = 'queued' AS "queued!""#,
            new_id.get(),
            &*self.kind,
            self.payload,
            wait.as_secs_f64(),
            self.max_attempts,
            self.unique_key,
            self.trace,
        )
        .fetch_one(&mut *conn)
        .await?;
        if row.queued && wait.is_zero() {
            sqlx::query("SELECT pg_notify('una_jobs', '')")
                .execute(&mut *conn)
                .await?;
        }
        Ok(Some(row.id))
    }

    /// Queues several jobs on `conn` in one statement, as [`Enqueue::send`]
    /// queues one: a batch's jobs cost what one does. Returns how many were
    /// queued (a taken unique key queues nothing). Debounced entries are sent
    /// individually so each updates its quiet window.
    pub async fn send_all(
        jobs: Vec<Self>,
        conn: &mut PgConnection,
        ids: &IdGenerator,
    ) -> una_core::Result<u64> {
        if jobs.is_empty() {
            return Ok(0);
        }
        let (debounced, jobs): (Vec<_>, Vec<_>) =
            jobs.into_iter().partition(|j| j.debounce.is_some());
        let mut total = 0u64;
        for job in debounced {
            if job.send(&mut *conn, ids).await?.is_some() {
                total += 1;
            }
        }
        if jobs.is_empty() {
            return Ok(total);
        }
        let mut new_ids = Vec::with_capacity(jobs.len());
        for _ in &jobs {
            new_ids.push(crate::node::patient_id(ids).await?.get());
        }
        let kinds: Vec<String> = jobs.iter().map(|j| j.kind.to_string()).collect();
        let payloads: Vec<Value> = jobs.iter().map(|j| j.payload.clone()).collect();
        let run_at: Vec<Option<DateTime<Utc>>> = jobs.iter().map(|j| j.run_at).collect();
        let attempts: Vec<i32> = jobs.iter().map(|j| j.max_attempts).collect();
        let keys: Vec<Option<String>> = jobs.iter().map(|j| j.unique_key.clone()).collect();
        let traces: Vec<Option<String>> = jobs.iter().map(|j| j.trace.clone()).collect();
        let queued = sqlx::query!(
            "INSERT INTO jobs (id, kind, payload, run_at, max_attempts, unique_key, trace)
             SELECT u.id, u.kind, u.payload, COALESCE(u.run_at, now()), u.attempts, u.key, u.trace
             FROM UNNEST($1::bigint[], $2::text[], $3::jsonb[], $4::timestamptz[], $5::int[], $6::text[], $7::text[])
                 AS u (id, kind, payload, run_at, attempts, key, trace)
             ON CONFLICT (unique_key) WHERE unique_key IS NOT NULL AND status <> 'dead'
             DO NOTHING",
            &new_ids,
            &kinds,
            &payloads,
            &run_at as &[Option<DateTime<Utc>>],
            &attempts,
            &keys as &[Option<String>],
            &traces as &[Option<String>],
        )
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if queued > 0 {
            sqlx::query("SELECT pg_notify('una_jobs', '')")
                .execute(&mut *conn)
                .await?;
        }
        Ok(total + queued)
    }
}

#[derive(Debug)]
struct Claimed {
    id: Id,
    kind: String,
    payload: Value,
    attempts: i32,
    /// Seconds between the job becoming due and this claim.
    waited: f64,
    trace: Option<String>,
}

/// Runs jobs until `shutdown`, at most `worker.concurrency` at a time.
pub(crate) struct Worker {
    pub(crate) state: AppState,
    pub(crate) jobs: Arc<HashMap<String, JobEntry>>,
    pub(crate) wake: Arc<Notify>,
    pub(crate) worker_id: String,
    /// See `KernelOptions::redeliver`; only `run_ready` honours it.
    pub(crate) redeliver: bool,
    /// The kinds that are [`Job::HEAVY`].
    heavy: Vec<String>,
}

/// One if the job that just finished was a heavy one.
fn heavy_done(done: Option<Result<bool, tokio::task::JoinError>>) -> usize {
    usize::from(matches!(done, Some(Ok(true))))
}

impl Worker {
    pub(crate) fn new(
        state: AppState,
        jobs: Arc<HashMap<String, JobEntry>>,
        wake: Arc<Notify>,
    ) -> Self {
        // Not the node id: a process can come to hold another one.
        let worker_id = format!("{:08x}-pid{}", rand::random::<u32>(), std::process::id());
        let heavy = jobs
            .iter()
            .filter(|(_, entry)| entry.heavy)
            .map(|(kind, _)| kind.clone())
            .collect();
        Self {
            state,
            jobs,
            wake,
            worker_id,
            redeliver: false,
            heavy,
        }
    }

    pub(crate) async fn run(self, shutdown: CancellationToken) {
        let config = self.state.config().worker.clone();
        let poll = Duration::from_millis(config.poll_interval_ms);
        let mut running: JoinSet<bool> = JoinSet::new();
        let mut heavy_running = 0usize;
        let mut next_reap = Instant::now();
        info!(worker = %self.worker_id, concurrency = config.concurrency, "job worker started");

        while !shutdown.is_cancelled() {
            while let Some(done) = running.try_join_next() {
                heavy_running -= heavy_done(Some(done));
            }
            if Instant::now() >= next_reap {
                if let Err(e) = reap(self.state.db()).await {
                    warn!(error = %e, "failed to requeue expired job leases");
                }
                next_reap = Instant::now() + REAP_INTERVAL;
            }

            let free = config.concurrency.saturating_sub(running.len());
            if free == 0 {
                tokio::select! {
                    done = running.join_next() => heavy_running -= heavy_done(done),
                    () = shutdown.cancelled() => break,
                }
                continue;
            }

            // A job claimed now would fail at its first id and use up an
            // attempt; left alone it runs here, or on another worker, later.
            // Holding a node id isn't the question: one whose reservation
            // ran out makes no ids either.
            if self.state.ids().available().is_err() {
                tokio::select! {
                    () = tokio::time::sleep(poll) => {}
                    done = running.join_next(), if !running.is_empty() => heavy_running -= heavy_done(done),
                    () = shutdown.cancelled() => break,
                }
                continue;
            }

            // Heavy jobs take their own few slots; the rest go to the others.
            let heavy_free = config
                .heavy_concurrency
                .saturating_sub(heavy_running)
                .min(free);
            let claimed = match self.claim_lanes(free, heavy_free).await {
                Ok(claimed) => claimed,
                Err(e) => {
                    warn!(error = %e, "failed to claim jobs");
                    tokio::select! {
                        () = tokio::time::sleep(poll) => {}
                        () = shutdown.cancelled() => break,
                    }
                    continue;
                }
            };
            let got = claimed.len();
            for job in claimed {
                let heavy = self.heavy.contains(&job.kind);
                heavy_running += usize::from(heavy);
                let run = execute(
                    self.state.clone(),
                    self.jobs.clone(),
                    self.worker_id.clone(),
                    job,
                );
                running.spawn(async move {
                    run.await;
                    heavy
                });
            }
            if got < free {
                tokio::select! {
                    () = self.wake.notified() => {}
                    () = tokio::time::sleep(poll) => {}
                    done = running.join_next(), if !running.is_empty() => heavy_running -= heavy_done(done),
                    () = shutdown.cancelled() => break,
                }
            }
        }

        info!(in_flight = running.len(), "job worker stopping");
        let drain = async { while running.join_next().await.is_some() {} };
        if tokio::time::timeout(SHUTDOWN_GRACE, drain).await.is_err() {
            warn!("abandoning in-flight jobs; they retry once their leases expire");
        }
    }

    /// Claims up to `free` jobs, at most `heavy_free` of them heavy ones.
    async fn claim_lanes(&self, free: usize, heavy_free: usize) -> sqlx::Result<Vec<Claimed>> {
        let mut claimed = if heavy_free > 0 && !self.heavy.is_empty() {
            self.claim_heavy(heavy_free).await?
        } else {
            Vec::new()
        };
        let rest = free - claimed.len();
        if rest > 0 {
            claimed.extend(self.claim(rest, &self.heavy).await?);
        }
        Ok(claimed)
    }

    /// Claims and runs ready jobs one after another. Returns how many ran.
    pub(crate) async fn run_ready(&self, limit: usize) -> anyhow::Result<usize> {
        let mut claimed = self.claim(limit, &[]).await?;
        // In queue order, so tests and tools see a deterministic sequence.
        claimed.sort_by_key(|job| job.id);
        let count = claimed.len();
        for job in claimed {
            let again = self
                .redeliver
                .then(|| (job.kind.clone(), job.payload.clone()));
            let succeeded = execute(
                self.state.clone(),
                self.jobs.clone(),
                self.worker_id.clone(),
                job,
            )
            .await;
            if let (true, Some((kind, payload))) = (succeeded, again)
                && let Some(entry) = self.jobs.get(&kind)
            {
                (entry.handler)(self.state.clone(), payload)
                    .await
                    .with_context(|| {
                        format!("job `{kind}` failed when delivered a second time; handlers must be idempotent")
                    })?;
            }
        }
        Ok(count)
    }

    /// Claims the first `limit` jobs due, passing over those of the kinds
    /// `except` and of paused ones. It reads each of those it passes over,
    /// so what it costs grows with how many are due before the jobs it takes,
    /// and with nothing else that is due.
    ///
    /// The kinds passed over are one array, read once, and `COALESCE` keeps
    /// its share of the queue from being estimated: with a kind that is all
    /// of the backlog, or a table of paused kinds never analyzed, the
    /// planner expects next to no job to be left, and reads and sorts every
    /// one that is due to claim a few.
    async fn claim(&self, limit: usize, except: &[String]) -> sqlx::Result<Vec<Claimed>> {
        sqlx::query_as!(
            Claimed,
            r#"UPDATE jobs
               SET status = 'running', attempts = attempts + 1, locked_by = $1,
                   locked_until = now() + make_interval(secs => $2), updated_at = now()
               WHERE id IN (
                   SELECT id FROM jobs
                   WHERE status = 'queued' AND run_at <= now()
                     AND NOT COALESCE(kind = ANY (ARRAY(
                         SELECT p.kind FROM paused_job_kinds p UNION ALL SELECT unnest($4::text[])
                     )), false)
                   ORDER BY run_at, id
                   LIMIT $3
                   FOR UPDATE SKIP LOCKED
               )
               RETURNING id AS "id: Id", kind, payload, attempts,
                         GREATEST(EXTRACT(EPOCH FROM now() - run_at), 0)::float8 AS "waited!",
                         trace"#,
            self.worker_id,
            self.lease(),
            limit as i64,
            except,
        )
        .fetch_all(self.state.db().rw())
        .await
    }

    /// Claims the first `limit` heavy jobs due, of the kinds not paused.
    ///
    /// Each kind's first are found by `jobs_ready_kind`: usually there are
    /// none, and the queue's own order would have every other job due read
    /// to learn that. Kind and time are compared as one row, in that index's
    /// order, because no other index answers it so: with `kind = ...` the
    /// planner reads the whole queue by time when one kind is most of it.
    ///
    /// The statement locks up to `limit` jobs of each kind and takes the
    /// oldest of them; a claim made in that moment passes over the rest and
    /// finds them at its next turn.
    async fn claim_heavy(&self, limit: usize) -> sqlx::Result<Vec<Claimed>> {
        sqlx::query_as!(
            Claimed,
            r#"UPDATE jobs
               SET status = 'running', attempts = attempts + 1, locked_by = $1,
                   locked_until = now() + make_interval(secs => $2), updated_at = now()
               WHERE id IN (
                   SELECT due.id FROM unnest($4::text[]) AS heavy (kind)
                   CROSS JOIN LATERAL (
                       SELECT j.id, j.run_at FROM jobs j
                       WHERE j.status = 'queued'
                         AND (j.kind, j.run_at) >= (heavy.kind, '-infinity'::timestamptz)
                         AND (j.kind, j.run_at) <= (heavy.kind, now())
                       ORDER BY j.kind, j.run_at, j.id
                       LIMIT $3
                       FOR UPDATE SKIP LOCKED
                   ) due
                   WHERE NOT EXISTS (
                       SELECT 1 FROM paused_job_kinds p WHERE p.kind = heavy.kind
                   )
                   ORDER BY due.run_at, due.id
                   LIMIT $3
               )
               RETURNING id AS "id: Id", kind, payload, attempts,
                         GREATEST(EXTRACT(EPOCH FROM now() - run_at), 0)::float8 AS "waited!",
                         trace"#,
            self.worker_id,
            self.lease(),
            limit as i64,
            &self.heavy,
        )
        .fetch_all(self.state.db().rw())
        .await
    }

    fn lease(&self) -> f64 {
        self.state.config().worker.lease_secs as f64
    }
}

/// Runs one claimed job in a span of its own and records how it went.
/// Returns whether it succeeded.
async fn execute(
    state: AppState,
    jobs: Arc<HashMap<String, JobEntry>>,
    worker_id: String,
    job: Claimed,
) -> bool {
    let span = Span::job(&job.kind, job.attempts, job.trace.as_deref());
    span.run(execute_in(&span, state, jobs, worker_id, job))
        .await
}

async fn execute_in(
    span: &Span,
    state: AppState,
    jobs: Arc<HashMap<String, JobEntry>>,
    worker_id: String,
    job: Claimed,
) -> bool {
    let started = Instant::now();
    let Claimed {
        id,
        kind,
        payload,
        attempts,
        waited,
        trace: _,
    } = job;
    metrics::histogram!("una_job_wait_seconds", "kind" => kind.clone()).record(waited);
    // Dropped (and so stopped) even if this task is aborted mid-job.
    let heartbeat = AbortOnDrop(tokio::spawn(heartbeat(
        state.clone(),
        id,
        worker_id.clone(),
    )));

    let outcome = match jobs.get(&kind) {
        Some(entry) => {
            let run = (entry.handler)(state.clone(), payload);
            match AssertUnwindSafe(run).catch_unwind().await {
                Ok(result) => result,
                Err(panic) => Err(anyhow!("job panicked: {}", panic_message(panic.as_ref()))),
            }
        }
        None => Err(anyhow!("no handler is registered for job kind `{kind}`")),
    };
    drop(heartbeat);

    let recorded = match &outcome {
        Ok(()) => complete(state.db(), id, &worker_id).await.map(|()| "ok"),
        Err(e) => fail(state.db(), id, attempts, &worker_id, &format!("{e:#}"))
            .await
            .map(|status| {
                if status == Some(JobStatus::Dead) {
                    "dead"
                } else {
                    "retry"
                }
            }),
    };
    match recorded {
        Ok(label) => {
            span.outcome(label);
            if outcome.is_err() {
                span.failed("job_failed");
            }
            metrics::counter!("una_jobs_total", "kind" => kind.clone(), "outcome" => label)
                .increment(1);
            metrics::histogram!("una_job_duration_seconds", "kind" => kind.clone())
                .record(started.elapsed().as_secs_f64());
            match &outcome {
                Ok(()) => debug!(job = %id, kind, "job done"),
                Err(e) => {
                    warn!(job = %id, kind, attempts, outcome = label, error = format!("{e:#}"), "job failed")
                }
            }
        }
        Err(e) => {
            span.failed("not_recorded");
            warn!(job = %id, kind, error = %e, "failed to record job outcome");
        }
    }
    outcome.is_ok()
}

async fn complete(db: &Db, id: Id, worker_id: &str) -> sqlx::Result<()> {
    // Fast path for non-debounced jobs (and debounced jobs that stayed quiet
    // while running): delete directly if no follow-up was requested.
    let deleted = sqlx::query!(
        "DELETE FROM jobs WHERE id = $1 AND locked_by = $2 AND debounce_run_at IS NULL",
        id.get(),
        worker_id
    )
    .execute(db.rw())
    .await?
    .rows_affected();
    if deleted > 0 {
        return Ok(());
    }
    // A concurrent debounce set `debounce_run_at` while we ran; move the row
    // back to `queued` for that time instead of deleting it. If our lease was
    // reaped, `locked_by` no longer matches and nothing is changed.
    let requeued = sqlx::query!(
        "UPDATE jobs
         SET status = 'queued',
             run_at = debounce_run_at,
             debounce_run_at = NULL,
             attempts = 0,
             last_error = NULL,
             locked_by = NULL,
             locked_until = NULL,
             updated_at = now()
         WHERE id = $1 AND locked_by = $2 AND debounce_run_at IS NOT NULL",
        id.get(),
        worker_id
    )
    .execute(db.rw())
    .await?
    .rows_affected();
    if requeued > 0 {
        sqlx::query("SELECT pg_notify('una_jobs', '')")
            .execute(db.rw())
            .await?;
    }
    Ok(())
}

async fn fail(
    db: &Db,
    id: Id,
    attempts: i32,
    worker_id: &str,
    error: &str,
) -> sqlx::Result<Option<JobStatus>> {
    sqlx::query_scalar!(
        r#"UPDATE jobs
           SET status = CASE WHEN attempts >= max_attempts THEN 'dead'::job_status
                             ELSE 'queued'::job_status END,
               run_at = GREATEST(
                   now() + make_interval(secs => $3),
                   COALESCE(debounce_run_at, '-infinity'::timestamptz)
               ),
               debounce_run_at = NULL,
               last_error = left($4, $5),
               locked_by = NULL, locked_until = NULL, updated_at = now()
           WHERE id = $1 AND locked_by = $2
           RETURNING status AS "status: JobStatus""#,
        id.get(),
        worker_id,
        backoff(attempts).as_secs_f64(),
        error,
        MAX_ERROR_LEN,
    )
    .fetch_optional(db.rw())
    .await
}

/// Requeues jobs whose worker stopped renewing their lease.
async fn reap(db: &Db) -> sqlx::Result<()> {
    let result = sqlx::query!(
        r#"UPDATE jobs
           SET status = CASE WHEN attempts >= max_attempts THEN 'dead'::job_status
                             ELSE 'queued'::job_status END,
               run_at = GREATEST(run_at, COALESCE(debounce_run_at, run_at)),
               debounce_run_at = NULL,
               last_error = COALESCE(last_error, 'lease expired'),
               locked_by = NULL, locked_until = NULL, updated_at = now()
           WHERE status = 'running' AND locked_until < now()"#,
    )
    .execute(db.rw())
    .await?;
    if result.rows_affected() > 0 {
        warn!(
            count = result.rows_affected(),
            "requeued jobs with expired leases"
        );
    }
    Ok(())
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn heartbeat(state: AppState, id: Id, worker_id: String) {
    let lease = state.config().worker.lease_secs;
    let every = Duration::from_secs((lease / 3).max(1));
    loop {
        tokio::time::sleep(every).await;
        let renewed = sqlx::query!(
            "UPDATE jobs SET locked_until = now() + make_interval(secs => $3)
             WHERE id = $1 AND locked_by = $2",
            id.get(),
            worker_id,
            lease as f64,
        )
        .execute(state.db().rw())
        .await;
        if let Err(e) = renewed {
            warn!(job = %id, error = %e, "failed to renew job lease");
        }
    }
}

/// 2^attempts seconds, capped at an hour, with ±25% jitter.
fn backoff(attempts: i32) -> Duration {
    let base = 2_f64.powi(attempts.clamp(0, 12)).min(3_600.0);
    Duration::from_secs_f64(base * rand::random_range(0.75..1.25))
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string panic payload")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        for _ in 0..100 {
            let first = backoff(1).as_secs_f64();
            assert!((1.5..=2.5).contains(&first));
            let late = backoff(30).as_secs_f64();
            assert!((2_700.0..=4_500.0).contains(&late));
        }
    }

    const HEAVY_KINDS: [&str; 2] = ["test.video", "test.zip"];

    /// A worker whose heavy kinds are [`HEAVY_KINDS`], over `pool`.
    async fn worker(pool: &sqlx::PgPool) -> Worker {
        let kernel = crate::Kernel::new(
            crate::Config::for_tests(),
            crate::Registry::build(&[]).unwrap(),
            Db::from_pool(pool.clone()),
            crate::KernelOptions::default(),
        )
        .await
        .unwrap();
        let entry = JobEntry {
            handler: Arc::new(|_, _| Box::pin(async { Ok(()) })),
            max_attempts: 1,
            heavy: true,
        };
        let jobs = HEAVY_KINDS.map(|kind| (kind.to_owned(), entry.clone()));
        Worker::new(
            kernel.state().clone(),
            Arc::new(HashMap::from(jobs)),
            Arc::new(Notify::new()),
        )
    }

    /// Queues jobs of `kind` with the ids `ids`, due the longer ago the
    /// lower the id.
    async fn due(pool: &sqlx::PgPool, kind: &str, ids: std::ops::RangeInclusive<i64>) {
        sqlx::query(
            "INSERT INTO jobs (id, kind, run_at)
             SELECT g, $1, now() - interval '1 day' + g * interval '1 second'
             FROM generate_series($2, $3) g",
        )
        .bind(kind)
        .bind(ids.start())
        .bind(ids.end())
        .execute(pool)
        .await
        .unwrap();
    }

    fn ids(claimed: Vec<Claimed>) -> Vec<i64> {
        let mut ids: Vec<i64> = claimed.iter().map(|job| job.id.get()).collect();
        ids.sort_unstable();
        ids
    }

    /// The most pages one claim read since `pg_stat_statements_reset`.
    async fn pages(pool: &sqlx::PgPool) -> i64 {
        sqlx::query_scalar(
            "SELECT max((shared_blks_hit + shared_blks_read) / calls) FROM pg_stat_statements
             WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database())
               AND query LIKE 'UPDATE jobs%'",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    /// Neither a claim that finds no heavy job nor one that takes light
    /// ones reads the backlog, but for the paused jobs that are due before
    /// those it takes: it passes over each of them.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_claim_costs_the_same_however_much_is_due(pool: sqlx::PgPool) {
        sqlx::query("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")
            .execute(&pool)
            .await
            .unwrap();
        let worker = worker(&pool).await;
        due(&pool, "test.other", 1..=1_000).await;
        due(&pool, "test.light", 1_001..=21_000).await;
        for paused in [None, Some("test.other")] {
            if let Some(kind) = paused {
                sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ($1)")
                    .bind(kind)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            sqlx::query("ANALYZE jobs").execute(&pool).await.unwrap();
            // This database's alone: other tests count theirs meanwhile.
            sqlx::query(
                "SELECT pg_stat_statements_reset(0, (SELECT oid FROM pg_database WHERE datname = current_database()), 0)",
            )
                .execute(&pool)
                .await
                .unwrap();
            let claimed = worker.claim_lanes(4, 2).await.unwrap();
            assert_eq!(claimed.len(), 4);
            let pages = pages(&pool).await;
            assert!(pages < 100, "a claim read {pages} pages, {paused:?} paused");
        }
    }

    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn heavy_jobs_are_claimed_oldest_first_across_kinds(pool: sqlx::PgPool) {
        let worker = worker(&pool).await;
        due(&pool, "test.light", 1..=5).await;
        due(&pool, "test.video", 10..=11).await;
        due(&pool, "test.zip", 12..=12).await;
        due(&pool, "test.video", 13..=14).await;
        sqlx::query("UPDATE jobs SET run_at = now() + interval '1 hour' WHERE id = 10")
            .execute(&pool)
            .await
            .unwrap();
        // Two workers at once take different jobs.
        let (one, other) = tokio::join!(worker.claim_lanes(1, 1), worker.claim_lanes(1, 1));
        let mut taken = ids(one.unwrap());
        taken.extend(ids(other.unwrap()));
        taken.sort_unstable();
        taken.dedup();
        assert_eq!(taken.len(), 2);

        sqlx::query("UPDATE jobs SET status = 'queued' WHERE status = 'running'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(ids(worker.claim_lanes(2, 2).await.unwrap()), [11, 12]);
        // A paused kind is passed over, in either lane.
        sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ('test.video'), ('test.light')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(ids(worker.claim_lanes(5, 2).await.unwrap()), [0_i64; 0]);
        sqlx::query("DELETE FROM paused_job_kinds")
            .execute(&pool)
            .await
            .unwrap();
        // The heavy ones left, and no more than two of them; the rest light.
        assert_eq!(
            ids(worker.claim_lanes(5, 1).await.unwrap()),
            [1, 2, 3, 4, 13]
        );
        assert_eq!(ids(worker.claim_lanes(5, 2).await.unwrap()), [5, 14]);
    }
}
