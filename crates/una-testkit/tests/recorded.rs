//! The kit reads back what a test's work left (events published, jobs
//! waiting or dead) by type, and asserts on answers naming the body.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::catch_unwind;
use std::sync::Arc;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use una_kernel::{AppState, DomainEvent, Enqueue, Job, Manifest, Module, Registrar, publish};
use una_testkit::{Auth, Reply, TestApp};

struct Seats;

impl Module for Seats {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "seats",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.job::<Release>();
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Taken {
    seat: u32,
}

impl DomainEvent for Taken {
    const TYPE: &'static str = "seats.taken";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Release {
    seat: u32,
}

impl Job for Release {
    const KIND: &'static str = "seats.release";

    async fn run(self, _state: AppState) -> anyhow::Result<()> {
        Ok(())
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_and_jobs_read_back_by_type(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(Seats)]).await;
    let state = app.state();
    let mut tx = state.db().rw().begin().await.unwrap();
    publish(&mut tx, state.ids(), &Taken { seat: 1 })
        .await
        .unwrap();
    publish(&mut tx, state.ids(), &Taken { seat: 2 })
        .await
        .unwrap();
    Enqueue::new(&Release { seat: 1 })
        .unwrap()
        .send(&mut tx, state.ids())
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        app.published::<Taken>().await,
        [Taken { seat: 1 }, Taken { seat: 2 }]
    );
    assert_eq!(app.queued::<Release>().await, [Release { seat: 1 }]);
    assert!(app.dead::<Release>().await.is_empty());

    app.kernel.run_pending().await.unwrap();
    assert!(
        app.queued::<Release>().await.is_empty(),
        "a run job is gone"
    );
    // Events stay in the outbox after their subscribers ran.
    assert_eq!(app.published::<Taken>().await.len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn answers_are_asserted_with_their_body(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;

    let missing = app.get("/api/v1/nowhere", &Auth::None).await;
    missing
        .assert_problem(StatusCode::NOT_FOUND, "not_found")
        .assert_status(StatusCode::NOT_FOUND);

    let page = Reply {
        status: StatusCode::OK,
        body: json!({ "items": [{ "id": "1" }, { "id": "2" }], "next_cursor": "abc" }),
    };
    assert_eq!(page.assert_page_len(2)[1]["id"], "2");
    assert_eq!(page.next_cursor(), Some("abc"));
    assert_eq!(page.assert_ok()["next_cursor"], "abc");

    let failed = catch_unwind(|| {
        missing.assert_ok();
    })
    .expect_err("a 404 isn't a success");
    let message = failed.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        message.contains("404") && message.contains("not_found"),
        "the message names the answer: {message}"
    );
}
