//! Durable background jobs on Postgres.
//!
//! Workers claim ready jobs with `FOR UPDATE SKIP LOCKED` and lease them for
//! `worker.lease_secs`, renewing the lease while a job runs, so the jobs of a
//! crashed worker return to the queue once the lease expires. Failures back
//! off exponentially with jitter; after `max_attempts` a job is marked dead
//! and kept for inspection. Successful jobs are deleted.
//!
//! A lease belongs to one claim, not to a worker. A run whose lease was taken
//! or can't be renewed is stopped: its handler is dropped at the `await` it
//! is at, as if its process had ended there, and the job is retried like a
//! crashed worker's. What it handed to `spawn_blocking` or `tokio::spawn`
//! goes on to its own end.
//!
//! Delivery is at least once: handlers must be idempotent.

use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use futures::FutureExt;
use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Connection, PgConnection};
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep_until, timeout_at};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use una_core::{Id, IdGenerator};
use una_db::Db;

use crate::state::AppState;
use crate::trace::Span;
use crate::workflow::WorkflowRunJob;
use crate::workflow_ops::{job_goes_on, jobs_died};

pub use crate::jobs_ops::{
    BulkRetry, ForgetOne, JobDetail, JobSummary, ListFilter, PausedKind, RetryOne, forget_dead_in,
    forget_one_in, list, pause_kind_in, paused_kinds, resume_kind_in, retry_dead_in, retry_one_in,
    show,
};

const REAP_INTERVAL: Duration = Duration::from_secs(30);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(30);
const MAX_ERROR_LEN: i32 = 4_000;
/// The least time a try to renew a lease is given, and between two of them.
const MIN_RENEWAL: Duration = Duration::from_secs(1);

pub trait Job: Serialize + DeserializeOwned + Send + 'static {
    /// Unique, stable name, prefixed with the module name: `posts.publish_scheduled`.
    const KIND: &'static str;
    const MAX_ATTEMPTS: i32 = 10;
    /// A job that holds a lot of memory or CPU for a long time, such as a
    /// video transcode. A worker runs at most `worker.heavy_concurrency` of
    /// these at once, so they can't crowd out the quick jobs behind them.
    const HEAVY: bool = false;

    /// Does the work. Long work that doesn't `await`, on the CPU or in a
    /// blocking call, goes to `tokio::task::spawn_blocking`: while a handler
    /// keeps its thread busy, the job's lease may not be renewed, and past
    /// `worker.lease_secs` another run takes the job beside this one.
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

/// A job this process runs, for as long as it holds the lease.
#[derive(Debug)]
struct Claimed {
    job: Due,
    lease: Lease,
}

#[derive(Debug)]
struct Due {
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
    /// Claims made, which tells their holders apart.
    claims: AtomicU64,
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
            claims: AtomicU64::new(0),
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
            let batch = match self.claim_lanes(free, heavy_free).await {
                Ok(batch) => batch,
                Err(e) => {
                    warn!(error = %e, "failed to claim jobs");
                    tokio::select! {
                        () = tokio::time::sleep(poll) => {}
                        () = shutdown.cancelled() => break,
                    }
                    continue;
                }
            };
            let got = batch.len();
            for claimed in batch {
                let heavy = self.heavy.contains(&claimed.job.kind);
                heavy_running += usize::from(heavy);
                let run = execute(self.state.clone(), self.jobs.clone(), claimed);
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
        let mut batch = self.claim(limit, &[]).await?;
        // In queue order, so tests and tools see a deterministic sequence.
        batch.sort_by_key(|claimed| claimed.job.id);
        let count = batch.len();
        for claimed in batch {
            let again = self
                .redeliver
                .then(|| (claimed.job.kind.clone(), claimed.job.payload.clone()));
            let succeeded = execute(self.state.clone(), self.jobs.clone(), claimed).await;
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
        let mut conn = self.state.db().rw().acquire().await?;
        let lease = self.lease();
        let due = sqlx::query_as!(
            Due,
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
            lease.holder,
            lease.length.as_secs_f64(),
            limit as i64,
            except,
        )
        .fetch_all(&mut *conn)
        .await?;
        Ok(lease.over(due))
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
        let mut conn = self.state.db().rw().acquire().await?;
        let lease = self.lease();
        let due = sqlx::query_as!(
            Due,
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
            lease.holder,
            lease.length.as_secs_f64(),
            limit as i64,
            &self.heavy,
        )
        .fetch_all(&mut *conn)
        .await?;
        Ok(lease.over(due))
    }

    /// The lease of a claim about to be sent, by a holder no other claim has:
    /// a worker can come to take back a job one of its own runs still has.
    fn lease(&self) -> Lease {
        let claim = self.claims.fetch_add(1, Ordering::Relaxed);
        Lease {
            holder: format!("{}.{claim}", self.worker_id),
            length: Duration::from_secs(self.state.config().worker.lease_secs),
            since: Instant::now(),
        }
    }
}

/// One claim's hold on its jobs, which ends unless it is renewed.
#[derive(Debug, Clone)]
struct Lease {
    /// `jobs.locked_by` for as long as this claim holds the job.
    holder: String,
    length: Duration,
    /// Just before the claim was sent over a connection it already had, so
    /// that the lease never seems to last longer here than in the database.
    since: Instant,
}

/// Why a run no longer has its job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    /// The database says so.
    Taken,
    /// The database couldn't be asked for the length of the lease, and any
    /// worker that reaches it may take the job.
    Expired,
}

impl Lease {
    fn over(&self, due: Vec<Due>) -> Vec<Claimed> {
        due.into_iter()
            .map(|job| Claimed {
                job,
                lease: self.clone(),
            })
            .collect()
    }

    /// Renews the lease on the job `id` for as long as it can, from a third
    /// of its length on. Returns once it is lost.
    ///
    /// A try that fails says nothing about who has the job: the pool is
    /// often only busy. Tries go on until the lease has ended, each cut
    /// short well before that, so that one stuck on a dead connection
    /// leaves time for others. A suspended process can't tell that time has
    /// passed; it learns at its next renewal that the job was taken.
    async fn keep(self, db: Db, id: Id) -> Lost {
        let every = self.length / 3;
        let retry = (self.length / 30).max(MIN_RENEWAL);
        let mut until = self.since + self.length;
        let mut next = self.since + every;
        loop {
            sleep_until(next.into()).await;
            let start = Instant::now();
            let limit = until.min(start + self.length / 10).max(start + MIN_RENEWAL);
            let error = match timeout_at(limit.into(), self.renew(&db, id)).await {
                Ok(Ok(Some(renewed))) => {
                    until = renewed + self.length;
                    next = renewed + every;
                    continue;
                }
                Ok(Ok(None)) => return Lost::Taken,
                Ok(Err(e)) => e.to_string(),
                Err(_) => "timed out".to_owned(),
            };
            warn!(job = %id, error, "failed to renew job lease");
            let now = Instant::now();
            if now >= until {
                return Lost::Expired;
            }
            next = until.min(now + retry);
        }
    }

    /// From when the lease counts anew; `None` if another claim has the job,
    /// or it is no longer running.
    async fn renew(&self, db: &Db, id: Id) -> sqlx::Result<Option<Instant>> {
        // The wait for a connection isn't time the lease has lasted.
        let mut conn = db.rw().acquire().await?;
        let asked = Instant::now();
        let renewed = sqlx::query!(
            "UPDATE jobs SET locked_until = now() + make_interval(secs => $3)
             WHERE id = $1 AND locked_by = $2",
            id.get(),
            self.holder,
            self.length.as_secs_f64(),
        )
        .execute(&mut *conn)
        .await?;
        Ok((renewed.rows_affected() > 0).then_some(asked))
    }
}

/// Runs one claimed job in a span of its own and records how it went.
/// Returns whether it succeeded, still having the job when it ended.
async fn execute(state: AppState, jobs: Arc<HashMap<String, JobEntry>>, claimed: Claimed) -> bool {
    let job = &claimed.job;
    let span = Span::job(&job.kind, job.attempts, job.trace.as_deref());
    span.run(execute_in(&span, state, jobs, claimed)).await
}

async fn execute_in(
    span: &Span,
    state: AppState,
    jobs: Arc<HashMap<String, JobEntry>>,
    Claimed { job, lease }: Claimed,
) -> bool {
    let started = Instant::now();
    let Due {
        id,
        kind,
        payload,
        attempts,
        waited,
        trace: _,
    } = job;
    metrics::histogram!("una_job_wait_seconds", "kind" => kind.clone()).record(waited);
    let holder = lease.holder.clone();
    // Dropped (and so stopped) even if this task is aborted mid-job. A task
    // of its own doesn't make it independent of the handler: while one keeps
    // its thread busy, an otherwise idle runtime can leave the keeper, or the
    // timer it waits for, to that thread. See `Job::run`.
    let mut keeper = AbortOnDrop(tokio::spawn(lease.keep(state.db().clone(), id)));

    // The handler first: one that finished as its lease was lost has done
    // its work, and the job's row says whether that still counts.
    let ran = tokio::select! {
        biased;
        outcome = handle(&state, &jobs, &kind, payload) => Ok(outcome),
        // A keeper that panicked renews nothing any more.
        lost = &mut keeper.0 => Err(lost.unwrap_or(Lost::Expired)),
    };
    // From here on only the row is asked. A renewal still on its way finds
    // no row of this holder's once the outcome is written.
    drop(keeper);

    let recorded = match &ran {
        Ok(Ok(())) => complete(state.db(), id, &kind, &holder)
            .await
            .map(|had| if had { "ok" } else { "lost" }),
        Ok(Err(e)) => fail(state.db(), id, &kind, attempts, &holder, &format!("{e:#}"))
            .await
            .map(|status| match status {
                Some(JobStatus::Dead) => "dead",
                Some(_) => "retry",
                None => "lost",
            }),
        Err(_) => Ok("lost"),
    };
    let succeeded = matches!(ran, Ok(Ok(())));
    let label = match recorded {
        Ok(label) => label,
        Err(e) => {
            span.failed("not_recorded");
            warn!(job = %id, kind, error = %e, "failed to record job outcome");
            return succeeded;
        }
    };
    span.outcome(label);
    if label == "lost" {
        span.failed("lease_lost");
    } else if !succeeded {
        span.failed("job_failed");
    }
    metrics::counter!("una_jobs_total", "kind" => kind.clone(), "outcome" => label).increment(1);
    metrics::histogram!("una_job_duration_seconds", "kind" => kind.clone())
        .record(started.elapsed().as_secs_f64());
    match &ran {
        Err(why) => {
            warn!(job = %id, kind, attempts, ?why, "stopped a job whose lease was lost");
        }
        Ok(Ok(())) if label == "lost" => {
            warn!(job = %id, kind, attempts, "job done after its lease was lost");
        }
        Ok(Ok(())) => debug!(job = %id, kind, "job done"),
        Ok(Err(e)) => {
            warn!(job = %id, kind, attempts, outcome = label, error = format!("{e:#}"), "job failed");
        }
    }
    succeeded && label != "lost"
}

/// Runs a job's handler. A panic in it is a failure like any other.
async fn handle(
    state: &AppState,
    jobs: &HashMap<String, JobEntry>,
    kind: &str,
    payload: Value,
) -> anyhow::Result<()> {
    let entry = jobs
        .get(kind)
        .ok_or_else(|| anyhow!("no handler is registered for job kind `{kind}`"))?;
    let run = (entry.handler)(state.clone(), payload);
    AssertUnwindSafe(run)
        .catch_unwind()
        .await
        .unwrap_or_else(|panic| Err(anyhow!("job panicked: {}", panic_message(panic.as_ref()))))
}

/// Ends the job for good, unless a change made while it ran asks for another
/// run. Returns whether `holder` still had it.
async fn complete(db: &Db, id: Id, kind: &str, holder: &str) -> sqlx::Result<bool> {
    if kind == WorkflowRunJob::KIND {
        return complete_turn(db, id, holder).await;
    }
    // Fast path for non-debounced jobs (and debounced jobs that stayed quiet
    // while running): delete directly if no follow-up was requested.
    let deleted = sqlx::query!(
        "DELETE FROM jobs WHERE id = $1 AND locked_by = $2 AND debounce_run_at IS NULL",
        id.get(),
        holder
    )
    .execute(db.rw())
    .await?
    .rows_affected();
    if deleted > 0 {
        return Ok(true);
    }
    // A concurrent debounce set `debounce_run_at` while we ran; move the row
    // back to `queued` for that time instead of deleting it. If the lease was
    // lost, `locked_by` no longer names this claim, even if the same worker
    // took the job again, and nothing is changed.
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
        holder
    )
    .execute(db.rw())
    .await?
    .rows_affected();
    if requeued > 0 {
        sqlx::query("SELECT pg_notify('una_jobs', '')")
            .execute(db.rw())
            .await?;
    }
    Ok(requeued > 0)
}

/// [`complete`] for a turn of a workflow, whose job is queued again if the
/// workflow has no other to go on with.
async fn complete_turn(db: &Db, id: Id, holder: &str) -> sqlx::Result<bool> {
    let mut tx = db.rw().begin().await?;
    let had = sqlx::query_scalar!(
        "SELECT id FROM jobs WHERE id = $1 AND locked_by = $2 FOR UPDATE",
        id.get(),
        holder
    )
    .fetch_optional(&mut *tx)
    .await?;
    if had.is_none() {
        return Ok(false);
    }
    if job_goes_on(&mut tx, id).await? {
        sqlx::query("SELECT pg_notify('una_jobs', '')")
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query!("DELETE FROM jobs WHERE id = $1", id.get())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Queues the job again after a wait, or marks it dead after its last
/// attempt, and with it the workflow whose turns it ran. `None` if `holder`
/// no longer had it.
async fn fail(
    db: &Db,
    id: Id,
    kind: &str,
    attempts: i32,
    holder: &str,
    error: &str,
) -> sqlx::Result<Option<JobStatus>> {
    let mut conn = db.rw().acquire().await?;
    if kind != WorkflowRunJob::KIND {
        return fail_in(&mut conn, id, attempts, holder, error).await;
    }
    let mut tx = conn.begin().await?;
    let status = fail_in(&mut tx, id, attempts, holder, error).await?;
    if status == Some(JobStatus::Dead) {
        jobs_died(&mut tx, &[id]).await?;
    }
    tx.commit().await?;
    Ok(status)
}

async fn fail_in(
    conn: &mut PgConnection,
    id: Id,
    attempts: i32,
    holder: &str,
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
        holder,
        backoff(attempts).as_secs_f64(),
        error,
        MAX_ERROR_LEN,
    )
    .fetch_optional(conn)
    .await
}

/// Requeues jobs whose worker stopped renewing their lease. Those that had
/// their last attempt die, and with them the workflows whose turns they ran.
async fn reap(db: &Db) -> sqlx::Result<()> {
    let mut tx = db.rw().begin().await?;
    let taken = sqlx::query!(
        r#"UPDATE jobs
           SET status = CASE WHEN attempts >= max_attempts THEN 'dead'::job_status
                             ELSE 'queued'::job_status END,
               run_at = GREATEST(run_at, COALESCE(debounce_run_at, run_at)),
               debounce_run_at = NULL,
               last_error = COALESCE(last_error, 'lease expired'),
               locked_by = NULL, locked_until = NULL, updated_at = now()
           WHERE status = 'running' AND locked_until < now()
           RETURNING id AS "id: Id", status = 'dead' AND kind = $1 AS "ends_workflow!""#,
        WorkflowRunJob::KIND,
    )
    .fetch_all(&mut *tx)
    .await?;
    let ended: Vec<Id> = taken
        .iter()
        .filter(|job| job.ends_workflow)
        .map(|job| job.id)
        .collect();
    if !ended.is_empty() {
        jobs_died(&mut tx, &ended).await?;
    }
    tx.commit().await?;
    if !taken.is_empty() {
        warn!(count = taken.len(), "requeued jobs with expired leases");
    }
    Ok(())
}

struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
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
        worker_with(pool, |_| Box::pin(async { Ok(()) })).await
    }

    /// The same, with every job of those kinds run by `handler`.
    async fn worker_with(
        pool: &sqlx::PgPool,
        handler: impl Fn(AppState) -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync + 'static,
    ) -> Worker {
        let kernel = crate::Kernel::new(
            crate::Config::for_tests(),
            crate::Registry::build(&[]).unwrap(),
            Db::from_pool(pool.clone()),
            // No node id to keep, which would take connections now and then.
            crate::KernelOptions {
                ids: crate::IdSource::Fixed(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let entry = JobEntry {
            handler: Arc::new(move |state, _| handler(state)),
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
        let mut ids: Vec<i64> = claimed.iter().map(|c| c.job.id.get()).collect();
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

    /// Takes every running job from whoever runs it, as [`reap`] does.
    const TAKE_BACK: &str =
        "UPDATE jobs SET status = 'queued', locked_by = NULL, locked_until = NULL
         WHERE status = 'running'";

    async fn left(pool: &sqlx::PgPool) -> Vec<(i64, JobStatus, i32)> {
        sqlx::query_as("SELECT id, status, attempts FROM jobs ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    /// A pool of one connection over the same database, which gives up a
    /// wait for it after two seconds.
    async fn narrow(pool: &sqlx::PgPool) -> sqlx::PgPool {
        sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(2))
            .connect_with((*pool.connect_options()).clone())
            .await
            .unwrap()
    }

    /// A lease of `length` taken `age` ago on job 1, which it makes.
    async fn leased(pool: &sqlx::PgPool, length: Duration, age: Duration) -> Lease {
        sqlx::query(
            "INSERT INTO jobs (id, kind, status, attempts, locked_by, locked_until)
             VALUES (1, 'test.zip', 'running', 1, 'me.0', now() + make_interval(secs => $1))",
        )
        .bind((length - age).as_secs_f64())
        .execute(pool)
        .await
        .unwrap();
        Lease {
            holder: "me.0".into(),
            length,
            since: Instant::now().checked_sub(age).unwrap(),
        }
    }

    /// How long the lease on job 1 has left in the database.
    async fn left_of_lease(pool: &sqlx::PgPool) -> f64 {
        sqlx::query_scalar("SELECT EXTRACT(EPOCH FROM locked_until - now())::float8 FROM jobs")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// One worker that takes the same job twice holds it by the second claim
    /// alone: the first can't renew it, end it or fail it.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_claim_no_longer_holds_a_job_its_worker_took_again(pool: sqlx::PgPool) {
        let worker = worker(&pool).await;
        let db = worker.state.db();
        for (kind, id) in [
            ("test.zip", 1),
            ("test.light", 2),
            (WorkflowRunJob::KIND, 3),
        ] {
            due(&pool, kind, id..=id).await;
            let first = worker.claim_lanes(1, 1).await.unwrap().remove(0);
            sqlx::query(TAKE_BACK).execute(&pool).await.unwrap();
            let again = worker.claim_lanes(1, 1).await.unwrap().remove(0);
            assert_ne!(first.lease.holder, again.lease.holder);

            let job = first.job.id;
            let old = &first.lease;
            assert!(old.renew(db, job).await.unwrap().is_none());
            assert!(!complete(db, job, kind, &old.holder).await.unwrap());
            assert_eq!(
                fail(db, job, kind, 1, &old.holder, "late").await.unwrap(),
                None
            );
            assert_eq!(left(&pool).await, [(id, JobStatus::Running, 2)]);

            assert!(again.lease.renew(db, job).await.unwrap().is_some());
            assert!(complete(db, job, kind, &again.lease.holder).await.unwrap());
            assert!(left(&pool).await.is_empty());
        }
    }

    /// What `una_jobs_total` says of job kind `test.zip`, each count after
    /// its outcome.
    fn outcomes(recorder: &metrics_exporter_prometheus::PrometheusRecorder) -> Vec<String> {
        let text = recorder.handle().render();
        text.lines()
            .filter_map(|line| line.strip_prefix(r#"una_jobs_total{kind="test.zip",outcome=""#))
            .map(|rest| rest.replace("\"}", ""))
            .collect()
    }

    /// A handler that ends, well or not, after its job was taken from it
    /// hasn't done the job: whoever has it now does.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_run_that_ends_without_its_job_did_not_succeed(pool: sqlx::PgPool) {
        // This thread's, and so this test's alone.
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let _counting = metrics::set_default_local_recorder(&recorder);
        for fails in [false, true] {
            let worker = worker_with(&pool, move |state| {
                Box::pin(async move {
                    sqlx::query(TAKE_BACK).execute(state.db().rw()).await?;
                    anyhow::ensure!(!fails, "failed late");
                    Ok(())
                })
            })
            .await;
            due(&pool, "test.zip", 1..=1).await;
            let claimed = worker.claim_lanes(1, 1).await.unwrap().remove(0);
            let succeeded = execute(worker.state.clone(), worker.jobs.clone(), claimed).await;
            assert!(!succeeded, "fails: {fails}");
            assert_eq!(left(&pool).await, [(1, JobStatus::Queued, 1)]);
            sqlx::query("DELETE FROM jobs")
                .execute(&pool)
                .await
                .unwrap();
        }
        assert_eq!(outcomes(&recorder), ["lost 2"]);
    }

    /// Renewals wait for the pool every request and job uses. One that is
    /// taken for a while costs no run its job: a try that gets no connection
    /// is made again, and only the end of the lease ends the run.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_busy_pool_does_not_lose_a_lease_that_lasts(pool: sqlx::PgPool) {
        let lease = leased(&pool, Duration::from_secs(30), Duration::from_secs(11)).await;
        let busy = narrow(&pool).await;
        let taken = busy.acquire().await.unwrap();
        // It is past the time of its first renewal, so tries begin at once.
        let keeper = tokio::spawn(lease.keep(Db::from_pool(busy.clone()), Id::from_raw(1)));
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert!(!keeper.is_finished(), "gave up at {:?}", keeper.await);
        assert!(left_of_lease(&pool).await < 19.0);

        drop(taken);
        let renewed = async {
            while left_of_lease(&pool).await < 20.0 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(15), renewed)
            .await
            .expect("renewed once the pool had a connection");
        assert!(!keeper.is_finished());
        keeper.abort();
    }

    /// Without a renewal the run has its job for the whole lease, and no
    /// longer: neither a pool with nothing to give nor a statement that
    /// doesn't come back holds it up.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_lease_that_cannot_be_renewed_ends_when_it_would(pool: sqlx::PgPool) {
        let lease = leased(&pool, Duration::from_secs(3), Duration::ZERO).await;
        let since = lease.since;
        let busy = narrow(&pool).await;
        let taken = busy.acquire().await.unwrap();
        let keep = lease
            .clone()
            .keep(Db::from_pool(busy.clone()), Id::from_raw(1));
        let lost = tokio::time::timeout(Duration::from_secs(20), keep).await;
        assert_eq!(lost, Ok(Lost::Expired));
        assert!(since.elapsed() >= lease.length, "{:?}", since.elapsed());
        drop(taken);

        // Another transaction has the job's row, and keeps it.
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM jobs WHERE id = 1 FOR UPDATE")
            .execute(&mut *tx)
            .await
            .unwrap();
        let lease = Lease {
            since: Instant::now(),
            ..lease
        };
        let since = lease.since;
        let keep = lease
            .clone()
            .keep(Db::from_pool(pool.clone()), Id::from_raw(1));
        let lost = tokio::time::timeout(Duration::from_secs(20), keep).await;
        assert_eq!(lost, Ok(Lost::Expired));
        assert!(since.elapsed() >= lease.length, "{:?}", since.elapsed());
    }

    /// A handler is stopped with its transaction open, as one that keeps the
    /// pool's last connection from its own renewals is: nothing it wrote
    /// stays, and the connection goes back.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_run_stopped_in_a_transaction_gives_it_up(pool: sqlx::PgPool) {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let _counting = metrics::set_default_local_recorder(&recorder);
        let busy = narrow(&pool).await;
        let worker = worker_with(&busy, |state| {
            Box::pin(async move {
                let mut tx = state.db().rw().begin().await?;
                sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ('test.half')")
                    .execute(&mut *tx)
                    .await?;
                std::future::pending::<()>().await;
                Ok(())
            })
        })
        .await;
        let lease = leased(&pool, Duration::from_secs(3), Duration::ZERO).await;
        let job = Due {
            id: Id::from_raw(1),
            kind: "test.zip".into(),
            payload: Value::Null,
            attempts: 1,
            waited: 0.0,
            trace: None,
        };
        let run = execute(
            worker.state.clone(),
            worker.jobs.clone(),
            Claimed { job, lease },
        );
        let succeeded = tokio::time::timeout(Duration::from_secs(20), run).await;
        assert_eq!(succeeded, Ok(false));
        assert_eq!(outcomes(&recorder), ["lost 1"]);
        // Not requeued by the run: that is for the next `reap`.
        assert_eq!(left(&pool).await, [(1, JobStatus::Running, 1)]);

        let kinds = async {
            loop {
                let read = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM paused_job_kinds");
                if let Ok(kinds) = read.fetch_one(&busy).await {
                    return kinds;
                }
            }
        };
        let kinds = tokio::time::timeout(Duration::from_secs(15), kinds).await;
        assert_eq!(kinds, Ok(0), "the connection didn't come back");
    }
}
