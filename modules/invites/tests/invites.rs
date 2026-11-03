#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_invites::InvitesSettings;
use una_testkit::{Auth, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_invites::InvitesModule),
        ],
    )
    .await
}

async fn invite_only(app: &TestApp, on: bool) {
    let settings = InvitesSettings {
        invite_only: on,
        ..InvitesSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
}

fn sign_up(email: &str, invite: Option<&str>) -> Value {
    json!({
        "email": email,
        "password": "a long passphrase",
        "display_name": "New Person",
        "client": "native",
        "invite": invite,
    })
}

fn code_of(link: &str) -> String {
    link.split_once("invite=").unwrap().1.to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn invite_only_sites_need_an_invitation(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    invite_only(&app, true).await;

    let refused = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("new@example.org", None),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.code(), Some("invite_required"));
    let made_up = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("new@example.org", Some("nope")),
        )
        .await;
    assert_eq!(made_up.body["errors"][0]["code"], "invite_invalid");

    // Guests can't invite; members email an invitation.
    let ask = json!({ "email": "friend@example.org" });
    assert_eq!(
        app.post("/api/v1/invites", &Auth::None, ask.clone())
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let sent = app.post("/api/v1/invites", &ana.auth, ask).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    assert_eq!(sent.body["invite"]["status"], "pending");
    let link = sent.body["link"].as_str().unwrap();
    assert!(link.starts_with("https://app.example/register?invite="));
    let emails = app.emails().await;
    let email = emails
        .iter()
        .find(|e| e.to == "friend@example.org")
        .unwrap();
    assert!(email.body.contains(link), "{}", email.body);
    assert!(email.subject.contains("ana"));

    let code = code_of(link);
    let checked = app
        .post(
            "/api/v1/invites/check",
            &Auth::None,
            json!({ "code": code }),
        )
        .await;
    assert_eq!(
        checked.body,
        json!({ "valid": true, "email": "friend@example.org", "invite_only": true })
    );

    // Any address may use it, once.
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("other@example.org", Some(&code)),
        )
        .await;
    assert_eq!(joined.status, StatusCode::CREATED, "{}", joined.body);
    let again = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("third@example.org", Some(&code)),
        )
        .await;
    assert_eq!(again.body["errors"][0]["code"], "invite_invalid");
    let checked = app
        .post(
            "/api/v1/invites/check",
            &Auth::None,
            json!({ "code": code }),
        )
        .await;
    assert_eq!(checked.body["valid"], false);

    let mine = app.get("/api/v1/invites", &ana.auth).await;
    assert_eq!(mine.body["items"][0]["status"], "joined");
    assert_eq!(mine.body["items"][0]["seen"], true);

    // The inviter and the new member are friends, and the inviter is told.
    app.kernel.run_pending().await.unwrap();
    let new_profile = joined.body["profile"]["id"].as_str().unwrap();
    let friends: i64 = sqlx::query_scalar("SELECT count(*) FROM friendships")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(friends, 1);
    let notes = app.get("/api/v1/notifications", &ana.auth).await;
    assert_eq!(notes.body["items"][0]["kind"], "invites.joined");
    assert_eq!(notes.body["items"][0]["actor"]["id"], new_profile);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn links_can_be_shared_and_revoked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    invite_only(&app, true).await;

    let shared = app.post("/api/v1/invites", &ana.auth, json!({})).await;
    assert_eq!(shared.status, StatusCode::CREATED);
    assert!(shared.body["invite"]["email"].is_null());
    let id = shared.body["invite"]["id"].as_str().unwrap();
    let code = code_of(shared.body["link"].as_str().unwrap());

    // Only the inviter or staff revoke.
    let revoke = format!("/api/v1/invites/{id}");
    assert_eq!(
        app.delete(&revoke, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.delete(&revoke, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let refused = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("new@example.org", Some(&code)),
        )
        .await;
    assert_eq!(refused.body["errors"][0]["code"], "invite_invalid");
    assert_eq!(
        app.get("/api/v1/invites", &ana.auth).await.body["items"][0]["status"],
        "revoked"
    );
    assert!(
        app.get("/api/v1/invites", &bob.auth).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Expired codes don't work.
    let expiring = app.post("/api/v1/invites", &ana.auth, json!({})).await;
    sqlx::query("UPDATE invites SET expires_at = now() - interval '1 minute'")
        .execute(&pool)
        .await
        .unwrap();
    let code = code_of(expiring.body["link"].as_str().unwrap());
    let refused = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("new@example.org", Some(&code)),
        )
        .await;
    assert_eq!(refused.body["errors"][0]["code"], "invite_invalid");

    // On an open site a stale code doesn't stop anyone.
    invite_only(&app, false).await;
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("new@example.org", Some(&code)),
        )
        .await;
    assert_eq!(joined.status, StatusCode::CREATED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn requests_are_reviewed_by_staff(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, boss) = (app.member("ana").await, app.member("boss").await);
    app.grant(&boss, "admin").await;
    let ask = json!({ "name": "Dee", "email": "dee@example.org", "note": "I run a book club." });

    // Only while joining is invite-only.
    assert_eq!(
        app.post("/api/v1/invites/requests", &Auth::None, ask.clone())
            .await
            .code(),
        Some("requests_closed")
    );
    invite_only(&app, true).await;
    assert_eq!(
        app.post("/api/v1/invites/requests", &Auth::None, ask.clone())
            .await
            .status,
        StatusCode::ACCEPTED
    );
    // Asking twice looks the same and keeps one request.
    assert_eq!(
        app.post("/api/v1/invites/requests", &Auth::None, ask)
            .await
            .status,
        StatusCode::ACCEPTED
    );
    let bad = app
        .post(
            "/api/v1/invites/requests",
            &Auth::None,
            json!({ "name": "", "email": "nope" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.body["errors"].as_array().unwrap().len(), 2);

    assert_eq!(
        app.get("/api/v1/invites/requests", &ana.auth).await.status,
        StatusCode::FORBIDDEN
    );
    let pending = app.get("/api/v1/invites/requests", &boss.auth).await;
    let items = pending.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let id = items[0]["id"].as_str().unwrap();

    let decide = format!("/api/v1/invites/requests/{id}");
    assert_eq!(
        app.post(&decide, &ana.auth, json!({ "decision": "approve" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let approved = app
        .post(&decide, &boss.auth, json!({ "decision": "approve" }))
        .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.body);
    assert_eq!(approved.body["status"], "approved");
    assert_eq!(
        app.post(&decide, &boss.auth, json!({ "decision": "reject" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // The approved person is emailed an invitation from the site.
    let emails = app.emails().await;
    let email = emails.iter().find(|e| e.to == "dee@example.org").unwrap();
    let link = email
        .body
        .split_whitespace()
        .find(|w| w.contains("invite="))
        .unwrap();
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("dee@example.org", Some(&code_of(link))),
        )
        .await;
    assert_eq!(joined.status, StatusCode::CREATED, "{}", joined.body);
}
