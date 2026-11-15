//! Problem codes a module declares with `Registrar::problem_code`, as a
//! module outside this repository must, are published in `ProblemCode`
//! with the platform's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use una_api::{PROBLEM_CODES, SystemModule};
use una_db::Db;
use una_kernel::{Config, Kernel, KernelOptions, Manifest, Module, Registrar, Registry};

/// A site's module with a code of its own and one the platform has.
struct Booking;

impl Module for Booking {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "booking",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.problem_code("seat_taken");
        r.problem_code("gone");
        r.problem_code("seat_taken");
    }
}

fn modules(with_booking: bool) -> Vec<Arc<dyn Module>> {
    let mut modules: Vec<Arc<dyn Module>> = vec![Arc::new(SystemModule)];
    if with_booking {
        modules.push(Arc::new(Booking));
    }
    modules
}

fn codes(doc: &Value) -> Vec<&str> {
    doc["components"]["schemas"]["ProblemCode"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap())
        .collect()
}

#[test]
fn declared_codes_follow_the_platforms_once_each() {
    let doc = una_api::openapi(Registry::build(&modules(true)).unwrap());
    let mut expected = PROBLEM_CODES.to_vec();
    expected.push("seat_taken");
    assert_eq!(codes(&doc), expected);
}

#[test]
fn without_declared_codes_the_enum_is_the_platforms_list() {
    let doc = una_api::openapi(Registry::build(&modules(false)).unwrap());
    assert_eq!(codes(&doc), PROBLEM_CODES);
}

/// The document a server serves is built from its kernel, not from a
/// registry, and says the same.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_served_document_names_declared_codes(pool: PgPool) {
    let mut kernel = Kernel::new(
        Config::for_tests(),
        Registry::build(&modules(true)).unwrap(),
        Db::from_pool(pool),
        KernelOptions::default(),
    )
    .await
    .unwrap();
    let app = una_api::app(&mut kernel);
    let response = app
        .oneshot(
            Request::get("/api/v1/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let doc: Value = serde_json::from_slice(&body).unwrap();
    let served = codes(&doc);
    assert_eq!(served.last(), Some(&"seat_taken"));
    assert_eq!(served.len(), PROBLEM_CODES.len() + 1);
}
