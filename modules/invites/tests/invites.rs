#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_graph::events::{Befriended, Followed};
use una_invites::InvitesSettings;
use una_testkit::{Auth, Member, TestApp};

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
    refused.assert_problem(StatusCode::FORBIDDEN, "invite_required");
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

/// Studio's Invitations app shows the requests to the part of Studio it
/// belongs to (extensions), so a site's first owner, who holds no member
/// staff role, can handle them; member staff with `invites.manage` still
/// can, as before, without Studio's two-factor or confirmation.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_handles_requests_too(pool: PgPool) {
    let app = app(&pool).await;
    let (owner, mod_, content, ana) = (
        app.member("owner").await,
        app.member("mod").await,
        app.member("content").await,
        app.member("ana").await,
    );
    app.grant_studio(&owner, "owner").await;
    app.grant(&mod_, "moderator").await;
    // Every part of Studio but extensions.
    sqlx::query("INSERT INTO studio_roles (key, title) VALUES ('editors', 'Editors')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO studio_role_permissions (role, permission)
         SELECT 'editors', unnest($1::text[])",
    )
    .bind(
        una_admin::permissions::ALL
            .iter()
            .map(|(p, _)| (*p).to_owned())
            .filter(|p| p != una_admin::permissions::EXTENSIONS)
            .collect::<Vec<_>>(),
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    app.grant_studio(&content, "editors").await;
    invite_only(&app, true).await;
    for (name, email) in [("Dee", "dee@example.org"), ("Eve", "eve@example.org")] {
        let asked = app
            .post(
                "/api/v1/invites/requests",
                &Auth::None,
                json!({ "name": name, "email": email }),
            )
            .await;
        assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    }

    // Studio asks for two-factor, which a moderator's permission doesn't.
    let refused = app.get("/api/v1/invites/requests", &owner.auth).await;
    assert_eq!(
        refused.code(),
        Some("two_factor_required"),
        "{}",
        refused.body
    );
    let listed = app.get("/api/v1/invites/requests", &mod_.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(
        app.get("/api/v1/invites/requests", &Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    for who in [&ana, &content] {
        let reply = app.get("/api/v1/invites/requests", &who.auth).await;
        assert_eq!(reply.code(), Some("permission_denied"), "{}", reply.body);
    }
    let pending = app.get("/api/v1/invites/requests", &owner.auth).await;
    assert_eq!(pending.status, StatusCode::OK, "{}", pending.body);
    let ids: Vec<String> = pending.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 2);
    // The launcher's badge counts them for whoever the routes let in.
    for (who, count) in [(&owner, 2), (&content, 0)] {
        let notices = app.get("/api/v1/admin/studio/notices", &who.auth).await;
        assert_eq!(notices.status, StatusCode::OK, "{}", notices.body);
        assert_eq!(notices.body["invite_requests"], count, "{}", notices.body);
    }

    let decide = |id: &str| format!("/api/v1/invites/requests/{id}");
    let approve = json!({ "decision": "approve" });
    for who in [&ana, &content] {
        let reply = app.post(&decide(&ids[0]), &who.auth, approve.clone()).await;
        assert_eq!(reply.code(), Some("permission_denied"), "{}", reply.body);
    }
    // A Studio change: confirmed first.
    let unconfirmed = app
        .post(&decide(&ids[0]), &owner.auth, approve.clone())
        .await;
    assert_eq!(unconfirmed.code(), Some("confirmation_required"));
    app.confirm(&owner).await;
    let approved = app.post(&decide(&ids[0]), &owner.auth, approve).await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.body);
    assert_eq!(approved.body["status"], "approved");
    // Member staff decide as they always have.
    let rejected = app
        .post(
            &decide(&ids[1]),
            &mod_.auth,
            json!({ "decision": "reject" }),
        )
        .await;
    assert_eq!(rejected.status, StatusCode::OK, "{}", rejected.body);

    // Each decision is in the audit log, by who made it.
    let audited: Vec<(String, i64)> = sqlx::query_as(
        "SELECT action, account_id FROM admin_audit WHERE action LIKE 'invites.%' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        vec![
            ("invites.request.approve".to_owned(), owner.account_id.get()),
            ("invites.request.reject".to_owned(), mod_.account_id.get()),
        ]
    );
}

/// Someone new, who joined with an invitation from `inviter`: how to act as
/// them, and their profile. What follows from joining hasn't run yet.
async fn invited_by(app: &TestApp, inviter: &Member) -> (Auth, String) {
    let sent = app.post("/api/v1/invites", &inviter.auth, json!({})).await;
    sent.assert_status(StatusCode::CREATED);
    let code = code_of(sent.body["link"].as_str().unwrap());
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("new@example.org", Some(&code)),
        )
        .await;
    joined.assert_status(StatusCode::CREATED);
    let token = joined.body["session"]["token"].as_str().unwrap().to_owned();
    let profile = joined.body["profile"]["id"].as_str().unwrap().to_owned();
    (Auth::Bearer(token), profile)
}

/// A profile's friends, followers and following, as it counts them.
async fn counts(app: &TestApp, profile: &str) -> [i64; 3] {
    let view = app
        .get(
            &format!("/api/v1/profiles/{profile}/connections"),
            &Auth::None,
        )
        .await;
    view.assert_ok();
    ["friends", "followers", "following"].map(|key| view.body[key].as_i64().unwrap())
}

async fn friendships(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM friendships")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn friends_by_invitation_are_counted_and_follow_each_other(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let anas = ana.profile_id.to_string();
    for (from, to) in [(&ana, &bob), (&bob, &ana)] {
        app.post(
            &format!("/api/v1/profiles/{}/friend", to.profile_id),
            &from.auth,
            json!({}),
        )
        .await
        .assert_ok();
    }
    app.kernel.run_pending().await.unwrap();
    let announced = async || {
        let follows = app.published::<Followed>().await.len();
        (follows, app.published::<Befriended>().await.len())
    };
    let before = announced().await;

    // Delivered twice by `run_pending`, and counted once.
    let (new, news) = invited_by(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(counts(&app, &anas).await, [2, 2, 2]);
    assert_eq!(counts(&app, &news).await, [1, 1, 1]);

    // The inviter hears that the person joined, and nothing more; the new
    // member isn't told of a follow nobody chose.
    assert_eq!(announced().await, before);
    let told = app.notified(ana.profile_id, "invites.joined").await;
    assert_eq!(told.len(), 1);
    app.get("/api/v1/notifications", &new)
        .await
        .assert_page_len(0);

    // Ending it takes off what it added.
    app.delete(&format!("/api/v1/profiles/{anas}/friend"), &new)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(counts(&app, &anas).await, [1, 2, 2]);
    assert_eq!(counts(&app, &news).await, [0, 1, 1]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_request_sent_meanwhile_is_answered_by_the_friendship(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (new, _) = invited_by(&app, &ana).await;
    let account: i64 = sqlx::query_scalar("SELECT joined_account_id FROM invites")
        .fetch_one(&pool)
        .await
        .unwrap();
    una_identity::mark_email_verified(app.state().db(), una_core::Id::from_raw(account))
        .await
        .unwrap();
    let asked = app
        .post(
            &format!("/api/v1/profiles/{}/friend", ana.profile_id),
            &new,
            json!({}),
        )
        .await;
    assert_eq!(asked.assert_ok()["status"], "requested");
    app.kernel.run_pending().await.unwrap();
    assert_eq!(friendships(&pool).await, 1);
    app.get("/api/v1/me/friend-requests", &ana.auth)
        .await
        .assert_page_len(0);
}

/// A new member may still be waiting for approval; one gone by then would
/// leave the inviter a friend nobody is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_member_waiting_for_approval_makes_a_friend_and_one_gone_none(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let anas = ana.profile_id.to_string();
    for (status, friends) in [("deleted", 0), ("pending", 1)] {
        let (_, news) = invited_by(&app, &ana).await;
        sqlx::query(
            "UPDATE profiles SET status = $2::text::profile_status, handle = NULL WHERE id = $1",
        )
        .bind(news.parse::<i64>().unwrap())
        .bind(status)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE accounts SET email = id || '@example.org' WHERE email = 'new@example.org'",
        )
        .execute(&pool)
        .await
        .unwrap();
        app.kernel.run_pending().await.unwrap();
        assert_eq!(friendships(&pool).await, friends, "{status}");
        assert_eq!(counts(&app, &anas).await, [friends; 3], "{status}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_inviter_who_is_gone_makes_no_friend(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let suspended = "UPDATE profiles SET status = 'suspended' WHERE id = $1";
    let sent = app.post("/api/v1/invites", &bob.auth, json!({})).await;
    let bobs = code_of(sent.body["link"].as_str().unwrap());

    // Suspended between the sign-up and what follows from it.
    let (_, news) = invited_by(&app, &ana).await;
    sqlx::query(suspended)
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    // Gone before the link was used; it still lets people in.
    app.post(
        "/api/v1/me/delete",
        &bob.auth,
        json!({ "current_password": "a long passphrase" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            sign_up("other@example.org", Some(&bobs)),
        )
        .await;
    joined.assert_status(StatusCode::CREATED);
    app.kernel.run_pending().await.unwrap();

    assert_eq!(friendships(&pool).await, 0);
    let others = joined.body["profile"]["id"].as_str().unwrap();
    for profile in [news.as_str(), others] {
        assert_eq!(counts(&app, profile).await, [0, 0, 0]);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_revoking_someones_invitation_is_recorded(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moderator) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moderator, "moderator").await;
    let invite = async |by: &Member| -> String {
        let made = app.post("/api/v1/invites", &by.auth, json!({})).await;
        made.assert_status(StatusCode::CREATED);
        made.body["invite"]["id"].as_str().unwrap().to_owned()
    };
    let revoke = async |id: &str, by: &Auth| {
        app.delete(&format!("/api/v1/invites/{id}"), by)
            .await
            .status
    };
    let recorded = async || -> Vec<(String, String, i64, Option<i64>)> {
        sqlx::query_as(
            "SELECT action, target, account_id, subject_profile_id FROM admin_audit
             WHERE action LIKE 'invites.%' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    // One's own leaves no record, nor does being refused.
    let (own, anas, staffs) = (
        invite(&ana).await,
        invite(&ana).await,
        invite(&moderator).await,
    );
    assert_eq!(revoke(&own, &ana.auth).await, StatusCode::NO_CONTENT);
    assert_eq!(
        revoke(&staffs, &moderator.auth).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(revoke(&anas, &bob.auth).await, StatusCode::NOT_FOUND);
    assert_eq!(revoke(&anas, &Auth::None).await, StatusCode::UNAUTHORIZED);
    assert_eq!(recorded().await, []);

    // Someone else's does, once, naming whose it was.
    assert_eq!(revoke(&anas, &moderator.auth).await, StatusCode::NO_CONTENT);
    assert_eq!(revoke(&anas, &moderator.auth).await, StatusCode::NOT_FOUND);
    // One the site sent is nobody's.
    let sites = una_core::Id::from_raw(77);
    sqlx::query(
        "INSERT INTO invites (id, email, token_hash, expires_at)
         VALUES ($1, 'dee@example.org', 'hash', now() + interval '1 day')",
    )
    .bind(sites.get())
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        revoke(&sites.to_string(), &moderator.auth).await,
        StatusCode::NO_CONTENT
    );
    let by = moderator.account_id.get();
    let action = || "invites.revoke".to_owned();
    assert_eq!(
        recorded().await,
        [
            (action(), anas, by, Some(ana.profile_id.get())),
            (action(), sites.to_string(), by, None),
        ]
    );
}
