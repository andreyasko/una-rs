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
