//! What `/me` says of a limited account's standing, and what its writes
//! answer: an unconfirmed email, a profile waiting for approval, a
//! suspension, and good standing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_testkit::{Auth, Member, TestApp};

/// Signs up without confirming the address, as a native client.
async fn sign_up(app: &TestApp, name: &str) -> Member {
    let reply = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": format!("{name}@example.com"),
                "password": "a long passphrase",
                "display_name": name,
                "client": "native",
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    Member {
        auth: Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned()),
        account_id: serde_json::from_value(reply.body["account_id"].clone()).unwrap(),
        profile_id: serde_json::from_value(reply.body["profile"]["id"].clone()).unwrap(),
    }
}

async fn standing(app: &TestApp, member: &Member) -> Value {
    let reply = app.get("/api/v1/me", &member.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["standing"].clone()
}

/// A write that needs a permission every member holds.
async fn create_profile(app: &TestApp, member: &Member) -> (StatusCode, Option<String>) {
    let reply = app
        .post(
            "/api/v1/profiles",
            &member.auth,
            json!({ "kind": "organization", "display_name": "Second" }),
        )
        .await;
    (reply.status, reply.code().map(str::to_owned))
}

async fn set_account_status(app: &TestApp, account: Id, status: &str) {
    sqlx::query("UPDATE accounts SET status = $2::account_status WHERE id = $1")
        .bind(account.get())
        .bind(status)
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unconfirmed_standing_names_the_address_and_what_to_do(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let ana = sign_up(&app, "ana").await;
    assert_eq!(
        standing(&app, &ana).await,
        json!({
            "state": "unconfirmed",
            "actions": ["resend_verification", "change_email"],
            "email": "ana@example.com",
            "until": null,
        })
    );
    // Writes it holds no permission for say why, not just "denied".
    assert_eq!(
        create_profile(&app, &ana).await,
        (StatusCode::FORBIDDEN, Some("email_unverified".into()))
    );

    una_identity::mark_email_verified(app.state().db(), ana.account_id)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        standing(&app, &ana).await,
        json!({ "state": null, "actions": [], "email": null, "until": null })
    );
    assert_eq!(create_profile(&app, &ana).await.0, StatusCode::CREATED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pending_and_suspended_standings_answer_their_own_codes(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let bob = app.member("bob").await;
    let good = json!({ "state": null, "actions": [], "email": null, "until": null });
    assert_eq!(standing(&app, &bob).await, good);

    // A profile waiting for a moderator: nothing to do but wait.
    sqlx::query("UPDATE profiles SET status = 'pending' WHERE id = $1")
        .bind(bob.profile_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        standing(&app, &bob).await,
        json!({ "state": "pending", "actions": [], "email": null, "until": null })
    );
    assert_eq!(
        create_profile(&app, &bob).await,
        (StatusCode::FORBIDDEN, Some("profile_pending".into()))
    );
    sqlx::query("UPDATE profiles SET status = 'active' WHERE id = $1")
        .bind(bob.profile_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;

    // A suspended account keeps its session, with the roles it has left.
    set_account_status(&app, bob.account_id, "suspended").await;
    assert_eq!(
        standing(&app, &bob).await,
        json!({ "state": "suspended", "actions": [], "email": null, "until": null })
    );
    assert_eq!(
        create_profile(&app, &bob).await,
        (StatusCode::FORBIDDEN, Some("account_suspended".into()))
    );

    set_account_status(&app, bob.account_id, "active").await;
    assert_eq!(standing(&app, &bob).await, good);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_have_no_standing_to_read(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    let reply = app.get("/api/v1/me", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}
