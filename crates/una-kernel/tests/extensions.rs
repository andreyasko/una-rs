#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use una_core::Error;
use una_kernel::{AppState, Manifest, Module, Registrar, Registry, Roles, notify, rate};

/// A cache another node invalidates through a change notification.
struct Counter {
    reloads: AtomicUsize,
}

/// Depends on `Counter` being initialized first.
struct Doubler {
    base: usize,
}

struct First;

impl Module for First {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "first",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|_state: AppState| async {
            Ok(Counter {
                reloads: AtomicUsize::new(0),
            })
        });
        r.on_change("test.counter", |state: AppState| async move {
            state
                .ext::<Counter>()
                .reloads
                .fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
    }
}

struct Second;

impl Module for Second {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "second",
            version: "1",
            core: false,
            depends_on: &["first"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|state: AppState| async move {
            Ok(Doubler {
                base: state.ext::<Counter>().reloads.load(Ordering::SeqCst) + 21,
            })
        });
    }
}

#[test]
fn dependencies_must_be_listed_first() {
    let wrong: Vec<Arc<dyn Module>> = vec![Arc::new(Second), Arc::new(First)];
    let error = Registry::build(&wrong).err().unwrap().to_string();
    assert!(error.contains("must be listed after"), "{error}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn extensions_initialize_in_order_and_hooks_run_on_every_node(pool: PgPool) {
    let modules = || -> Vec<Arc<dyn Module>> { vec![Arc::new(First), Arc::new(Second)] };
    let writer = common::kernel(&pool, modules()).await;
    let reader = common::kernel(&pool, modules()).await;
    assert_eq!(reader.state().ext::<Doubler>().base, 21);
    assert!(reader.state().try_ext::<String>().is_none());

    let shutdown = CancellationToken::new();
    let mut tasks = reader.spawn(Roles::default(), shutdown.clone());
    let counter = reader.state().ext::<Counter>();
    // Connecting runs every hook once, to catch up on missed changes.
    assert!(
        common::eventually(Duration::from_secs(5), || async {
            counter.reloads.load(Ordering::SeqCst) == 1
        })
        .await
    );

    let mut tx = pool.begin().await.unwrap();
    notify(&mut tx, "test.counter").await.unwrap();
    tx.commit().await.unwrap();
    let _ = writer;

    let reloaded = common::eventually(Duration::from_secs(5), || async {
        counter.reloads.load(Ordering::SeqCst) == 2
    })
    .await;
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    assert!(reloaded);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rate_limits_cap_hits_per_window(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![]).await;
    let db = kernel.state().db();
    for _ in 0..3 {
        rate::hit(db, "login:ip:1.2.3.4", 3, Duration::from_secs(600))
            .await
            .unwrap();
    }
    let Err(Error::RateLimited { retry_after_secs }) =
        rate::hit(db, "login:ip:1.2.3.4", 3, Duration::from_secs(600)).await
    else {
        panic!("expected the fourth hit to be limited");
    };
    assert!((1..=600).contains(&retry_after_secs));
    // Other keys have their own budget.
    rate::hit(db, "login:ip:5.6.7.8", 3, Duration::from_secs(600))
        .await
        .unwrap();
}
