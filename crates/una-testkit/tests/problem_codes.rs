//! A module's tests fail when it answers a problem code the API document
//! doesn't list, so a module outside the tree finds out from its own
//! tests of denied paths.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use futures::FutureExt;
use sqlx::PgPool;
use una_kernel::http::ApiResult;
use una_kernel::{AppState, Manifest, Module, Registrar};
use una_testkit::{Auth, TestApp};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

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
        r.problem_code("row_full");
        r.routes(
            OpenApiRouter::<AppState>::new()
                .routes(routes!(row))
                .routes(routes!(seat)),
        );
    }
}

#[utoipa::path(post, path = "/seats/row", operation_id = "row", tag = "seats",
    security((), ("session" = []), ("bearer" = [])), responses((status = 204)))]
async fn row() -> ApiResult<()> {
    Err(una_core::Error::conflict("row_full").into())
}

/// Never declared.
#[utoipa::path(post, path = "/seats/seat", operation_id = "seat", tag = "seats",
    security((), ("session" = []), ("bearer" = [])), responses((status = 204)))]
async fn seat() -> ApiResult<()> {
    Err(una_core::Error::conflict("seat_taken").into())
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_undeclared_problem_code_fails_the_test(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(Seats)]).await;

    let declared = app
        .post("/api/v1/seats/row", &Auth::None, serde_json::json!({}))
        .await;
    assert_eq!(declared.code(), Some("row_full"));
    // A platform code needs no declaring.
    let platform = app.get("/api/v1/nowhere", &Auth::None).await;
    assert_eq!(platform.code(), Some("not_found"));

    let undeclared =
        AssertUnwindSafe(app.post("/api/v1/seats/seat", &Auth::None, serde_json::json!({})))
            .catch_unwind()
            .await
            .expect_err("`seat_taken` isn't in the document");
    let message = undeclared
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(message.contains("problem code `seat_taken`"), "{message}");
}
