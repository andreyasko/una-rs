//! What invitations keep of someone who deleted their account: no address
//! and no request, of theirs or of those they invited.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

const PASSWORD: &str = "a long passphrase";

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
            Arc::new(una_admin::AdminModule),
            Arc::new(una_invites::InvitesModule),
        ],
    )
    .await
}

/// Invites `email` as `who`; the invitation's code.
async fn invite(app: &TestApp, who: &Member, email: &str) -> String {
    let sent = app
        .post("/api/v1/invites", &who.auth, json!({ "email": email }))
        .await;
    sent.assert_status(StatusCode::CREATED);
    let link = sent.body["link"].as_str().unwrap();
    link.split_once("invite=").unwrap().1.to_owned()
}

/// Signs `email` up with an invitation: how to act as them.
async fn join(app: &TestApp, email: &str, code: &str) -> Auth {
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({ "email": email, "password": PASSWORD, "display_name": "New Person",
                    "client": "native", "invite": code }),
        )
        .await;
    joined.assert_status(StatusCode::CREATED);
    Auth::Bearer(joined.body["session"]["token"].as_str().unwrap().to_owned())
}

async fn delete(app: &TestApp, auth: &Auth, password: &str) -> StatusCode {
    let gone = app
        .post(
            "/api/v1/me/delete",
            auth,
            json!({ "current_password": password }),
        )
        .await
        .status;
    app.kernel.run_pending().await.unwrap();
    gone
}

async fn request(app: &TestApp, email: &str, status: &str, code: Option<&str>) {
    sqlx::query(
        "INSERT INTO invite_requests (id, name, email, note, status, invite_id)
         VALUES ($1, 'Someone', $2, 'I am a nurse', $3::invite_request_status,
                 (SELECT id FROM invites WHERE token_hash = sha256(convert_to($4, 'UTF8'))))",
    )
    .bind(app.state().new_id().unwrap().get())
    .bind(email)
    .bind(status)
    .bind(code)
    .execute(app.state().db().rw())
    .await
    .unwrap();
}

/// The addresses invitations and requests still name.
async fn named(pool: &PgPool) -> (Vec<String>, Vec<String>) {
    let list = async |sql: &'static str| -> Vec<String> {
        sqlx::query_scalar(sql).fetch_all(pool).await.unwrap()
    };
    (
        list("SELECT email::text FROM invites WHERE email IS NOT NULL ORDER BY 1").await,
        list("SELECT email::text FROM invite_requests ORDER BY 1").await,
    )
}

fn strings(of: &[&str]) -> Vec<String> {
    of.iter().map(|s| (*s).to_owned()).collect()
}

/// The invitation someone joined by, others sent to their address and the
/// requests that led to them lose it with their account; those they sent
/// lose the addresses they went to. Everyone else's stay, and so do all of
/// them when the deletion is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn addresses_go_with_the_account(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let joined_by = invite(&app, &bob, "work@example.org").await;
    let auth = join(&app, "new@example.org", &joined_by).await;
    invite(&app, &bob, "NEW@example.org").await;
    invite(&app, &bob, "other@example.org").await;
    // Asked under one address, joined under another; asked again under
    // the account's own; and someone else's.
    request(&app, "asked@example.org", "approved", Some(&joined_by)).await;
    request(&app, "new@example.org", "rejected", None).await;
    request(&app, "other@example.org", "pending", None).await;
    sqlx::query("UPDATE accounts SET email_verified_at = now() WHERE email = 'new@example.org'")
        .execute(&pool)
        .await
        .unwrap();
    let before = named(&pool).await;

    assert_eq!(
        delete(&app, &auth, "not the passphrase").await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(named(&pool).await, before);
    assert_eq!(delete(&app, &auth, PASSWORD).await, StatusCode::NO_CONTENT);
    assert_eq!(
        named(&pool).await,
        (
            strings(&["other@example.org"]),
            strings(&["other@example.org"])
        )
    );
    // Bob still sees that he sent them.
    let sent = app.get("/api/v1/invites", &bob.auth).await;
    let list = sent.body["items"].as_array().unwrap();
    assert_eq!(list.len(), 3, "{}", sent.body);
    assert_eq!(list[2]["status"], "joined");
    assert_eq!(list[2]["email"], Value::Null);

    // Whoever Bob invited is nobody's to keep once he is gone; the link
    // they hold still lets them in.
    let code = invite(&app, &bob, "late@example.org").await;
    assert_eq!(
        delete(&app, &bob.auth, PASSWORD).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        named(&pool).await,
        (vec![], strings(&["other@example.org"]))
    );
    join(&app, "late@example.org", &code).await;
    drop(ana);
}

/// An address the account never confirmed may be someone else's: what they
/// asked for under it isn't taken away by whoever signed up with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unconfirmed_address_takes_nobodys_request(pool: PgPool) {
    let app = app(&pool).await;
    let bob = app.member("bob").await;
    invite(&app, &bob, "victim@example.org").await;
    request(&app, "victim@example.org", "pending", None).await;
    let theirs = named(&pool).await;
    let code = invite(&app, &bob, "any@example.org").await;
    let auth = join(&app, "victim@example.org", &code).await;
    sqlx::query("UPDATE accounts SET email_verified_at = NULL WHERE email = 'victim@example.org'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(delete(&app, &auth, PASSWORD).await, StatusCode::NO_CONTENT);
    assert_eq!(named(&pool).await, theirs);
}

/// Invitations go 90 days after their links ran out and requests 90 days
/// after staff decided them; a request that waits is kept however old, and
/// one decided before that was noted goes by when it was made.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_is_over_goes_after_ninety_days(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for (email, days) in [("old@example.com", 91), ("new@example.com", 89)] {
        invite(&app, &ana, email).await;
        sqlx::query("UPDATE invites SET expires_at = now() - make_interval(days => $2) WHERE email = $1::citext")
            .bind(email)
            .bind(days)
            .execute(&pool)
            .await
            .unwrap();
    }
    invite(&app, &ana, "open@example.com").await;
    for (email, status, made, decided) in [
        ("waits@example.com", "pending", 400, None),
        ("long-ago@example.com", "rejected", 400, Some(91)),
        ("lately@example.com", "approved", 400, Some(89)),
        ("unnoted@example.com", "approved", 91, None),
        ("unnoted-new@example.com", "rejected", 89, None),
    ] {
        request(&app, email, status, None).await;
        sqlx::query(
            "UPDATE invite_requests SET created_at = now() - make_interval(days => $2),
                 handled_at = now() - make_interval(days => $3) WHERE email = $1::citext",
        )
        .bind(email)
        .bind(made)
        .bind(decided)
        .execute(&pool)
        .await
        .unwrap();
    }
    una_kernel::Job::run(una_invites::PruneInvites, app.state().clone())
        .await
        .unwrap();
    assert_eq!(
        named(&pool).await,
        (
            strings(&["new@example.com", "open@example.com"]),
            strings(&[
                "lately@example.com",
                "unnoted-new@example.com",
                "waits@example.com"
            ]),
        )
    );
}
