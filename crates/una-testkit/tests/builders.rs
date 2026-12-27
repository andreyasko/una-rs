//! How a builder fails, on the routes the core modules have. What each
//! shorthand makes is tested where its module is (`bin/una/tests/builders.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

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
    let message = |build: &dyn Fn()| {
        let payload = catch_unwind(AssertUnwindSafe(build)).expect_err("it should panic");
        *payload.downcast::<String>().unwrap()
    };
    let lost = message(&|| drop(app.item_by(&ana, "/api/v1/notes").title("Lost")));
    assert!(lost.starts_with("/api/v1/notes has no title"), "{lost}");

    type Setter = for<'a> fn(Builder<'a>) -> Builder<'a>;
    let setters: [(&str, Setter); 9] = [
        ("group", |b| b.in_group(1)),
        ("category", |b| b.in_category(1)),
        ("audience", |b| b.audience("private")),
        ("audience", |b| b.selected(&[])),
        ("cover", |b| b.with_cover()),
        ("uploads", |b| b.with_pictures(1)),
        ("uploads", |b| b.attach(1)),
        ("poll", |b| b.with_poll()),
        ("time to be published", |b| {
            b.scheduled(Duration::from_hours(1))
        }),
    ];
    let group = app.group_by(&ana);
    let feed_post = app.feed_post_by(&ana);
    let comment = app.comment_by(&ana, 1);
    let own = app.item_by(&ana, "/api/v1/notes");
    for (builder, has) in [
        (group, &["cover"][..]),
        (feed_post, &["group", "audience", "uploads", "poll"]),
        (comment, &[]),
        (own, &[]),
    ] {
        for (what, set) in setters {
            if has.contains(&what) {
                drop(set(builder.clone()));
            } else {
                let refused = message(&|| drop(set(builder.clone())));
                let expected = format!("has no {what} a builder knows");
                assert!(refused.contains(&expected), "{refused}");
            }
        }
    }
}

/// The panic itself is in the test kit, whichever of a test's calls it was.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refusal_names_the_line_that_asked(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ana = app.member("ana").await;
    let here = line!() + 1;
    let made = AssertUnwindSafe(app.organization_by(&ana).title("").create());
    let tied = AssertUnwindSafe(app.follow(&ana, &ana));
    let refusals = [
        (here, made.catch_unwind().await.map(drop)),
        (here + 1, tied.catch_unwind().await),
    ];
    for (line, refused) in refusals {
        let message = *refused.unwrap_err().downcast::<String>().unwrap();
        let at = format!("{}:{line}:", file!());
        assert!(message.contains(&at), "{at} in: {message}");
    }
}
