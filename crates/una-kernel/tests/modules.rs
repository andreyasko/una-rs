#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use una_core::Error;
use una_kernel::{AppState, Job, Manifest, Module, PermissionSpec, Registrar, Registry};

struct Feature;

impl Module for Feature {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "feature",
            version: "1",
            core: false,
            depends_on: &["kernel"],
        }
    }

    fn register(&self, _: &mut Registrar<'_>) {}
}

struct NeedsMissing;

impl Module for NeedsMissing {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "needy",
            version: "1",
            core: false,
            depends_on: &["absent"],
        }
    }

    fn register(&self, _: &mut Registrar<'_>) {}
}

#[derive(Default, Serialize, Deserialize)]
struct Tick;

impl Job for Tick {
    const KIND: &'static str = "ticker.tick";

    async fn run(self, _: AppState) -> anyhow::Result<()> {
        Ok(())
    }
}

struct Ticker;

impl Module for Ticker {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "ticker",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.job::<Tick>();
        r.cron("ticker.every_second", "* * * * * *", Tick);
    }
}

struct BadCron;

impl Module for BadCron {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "bad_cron",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.cron("bad_cron.never", "whenever", Tick);
    }
}

/// Declares a permission named after another module.
struct ForeignPermission;

impl Module for ForeignPermission {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "foreign",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.permission(PermissionSpec {
            key: "posts.create",
            description: "Not ours.",
            granted_to: &[],
            quota: None,
        });
    }
}

#[test]
fn registry_rejects_invalid_module_sets() {
    let duplicate: Vec<Arc<dyn Module>> = vec![Arc::new(Feature), Arc::new(Feature)];
    assert!(Registry::build(&duplicate).is_err());
    assert!(Registry::build(&[Arc::new(NeedsMissing) as Arc<dyn Module>]).is_err());
    assert!(Registry::build(&[Arc::new(BadCron) as Arc<dyn Module>]).is_err());
    let foreign = Registry::build(&[Arc::new(ForeignPermission) as Arc<dyn Module>])
        .err()
        .unwrap()
        .to_string();
    assert!(foreign.contains("must start with `foreign.`"), "{foreign}");
    assert!(Registry::build(&[Arc::new(Feature) as Arc<dyn Module>]).is_ok());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn optional_modules_can_be_disabled_core_ones_cannot(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![Arc::new(Feature)]).await;
    let (modules, db) = (kernel.state().modules(), kernel.state().db());
    assert!(modules.is_enabled("feature"));

    modules.set_enabled(db, "feature", false).await.unwrap();
    assert!(!modules.is_enabled("feature"));
    assert!(matches!(
        modules.set_enabled(db, "kernel", false).await,
        Err(Error::Conflict { .. })
    ));
    assert!(matches!(
        modules.set_enabled(db, "nope", true).await,
        Err(Error::NotFound { .. })
    ));

    let restarted = common::kernel(&pool, vec![Arc::new(Feature)]).await;
    assert!(!restarted.state().modules().is_enabled("feature"));
    assert!(restarted.state().modules().is_enabled("kernel"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_scheduler_queues_each_occurrence_once(pool: PgPool) {
    let a = common::kernel(&pool, vec![Arc::new(Ticker)]).await;
    let b = common::kernel(&pool, vec![Arc::new(Ticker)]).await;
    let shutdown = CancellationToken::new();
    let stop = {
        let shutdown = shutdown.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(3_500)).await;
            shutdown.cancel();
        }
    };
    tokio::join!(
        a.run_scheduler(shutdown.clone()),
        b.run_scheduler(shutdown.clone()),
        stop
    );

    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT unique_key FROM jobs WHERE kind = 'ticker.tick' ORDER BY unique_key",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        (2..=4).contains(&keys.len()),
        "unexpected occurrences: {keys:?}"
    );
    let seconds: Vec<i64> = keys
        .iter()
        .map(|k| {
            k.strip_prefix("cron:ticker.every_second:")
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    assert!(
        seconds.windows(2).all(|w| w[1] == w[0] + 1),
        "gaps or repeats: {seconds:?}"
    );
}
