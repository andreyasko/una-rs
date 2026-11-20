//! What the worker records about a job's wait.
//!
//! One test, alone in its binary: the recorder is the process's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use una_kernel::{AppState, Enqueue, Job, Manifest, Module, Registrar};

#[derive(Serialize, Deserialize)]
struct Late;

impl Job for Late {
    const KIND: &'static str = "test.late";

    async fn run(self, _: AppState) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Prompt;

impl Job for Prompt {
    const KIND: &'static str = "test.prompt";

    async fn run(self, _: AppState) -> anyhow::Result<()> {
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
        r.job::<Late>();
        r.job::<Prompt>();
    }
}

/// The value of the one sample line that starts with `series`.
fn value(text: &str, series: &str) -> f64 {
    let found: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix(series))
        .filter_map(|rest| rest.strip_prefix(' '))
        .collect();
    assert_eq!(found.len(), 1, "{series} in:\n{text}");
    found[0].parse().unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_jobs_wait_is_counted_from_when_it_was_due(pool: PgPool) {
    let handle = una_kernel::telemetry::install_metrics().unwrap();
    let kernel = common::kernel(&pool, vec![Arc::new(TestModule)]).await;
    let mut conn = pool.acquire().await.unwrap();

    // Due ten minutes ago, and due now. The wait is measured by the
    // database's clock, which may run a little behind this process's (a
    // VM's clock drifts), so "ten minutes ago" is taken from it too.
    let now: chrono::DateTime<chrono::Utc> = sqlx::query_scalar("SELECT now()")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    Enqueue::new(&Late)
        .unwrap()
        .run_at(now - chrono::Duration::minutes(10))
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();
    Enqueue::new(&Prompt)
        .unwrap()
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();
    // Due tomorrow: it doesn't run, and says nothing.
    Enqueue::new(&Late)
        .unwrap()
        .run_at(now + chrono::Duration::days(1))
        .send(&mut conn, kernel.state().ids())
        .await
        .unwrap();
    assert_eq!(kernel.run_pending().await.unwrap(), 2);

    let text = handle.render();
    let late = r#"{kind="test.late""#;
    assert_eq!(
        value(&text, r#"una_job_wait_seconds_count{kind="test.late"}"#),
        1.0
    );
    let waited = value(&text, r#"una_job_wait_seconds_sum{kind="test.late"}"#);
    assert!(waited >= 600.0, "{waited}");
    // In the buckets a backlog needs: past five minutes, within fifteen.
    assert_eq!(
        value(
            &text,
            &format!(r#"una_job_wait_seconds_bucket{late},le="300"}}"#)
        ),
        0.0,
        "{text}"
    );
    assert_eq!(
        value(
            &text,
            &format!(r#"una_job_wait_seconds_bucket{late},le="900"}}"#)
        ),
        1.0,
        "{text}"
    );

    // A job taken as soon as it was due waited far less than the late one.
    assert_eq!(
        value(&text, r#"una_job_wait_seconds_count{kind="test.prompt"}"#),
        1.0
    );
    let prompt = value(&text, r#"una_job_wait_seconds_sum{kind="test.prompt"}"#);
    assert!((0.0..600.0).contains(&prompt), "{prompt}");
}
