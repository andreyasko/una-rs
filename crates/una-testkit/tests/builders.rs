//! How a builder fails, on the routes the core modules have. What each
//! shorthand makes is tested where its module is (`bin/una/tests/builders.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::{AssertUnwindSafe, catch_unwind};

use axum::http::StatusCode;
use futures::FutureExt;
use sqlx::PgPool;
use una_testkit::{Builder, TestApp};

/// The message making `builder` panics with.
async fn panic_of(builder: Builder<'_>) -> String {
    let made = AssertUnwindSafe(builder.create()).catch_unwind().await;
    let payload = made.expect_err("it should panic");
    *payload.downcast::<String>().expect("a formatted message")
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refused_create_says_what_was_asked_and_answered(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ana = app.member("ana").await;
    let boats = || app.organization_by(&ana).set("handle", "boats");
    boats().create().await;
    let message = panic_of(boats()).await;
    for part in ["POST /api/v1/profiles", "409", "handle_taken"] {
        assert!(message.contains(part), "{part} in: {message}");
    }
    // A test of the refusal itself gets the answer.
    let refused = boats().attempt().await;
    refused.assert_problem(StatusCode::CONFLICT, "handle_taken");
}

/// A route that makes nothing, or answers no id, isn't taken for one that does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_201_with_an_id_is_made(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ana = app.member("ana").await;
    let confirm = app.item_by(&ana, "/api/v1/me/confirm");
    let message = panic_of(confirm.set("password", "a long passphrase")).await;
    assert!(message.contains("200 OK"), "{message}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_field_a_kind_doesnt_have_is_never_dropped(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ana = app.member("ana").await;
    let lost = AssertUnwindSafe(|| drop(app.item_by(&ana, "/api/v1/notes").title("Lost")));
    let payload = catch_unwind(lost).expect_err("it should panic");
    let message = payload.downcast::<String>().unwrap();
    assert!(
        message.starts_with("/api/v1/notes has no title"),
        "{message}"
    );
}
