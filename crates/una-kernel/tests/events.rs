#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use una_kernel::{AppState, DomainEvent, Envelope, Manifest, Module, Registrar, publish};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Greeted {
    name: String,
}

impl DomainEvent for Greeted {
    const TYPE: &'static str = "test.greeted";
}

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
        r.on(
            "log_a",
            |state: AppState, e: Envelope<Greeted>| async move {
                common::log(&state, format!("a:{}", e.event.name)).await
            },
        );
        r.on(
            "log_b",
            |state: AppState, e: Envelope<Greeted>| async move {
                if e.event.name == "fail-b" {
                    anyhow::bail!("subscriber b is down");
                }
                common::log(&state, format!("b:{}", e.event.name)).await
            },
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn committed_events_reach_every_subscriber(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(Listeners)]).await;
    let ids = kernel.state().ids();

    let mut tx = pool.begin().await.unwrap();
    publish(&mut tx, ids, &Greeted { name: "ann".into() })
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut rolled_back = pool.begin().await.unwrap();
    publish(&mut rolled_back, ids, &Greeted { name: "bob".into() })
        .await
        .unwrap();
    rolled_back.rollback().await.unwrap();

    assert_eq!(kernel.run_pending().await.unwrap(), 2);
    assert_eq!(common::entries(&pool).await, ["a:ann", "b:ann"]);
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM outbox WHERE dispatched_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pending, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failing_subscriber_does_not_hold_back_others(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = common::kernel(&pool, vec![Arc::new(Listeners)]).await;

    let mut tx = pool.begin().await.unwrap();
    publish(
        &mut tx,
        kernel.state().ids(),
        &Greeted {
            name: "fail-b".into(),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    kernel.run_pending().await.unwrap();
    assert_eq!(common::entries(&pool).await, ["a:fail-b"]);
    let retrying: Vec<(String, i32)> =
        sqlx::query_as("SELECT kind, attempts FROM jobs WHERE status = 'queued'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(retrying, [("event:test.greeted:test.log_b".to_owned(), 1)]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_without_subscribers_are_just_marked_dispatched(pool: PgPool) {
    let kernel = common::kernel(&pool, vec![]).await;
    let mut tx = pool.begin().await.unwrap();
    publish(
        &mut tx,
        kernel.state().ids(),
        &Greeted {
            name: "nobody".into(),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(kernel.run_pending().await.unwrap(), 0);
    let dispatched: bool = sqlx::query_scalar("SELECT dispatched_at IS NOT NULL FROM outbox")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(dispatched);
}

/// Out of reserved ids, the dispatcher's round fails and is tried again:
/// nothing panics, and the event is handed over once when ids are back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_round_without_ids_fails_and_the_next_dispatches(pool: PgPool) {
    common::create_log(&pool).await;
    let kernel = una_kernel::Kernel::new(
        una_kernel::Config::for_tests(),
        una_kernel::Registry::build(&[Arc::new(Listeners) as Arc<dyn Module>]).unwrap(),
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions {
            ids: una_kernel::IdSource::Fixed(1),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let ids = kernel.state().ids();
    let mut tx = pool.begin().await.unwrap();
    publish(&mut tx, ids, &Greeted { name: "ann".into() })
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // The reservation ended before the last id made.
    ids.grant(1, 0, ids.last_ms() - 1);
    assert_eq!(ids.next_id(), Err(una_core::NoId::Exhausted));
    let failed = kernel.run_pending().await.unwrap_err();
    assert!(
        format!("{failed:#}").contains("ids_unavailable"),
        "{failed:#}"
    );
    assert!(common::entries(&pool).await.is_empty());

    ids.raise(1, ids.last_ms() + 86_400_000);
    assert_eq!(kernel.run_pending().await.unwrap(), 2);
    assert_eq!(common::entries(&pool).await, ["a:ann", "b:ann"]);
}

/// Recording an event or queueing a job when the reserved ids have just
/// run out waits for the renewal that is on its way instead of failing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn publishing_waits_out_a_moment_without_ids(pool: PgPool) {
    let kernel = una_kernel::Kernel::new(
        una_kernel::Config::for_tests(),
        una_kernel::Registry::build(&[]).unwrap(),
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions {
            ids: una_kernel::IdSource::Fixed(1),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let state = kernel.state().clone();
    state.ids().set_patience(std::time::Duration::from_secs(30));
    state.ids().revoke();
    assert_eq!(state.ids().next_id(), Err(una_core::NoId::NoNode));

    let renewal = tokio::spawn({
        let state = state.clone();
        async move {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            state.ids().grant(1, 0, i64::MAX);
        }
    });
    let mut tx = pool.begin().await.unwrap();
    let event = publish(&mut tx, state.ids(), &Greeted { name: "ann".into() })
        .await
        .expect("an id once the renewal came");
    assert_eq!(event.node(), 1);
    renewal.await.unwrap();

    // With nobody renewing there is nothing to wait for: it fails at once,
    // and as the kind of failure a caller answers 503 for, whatever
    // wrapped it on the way.
    state.ids().set_patience(std::time::Duration::ZERO);
    state.ids().revoke();
    let failed = publish(&mut tx, state.ids(), &Greeted { name: "bob".into() })
        .await
        .unwrap_err()
        .context("recording that bob was greeted");
    assert!(matches!(
        una_core::Error::from(failed),
        una_core::Error::Unavailable {
            reason: "ids_unavailable"
        }
    ));
}
