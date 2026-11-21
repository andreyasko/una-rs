//! `Idempotency-Key` on admin changes and on the routes that carry secrets
//! (`una_kernel::idempotency`): a refusal that asks for a step first isn't
//! kept under its key, so the same key runs once the step is taken, and
//! nothing of a route marked `x-una-secret` is recorded.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, Reply, TestApp};

async fn site(pool: &PgPool, two_factor: bool) -> (TestApp, Member) {
    let app = TestApp::new(pool, vec![Arc::new(una_admin::AdminModule)]).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: two_factor,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    (app, boss)
}

async fn keyed(
    app: &TestApp,
    method: Method,
    uri: &str,
    auth: &Auth,
    body: Value,
    key: &str,
) -> (Reply, bool) {
    let (reply, headers) = app
        .call_with(method, uri, auth, Some(body), &[("idempotency-key", key)])
        .await;
    let replayed = headers.get("idempotent-replayed").is_some();
    (reply, replayed)
}

async fn kept(app: &TestApp) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM idempotency_keys")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

fn named(name: &str) -> Value {
    json!({ "name": name, "default_locale": "en" })
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_refused_for_confirmation_runs_under_the_same_key_once_confirmed(pool: PgPool) {
    let (app, boss) = site(&pool, false).await;
    let uri = "/api/v1/admin/settings/site";

    let (refused, _) = keyed(&app, Method::PUT, uri, &boss.auth, named("Club"), "k-1").await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(refused.body["code"], "confirmation_required");
    assert_eq!(kept(&app).await, 0, "the refusal isn't kept under its key");

    app.confirm(&boss).await;
    let (saved, replayed) = keyed(&app, Method::PUT, uri, &boss.auth, named("Club"), "k-1").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert!(!replayed, "it ran, rather than replaying the refusal");
    assert_eq!(saved.body["value"]["name"], "Club");

    // From now on the key answers as any other: the change, replayed.
    let (again, replayed) = keyed(&app, Method::PUT, uri, &boss.auth, named("Club"), "k-1").await;
    assert_eq!(again.status, StatusCode::OK);
    assert!(replayed);
    assert_eq!(kept(&app).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_refused_for_two_factor_isnt_kept(pool: PgPool) {
    let (app, boss) = site(&pool, true).await;
    let uri = "/api/v1/admin/settings/site";
    app.confirm(&boss).await;

    let (refused, _) = keyed(&app, Method::PUT, uri, &boss.auth, named("Club"), "k-2").await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(refused.body["code"], "two_factor_required");
    assert_eq!(kept(&app).await, 0, "the refusal isn't kept under its key");

    // Once the account may (here: the site stops asking), the same key runs.
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let (saved, replayed) = keyed(&app, Method::PUT, uri, &boss.auth, named("Club"), "k-2").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert!(!replayed);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn other_refusals_are_still_kept(pool: PgPool) {
    let (app, boss) = site(&pool, false).await;
    app.confirm(&boss).await;
    // A group that doesn't exist: a refusal of the request itself, kept.
    let (missing, _) = keyed(
        &app,
        Method::PUT,
        "/api/v1/admin/settings/no_such_group",
        &boss.auth,
        json!({}),
        "k-3",
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);
    let (again, replayed) = keyed(
        &app,
        Method::PUT,
        "/api/v1/admin/settings/no_such_group",
        &boss.auth,
        json!({}),
        "k-3",
    )
    .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert!(replayed);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nothing_of_a_route_marked_secret_is_recorded(pool: PgPool) {
    let (app, boss) = site(&pool, false).await;

    // A wrong password, then the right one, under one key: each runs, and
    // no fingerprint of either body is stored.
    let (wrong, _) = keyed(
        &app,
        Method::POST,
        "/api/v1/me/confirm",
        &boss.auth,
        json!({ "password": "not the passphrase" }),
        "c-1",
    )
    .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "{}", wrong.body);
    assert_eq!(kept(&app).await, 0);
    let (right, replayed) = keyed(
        &app,
        Method::POST,
        "/api/v1/me/confirm",
        &boss.auth,
        json!({ "password": "a long passphrase" }),
        "c-1",
    )
    .await;
    assert_eq!(right.status, StatusCode::OK, "{}", right.body);
    assert!(!replayed);
    assert_eq!(kept(&app).await, 0);

    // A new two-factor secret is an answer that isn't kept either.
    let (setup, _) = keyed(
        &app,
        Method::POST,
        "/api/v1/me/2fa/totp",
        &boss.auth,
        json!({}),
        "c-2",
    )
    .await;
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
    let (password, _) = keyed(
        &app,
        Method::POST,
        "/api/v1/me/password",
        &boss.auth,
        json!({ "current_password": "a long passphrase", "new_password": "another long passphrase" }),
        "c-3",
    )
    .await;
    assert_eq!(password.status, StatusCode::NO_CONTENT, "{}", password.body);
    assert_eq!(kept(&app).await, 0);
    let stored: Vec<Vec<u8>> = sqlx::query_scalar("SELECT fingerprint FROM idempotency_keys")
        .fetch_all(app.state().db().rw())
        .await
        .unwrap();
    assert!(stored.is_empty());

    // An ordinary change under a key is recorded, as before.
    let other = app.member("other").await;
    let (_, _) = keyed(
        &app,
        Method::PUT,
        "/api/v1/me/active-profile",
        &other.auth,
        json!({ "profile_id": other.profile_id }),
        "c-4",
    )
    .await;
    assert_eq!(kept(&app).await, 1);
}
