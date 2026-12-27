//! Query budgets count every statement a piece of a test sends, and fail a
//! list that asks the database something for each of its items.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use axum::extract::State;
use futures::FutureExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Acquire, PgPool};
use una_kernel::http::{ApiResult, Json, Query};
use una_kernel::{AppState, Manifest, Module, Registrar};
use una_testkit::guardrails::{Budget, budgets_hold};
use una_testkit::{Auth, TestApp};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

struct Shelves;

impl Module for Shelves {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "shelves",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.routes(OpenApiRouter::<AppState>::new().routes(routes!(shelf)));
    }
}

#[derive(Deserialize)]
struct Shelf {
    limit: i32,
    /// Asks about each book in a query of its own.
    one_by_one: bool,
}

#[utoipa::path(get, path = "/shelves/books", operation_id = "listBooks", tag = "shelves",
    security((), ("session" = []), ("bearer" = [])), responses((status = 200)))]
async fn shelf(
    State(state): State<AppState>,
    Query(shelf): Query<Shelf>,
) -> ApiResult<Json<Value>> {
    let db = state.db().ro();
    let books: Vec<i32> = sqlx::query_scalar("SELECT generate_series(1, $1)")
        .bind(shelf.limit)
        .fetch_all(db)
        .await?;
    if shelf.one_by_one {
        for book in &books {
            sqlx::query("SELECT $1::int AS written_by")
                .bind(book)
                .execute(db)
                .await?;
        }
    }
    Ok(Json(json!({ "items": books })))
}

fn budget(one_by_one: bool, queries: i64) -> Budget {
    Budget {
        operation: "listBooks",
        path: format!("/api/v1/shelves/books?one_by_one={one_by_one}"),
        auth: Auth::None,
        warm: queries,
        cold: queries,
    }
}

/// What `budgets_hold` says of `budget`, or `None` when it holds.
async fn complaint(app: &TestApp, budget: Budget) -> Option<String> {
    AssertUnwindSafe(budgets_hold(app, &[budget], true))
        .catch_unwind()
        .await
        .err()
        .map(|panic| panic.downcast_ref::<String>().cloned().unwrap_or_default())
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_list_that_asks_for_each_item_fails_its_budget(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(Shelves)]).await;
    assert_eq!(complaint(&app, budget(false, 1)).await, None);

    // However large its budget is.
    let said = complaint(&app, budget(true, 100)).await.unwrap();
    assert!(
        said.contains("a page of 3 items made 4 queries and a page of 1 made 2"),
        "{said}"
    );
    assert!(said.contains("3 × SELECT $1::int AS written_by"), "{said}");

    // One that costs the same whatever its size, and too much.
    let said = complaint(&app, budget(false, 0)).await.unwrap();
    assert!(said.contains("1 queries a page, budget 0"), "{said}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_statement_is_counted(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ((), statements) = app
        .statements(|| async {
            // As long as sqlx's summary of it, and longer.
            sqlx::query("SELECT 1").execute(&pool).await.unwrap();
            for n in 0..3 {
                sqlx::query("SELECT $1::int AS one, 2 AS two")
                    .bind(n)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            // Slow ones are logged as warnings.
            sqlx::query("SELECT pg_sleep(1.1) AS a_slow_one")
                .execute(&pool)
                .await
                .unwrap();
            let spawned = pool.clone();
            tokio::spawn(async move {
                sqlx::query("SELECT 'spawned' AS a_task")
                    .execute(&spawned)
                    .await
                    .unwrap();
            })
            .await
            .unwrap();
            let mut tx = pool.begin().await.unwrap();
            sqlx::query("SELECT 'in a transaction' AS it")
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        })
        .await;
    // The most run first, then by text.
    let expected = [
        ("SELECT $1::int AS one, 2 AS two", 3),
        ("BEGIN", 1),
        ("COMMIT", 1),
        ("SELECT 'in a transaction' AS it", 1),
        ("SELECT 'spawned' AS a_task", 1),
        ("SELECT 1", 1),
        ("SELECT pg_sleep(1.1) AS a_slow_one", 1),
    ]
    .map(|(query, calls)| (query.to_owned(), calls));
    assert_eq!(statements, expected);

    // Nothing sent before or after is.
    sqlx::query("SELECT 1").execute(&pool).await.unwrap();
    let ((), none) = app.count_queries(|| async {}).await;
    assert_eq!(none, 0);
}

/// sqlx doesn't log what starts one, so its end counts for both.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn transactions_count_what_starts_and_ends_them(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ((), statements) = app
        .statements(|| async {
            let mut outer = pool.begin().await.unwrap();
            outer.begin().await.unwrap().commit().await.unwrap();
            outer.begin().await.unwrap().rollback().await.unwrap();
            outer.rollback().await.unwrap();
        })
        .await;
    let expected = [
        ("SAVEPOINT", 2),
        ("BEGIN", 1),
        ("RELEASE SAVEPOINT _sqlx_savepoint_1", 1),
        ("ROLLBACK", 1),
        ("ROLLBACK TO SAVEPOINT _sqlx_savepoint_1", 1),
    ]
    .map(|(query, calls)| (query.to_owned(), calls));
    assert_eq!(statements, expected);
}

/// A count of a task on another thread would be short, so it isn't taken.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_runtime_of_many_threads_is_refused(pool: PgPool) {
    let app = Arc::new(TestApp::new(&pool, vec![]).await);
    let refused = std::thread::spawn(move || {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(app.count_queries(|| async {}))
    })
    .join();
    assert!(refused.is_err());
}
