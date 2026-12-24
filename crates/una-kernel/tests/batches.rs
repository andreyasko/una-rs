//! What the kernel's own background work costs the database: an outbox
//! batch queues its jobs in one statement, and the prunes delete in
//! statements of a bounded size.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use una_kernel::{AppState, DomainEvent, Envelope, Kernel, Manifest, Module, Registrar, publish};

/// Rows a prune deletes per statement.
const BATCH: i64 = 5_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Greeted {
    name: String,
}

impl DomainEvent for Greeted {
    const TYPE: &'static str = "test.greeted";
}

/// Two subscribers of its own event and one of every event.
struct Listeners;

impl Module for Listeners {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "test",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.on("a", |state: AppState, e: Envelope<Greeted>| async move {
            common::log(&state, format!("a:{}", e.event.name)).await
        });
        r.on("b", |state: AppState, e: Envelope<Greeted>| async move {
            common::log(&state, format!("b:{}", e.event.name)).await
        });
        r.on_any(
            "any",
            |_state: &AppState, _event_type: &str| true,
            |state: AppState, e: una_kernel::AnyEvent| async move {
                common::log(&state, format!("any:{}", e.event["name"].as_str().unwrap())).await
            },
        );
    }
}

/// Counts this database's statements from here on.
async fn start_counting(pool: &PgPool) {
    sqlx::query("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")
        .execute(pool)
        .await
        .expect("pg_stat_statements must be preloaded (see docker-compose.yml)");
    sqlx::query(
        "SELECT pg_stat_statements_reset(0, (SELECT oid FROM pg_database WHERE datname = current_database()), 0)",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// How many times statements starting with `start` ran since
/// [`start_counting`], and the rows they changed.
async fn ran(pool: &PgPool, start: &str) -> (i64, i64) {
    sqlx::query_as(
        "SELECT COALESCE(sum(calls), 0)::bigint, COALESCE(sum(rows), 0)::bigint
         FROM pg_stat_statements
         WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database())
           AND starts_with(query, $1)",
    )
    .bind(start)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// Queues a job of the kernel's own, as its cron entry does.
async fn queue(pool: &PgPool, kind: &str) {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, $1, 'null')")
        .bind(kind)
        .execute(pool)
        .await
        .unwrap();
}

async fn run(pool: &PgPool, kernel: &Kernel, kind: &str) {
    queue(pool, kind).await;
    assert_eq!(kernel.run_pending().await.unwrap(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_batch_of_events_queues_its_jobs_in_one_statement(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(Listeners)]).await;
    let mut tx = pool.begin().await.unwrap();
    for name in ["ann", "bob", "cyd"] {
        publish(
            &mut tx,
            kernel.state().ids(),
            &Greeted { name: name.into() },
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();

    start_counting(&pool).await;
    assert_eq!(kernel.run_pending().await.unwrap(), 9);
    assert_eq!(ran(&pool, "INSERT INTO jobs").await, (1, 9));
    assert_eq!(
        common::entries(&pool).await,
        [
            "a:ann", "a:bob", "a:cyd", "any:ann", "any:bob", "any:cyd", "b:ann", "b:bob", "b:cyd"
        ]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_rate_limits_go_in_batches(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![]).await;
    sqlx::query(
        "INSERT INTO rate_limits (key, window_start, hits)
         SELECT 'old', now() - interval '2 days' - n * interval '1 second', 1
         FROM generate_series(0, $1) n
         UNION ALL SELECT 'new', now(), 1",
    )
    .bind(BATCH)
    .execute(&pool)
    .await
    .unwrap();
    start_counting(&pool).await;
    run(&pool, &kernel, "kernel.prune_rate_limits").await;
    assert_eq!(
        ran(&pool, "DELETE FROM rate_limits").await,
        (2, BATCH + 1),
        "a full batch, then the one row left"
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM rate_limits").await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_dead_jobs_go_in_batches(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![]).await;
    sqlx::query(
        "INSERT INTO jobs (id, kind, status, updated_at)
         SELECT 100 + n, 'test.gone', 'dead'::job_status, now() - interval '31 days' FROM generate_series(0, $1) n
         UNION ALL SELECT 2, 'test.gone', 'dead', now()",
    )
    .bind(BATCH)
    .execute(&pool)
    .await
    .unwrap();
    start_counting(&pool).await;
    run(&pool, &kernel, "kernel.prune_dead_jobs").await;
    assert_eq!(
        ran(&pool, "DELETE FROM jobs WHERE status").await,
        (2, BATCH + 1),
        "a full batch, then the one row left"
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM jobs").await, 1);
}

/// An admin's retry of an old dead job that commits while the prune is
/// deleting wins: the job runs again instead of vanishing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_dead_job_retried_while_it_is_pruned_stays(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![]).await;
    sqlx::query(
        "INSERT INTO jobs (id, kind, status, updated_at)
         VALUES (2, 'test.gone', 'dead', now() - interval '31 days')",
    )
    .execute(&pool)
    .await
    .unwrap();
    queue(&pool, "kernel.prune_dead_jobs").await;
    let mut retry = pool.begin().await.unwrap();
    sqlx::query(
        "UPDATE jobs SET status = 'queued', run_at = now() + interval '1 day', updated_at = now()
         WHERE id = 2",
    )
    .execute(&mut *retry)
    .await
    .unwrap();
    let (pruned, ()) = tokio::join!(kernel.run_pending(), async {
        assert!(
            common::eventually(Duration::from_secs(10), || async {
                count(
                    &pool,
                    "SELECT count(*) FROM pg_stat_activity
                     WHERE datname = current_database() AND wait_event_type = 'Lock'
                       AND query LIKE 'DELETE FROM jobs%'",
                )
                .await
                    == 1
            })
            .await,
            "the prune waits for the retry"
        );
        retry.commit().await.unwrap();
    });
    assert_eq!(pruned.unwrap(), 1);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM jobs WHERE id = 2").await,
        1
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_outbox_events_go_in_batches(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![]).await;
    sqlx::query(
        "INSERT INTO outbox (id, event_type, payload, dispatched_at)
         SELECT 100 + n, 'test.gone', '{}'::jsonb, now() - interval '8 days' FROM generate_series(0, $1) n
         UNION ALL SELECT 2, 'test.gone', '{}', now()",
    )
    .bind(BATCH)
    .execute(&pool)
    .await
    .unwrap();
    start_counting(&pool).await;
    run(&pool, &kernel, "kernel.prune_outbox").await;
    assert_eq!(ran(&pool, "DELETE FROM outbox").await, (2, BATCH + 1));
    assert_eq!(count(&pool, "SELECT count(*) FROM outbox").await, 1);
}
