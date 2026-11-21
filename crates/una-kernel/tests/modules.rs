#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::{ConnectOptions, PgPool};
use tokio_util::sync::CancellationToken;
use una_core::Error;
use una_db::Db;
use una_kernel::telemetry::{MetricKind, MetricSpec};
use una_kernel::{
    AppState, Config, Job, Kernel, KernelOptions, Manifest, Module, PermissionSpec, Registrar,
    Registry,
};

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
            sensitive: false,
        });
    }
}

/// Declares a Studio permission, which any module may, with the default
/// holders given, which a Studio permission may not name.
struct StudioPermission {
    holders: &'static [&'static str],
}

impl Module for StudioPermission {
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
            key: "studio.foreign",
            description: "A part of Studio.",
            granted_to: self.holders,
            quota: None,
            sensitive: false,
        });
    }
}

/// Declares its problem codes: one a client can switch on, and two it
/// can't.
struct Codes;

impl Module for Codes {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "codes",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.problem_code("seat_taken");
        r.problem_code("Seat-Taken");
        r.problem_code("");
        r.problem_code("seat_taken");
    }
}

struct GoodCodes;

impl Module for GoodCodes {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "good_codes",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.problem_code("seat_taken");
        r.problem_code("row_2_full");
        r.problem_code("seat_taken");
    }
}

#[test]
fn problem_codes_are_words_listed_once() {
    let refused = Registry::build(&[Arc::new(Codes) as Arc<dyn Module>])
        .err()
        .unwrap()
        .to_string();
    assert!(
        refused.contains("`Seat-Taken` of module `codes`"),
        "{refused}"
    );
    assert!(
        refused.contains("problem code `` of module `codes`"),
        "{refused}"
    );
    let registry = Registry::build(&[Arc::new(GoodCodes) as Arc<dyn Module>]).unwrap();
    assert_eq!(registry.problem_codes(), ["seat_taken", "row_2_full"]);
}

/// Declares metrics outside its namespace, and one twice.
struct Metrics;

impl Module for Metrics {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "booking",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        let spec = |name| MetricSpec {
            name,
            kind: MetricKind::Counter,
            labels: &[],
            help: "Seats.",
        };
        r.metric(spec("booking_seats_total"));
        r.metric(spec("booking_seats_total"));
        r.metric(spec("una_http_requests_total"));
        r.metric(spec("booking_"));
    }
}

#[test]
fn module_metrics_are_namespaced_and_declared_once() {
    let refused = Registry::build(&[Arc::new(Metrics) as Arc<dyn Module>])
        .err()
        .unwrap()
        .to_string();
    assert!(
        refused.contains("metric `booking_seats_total` is declared twice"),
        "{refused}"
    );
    assert!(
        refused.contains(
            "metric `una_http_requests_total` of module `booking` must start with `booking_`"
        ),
        "{refused}"
    );
    assert!(
        refused.contains("metric `booking_` of module `booking` must start"),
        "{refused}"
    );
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
    let studio =
        |holders| Registry::build(&[Arc::new(StudioPermission { holders }) as Arc<dyn Module>]);
    assert!(studio(&[]).is_ok());
    let held = studio(&["admin"]).err().unwrap().to_string();
    assert!(held.contains("only Studio roles hold it"), "{held}");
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

/// The leader's lock belongs to its session, which a pooler in transaction
/// mode would hand to someone else: it has to come from the direct pool.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_cron_leader_holds_a_direct_connection(pool: PgPool) {
    let config = una_db::DbConfig {
        url: pool.connect_options().to_url_lossy().to_string(),
        min_connections: 0,
        ..una_db::DbConfig::default()
    };
    let db = Db::connect(&config, "una-test").await.unwrap();
    let registry = Registry::build(&[Arc::new(Ticker) as Arc<dyn Module>]).unwrap();
    let kernel = Kernel::new(
        Config::for_tests(),
        registry,
        db.clone(),
        KernelOptions::default(),
    )
    .await
    .unwrap();

    let shutdown = CancellationToken::new();
    let observe = async {
        let held = |pool: &PgPool| pool.size() as usize - pool.num_idle();
        let leading = common::eventually(Duration::from_secs(5), || async {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM jobs WHERE kind = 'ticker.tick')",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        })
        .await;
        let counts = (held(db.direct()), held(db.rw()));
        shutdown.cancel();
        (leading, counts)
    };
    let ((leading, (direct, shared)), ()) =
        tokio::join!(observe, kernel.run_scheduler(shutdown.clone()));
    assert!(leading, "the scheduler queued an occurrence");
    assert_eq!(direct, 1, "the leader's session");
    assert_eq!(shared, 0, "nothing held from the requests' pool");
}

/// A fire time that comes due while the process has no id to give its job
/// is queued when ids are back, not skipped: the scheduler keeps leading.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_fire_time_without_an_id_is_queued_later(pool: PgPool) {
    let kernel = Kernel::new(
        Config::for_tests(),
        Registry::build(&[Arc::new(Ticker) as Arc<dyn Module>]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions {
            ids: una_kernel::IdSource::Fixed(3),
            ..KernelOptions::default()
        },
    )
    .await
    .unwrap();
    let ids = kernel.state().ids();
    let seconds = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT unique_key FROM jobs WHERE kind = 'ticker.tick' ORDER BY unique_key",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .map(|k| {
            k.strip_prefix("cron:ticker.every_second:")
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect::<Vec<i64>>()
    };

    let shutdown = CancellationToken::new();
    let observe = async {
        assert!(
            common::eventually(Duration::from_secs(10), || async {
                !seconds().await.is_empty()
            })
            .await,
            "the scheduler never queued anything"
        );
        ids.revoke();
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        let without = seconds().await;
        ids.grant(3, 0, i64::MAX);
        let caught_up = common::eventually(Duration::from_secs(10), || async {
            seconds().await.len() >= without.len() + 3
        })
        .await;
        shutdown.cancel();
        assert!(caught_up, "nothing was queued after ids came back");
    };
    tokio::join!(kernel.run_scheduler(shutdown.clone()), observe);

    let queued = seconds().await;
    assert!(
        queued.windows(2).all(|w| w[1] == w[0] + 1),
        "fire times were skipped: {queued:?}"
    );
}
