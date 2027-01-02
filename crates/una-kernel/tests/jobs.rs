#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use una_kernel::{AppState, Enqueue, Job, JobStatus, Manifest, Module, Registrar, Roles};

#[derive(Serialize, Deserialize)]
struct Record {
    entry: String,
}

impl Job for Record {
    const KIND: &'static str = "test.record";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        common::log(&state, self.entry).await
    }
}

#[derive(Serialize, Deserialize)]
struct Other {
    entry: String,
}

impl Job for Other {
    const KIND: &'static str = "test.other";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        common::log(&state, self.entry).await
    }
}

struct Gate {
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    entered_once: std::sync::atomic::AtomicBool,
    in_flight: std::sync::atomic::AtomicUsize,
    max_in_flight: std::sync::atomic::AtomicUsize,
}

static GATES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Arc<Gate>>>> =
    std::sync::LazyLock::new(Default::default);

#[derive(Serialize, Deserialize)]
struct Gated {
    gate: String,
    entry: String,
}

impl Job for Gated {
    const KIND: &'static str = "test.gated";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        use std::sync::atomic::Ordering;
        let gate = GATES.lock().unwrap().get(&self.gate).cloned();
        if let Some(gate) = &gate {
            let now = gate.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            gate.max_in_flight.fetch_max(now, Ordering::SeqCst);
            if !gate.entered_once.swap(true, Ordering::SeqCst) {
                gate.entered.notify_waiters();
                gate.release.notified().await;
            }
            let res = common::log(&state, self.entry).await;
            gate.in_flight.fetch_sub(1, Ordering::SeqCst);
            return res;
        }
        common::log(&state, self.entry).await
    }
}

#[derive(Serialize, Deserialize)]
struct AlwaysFails;

impl Job for AlwaysFails {
    const KIND: &'static str = "test.always_fails";
    const MAX_ATTEMPTS: i32 = 2;

    async fn run(self, _: AppState) -> anyhow::Result<()> {
        anyhow::bail!("boom")
    }
}

#[derive(Serialize, Deserialize)]
struct Panics;

impl Job for Panics {
    const KIND: &'static str = "test.panics";
    const MAX_ATTEMPTS: i32 = 1;

    async fn run(self, _: AppState) -> anyhow::Result<()> {
        panic!("kaboom")
    }
}

/// How many `Slow` jobs are running, and the most that ran at once.
static SLOW_RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SLOW_MOST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[derive(Serialize, Deserialize)]
struct Slow {
    entry: String,
}

impl Job for Slow {
    const KIND: &'static str = "test.slow";
    const HEAVY: bool = true;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        use std::sync::atomic::Ordering;
        let now = SLOW_RUNNING.fetch_add(1, Ordering::SeqCst) + 1;
        SLOW_MOST.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(400)).await;
        SLOW_RUNNING.fetch_sub(1, Ordering::SeqCst);
        common::log(&state, self.entry).await
    }
}

/// The runs a [`Held`] job has had: how many began, how many were stopped
/// before their end, and a permit for each that may finish.
struct Runs {
    began: std::sync::atomic::AtomicUsize,
    stopped: std::sync::atomic::AtomicUsize,
    finish: tokio::sync::Semaphore,
}

impl Runs {
    fn began(&self) -> usize {
        self.began.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn stopped(&self) -> usize {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }
}

static RUNS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Arc<Runs>>>> =
    std::sync::LazyLock::new(Default::default);

/// Counts a run as stopped unless it got to its end.
struct Stopped(Option<Arc<Runs>>);

impl Drop for Stopped {
    fn drop(&mut self) {
        if let Some(runs) = &self.0 {
            runs.stopped
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// Holds its place, and no connection, until the test lets it finish.
#[derive(Serialize, Deserialize)]
struct Held {
    runs: String,
}

impl Job for Held {
    const KIND: &'static str = "test.held";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let runs = RUNS.lock().unwrap()[&self.runs].clone();
        let run = runs.began.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let mut stopped = Stopped(Some(runs.clone()));
        runs.finish.acquire().await?.forget();
        common::log(&state, format!("run {run}")).await?;
        stopped.0 = None;
        Ok(())
    }
}

struct TestModule;

impl Module for TestModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "test",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.job::<Record>();
        r.job::<Other>();
        r.job::<Gated>();
        r.job::<AlwaysFails>();
        r.job::<Panics>();
        r.job::<Slow>();
        r.job::<Held>();
    }
}

fn record(entry: &str) -> Enqueue {
    Enqueue::new(&Record {
        entry: entry.into(),
    })
    .unwrap()
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    status: JobStatus,
    attempts: i32,
    last_error: Option<String>,
}

async fn only_job(pool: &PgPool) -> Row {
    sqlx::query_as("SELECT status, attempts, last_error FROM jobs WHERE kind NOT LIKE 'kernel.%'")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn job_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM jobs")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn runs_queued_jobs_and_deletes_them(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    record("a")
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();
    record("b")
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    assert_eq!(kernel.run_pending().await.unwrap(), 2);
    assert_eq!(common::entries(&pool).await, ["a", "b"]);
    assert_eq!(job_count(&pool).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn failures_back_off_then_die(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    Enqueue::new(&AlwaysFails)
        .unwrap()
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    assert_eq!(kernel.run_pending().await.unwrap(), 1);
    let job = only_job(&pool).await;
    assert_eq!((job.status, job.attempts), (JobStatus::Queued, 1));
    assert!(job.last_error.unwrap().contains("boom"));
    // Backed off: not ready yet.
    assert_eq!(kernel.run_pending().await.unwrap(), 0);

    sqlx::query("UPDATE jobs SET run_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(kernel.run_pending().await.unwrap(), 1);
    let job = only_job(&pool).await;
    assert_eq!((job.status, job.attempts), (JobStatus::Dead, 2));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn panics_count_as_failures(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    Enqueue::new(&Panics)
        .unwrap()
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    kernel.run_pending().await.unwrap();
    let job = only_job(&pool).await;
    assert_eq!(job.status, JobStatus::Dead);
    assert!(job.last_error.unwrap().contains("kaboom"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unknown_kinds_are_retried_not_lost(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    // A job queued by a newer release this binary doesn't know yet.
    sqlx::query("INSERT INTO jobs (id, kind) VALUES (1, 'test.from_the_future')")
        .execute(&mut *conn)
        .await
        .unwrap();

    kernel.run_pending().await.unwrap();
    let job = only_job(&pool).await;
    assert_eq!((job.status, job.attempts), (JobStatus::Queued, 1));
    assert!(job.last_error.unwrap().contains("no handler"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unique_keys_dedupe_live_jobs_only(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let ids = kernel.state().ids();
    let mut conn = pool.acquire().await.unwrap();

    assert!(
        record("x")
            .unique_key("k")
            .send(&mut conn, ids)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        record("x")
            .unique_key("k")
            .send(&mut conn, ids)
            .await
            .unwrap()
            .is_none()
    );
    kernel.run_pending().await.unwrap();
    assert!(
        record("x")
            .unique_key("k")
            .send(&mut conn, ids)
            .await
            .unwrap()
            .is_some()
    );
    kernel.run_pending().await.unwrap();

    assert_eq!(common::entries(&pool).await, ["x", "x"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn delayed_jobs_wait_for_their_time(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    let later = chrono::Utc::now() + chrono::Duration::hours(1);
    record("later")
        .run_at(later)
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    assert_eq!(kernel.run_pending().await.unwrap(), 0);
    assert_eq!(job_count(&pool).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn background_worker_runs_new_and_orphaned_jobs(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    // A job whose worker died mid-run: its lease has expired.
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, status, attempts, locked_by, locked_until)
         VALUES (1, 'test.record', '{\"entry\": \"orphan\"}', 'running', 1, 'gone', now() - interval '1 minute')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    let mut conn = pool.acquire().await.unwrap();
    record("fresh")
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    let done = common::eventually(Duration::from_secs(10), || async {
        common::entries(&pool).await == ["fresh", "orphan"]
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    assert!(
        done,
        "worker didn't run both jobs: {:?}",
        common::entries(&pool).await
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn heavy_jobs_keep_to_their_lane(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    // Five heavy jobs queued ahead of a quick one.
    for n in 0..5 {
        Enqueue::new(&Slow {
            entry: format!("slow-{n}"),
        })
        .unwrap()
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();
    }
    record("quick")
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    // The quick job doesn't wait behind them.
    let quick = common::eventually(Duration::from_secs(5), || async {
        common::entries(&pool).await.contains(&"quick".to_owned())
    })
    .await;
    let then = common::entries(&pool).await;
    assert!(quick && then.len() < 6, "the quick job waited: {then:?}");
    let done = common::eventually(Duration::from_secs(15), || async {
        common::entries(&pool).await.len() == 6
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    let entries = common::entries(&pool).await;
    assert!(done, "not every job ran: {entries:?}");
    // Two at a time (`worker.heavy_concurrency`), though sixteen slots were free.
    assert_eq!(SLOW_MOST.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[tokio::test]
async fn batches_run_until_one_comes_back_short() {
    let mut left = 2_500u64;
    let handled = una_kernel::jobs::in_batches(1_000, Duration::from_mins(1), || {
        let rows = left.min(1_000);
        left -= rows;
        async move { Ok(rows) }
    })
    .await
    .unwrap();
    assert_eq!(handled, 2_500);

    // Out of time, it stops with work left for the next run.
    let handled = una_kernel::jobs::in_batches(10, Duration::ZERO, || async { Ok(10) })
        .await
        .unwrap();
    assert_eq!(handled, 10);
}

/// A worker whose process holds no node id leaves jobs in the queue: one
/// claimed then would fail at its first id and lose an attempt.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_worker_without_a_node_id_claims_nothing(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = una_kernel::Kernel::new(
        una_kernel::Config::for_tests(),
        una_kernel::Registry::build(&[Arc::new(TestModule) as Arc<dyn una_kernel::Module>])
            .unwrap(),
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions {
            ids: una_kernel::IdSource::Fixed(2),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let ids = kernel.state().ids();
    let mut conn = pool.acquire().await.unwrap();
    record("later").send(&mut conn, ids).await.unwrap();
    ids.revoke();

    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let job = only_job(&pool).await;
    assert!(
        matches!(job.status, JobStatus::Queued) && job.attempts == 0,
        "{job:?}"
    );

    ids.grant(2, 0, i64::MAX);
    let done = common::eventually(Duration::from_secs(10), || async {
        common::entries(&pool).await == ["later"]
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    assert!(done, "the job never ran once the id was back");
}

/// Nor does one whose reservation ran out: it still holds its node id, and
/// has no millisecond left to stamp.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_worker_out_of_reserved_ids_claims_nothing(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = una_kernel::Kernel::new(
        una_kernel::Config::for_tests(),
        una_kernel::Registry::build(&[Arc::new(TestModule) as Arc<dyn una_kernel::Module>])
            .unwrap(),
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions {
            ids: una_kernel::IdSource::Fixed(2),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let ids = kernel.state().ids();
    let mut conn = pool.acquire().await.unwrap();
    record("later").send(&mut conn, ids).await.unwrap();
    // A reservation that ended a minute ago, as with the database the
    // keeper renews over away.
    let past = kernel.state().clock().now_ms() - 60_000;
    ids.grant(2, past - 1, past);
    assert_eq!(ids.node(), Some(2));
    assert_eq!(ids.next_id(), Err(una_core::NoId::Exhausted));

    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let job = only_job(&pool).await;
    assert!(
        matches!(job.status, JobStatus::Queued) && job.attempts == 0,
        "{job:?}"
    );
    assert!(common::entries(&pool).await.is_empty());

    ids.raise(2, i64::MAX);
    let done = common::eventually(Duration::from_secs(10), || async {
        common::entries(&pool).await == ["later"]
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    assert!(done, "the job never ran once ids were back");
}

/// Several jobs queue in one statement: one of two sharing a unique key,
/// counted, with one wake-up for the workers; a second call whose keys are
/// taken queues nothing and wakes nobody. The jobs run as any do.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn send_all_queues_a_batch_in_one_go(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let ids = kernel.state().ids();
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool)
        .await
        .unwrap();
    listener.listen("una_jobs").await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let batch = || {
        vec![
            record("a").unique_key("same"),
            record("b").unique_key("same"),
            record("c"),
        ]
    };
    let queued = Enqueue::send_all(batch(), &mut conn, ids).await.unwrap();
    assert_eq!(queued, 2);
    let woken = tokio::time::timeout(Duration::from_secs(2), listener.recv()).await;
    assert!(matches!(woken, Ok(Ok(_))), "the workers are woken");
    assert_eq!(
        Enqueue::send_all(vec![record("d").unique_key("same")], &mut conn, ids)
            .await
            .unwrap(),
        0
    );
    let quiet = tokio::time::timeout(Duration::from_millis(300), listener.recv()).await;
    assert!(quiet.is_err(), "nothing queued, nobody woken");
    assert_eq!(
        Enqueue::send_all(Vec::new(), &mut conn, ids).await.unwrap(),
        0
    );
    assert_eq!(kernel.run_pending().await.unwrap(), 2);
    let mut entries = common::entries(&pool).await;
    entries.sort();
    assert_eq!(entries, ["a", "c"]);
}

/// Repeated `Enqueue::debounce` calls under one key stay one row, push the
/// quiet window forward and keep the latest payload until quiet. The window
/// is an hour, so however slowly this runs it is never over before the test
/// ends it, by moving the job back that hour.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn debounce_coalesces_until_quiet_and_keeps_latest_payload(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let ids = kernel.state().ids();
    let mut conn = pool.acquire().await.unwrap();

    let window = Duration::from_secs(3600);
    let first_id = record("v1")
        .debounce("reindex:42", window)
        .send(&mut conn, ids)
        .await
        .unwrap()
        .unwrap();
    let first_run_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT run_at FROM jobs WHERE id = $1")
            .bind(first_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kernel.run_pending().await.unwrap(), 0);

    let second_id = record("v2")
        .debounce("reindex:42", window)
        .send(&mut conn, ids)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second_id, first_id, "coalesces into the existing row");
    assert_eq!(job_count(&pool).await, 1);
    let second_run_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT run_at FROM jobs WHERE id = $1")
            .bind(first_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        second_run_at > first_run_at,
        "quiet timer moved forward: {first_run_at} -> {second_run_at}"
    );
    assert_eq!(kernel.run_pending().await.unwrap(), 0);

    sqlx::query("UPDATE jobs SET run_at = run_at - make_interval(secs => $1) WHERE id = $2")
        .bind(window.as_secs_f64())
        .bind(first_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(kernel.run_pending().await.unwrap(), 1);
    assert_eq!(common::entries(&pool).await, ["v2"]);
    assert_eq!(job_count(&pool).await, 0);
}

/// Calling `Enqueue::debounce` while an earlier run of the same key is in
/// flight never overlaps runs and schedules one follow-up with the latest
/// payload once the first run finishes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn debounce_during_running_schedules_followup_without_overlap(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let ids = kernel.state().ids();

    let gate_id = format!("gate-{}", rand::random::<u64>());
    let gate = Arc::new(Gate {
        entered: tokio::sync::Notify::new(),
        release: tokio::sync::Notify::new(),
        entered_once: std::sync::atomic::AtomicBool::new(false),
        in_flight: std::sync::atomic::AtomicUsize::new(0),
        max_in_flight: std::sync::atomic::AtomicUsize::new(0),
    });
    GATES.lock().unwrap().insert(gate_id.clone(), gate.clone());

    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    let mut conn = pool.acquire().await.unwrap();

    Enqueue::new(&Gated {
        gate: gate_id.clone(),
        entry: "v1".into(),
    })
    .unwrap()
    .debounce("card:99", Duration::ZERO)
    .send(&mut conn, ids)
    .await
    .unwrap();

    // Wait until run #1 is actively executing inside the worker.
    let arrived = tokio::time::timeout(Duration::from_secs(5), async {
        while !gate.entered_once.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(arrived.is_ok(), "first run never started");

    // Two debounced updates arrive mid-run: stay on the one running row,
    // record `debounce_run_at`, and keep only the latest payload (`v3`).
    for entry in ["v2", "v3"] {
        Enqueue::new(&Gated {
            gate: gate_id.clone(),
            entry: entry.into(),
        })
        .unwrap()
        .debounce("card:99", Duration::from_millis(50))
        .send(&mut conn, ids)
        .await
        .unwrap();
    }
    assert_eq!(job_count(&pool).await, 1);
    let has_followup: bool = sqlx::query_scalar(
        "SELECT status = 'running' AND debounce_run_at IS NOT NULL FROM jobs WHERE unique_key = 'card:99'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(has_followup);

    // Release run #1; run #2 must run once with `v3` and then delete the row.
    gate.release.notify_waiters();
    let done = common::eventually(Duration::from_secs(5), || async {
        job_count(&pool).await == 0 && common::entries(&pool).await.len() == 2
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    GATES.lock().unwrap().remove(&gate_id);

    assert!(done, "follow-up run never completed");
    assert_eq!(
        gate.max_in_flight.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "debounced runs must never overlap"
    );
    assert_eq!(common::entries(&pool).await, ["v1", "v3"]);
}

/// Debounced jobs are delivered twice when `KernelOptions::redeliver` is on,
/// just like every other job in tests.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn debounced_jobs_are_delivered_twice_when_redeliver_is_on(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = una_kernel::Kernel::new(
        una_kernel::Config::for_tests(),
        una_kernel::Registry::build(&[Arc::new(TestModule) as Arc<dyn una_kernel::Module>])
            .unwrap(),
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions {
            redeliver: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    record("twice")
        .debounce("digest:1", Duration::ZERO)
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();

    assert_eq!(kernel.run_pending().await.unwrap(), 1);
    assert_eq!(common::entries(&pool).await, ["twice", "twice"]);
    assert_eq!(job_count(&pool).await, 0);
}

/// `Enqueue::send_all` honours debounced entries alongside plain ones.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn send_all_honours_debounced_entries(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();
    let queued = Enqueue::send_all(
        vec![
            record("old").debounce("k:deb", Duration::ZERO),
            record("new").debounce("k:deb", Duration::ZERO),
            record("plain"),
        ],
        &mut conn,
        kernel.state().ids(),
    )
    .await
    .unwrap();
    assert_eq!(queued, 3);
    assert_eq!(job_count(&pool).await, 2);
    assert_eq!(kernel.run_pending().await.unwrap(), 2);
    assert_eq!(common::entries(&pool).await, ["new", "plain"]);
}

/// Pausing a kind in Postgres stops every worker from claiming it while other
/// kinds keep running; resuming it wakes the worker to drain it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn paused_job_kinds_are_skipped_until_resumed(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let ids = kernel.state().ids();
    let mut conn = pool.acquire().await.unwrap();

    assert!(
        una_kernel::jobs::pause_kind_in(&mut conn, Record::KIND)
            .await
            .unwrap()
    );
    assert!(
        !una_kernel::jobs::pause_kind_in(&mut conn, Record::KIND)
            .await
            .unwrap()
    );

    record("held").send(&mut conn, ids).await.unwrap();
    Enqueue::new(&Other {
        entry: "runs".into(),
    })
    .unwrap()
    .send(&mut conn, ids)
    .await
    .unwrap();

    // Only `test.other` runs while `test.record` is paused.
    assert_eq!(kernel.run_pending().await.unwrap(), 1);
    assert_eq!(common::entries(&pool).await, ["runs"]);
    assert_eq!(job_count(&pool).await, 1);

    // Background worker also skips the paused kind, then wakes when resumed.
    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(common::entries(&pool).await, ["runs"]);

    assert!(
        una_kernel::jobs::resume_kind_in(&mut conn, Record::KIND)
            .await
            .unwrap()
    );
    assert!(
        !una_kernel::jobs::resume_kind_in(&mut conn, Record::KIND)
            .await
            .unwrap()
    );
    let done = common::eventually(Duration::from_secs(5), || async {
        job_count(&pool).await == 0
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}

    assert!(done, "paused job never ran after resume");
    assert_eq!(common::entries(&pool).await, ["held", "runs"]);
}

/// Bulk retrying dead jobs skips dead rows whose `unique_key` is already held
/// by a live job, and keeps only the newest dead row when duplicates share a
/// key, avoiding unique-index violations.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retry_dead_handles_unique_key_conflicts(pool: PgPool) {
    sqlx::query(
        "INSERT INTO jobs (id, kind, status, attempts, unique_key, last_error) VALUES
         (10, 'test.record', 'queued', 0, 'k1', NULL),
         (11, 'test.record', 'dead',   3, 'k1', 'old fail'),
         (12, 'test.record', 'dead',   3, 'k2', 'older dup'),
         (13, 'test.record', 'dead',   3, 'k2', 'newer dup'),
         (14, 'test.record', 'dead',   3, NULL, 'plain dead')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let outcome = una_kernel::jobs::retry_dead_in(&mut conn, None)
        .await
        .unwrap();
    assert_eq!(outcome.retried, 2);
    assert_eq!(outcome.skipped_conflict, 2);

    let statuses: Vec<(i64, JobStatus, i32, Option<String>)> =
        sqlx::query_as("SELECT id, status, attempts, last_error FROM jobs ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        statuses,
        vec![
            (10, JobStatus::Queued, 0, None),
            (11, JobStatus::Dead, 3, Some("old fail".into())),
            (12, JobStatus::Dead, 3, Some("older dup".into())),
            (13, JobStatus::Queued, 0, None),
            (14, JobStatus::Queued, 0, None),
        ]
    );
}

/// A kernel whose jobs' leases are renewed every 3 seconds and last 9, with
/// one [`Held`] job queued. Short enough to watch, and long enough that a
/// busy machine renews in time.
async fn with_a_held_job(pool: &PgPool) -> (una_kernel::Kernel, Arc<Runs>) {
    common::create_log(pool).await;
    let mut config = una_kernel::Config::for_tests();
    config.worker.lease_secs = 9;
    config.worker.concurrency = 3;
    let kernel = common::kernel_with(config, pool, vec![Arc::new(TestModule)]).await;
    let key = format!("held-{}", rand::random::<u64>());
    let runs = Arc::new(Runs {
        began: Default::default(),
        stopped: Default::default(),
        finish: tokio::sync::Semaphore::new(0),
    });
    RUNS.lock().unwrap().insert(key.clone(), runs.clone());
    let mut conn = pool.acquire().await.unwrap();
    Enqueue::new(&Held { runs: key })
        .unwrap()
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();
    (kernel, runs)
}

/// Takes the running job from its worker as `reap` does once its lease has
/// ended, to run again `due` from now.
async fn take_back(pool: &PgPool, due: Duration) {
    let taken = sqlx::query(
        "UPDATE jobs SET status = 'queued', locked_by = NULL, locked_until = NULL,
                run_at = now() + make_interval(secs => $1)
         WHERE status = 'running'",
    )
    .bind(due.as_secs_f64())
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(taken.rows_affected(), 1);
}

const SOON: Duration = Duration::from_secs(30);

/// A run whose job was taken from it stops where it is, and what it did
/// changes nothing about the job.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_run_whose_job_was_taken_stops(pool: PgPool) {
    let (kernel, runs) = with_a_held_job(&pool).await;
    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    assert!(common::eventually(SOON, || async { runs.began() == 1 }).await);

    take_back(&pool, Duration::from_hours(1)).await;
    let stopped = common::eventually(SOON, || async { runs.stopped() == 1 }).await;
    // One that was still going would now finish.
    runs.finish.add_permits(1);
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}

    assert!(stopped, "the run went on without its job");
    assert_eq!(runs.began(), 1);
    assert!(common::entries(&pool).await.is_empty());
    let job = only_job(&pool).await;
    assert_eq!((job.status, job.attempts), (JobStatus::Queued, 1));
    assert_eq!(job.last_error, None);
}

/// The usual case where one worker is all a site has: its own job comes
/// back to it. The first run stops, and neither renews the second's lease
/// nor ends its job.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_worker_that_takes_its_own_job_again_stops_the_first_run(pool: PgPool) {
    let (kernel, runs) = with_a_held_job(&pool).await;
    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    assert!(common::eventually(SOON, || async { runs.began() == 1 }).await);

    take_back(&pool, Duration::ZERO).await;
    assert!(common::eventually(SOON, || async { runs.began() == 2 }).await);
    let stopped = common::eventually(SOON, || async { runs.stopped() == 1 }).await;
    let job = only_job(&pool).await;
    runs.finish.add_permits(1);
    let done = common::eventually(SOON, || async { job_count(&pool).await == 0 }).await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}

    assert!(stopped, "the first run went on beside the second");
    assert_eq!((job.status, job.attempts), (JobStatus::Running, 2));
    assert!(done, "the second run didn't end its job");
    assert_eq!(common::entries(&pool).await, ["run 2"]);
    assert_eq!((runs.began(), runs.stopped()), (2, 1));
}

/// A worker told to stop lets its jobs finish, and keeps their leases for
/// as long as they take.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_worker_that_is_stopping_keeps_the_leases_of_its_jobs(pool: PgPool) {
    let (kernel, runs) = with_a_held_job(&pool).await;
    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    assert!(common::eventually(SOON, || async { runs.began() == 1 }).await);
    shutdown.cancel();

    let lease = || async {
        sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>("SELECT locked_until FROM jobs")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let before = lease().await;
    let renewed = common::eventually(SOON, || async { lease().await > before }).await;
    runs.finish.add_permits(1);
    while tasks.join_next().await.is_some() {}

    assert!(renewed, "the lease wasn't renewed while the worker stopped");
    assert_eq!(common::entries(&pool).await, ["run 1"]);
    assert_eq!(job_count(&pool).await, 0);
}
