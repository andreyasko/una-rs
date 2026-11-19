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
        r.job::<AlwaysFails>();
        r.job::<Panics>();
        r.job::<Slow>();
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
    let handled = una_kernel::jobs::in_batches(1_000, Duration::from_secs(60), || {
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
