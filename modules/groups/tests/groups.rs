#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp, blocked, racing};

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
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
        ],
    )
    .await
}

async fn group(app: &TestApp, owner: &Member, body: Value) -> String {
    let reply = app.post("/api/v1/groups", &owner.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn join(
    app: &TestApp,
    who: &Member,
    group: &str,
    body: Value,
) -> (StatusCode, Option<String>) {
    let reply = app
        .post(
            &format!("/api/v1/groups/{group}/membership"),
            &who.auth,
            body,
        )
        .await;
    (
        reply.status,
        reply.body["status"]
            .as_str()
            .or(reply.code())
            .map(str::to_owned),
    )
}

async fn post(app: &TestApp, who: &Member, group: &str, title: &str) -> una_testkit::Reply {
    app.post(
        "/api/v1/posts",
        &who.auth,
        json!({ "title": title, "body_html": "<p>hi</p>", "context_id": group }),
    )
    .await
}

async fn kinds(app: &TestApp, who: &Member) -> Vec<String> {
    app.kernel.run_pending().await.unwrap();
    let list = app.get("/api/v1/notifications", &who.auth).await.body;
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["kind"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn visibility_of_groups(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    let open = group(
        &app,
        &ana,
        json!({ "display_name": "Rustaceans", "handle": "rust" }),
    )
    .await;
    let secret = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "visibility": "secret" }),
    )
    .await;

    let seen = app
        .get(&format!("/api/v1/groups/{open}"), &Auth::None)
        .await
        .body;
    assert_eq!(
        (seen["member_count"].as_i64(), seen["viewer"].clone()),
        (Some(1), Value::Null)
    );
    assert_eq!(
        app.get(&format!("/api/v1/groups/{open}"), &ana.auth)
            .await
            .body["viewer"],
        json!({
            "status": "active", "role": "owner", "can_post": true, "can_edit": true,
            "can_moderate": true, "can_invite": true, "can_delete": true,
        })
    );
    for who in [&bob.auth, &Auth::None] {
        assert_eq!(
            app.get(&format!("/api/v1/groups/{secret}"), who)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        app.get(&format!("/api/v1/groups/{secret}"), &boss.auth)
            .await
            .status,
        StatusCode::OK,
        "staff see secret groups"
    );
    let listed: Vec<String> = app.get("/api/v1/groups", &Auth::None).await.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(listed, std::slice::from_ref(&open));
    assert_eq!(
        app.get("/api/v1/me/groups", &ana.auth)
            .await
            .body
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let taken = app
        .post(
            "/api/v1/groups",
            &bob.auth,
            json!({ "display_name": "Copy", "handle": "rust" }),
        )
        .await;
    assert_eq!(taken.code(), Some("handle_taken"));
    let invalid = app
        .post(
            "/api/v1/groups",
            &bob.auth,
            json!({ "display_name": " ", "handle": "no spaces" }),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<&str> = invalid.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["display_name", "handle"], "both, in one answer");
    // Groups aren't people: you can't follow one or act as one.
    assert_eq!(
        app.post(
            &format!("/api/v1/profiles/{open}/follow"),
            &bob.auth,
            json!({})
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": open })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

/// A quota counts the groups made, not the tries: one refused gives its use
/// back, which matters most where the quota is for life.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_refused_costs_no_use_of_the_quota(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    group(
        &app,
        &bob,
        json!({ "display_name": "Rustaceans", "handle": "rust" }),
    )
    .await;
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "member",
            "groups.create",
            Some(una_acl::Grant {
                allowed: true,
                quota: Some(una_kernel::Quota {
                    count: 1,
                    period_secs: 0,
                }),
            }),
        )
        .await
        .unwrap();
    let create = async |handle: &str| {
        app.post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Crabs", "handle": handle }),
        )
        .await
    };
    create("rust")
        .await
        .assert_problem(StatusCode::CONFLICT, "handle_taken");
    create("crabs").await.assert_status(StatusCode::CREATED);
    create("crabs2")
        .await
        .assert_problem(StatusCode::FORBIDDEN, "quota_used_up");
}

/// An invitation tells someone, so there is a limit on new ones; asking for
/// one that is there already, or that is refused, is no use of it. A role
/// that may not invite makes no links either, and is told so.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn new_invitations_are_counted(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    let id = group(&app, &ana, json!({ "display_name": "Crabs" })).await;
    let grant = async |allowed: bool| {
        let quota = una_kernel::Quota {
            count: 1,
            period_secs: 0,
        };
        let grant = una_acl::Grant {
            allowed,
            quota: Some(quota),
        };
        app.state()
            .ext::<una_acl::Acl>()
            .set_grant(app.state().db(), "member", "groups.invite", Some(grant))
            .await
            .unwrap();
    };
    let path = format!("/api/v1/groups/{id}/invitations");
    let invite = async |who: &Member| {
        let body = json!({ "profile_id": who.profile_id });
        app.post(&path, &ana.auth, body).await
    };
    let can_invite = async || {
        let seen = app.get(&format!("/api/v1/groups/{id}"), &ana.auth).await;
        seen.assert_ok()["viewer"]["can_invite"].clone()
    };
    grant(true).await;
    assert_eq!(can_invite().await, true);
    join(&app, &dee, &id, json!({})).await;
    invite(&dee)
        .await
        .assert_problem(StatusCode::CONFLICT, "already_member");
    for _ in 0..2 {
        invite(&bob).await.assert_status(StatusCode::NO_CONTENT);
    }
    invite(&cyd)
        .await
        .assert_problem(StatusCode::FORBIDDEN, "quota_used_up");
    // Refused, it left no invitation.
    let invited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM group_members WHERE status = 'invited'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(invited, 1);

    grant(false).await;
    assert_eq!(can_invite().await, false);
    invite(&cyd)
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    app.post(
        &format!("/api/v1/groups/{id}/invite-links"),
        &ana.auth,
        json!({}),
    )
    .await
    .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
}

/// Two members invite the same person at once, and someone asks twice to
/// join: the second is answered as after the first, and an invitation that
/// is there by then is no use of the limit.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_same_person_twice_at_once_is_once(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let open = group(&app, &ana, json!({ "display_name": "Open" })).await;
    let asks = json!({ "display_name": "Asks", "join_policy": "approval" });
    let asks = group(&app, &ana, asks).await;
    join(&app, &bob, &open, json!({})).await;

    // The first to write stops at the row it refers to.
    let gate = async || {
        let mut gate = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM profiles WHERE id = $1 FOR UPDATE")
            .bind(cyd.profile_id)
            .execute(&mut *gate)
            .await
            .unwrap();
        gate
    };
    let release = async |mut gate: sqlx::Transaction<'_, sqlx::Postgres>| {
        blocked(&mut gate, 2).await;
        gate.commit().await.unwrap();
    };

    let path = format!("/api/v1/groups/{open}/invitations");
    let body = json!({ "profile_id": cyd.profile_id });
    let held = gate().await;
    let (first, second, ()) = futures::join!(
        app.post(&path, &ana.auth, body.clone()),
        app.post(&path, &bob.auth, body.clone()),
        release(held),
    );
    first.assert_status(StatusCode::NO_CONTENT);
    second.assert_status(StatusCode::NO_CONTENT);
    let used: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(used), 0)::bigint FROM permission_usage WHERE permission = 'groups.invite'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(used, 1);

    let held = gate().await;
    let (first, second, ()) = futures::join!(
        join(&app, &cyd, &asks, json!({})),
        join(&app, &cyd, &asks, json!({})),
        release(held),
    );
    assert_eq!(first, (StatusCode::OK, Some("pending".into())));
    assert_eq!(second, first);
}

/// Two members who act on each other at once don't wait for each other.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_who_act_on_each_other_at_once_are_both_answered(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = group(&app, &ana, json!({ "display_name": "Crabs" })).await;
    join(&app, &bob, &id, json!({})).await;

    // Each may read its own row, and waits to change the other's.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM group_members FOR SHARE")
        .execute(&mut *gate)
        .await
        .unwrap();
    let path = format!("/api/v1/groups/{id}/invitations");
    let (one, other, ()) = futures::join!(
        app.post(&path, &ana.auth, json!({ "profile_id": bob.profile_id })),
        app.post(&path, &bob.auth, json!({ "profile_id": ana.profile_id })),
        async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        },
    );
    one.assert_problem(StatusCode::CONFLICT, "already_member");
    other.assert_problem(StatusCode::CONFLICT, "already_member");
}

/// The site's own names (`admin`, `support`) aren't a group's to take, as
/// they aren't a person's. One that has such a handle from before keeps it
/// while its other fields change.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_takes_no_reserved_handle(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let refused = |reply: una_testkit::Reply| {
        reply.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        let error = &reply.body["errors"][0];
        assert_eq!(
            (&error["field"], &error["code"]),
            (&json!("handle"), &json!("reserved"))
        );
    };
    refused(
        app.post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Site staff", "handle": "Admin" }),
        )
        .await,
    );
    let id = group(
        &app,
        &ana,
        json!({ "display_name": "Rustaceans", "handle": "rust" }),
    )
    .await;
    let path = format!("/api/v1/groups/{id}");
    refused(
        app.patch(&path, &ana.auth, json!({ "handle": "support" }))
            .await,
    );
    let kept = app.get(&path, &ana.auth).await;
    assert_eq!(kept.assert_ok()["handle"], "rust");

    sqlx::query("UPDATE profiles SET handle = 'help' WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let edited = app
        .patch(&path, &ana.auth, json!({ "about": "Crabs" }))
        .await;
    let edited = edited.assert_ok();
    assert_eq!(
        (&edited["about"], &edited["handle"]),
        (&json!("Crabs"), &json!("help"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn join_policies_requests_and_bans(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let open = group(&app, &ana, json!({ "display_name": "Open" })).await;
    let reviewed = group(
        &app,
        &ana,
        json!({ "display_name": "Reviewed", "join_policy": "approval" }),
    )
    .await;
    let invite_only = group(
        &app,
        &ana,
        json!({ "display_name": "Invite only", "join_policy": "invite" }),
    )
    .await;

    assert_eq!(
        join(&app, &bob, &open, json!({})).await,
        (StatusCode::OK, Some("active".into()))
    );
    assert_eq!(
        app.get(&format!("/api/v1/groups/{open}"), &Auth::None)
            .await
            .body["member_count"],
        2
    );

    assert_eq!(
        join(&app, &bob, &reviewed, json!({})).await.1.as_deref(),
        Some("pending")
    );
    assert!(
        kinds(&app, &ana)
            .await
            .contains(&"groups.join_requested".into())
    );
    let pending = app
        .get(
            &format!("/api/v1/groups/{reviewed}/members?status=pending"),
            &ana.auth,
        )
        .await
        .body;
    assert_eq!(pending["items"][0]["profile"]["handle"], "bob");
    assert_eq!(
        app.get(
            &format!("/api/v1/groups/{reviewed}/members?status=pending"),
            &bob.auth
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let approve = format!(
        "/api/v1/groups/{reviewed}/members/{}/approve",
        bob.profile_id
    );
    assert_eq!(
        app.post(&approve, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(kinds(&app, &bob).await.contains(&"groups.approved".into()));

    assert_eq!(
        join(&app, &bob, &invite_only, json!({})).await.1.as_deref(),
        Some("invitation_required")
    );
    app.post(
        &format!("/api/v1/groups/{open}/invitations"),
        &bob.auth,
        json!({ "profile_id": cyd.profile_id }),
    )
    .await;
    assert!(kinds(&app, &cyd).await.contains(&"groups.invited".into()));
    assert_eq!(
        join(&app, &cyd, &open, json!({})).await.1.as_deref(),
        Some("active")
    );

    let ban = format!("/api/v1/groups/{open}/members/{}/ban", bob.profile_id);
    assert_eq!(
        app.post(&ban, &cyd.auth, json!({})).await.status,
        StatusCode::FORBIDDEN,
        "members can't ban"
    );
    assert_eq!(
        app.post(&ban, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        join(&app, &bob, &open, json!({})).await.1.as_deref(),
        Some("banned")
    );
    assert_eq!(
        app.delete(&format!("/api/v1/groups/{open}/membership"), &bob.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        join(&app, &bob, &open, json!({})).await.1.as_deref(),
        Some("banned"),
        "leaving doesn't lift a ban"
    );
    app.delete(&ban, &ana.auth).await;
    assert_eq!(
        join(&app, &bob, &open, json!({})).await.1.as_deref(),
        Some("active")
    );

    let leave = app
        .delete(&format!("/api/v1/groups/{open}/membership"), &ana.auth)
        .await;
    assert_eq!(leave.code(), Some("owner_must_transfer"));
    let moved = app
        .post(
            &format!("/api/v1/groups/{open}/transfer"),
            &ana.auth,
            json!({ "profile_id": bob.profile_id }),
        )
        .await;
    assert_eq!(moved.body["viewer"]["role"], "admin");
    assert_eq!(
        app.delete(&format!("/api/v1/groups/{open}/membership"), &ana.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_only_act_downwards(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    let id = group(&app, &ana, json!({ "display_name": "Ranks" })).await;
    for m in [&bob, &cyd, &dee] {
        join(&app, m, &id, json!({})).await;
    }
    let role = |who: &Member| format!("/api/v1/groups/{id}/members/{}/role", who.profile_id);

    assert_eq!(
        app.put(&role(&bob), &ana.auth, json!({ "role": "admin" }))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.put(&role(&cyd), &bob.auth, json!({ "role": "moderator" }))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.put(&role(&dee), &bob.auth, json!({ "role": "admin" }))
            .await
            .code(),
        Some("role_too_high"),
        "only the owner names admins"
    );
    assert_eq!(
        app.put(&role(&dee), &cyd.auth, json!({ "role": "moderator" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.put(&role(&ana), &bob.auth, json!({ "role": "member" }))
            .await
            .code(),
        Some("role_too_high")
    );
    assert_eq!(
        app.delete(
            &format!("/api/v1/groups/{id}/members/{}", bob.profile_id),
            &cyd.auth
        )
        .await
        .code(),
        Some("role_too_high")
    );
    assert_eq!(
        app.delete(
            &format!("/api/v1/groups/{id}/members/{}", dee.profile_id),
            &cyd.auth
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get(&format!("/api/v1/groups/{id}"), &Auth::None)
            .await
            .body["member_count"],
        3
    );
    assert_eq!(
        app.patch(
            &format!("/api/v1/groups/{id}"),
            &cyd.auth,
            json!({ "about": "x" })
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.patch(
            &format!("/api/v1/groups/{id}"),
            &bob.auth,
            json!({ "about": "Ranked" })
        )
        .await
        .body["about"],
        "Ranked"
    );
    // A handle is set, kept by a change that doesn't name it, and taken away by `null`.
    let path = format!("/api/v1/groups/{id}");
    let set = app
        .patch(&path, &bob.auth, json!({ "handle": "Ranked_ones" }))
        .await;
    assert_eq!(set.body["handle"], "ranked_ones", "{}", set.body);
    let kept = app
        .patch(&path, &bob.auth, json!({ "about": "Still ranked" }))
        .await;
    assert_eq!(kept.body["handle"], "ranked_ones", "{}", kept.body);
    let cleared = app.patch(&path, &bob.auth, json!({ "handle": null })).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.body);
    assert!(cleared.body["handle"].is_null(), "{}", cleared.body);
    assert_eq!(cleared.body["about"], "Still ranked");
    // A form sends the field emptied, which asks for the same.
    app.patch(&path, &bob.auth, json!({ "handle": "ranked_again" }))
        .await;
    let emptied = app.patch(&path, &bob.auth, json!({ "handle": " " })).await;
    assert_eq!(emptied.status, StatusCode::OK, "{}", emptied.body);
    assert!(emptied.body["handle"].is_null(), "{}", emptied.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn invite_links_open_secret_groups(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = group(
        &app,
        &ana,
        json!({ "display_name": "Hidden", "visibility": "secret", "join_policy": "invite" }),
    )
    .await;
    assert_eq!(
        join(&app, &bob, &id, json!({})).await.0,
        StatusCode::NOT_FOUND
    );

    let link = app
        .post(
            &format!("/api/v1/groups/{id}/invite-links"),
            &ana.auth,
            json!({ "max_uses": 1 }),
        )
        .await
        .body;
    let token = link["token"].as_str().unwrap();
    assert!(
        link["url"]
            .as_str()
            .unwrap()
            .starts_with("https://app.example/groups/")
    );
    assert_eq!(
        join(&app, &bob, &id, json!({ "token": "forged" })).await.0,
        StatusCode::NOT_FOUND,
        "a token that doesn't work confirms nothing"
    );
    assert_eq!(
        join(&app, &bob, &id, json!({ "token": token }))
            .await
            .1
            .as_deref(),
        Some("active")
    );
    assert_eq!(
        join(&app, &cyd, &id, json!({ "token": token })).await.0,
        StatusCode::NOT_FOUND,
        "single use"
    );
    assert_eq!(
        app.get(&format!("/api/v1/groups/{id}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );
}

/// The link's token is shown once and kept only as a hash, so nothing of
/// the answer is recorded under an `Idempotency-Key` (`x-una-secret`): the
/// same key makes another link, and `idempotency_keys` holds no token.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invite_links_token_is_not_kept_under_a_key(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = group(
        &app,
        &ana,
        json!({ "display_name": "Hidden", "visibility": "secret" }),
    )
    .await;
    let uri = format!("/api/v1/groups/{id}/invite-links");
    let mut tokens = Vec::new();
    for _ in 0..2 {
        let (reply, headers) = app
            .call_with(
                axum::http::Method::POST,
                &uri,
                &ana.auth,
                Some(json!({})),
                &[("idempotency-key", "link-1")],
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        assert!(headers.get("idempotent-replayed").is_none());
        tokens.push(reply.body["token"].as_str().unwrap().to_owned());
    }
    assert_ne!(tokens[0], tokens[1], "each send made a link of its own");
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM idempotency_keys")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(kept, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn posting_into_groups(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let public = group(&app, &ana, json!({ "display_name": "Public" })).await;
    let closed = group(
        &app,
        &ana,
        json!({ "display_name": "Closed", "visibility": "closed" }),
    )
    .await;
    join(&app, &bob, &public, json!({})).await;

    let outsider = post(&app, &cyd, &public, "Sneaky").await;
    assert_eq!(
        (outsider.status, outsider.code()),
        (StatusCode::FORBIDDEN, Some("not_a_member")),
        "membership is checked on submit"
    );

    let open_post = post(&app, &bob, &public, "Hello public").await.body;
    assert_eq!(open_post["audience"], "public");
    let closed_post = post(&app, &ana, &closed, "Members only").await.body;
    assert_eq!(
        closed_post["audience"], "context",
        "closed groups keep posts to members"
    );
    let closed_uri = format!("/api/v1/posts/{}", closed_post["id"].as_str().unwrap());
    assert_eq!(
        app.get(&closed_uri, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get(&closed_uri, &cyd.auth).await.status,
        StatusCode::NOT_FOUND
    );
    join(&app, &cyd, &closed, json!({})).await;
    assert_eq!(
        app.get(&closed_uri, &cyd.auth).await.status,
        StatusCode::OK,
        "members see it once they join"
    );

    let listed = app
        .get(&format!("/api/v1/groups/{public}/content"), &Auth::None)
        .await
        .body;
    assert_eq!(listed["items"][0]["content_id"], open_post["id"]);
    let by_group = app
        .get(&format!("/api/v1/posts?context={public}"), &Auth::None)
        .await
        .body;
    assert_eq!(by_group["items"][0]["title"], "Hello public");

    // Making the group closed hides what was public.
    app.patch(
        &format!("/api/v1/groups/{public}"),
        &ana.auth,
        json!({ "visibility": "closed" }),
    )
    .await;
    let open_uri = format!("/api/v1/posts/{}", open_post["id"].as_str().unwrap());
    assert_eq!(
        app.get(&open_uri, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(app.get(&open_uri, &bob.auth).await.status, StatusCode::OK);

    app.patch(
        &format!("/api/v1/groups/{closed}"),
        &ana.auth,
        json!({ "post_policy": "admins" }),
    )
    .await;
    assert_eq!(
        post(&app, &cyd, &closed, "Me too").await.code(),
        Some("admins_only")
    );

    // Group moderators can delete posts in their group, not elsewhere.
    join(&app, &cyd, &public, json!({})).await;
    app.put(
        &format!("/api/v1/groups/{public}/members/{}/role", cyd.profile_id),
        &ana.auth,
        json!({ "role": "moderator" }),
    )
    .await;
    assert_eq!(
        app.delete(&open_uri, &cyd.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let elsewhere = app
        .post(
            "/api/v1/posts",
            &bob.auth,
            json!({ "title": "Mine", "body_html": "<p>x</p>" }),
        )
        .await
        .body;
    assert_eq!(
        app.delete(
            &format!("/api/v1/posts/{}", elsewhere["id"].as_str().unwrap()),
            &cyd.auth
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
}

/// Whoever moderates a group deletes the comments on what is in it, as they
/// do the posts, and is offered that; a member may not, nor another group's
/// moderator. It is recorded as a group moderator's doing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_moderators_delete_the_comments_in_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (cyd, dee) = (app.member("cyd").await, app.member("dee").await);
    let id = group(&app, &ana, json!({ "display_name": "Readers" })).await;
    let other = group(&app, &ana, json!({ "display_name": "Writers" })).await;
    for (who, moderates) in [(&cyd, &id), (&dee, &other)] {
        join(&app, who, &id, json!({})).await;
        join(&app, who, &other, json!({})).await;
        app.put(
            &format!("/api/v1/groups/{moderates}/members/{}/role", who.profile_id),
            &ana.auth,
            json!({ "role": "moderator" }),
        )
        .await
        .assert_ok();
    }
    join(&app, &bob, &id, json!({})).await;
    let posted = post(&app, &ana, &id, "Hello").await.body;
    let list = format!(
        "/api/v1/content/{}/comments",
        posted["id"].as_str().unwrap()
    );
    let written = app.post(&list, &ana.auth, json!({ "body": "Rude" })).await;
    assert_eq!(written.status, StatusCode::CREATED, "{}", written.body);
    let uri = format!("/api/v1/comments/{}", written.body["id"].as_str().unwrap());

    let offered = async |who: &Member| {
        app.get(&list, &who.auth).await.body["items"][0]["viewer"]["can_delete"].clone()
    };
    for who in [&bob, &dee] {
        assert_eq!(offered(who).await, false);
        app.delete(&uri, &who.auth)
            .await
            .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    }
    assert_eq!(offered(&cyd).await, true);
    // Suspended, they moderate nothing, neither the comment nor the post.
    let stand = async |status: &'static str| {
        sqlx::query("UPDATE accounts SET status = $2::text::account_status WHERE id = $1")
            .bind(cyd.account_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    stand("suspended").await;
    assert_eq!(offered(&cyd).await, false);
    let whole = format!("/api/v1/posts/{}", posted["id"].as_str().unwrap());
    for uri in [&uri, &whole] {
        let refused = app.delete(uri, &cyd.auth).await;
        assert_eq!(
            refused.status,
            StatusCode::FORBIDDEN,
            "{uri}: {}",
            refused.body
        );
    }
    let read = app.get(&whole, &cyd.auth).await;
    assert_eq!(read.body["viewer"]["can_delete"], false, "{}", read.body);
    stand("active").await;
    app.delete(&uri, &cyd.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let left = app.get(&list, &ana.auth).await;
    assert!(left.body["items"].as_array().unwrap().is_empty());
    let recorded: Value = sqlx::query_scalar(
        "SELECT details FROM admin_audit WHERE action = 'moderation.delete' AND profile_id = $1",
    )
    .bind(cyd.profile_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        recorded,
        json!({ "kind": "comment", "by": "group_moderator", "context": id })
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_a_group_removes_what_was_posted_in_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = group(&app, &ana, json!({ "display_name": "Readers" })).await;
    join(&app, &bob, &id, json!({})).await;
    let posted = post(&app, &bob, &id, "Hello").await.body;
    let post_uri = format!("/api/v1/posts/{}", posted["id"].as_str().unwrap());
    let uri = format!("/api/v1/groups/{id}");

    // Its owner or staff only.
    assert_eq!(
        app.delete(&uri, &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&uri, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    // Gone at once, before anything in it is removed.
    assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::NOT_FOUND);

    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    assert_eq!(
        app.get(&post_uri, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );
    let left = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM profiles WHERE id = $1"#,
        id.parse::<i64>().unwrap()
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_outlives_the_account_that_created_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = group(&app, &ana, json!({ "display_name": "Lasting" })).await;
    join(&app, &bob, &id, json!({})).await;
    app.post(
        &format!("/api/v1/groups/{id}/transfer"),
        &ana.auth,
        json!({ "profile_id": bob.profile_id }),
    )
    .await;
    let gone = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase" }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let reply = app.get(&format!("/api/v1/groups/{id}"), &bob.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["viewer"]["role"], "owner");
}

/// A group is a profile on the account that created it, but not one of the
/// account's: `/me` lists the people and organizations a session may act
/// as, and acting as the group is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_isnt_one_of_its_creators_profiles(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = group(&app, &ana, json!({ "display_name": "Not mine to be" })).await;
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    let kinds: Vec<&str> = me.body["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["person"]);
    let acting = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": id }),
        )
        .await;
    assert_eq!(acting.status, StatusCode::NOT_FOUND, "{}", acting.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn losing_membership_stops_editing_what_was_posted(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = group(&app, &ana, json!({ "display_name": "Edited" })).await;
    join(&app, &bob, &id, json!({})).await;
    let posted = post(&app, &bob, &id, "Mine").await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    let path = format!("/api/v1/posts/{}", posted.body["id"].as_str().unwrap());
    assert_eq!(
        app.patch(&path, &bob.auth, json!({ "title": "Still mine" }))
            .await
            .status,
        StatusCode::OK
    );
    app.post(
        &format!("/api/v1/groups/{id}/members/{}/ban", bob.profile_id),
        &ana.auth,
        json!({}),
    )
    .await;
    assert_eq!(
        app.patch(&path, &bob.auth, json!({ "title": "After the ban" }))
            .await
            .code(),
        Some("not_a_member")
    );
    assert_eq!(
        app.delete(&path, &bob.auth).await.status,
        StatusCode::NO_CONTENT,
        "what they posted they can still delete"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn bans_keep_their_rank_and_invitations_their_policy(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    let id = group(
        &app,
        &ana,
        json!({ "display_name": "Reviewed", "join_policy": "approval" }),
    )
    .await;
    for m in [&bob, &cyd] {
        join(&app, m, &id, json!({})).await;
        app.post(
            &format!("/api/v1/groups/{id}/members/{}/approve", m.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    }
    app.put(
        &format!("/api/v1/groups/{id}/members/{}/role", cyd.profile_id),
        &ana.auth,
        json!({ "role": "moderator" }),
    )
    .await;

    assert_eq!(
        app.post(
            &format!("/api/v1/groups/{id}/invitations"),
            &bob.auth,
            json!({ "profile_id": dee.profile_id }),
        )
        .await
        .status,
        StatusCode::FORBIDDEN,
        "a member's invitation would skip the approval"
    );
    // Someone in the group already isn't invited; someone invited is again.
    let invite = async |who: &Member| {
        app.post(
            &format!("/api/v1/groups/{id}/invitations"),
            &ana.auth,
            json!({ "profile_id": who.profile_id }),
        )
        .await
    };
    invite(&bob)
        .await
        .assert_problem(StatusCode::CONFLICT, "already_member");
    let eve = app.member("eve").await;
    for _ in 0..2 {
        invite(&eve).await.assert_status(StatusCode::NO_CONTENT);
    }

    let ban = format!("/api/v1/groups/{id}/members/{}/ban", dee.profile_id);
    assert_eq!(
        app.post(&ban, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.delete(&ban, &cyd.auth).await.code(),
        Some("role_too_high"),
        "a moderator can't lift the owner's ban"
    );
    assert_eq!(
        app.delete(&ban, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.post(&ban, &cyd.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.delete(&ban, &cyd.auth).await.status,
        StatusCode::NO_CONTENT,
        "whoever banned can lift it"
    );
    assert_eq!(
        app.delete(&ban, &bob.auth).await.status,
        StatusCode::FORBIDDEN,
        "members can't lift bans"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn outsiders_cant_tell_a_secret_group_exists(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = group(
        &app,
        &ana,
        json!({ "display_name": "Hidden", "visibility": "secret", "join_policy": "invite" }),
    )
    .await;
    let missing = "1234567890";
    for target in [id.as_str(), missing] {
        assert_eq!(
            join(&app, &bob, target, json!({ "token": "forged" })).await,
            (StatusCode::NOT_FOUND, Some("not_found".into())),
            "{target}"
        );
        assert_eq!(
            post(&app, &bob, target, "In").await.status,
            StatusCode::NOT_FOUND,
            "{target}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn closing_a_group_covers_whatever_is_written_into_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = group(&app, &ana, json!({ "display_name": "Closing" })).await;
    let posted = post(&app, &ana, &id, "Before").await;
    let post_id: i64 = posted.body["id"].as_str().unwrap().parse().unwrap();
    sqlx::query("UPDATE groups SET visibility = 'closed' WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    // A write that worked out its audience before the group closed.
    sqlx::query("UPDATE content SET audience = 'public' WHERE id = $1")
        .bind(post_id)
        .execute(&pool)
        .await
        .unwrap();
    let audience: String = sqlx::query_scalar("SELECT audience::text FROM content WHERE id = $1")
        .bind(post_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(audience, "context");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invitation_email_names_and_links_the_group(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, cyd) = (app.member("ana").await, app.member("cyd").await);
    let id = group(&app, &ana, json!({ "display_name": "Garden club" })).await;
    let reply = app
        .post(
            &format!("/api/v1/groups/{id}/invitations"),
            &ana.auth,
            json!({ "profile_id": cyd.profile_id }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
    // The hold is over.
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let sent: Vec<_> = app
        .emails()
        .await
        .into_iter()
        .filter(|e| e.to == "cyd@example.com" && !e.subject.starts_with("Confirm"))
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].subject, "ana invited you to join Garden club");
    assert!(
        sent[0]
            .body
            .contains(&format!("https://app.example/groups/{id}")),
        "{}",
        sent[0].body
    );
}

/// Across a block neither invites the other: the one who blocks is told
/// so, the one blocked finds no profile. The members list leaves out whom
/// the viewer blocks or is blocked by, but for the group's moderators.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn across_a_block_invitations_and_members(pool: PgPool) {
    let app = app(&pool).await;
    let (owner, ana, bob, cyd) = (
        app.member("owner").await,
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = group(&app, &owner, json!({ "display_name": "Club" })).await;
    for who in [&ana, &bob] {
        let (status, _) = join(&app, who, &id, json!({})).await;
        assert!(status.is_success(), "{status}");
    }
    // Invitations waiting each way, and one to cyd that the block doesn't
    // touch.
    let anas = group(&app, &ana, json!({ "display_name": "Ana's place" })).await;
    let bobs_place = group(&app, &bob, json!({ "display_name": "Bob's place" })).await;
    for (who, into, whom) in [
        (&ana, &anas, &bob),
        (&bob, &bobs_place, &ana),
        (&ana, &anas, &cyd),
    ] {
        let reply = app
            .post(
                &format!("/api/v1/groups/{into}/invitations"),
                &who.auth,
                json!({ "profile_id": whom.profile_id }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    let invited = |group: &str| {
        let (pool, group) = (&pool, group.to_owned());
        async move {
            let ids: Vec<i64> = sqlx::query_scalar(
                "SELECT profile_id FROM group_members WHERE group_id = $1 AND status = 'invited' ORDER BY profile_id",
            )
            .bind(group.parse::<i64>().unwrap())
            .fetch_all(pool)
            .await
            .unwrap();
            ids
        }
    };
    assert_eq!(
        invited(&anas).await,
        [cyd.profile_id.get()],
        "bob's withdrawn, cyd's kept"
    );
    assert!(invited(&bobs_place).await.is_empty(), "ana's withdrawn");

    let fresh = group(&app, &ana, json!({ "display_name": "Ana's" })).await;
    let invite = |who: &Member, into: &str, whom: &Member| {
        let (app, auth, uri, body) = (
            &app,
            who.auth.clone(),
            format!("/api/v1/groups/{into}/invitations"),
            json!({ "profile_id": whom.profile_id }),
        );
        async move { app.post(&uri, &auth, body).await }
    };
    let by_blocker = invite(&ana, &fresh, &bob).await;
    assert_eq!(
        (by_blocker.status, by_blocker.code()),
        (StatusCode::FORBIDDEN, Some("blocked")),
        "{}",
        by_blocker.body
    );
    let bobs = group(&app, &bob, json!({ "display_name": "Bob's" })).await;
    let by_blocked = invite(&bob, &bobs, &ana).await;
    assert_eq!(
        (by_blocked.status, by_blocked.code()),
        (StatusCode::NOT_FOUND, Some("not_found")),
        "{}",
        by_blocked.body
    );
    // Someone else is invited as ever.
    assert_eq!(
        invite(&ana, &fresh, &cyd).await.status,
        StatusCode::NO_CONTENT
    );

    let members = |auth: Auth| {
        let app = &app;
        let uri = format!("/api/v1/groups/{id}/members");
        async move {
            let page = app.get(&uri, &auth).await;
            assert_eq!(page.status, StatusCode::OK, "{}", page.body);
            let mut seen: Vec<String> = page.body["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["profile"]["handle"].as_str().unwrap().to_owned())
                .collect();
            seen.sort();
            seen
        }
    };
    assert_eq!(members(ana.auth.clone()).await, ["ana", "owner"]);
    assert_eq!(members(bob.auth.clone()).await, ["bob", "owner"]);
    for auth in [Auth::None, cyd.auth.clone(), owner.auth.clone()] {
        assert_eq!(members(auth).await, ["ana", "bob", "owner"]);
    }
}

/// `q` finds groups by name or the start of their handle, for the web
/// app's command palette; a secret group isn't found by name, not even by
/// its own members, as the list never shows one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn groups_are_found_by_name(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let rust = group(
        &app,
        &ana,
        json!({ "display_name": "Rustaceans", "handle": "crabs" }),
    )
    .await;
    let closed = group(
        &app,
        &ana,
        json!({ "display_name": "Rust core", "visibility": "closed" }),
    )
    .await;
    group(
        &app,
        &ana,
        json!({ "display_name": "Rust cabal", "visibility": "secret" }),
    )
    .await;
    group(&app, &ana, json!({ "display_name": "Gardeners" })).await;
    let found = |reply: una_testkit::Reply| -> Vec<String> {
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let mut ids: Vec<String> = reply.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };
    let mut both = vec![rust.clone(), closed.clone()];
    both.sort();
    for who in [&Auth::None, &ana.auth] {
        assert_eq!(found(app.get("/api/v1/groups?q=rust", who).await), both);
    }
    assert_eq!(
        found(app.get("/api/v1/groups?q=CRA", &Auth::None).await),
        std::slice::from_ref(&rust)
    );
    // Wildcards are words like any other.
    assert!(found(app.get("/api/v1/groups?q=%25%25", &Auth::None).await).is_empty());
    assert!(found(app.get("/api/v1/groups?q=r_st", &Auth::None).await).is_empty());
    for short in ["r", &"r".repeat(201)] {
        let refused = app
            .get(&format!("/api/v1/groups?q={short}"), &Auth::None)
            .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.body["errors"][0]["code"], "invalid_length");
    }
}

/// Staff act as owner of any group (`groups.manage_any`), audited, but
/// never let themselves in: inviting or approving themselves (or another
/// profile of their account), or joining by a link they made as staff, is
/// refused. What they do to members, and reading who is in a secret group
/// they aren't in, is recorded with the group (A6).
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_manage_any_group_audited_but_dont_let_themselves_in(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moe, "moderator").await;
    let secret = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "visibility": "secret", "join_policy": "approval" }),
    )
    .await;

    let invite = |who: &Member, profile: una_core::Id| {
        let (app, uri) = (&app, format!("/api/v1/groups/{secret}/invitations"));
        let auth = who.auth.clone();
        async move {
            app.post(&uri, &auth, json!({ "profile_id": profile }))
                .await
        }
    };
    let own = invite(&moe, moe.profile_id).await;
    assert_eq!(
        (own.status, own.code()),
        (StatusCode::FORBIDDEN, Some("staff_self_membership")),
        "{}",
        own.body
    );
    let link = app
        .post(
            &format!("/api/v1/groups/{secret}/invite-links"),
            &moe.auth,
            json!({}),
        )
        .await;
    assert_eq!(link.status, StatusCode::CREATED, "{}", link.body);
    let token = link.body["token"].as_str().unwrap();
    assert_eq!(
        join(&app, &moe, &secret, json!({ "token": token })).await,
        (StatusCode::FORBIDDEN, Some("staff_self_membership".into()))
    );
    // Anyone else given the link joins by it.
    assert_eq!(
        join(&app, &bob, &secret, json!({ "token": token })).await,
        (StatusCode::OK, Some("active".into()))
    );
    let banned = app
        .post(
            &format!("/api/v1/groups/{secret}/members/{}/ban", bob.profile_id),
            &moe.auth,
            json!({}),
        )
        .await;
    assert_eq!(banned.status, StatusCode::NO_CONTENT, "{}", banned.body);
    let listed = app
        .get(
            &format!("/api/v1/groups/{secret}/members?status=banned"),
            &moe.auth,
        )
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    // Ana, who runs it, records nothing.
    let unbanned = app
        .delete(
            &format!("/api/v1/groups/{secret}/members/{}/ban", bob.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(unbanned.status, StatusCode::NO_CONTENT, "{}", unbanned.body);
    // Not a member, Moe still isn't one.
    let mine = app
        .get(&format!("/api/v1/groups/{secret}/members"), &moe.auth)
        .await;
    assert!(
        mine.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["profile"]["id"] != moe.profile_id.to_string()),
        "{}",
        mine.body
    );

    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT action, account_id, subject_profile_id, subject_item_id FROM admin_audit
         WHERE starts_with(action, 'group.') ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let (group_id, moe_account) = (secret.parse::<i64>().unwrap(), moe.account_id.get());
    assert_eq!(
        rows,
        [
            (
                "group.invite_link".into(),
                Some(moe_account),
                Some(group_id),
                Some(group_id)
            ),
            (
                "group.ban".into(),
                Some(moe_account),
                Some(bob.profile_id.get()),
                Some(group_id)
            ),
            (
                "group.members_read".into(),
                Some(moe_account),
                Some(group_id),
                Some(group_id)
            ),
            (
                "group.members_read".into(),
                Some(moe_account),
                Some(group_id),
                Some(group_id)
            ),
        ]
    );
}

/// `(action, actor, subject, subject item)` of an audit row.
type AuditRow = (String, Option<i64>, Option<i64>, Option<i64>);

/// Staff don't walk around the rule by what they did as staff: a group
/// they opened (made public, or open to join) they can't then join, and a
/// link one of their account's profiles made lets none of them in. A
/// join of their own standing is recorded (`group.join`, how), anyone
/// else's isn't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_dont_join_through_what_they_opened(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moe, "moderator").await;
    let secret = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "visibility": "secret", "join_policy": "approval" }),
    )
    .await;
    let opened = app
        .patch(
            &format!("/api/v1/groups/{secret}"),
            &moe.auth,
            json!({ "visibility": "public", "join_policy": "open" }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    assert_eq!(
        join(&app, &moe, &secret, json!({})).await,
        (StatusCode::FORBIDDEN, Some("staff_self_membership".into()))
    );
    // Everyone else walks in.
    assert_eq!(
        join(&app, &bob, &secret, json!({})).await,
        (StatusCode::OK, Some("active".into()))
    );

    // A group someone else opened, Moe joins as anyone does, recorded.
    let open = group(&app, &ana, json!({ "display_name": "Square" })).await;
    assert_eq!(
        join(&app, &moe, &open, json!({})).await,
        (StatusCode::OK, Some("active".into()))
    );

    // A link Moe made as staff lets in no profile of his account.
    let hidden = group(
        &app,
        &ana,
        json!({ "display_name": "Den", "visibility": "secret", "join_policy": "invite" }),
    )
    .await;
    let link = app
        .post(
            &format!("/api/v1/groups/{hidden}/invite-links"),
            &moe.auth,
            json!({}),
        )
        .await;
    assert_eq!(link.status, StatusCode::CREATED, "{}", link.body);
    let token = link.body["token"].as_str().unwrap().to_owned();
    let made = app
        .post(
            "/api/v1/profiles",
            &moe.auth,
            json!({ "kind": "organization", "display_name": "Moe's", "handle": "moes" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let org: una_core::Id = serde_json::from_value(made.body["id"].clone()).unwrap();
    let switched = app
        .put(
            "/api/v1/me/active-profile",
            &moe.auth,
            json!({ "profile_id": org }),
        )
        .await;
    assert_eq!(switched.status, StatusCode::NO_CONTENT, "{}", switched.body);
    assert_eq!(
        join(&app, &moe, &hidden, json!({ "token": token })).await,
        (StatusCode::FORBIDDEN, Some("staff_self_membership".into()))
    );
    assert_eq!(
        join(&app, &bob, &hidden, json!({ "token": token })).await,
        (StatusCode::OK, Some("active".into()))
    );

    let rows: Vec<JoinRow> = sqlx::query_as(
        "SELECT action, subject_profile_id, subject_item_id, details->>'via' FROM admin_audit
         WHERE starts_with(action, 'group.') AND action <> 'group.invite_link' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let (secret_id, open_id) = (secret.parse::<i64>().unwrap(), open.parse::<i64>().unwrap());
    assert_eq!(
        rows,
        [
            ("group.edit".into(), Some(secret_id), Some(secret_id), None),
            (
                "group.join".into(),
                Some(moe.profile_id.get()),
                Some(open_id),
                Some("open".into())
            ),
        ]
    );
}

/// `(action, subject profile, subject item, how they joined)` of an audit row.
type JoinRow = (String, Option<i64>, Option<i64>, Option<String>);

/// What `viewer` says a profile may do is what the routes allow it: the
/// group's tools are offered by it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_viewer_is_told_what_its_role_allows(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
        app.member("eve").await,
    );
    let id = group(&app, &ana, json!({ "display_name": "Tools" })).await;
    for m in [&bob, &cyd, &dee] {
        join(&app, m, &id, json!({})).await;
    }
    let role = |who: &Member| format!("/api/v1/groups/{id}/members/{}/role", who.profile_id);
    app.put(&role(&bob), &ana.auth, json!({ "role": "admin" }))
        .await;
    app.put(&role(&cyd), &ana.auth, json!({ "role": "moderator" }))
        .await;
    let may = |viewer: &Value| {
        [
            "can_post",
            "can_edit",
            "can_moderate",
            "can_invite",
            "can_delete",
        ]
        .map(|k| viewer[k].as_bool().unwrap())
    };
    let path = format!("/api/v1/groups/{id}");
    let seen = async |who: &Member| app.get(&path, &who.auth).await.body["viewer"].clone();
    assert_eq!(may(&seen(&ana).await), [true; 5], "the owner");
    assert_eq!(
        may(&seen(&bob).await),
        [true, true, true, true, false],
        "an admin"
    );
    assert_eq!(
        may(&seen(&cyd).await),
        [true, false, true, true, false],
        "a moderator"
    );
    assert_eq!(
        may(&seen(&dee).await),
        [true, false, false, true, false],
        "a member invites into an open group"
    );
    assert_eq!(seen(&eve).await, Value::Null, "an outsider has no viewer");

    app.patch(
        &format!("/api/v1/groups/{id}"),
        &ana.auth,
        json!({ "join_policy": "approval", "post_policy": "admins" }),
    )
    .await;
    assert_eq!(
        may(&seen(&dee).await),
        [false; 5],
        "nor where joining needs approval, and admins post"
    );
    // And what the flags say is what the routes answer.
    assert_eq!(
        app.post(
            &format!("/api/v1/groups/{id}/invitations"),
            &dee.auth,
            json!({ "profile_id": eve.profile_id }),
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        join(&app, &eve, &id, json!({})).await.1.as_deref(),
        Some("pending")
    );
    let asked = seen(&eve).await;
    assert_eq!(
        (asked["status"].as_str(), may(&asked)),
        (Some("pending"), [false; 5])
    );
    assert_eq!(
        app.get(
            &format!("/api/v1/groups/{id}/members?status=pending"),
            &dee.auth
        )
        .await
        .status,
        StatusCode::FORBIDDEN,
        "a member doesn't moderate"
    );
    assert_eq!(
        app.post(
            &format!("/api/v1/groups/{id}/members/{}/approve", eve.profile_id),
            &cyd.auth,
            json!({}),
        )
        .await
        .status,
        StatusCode::NO_CONTENT,
        "a moderator does"
    );
    assert_eq!(
        app.delete(&format!("/api/v1/groups/{id}"), &bob.auth)
            .await
            .status,
        StatusCode::FORBIDDEN,
        "only the owner deletes"
    );
    let mine = app.get("/api/v1/me/groups", &cyd.auth).await.body;
    assert_eq!(
        may(&mine[0]["viewer"]),
        [false, false, true, true, false],
        "and /me/groups says the same"
    );
}

/// Groups are reported by whoever the group shows itself to, never by its
/// owner; moderators read a secret one through the report, recorded, and
/// may delete it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn groups_are_reported_and_deleted_by_moderators(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    let secret = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "about": "We sell stolen cards", "visibility": "secret" }),
    )
    .await;
    let body = json!({ "subject_type": "group", "subject_id": secret, "reason": "illegal" });
    // Outsiders, staff among them, don't know it exists.
    for who in [&bob, &boss] {
        let refused = app.post("/api/v1/reports", &who.auth, body.clone()).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
    }
    let own = app.post("/api/v1/reports", &ana.auth, body.clone()).await;
    assert_eq!(own.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", own.body);
    assert_eq!(own.body["errors"][0]["code"], "own_content");
    // An invitee sees it.
    let invited = app
        .post(
            &format!("/api/v1/groups/{secret}/invitations"),
            &ana.auth,
            json!({ "profile_id": cyd.profile_id }),
        )
        .await;
    assert!(invited.status.is_success(), "{}", invited.body);
    let sent = app.post("/api/v1/reports", &cyd.auth, body.clone()).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);

    let open = app
        .get("/api/v1/moderation/reports?subject_type=group", &boss.auth)
        .await;
    let one = &open.body["items"][0];
    assert_eq!(one["target_kind"], "group");
    assert_eq!(one["subject"]["title"], "Cabal");
    assert_eq!(one["subject"]["text"], "We sell stolen cards");
    assert_eq!(one["subject"]["author"]["id"], ana.profile_id.to_string());
    assert_eq!(one["subject"]["path"], format!("/groups/{secret}"));
    assert_eq!(one["actions"], json!(["dismiss", "delete"]));
    let reads: Vec<String> =
        sqlx::query_scalar("SELECT target FROM admin_audit WHERE action = 'report.read'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        reads,
        std::slice::from_ref(&secret),
        "a secret group is read through the report"
    );

    let id = one["id"].as_str().unwrap();
    let done = app
        .post(
            &format!("/api/v1/moderation/reports/{id}/resolve"),
            &boss.auth,
            json!({ "action": "delete" }),
        )
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
    assert_eq!(
        app.get(&format!("/api/v1/groups/{secret}"), &ana.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'moderation.report_delete' AND subject_profile_id = $1",
    )
    .bind(secret.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    app.kernel.run_pending().await.unwrap();
}

async fn upload(app: &TestApp, who: &Member) -> String {
    app.media(who).await.id
}

/// A new group takes a picture and a cover with it: the account's own images,
/// or nothing is made and the upload is left as it was.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_group_takes_its_pictures(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let unattached = async |id: &str| -> bool {
        sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media WHERE id = $1")
            .bind(id.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let (face, banner) = (upload(&app, &ana).await, upload(&app, &ana).await);
    let made = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Club", "avatar_media_id": face, "cover_media_id": banner }),
        )
        .await;
    made.assert_status(StatusCode::CREATED);
    assert_eq!(made.body["avatar"], format!("/api/v1/images/{face}"));
    assert_eq!(made.body["cover"], format!("/api/v1/images/{banner}"));
    let shown = app
        .get(
            &format!("/api/v1/groups/{}", made.body["id"].as_str().unwrap()),
            &Auth::None,
        )
        .await;
    assert_eq!(shown.assert_ok()["cover"], made.body["cover"]);
    assert!(!unattached(&face).await && !unattached(&banner).await);
    app.get(&format!("/api/v1/images/{banner}"), &Auth::None)
        .await
        .assert_ok();

    // Someone else's upload, one that isn't there and one that isn't an image: each named at its field, and no group.
    let bobs = upload(&app, &bob).await;
    let mine = upload(&app, &ana).await;
    let sound = app
        .upload(
            &ana.auth,
            "song.mp3",
            b"ID3\x03\x00\x00\x00\x00\x00\x00song",
        )
        .await;
    sound.assert_status(StatusCode::CREATED);
    let sound = sound.body["id"].as_str().unwrap().to_owned();
    for (field, media, code) in [
        ("cover_media_id", bobs.as_str(), "unknown_media"),
        ("avatar_media_id", bobs.as_str(), "unknown_media"),
        ("cover_media_id", "999", "unknown_media"),
        ("cover_media_id", sound.as_str(), "not_an_image"),
    ] {
        let mut body = json!({ "display_name": "Refused", "avatar_media_id": mine });
        body[field] = json!(media);
        let refused = app.post("/api/v1/groups", &ana.auth, body).await;
        refused.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            (
                &refused.body["errors"][0]["field"],
                &refused.body["errors"][0]["code"]
            ),
            (&json!(field), &json!(code))
        );
    }
    app.post(
        "/api/v1/groups",
        &Auth::None,
        json!({ "display_name": "Refused", "cover_media_id": mine }),
    )
    .await
    .assert_status(StatusCode::UNAUTHORIZED);
    let listed = app.get("/api/v1/groups", &Auth::None).await;
    listed.assert_page_len(1);
    for id in [&bobs, &mine, &sound] {
        assert!(unattached(id).await);
    }
}

/// A group's pictures are its admins', whichever of them made it, each from
/// their own uploads; staff change them too, audited.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_admins_set_its_pictures(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    for (who, role) in [(&bob, "admin"), (&cyd, "moderator")] {
        join(&app, who, &club, json!({})).await;
        app.put(
            &format!("/api/v1/groups/{club}/members/{}/role", who.profile_id),
            &ana.auth,
            json!({ "role": role }),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    }
    let shown = async || {
        let group = app
            .get(&format!("/api/v1/groups/{club}"), &Auth::None)
            .await;
        group.assert_ok();
        (group.body["avatar"].clone(), group.body["cover"].clone())
    };
    assert_eq!(shown().await, (Value::Null, Value::Null));

    let of = |id: &str, which: &str| format!("/api/v1/profiles/{id}/{which}");
    let mut wide = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(64, 24)
        .write_to(&mut wide, image::ImageFormat::Png)
        .unwrap();
    let face = upload(&app, &bob).await;
    let banner = app.upload(&bob.auth, "banner.png", wide.get_ref()).await;
    let banner = banner.body["id"].as_str().unwrap().to_owned();
    app.put(&of(&club, "avatar"), &bob.auth, json!({ "media_id": face }))
        .await
        .assert_ok();
    let set = app
        .put(
            &of(&club, "cover"),
            &bob.auth,
            json!({ "media_id": banner }),
        )
        .await;
    let paths = (
        json!(format!("/api/v1/images/{face}")),
        json!(format!("/api/v1/images/{banner}")),
    );
    assert_eq!(
        (&set.assert_ok()["avatar"], &set.body["cover"]),
        (&paths.0, &paths.1)
    );
    assert_eq!(shown().await, paths);
    let listed = app.get("/api/v1/groups", &Auth::None).await;
    assert_eq!(listed.assert_page_len(1)[0]["avatar"], paths.0);
    // How large the cover is comes once the picture has been read, in the list and on the group's page.
    assert_eq!(listed.assert_page_len(1)[0]["cover_size"], Value::Null);
    app.kernel.run_pending().await.unwrap();
    let size = json!({ "width": 64, "height": 24 });
    let listed = app.get("/api/v1/groups", &Auth::None).await;
    assert_eq!(listed.assert_page_len(1)[0]["cover_size"], size);
    let its_page = app
        .get(&format!("/api/v1/groups/{club}"), &Auth::None)
        .await;
    assert_eq!(its_page.body["cover_size"], size);

    // Not a moderator, a plain member or anyone else, with an upload of their own.
    for who in [&cyd, &dee] {
        let own = upload(&app, who).await;
        for which in ["avatar", "cover"] {
            app.put(&of(&club, which), &who.auth, json!({ "media_id": own }))
                .await
                .assert_status(StatusCode::FORBIDDEN);
            app.delete(&of(&club, which), &who.auth)
                .await
                .assert_status(StatusCode::FORBIDDEN);
        }
    }
    app.delete(&of(&club, "avatar"), &Auth::None)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    // Nor someone else's upload, another admin's included.
    let bobs = upload(&app, &bob).await;
    let foreign = app
        .put(&of(&club, "avatar"), &ana.auth, json!({ "media_id": bobs }))
        .await;
    foreign.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(foreign.body["errors"][0]["code"], "unknown_media");
    assert_eq!(shown().await, paths);

    // Whoever made the group or not, an admin takes one away; the other stays.
    app.delete(&of(&club, "avatar"), &bob.auth)
        .await
        .assert_ok();
    assert_eq!(shown().await, (Value::Null, paths.1.clone()));
    app.put(&of(&club, "avatar"), &bob.auth, json!({ "media_id": bobs }))
        .await
        .assert_ok();
    app.delete(&of(&club, "avatar"), &ana.auth)
        .await
        .assert_ok();
    assert_eq!(shown().await, (Value::Null, paths.1.clone()));

    // The upload stays its admin's, who can't take the group's picture away with it, an admin still or no more.
    app.put(
        &format!("/api/v1/groups/{club}/members/{}/role", bob.profile_id),
        &ana.auth,
        json!({ "role": "member" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    app.delete(&format!("/api/v1/media/{banner}"), &bob.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);
    assert_eq!(shown().await, (Value::Null, paths.1.clone()));

    // A secret group is answered as one that isn't there.
    let cabal = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "visibility": "secret" }),
    )
    .await;
    let dees = upload(&app, &dee).await;
    let secret = app
        .put(
            &of(&cabal, "avatar"),
            &dee.auth,
            json!({ "media_id": dees }),
        )
        .await;
    secret.assert_status(StatusCode::NOT_FOUND);
    let nothing = app
        .put(&of("999", "avatar"), &dee.auth, json!({ "media_id": dees }))
        .await;
    assert_eq!(secret.body, nothing.body);

    // Its own people record nothing; staff do.
    let audited = async || -> Vec<(AuditRow, Value)> {
        let rows: Vec<AuditRow> = sqlx::query_as(
            "SELECT action, account_id, subject_profile_id, subject_item_id
             FROM admin_audit WHERE action = 'profile.picture' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let details: Vec<Value> = sqlx::query_scalar(
            "SELECT details FROM admin_audit WHERE action = 'profile.picture' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        rows.into_iter().zip(details).collect()
    };
    assert_eq!(audited().await, []);
    app.grant(&dee, "moderator").await;
    app.put(
        &of(&cabal, "avatar"),
        &dee.auth,
        json!({ "media_id": dees }),
    )
    .await
    .assert_ok();
    app.delete(&of(&club, "cover"), &dee.auth).await.assert_ok();
    app.delete(&of(&ana.profile_id.to_string(), "cover"), &dee.auth)
        .await
        .assert_ok();
    let row = |id: i64, item: Option<i64>| {
        (
            "profile.picture".to_owned(),
            Some(dee.account_id.get()),
            Some(id),
            item,
        )
    };
    let (cabal, club): (i64, i64) = (cabal.parse().unwrap(), club.parse().unwrap());
    assert_eq!(
        audited().await,
        [
            (
                row(cabal, Some(cabal)),
                json!({ "which": "avatar", "removed": false })
            ),
            (
                row(club, Some(club)),
                json!({ "which": "cover", "removed": true })
            ),
            (
                row(ana.profile_id.get(), None),
                json!({ "which": "cover", "removed": true })
            ),
        ]
    );
    app.kernel.run_pending().await.unwrap();
}

/// The pictures a deleted group had expire with it, and the uploads' prune
/// deletes them; one its owner also has as their own stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_groups_pictures_go(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let of = |id: &str, which: &str| format!("/api/v1/profiles/{id}/{which}");
    let set = async |id: &str, which: &str, media: &str| {
        app.put(&of(id, which), &ana.auth, json!({ "media_id": media }))
            .await
            .assert_ok();
    };
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let band = group(&app, &ana, json!({ "display_name": "Band" })).await;
    let (face, banner) = (upload(&app, &ana).await, upload(&app, &ana).await);
    let shared = upload(&app, &ana).await;
    set(&club, "avatar", &face).await;
    set(&club, "cover", &banner).await;
    set(&band, "avatar", &shared).await;
    set(&ana.profile_id.to_string(), "cover", &shared).await;
    // Whether each upload is there, and whether it expires.
    let uploads = async || -> Vec<(i64, bool)> {
        sqlx::query_as("SELECT id, expires_at IS NOT NULL FROM media ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap()
    };
    let [face, banner, shared] = [&face, &banner, &shared].map(|id| id.parse::<i64>().unwrap());
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        uploads().await,
        [(face, false), (banner, false), (shared, false)]
    );

    for id in [&club, &band] {
        app.delete(&format!("/api/v1/groups/{id}"), &ana.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        uploads().await,
        [(face, true), (banner, true), (shared, false)]
    );

    sqlx::query(
        "UPDATE media SET expires_at = now() - interval '1 minute' WHERE expires_at IS NOT NULL",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'media.prune_uploads', 'null')")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(uploads().await, [(shared, false)]);
}

/// An owner deletes the group and then the account: the group's removal and
/// the erasure go over the same comments at the same moment, and both take
/// a comment's own row before its shared row.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_removed_while_its_owner_is_erased_waits_its_turn(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    join(&app, &bob, &club, json!({})).await;
    let posted = post(&app, &ana, &club, "Hello").await;
    posted.assert_status(StatusCode::CREATED);
    let item = posted.body["id"].as_str().unwrap();
    let mut comments = Vec::new();
    for _ in 0..3 {
        let reply = app
            .post(
                &format!("/api/v1/content/{item}/comments"),
                &bob.auth,
                json!({ "body": "Hi" }),
            )
            .await;
        reply.assert_status(StatusCode::CREATED);
        comments.push(reply.body["id"].as_str().unwrap().parse::<i64>().unwrap());
    }
    app.kernel.run_pending().await.unwrap();

    // The table has the first comment's row last, as it has any row changed
    // since it was written, and is read whole while it is small.
    sqlx::query("UPDATE content SET updated_at = now() WHERE id = $1")
        .bind(comments[0])
        .execute(&pool)
        .await
        .unwrap();

    // The erasure stops at the first comment's shared row.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content WHERE id = $1 FOR UPDATE")
        .bind(comments[0])
        .execute(&mut *gate)
        .await
        .unwrap();
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'social.erase_profile', $1)")
        .bind(json!({ "profile_id": ana.profile_id, "content": true }))
        .execute(&pool)
        .await
        .unwrap();
    let (erased, removed) = futures::join!(app.kernel.run_pending(), async {
        blocked(&mut gate, 1).await;
        app.delete(&format!("/api/v1/groups/{club}"), &ana.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(app.kernel.run_pending(), release).0
    });
    erased.unwrap();
    removed.unwrap();
    let failed: Vec<Option<String>> =
        sqlx::query_scalar("SELECT last_error FROM jobs WHERE last_error IS NOT NULL")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(failed, []);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// A group made closed while something else changes many of its items, which
/// takes them in the order of their ids: it takes them in that order too,
/// whatever order it finds them in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn closing_a_group_takes_its_items_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let mut posts = Vec::new();
    for title in ["One", "Two", "Three"] {
        let posted = post(&app, &ana, &club, title).await;
        posted.assert_status(StatusCode::CREATED);
        let id = posted.body["id"].as_str().unwrap();
        posts.push(id.parse::<i64>().unwrap());
    }
    // The table has the first one last, as it has any row changed since it
    // was written, and is read whole while it is small.
    sqlx::query("UPDATE content SET updated_at = now() WHERE id = $1")
        .bind(posts[0])
        .execute(&pool)
        .await
        .unwrap();

    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content WHERE id = $1 FOR UPDATE")
        .bind(posts[0])
        .execute(&mut *gate)
        .await
        .unwrap();
    let other = async {
        let mut tx = pool.begin().await.unwrap();
        let held = una_content::hold_all(&mut tx, &posts).await;
        tx.commit().await.unwrap();
        held
    };
    let path = format!("/api/v1/groups/{club}");
    let closed = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let close = app.patch(&path, &ana.auth, json!({ "visibility": "closed" }));
        futures::join!(close, release).0
    };
    let (other, closed) = futures::join!(other, closed);
    closed.assert_ok();
    other.unwrap();
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE audience <> 'context'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(open, 0);
}

/// A group made closed while one of its items is edited: saving who sees the
/// item reads the group, so the group is changed after its items are held.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_closed_while_an_item_of_it_is_edited(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let posted = post(&app, &ana, &club, "Hello").await;
    posted.assert_status(StatusCode::CREATED);
    let id = posted.body["id"].as_str().unwrap();

    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content WHERE id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let edit = json!({ "title": "Again", "audience": "public" });
    let path = format!("/api/v1/posts/{id}");
    let group = format!("/api/v1/groups/{club}");
    let closed = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let close = app.patch(&group, &ana.auth, json!({ "visibility": "closed" }));
        futures::join!(close, release).0
    };
    let (edited, closed) = futures::join!(app.patch(&path, &ana.auth, edit), closed);
    edited.assert_ok();
    closed.assert_ok();
    let after = app.get(&path, &ana.auth).await;
    assert_eq!(after.assert_ok()["title"], "Again");
    assert_eq!(after.body["audience"], "context");
}

async fn comment(app: &TestApp, who: &Member, on: &str, parent: Option<&str>) -> String {
    let path = format!("/api/v1/content/{on}/comments");
    let body = json!({ "body": "hi", "parent_id": parent });
    let reply = app.post(&path, &who.auth, body).await;
    reply.assert_status(StatusCode::CREATED);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn delete_comment(app: &TestApp, who: &Member, id: &str) {
    let path = format!("/api/v1/comments/{id}");
    let gone = app.delete(&path, &who.auth).await;
    gone.assert_status(StatusCode::NO_CONTENT);
}

/// Closes `club` while `reply`, the last under a deleted comment on `post`,
/// is being deleted: held up at the post's counters, as by another comment,
/// until the group's change waits too.
async fn close_while_deleting(app: &TestApp, ana: &Member, club: &str, post: &str, reply: &str) {
    let pool = app.state().db().rw();
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE")
        .bind(post.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let path = format!("/api/v1/groups/{club}");
    let closed = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let close = app.patch(&path, &ana.auth, json!({ "visibility": "closed" }));
        futures::join!(close, release).0
    };
    let ((), closed) = futures::join!(delete_comment(app, ana, reply), closed);
    closed.assert_ok();
    let left: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE kind = 'comment'), count(*) FILTER (WHERE audience <> 'context')
         FROM content",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 0), "the comments are gone, the post is members'");
}

/// A group made closed while the last reply under a deleted comment is
/// deleted, which takes that comment along: both take the two in the order
/// of their ids.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_closed_while_a_thread_in_it_goes(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let posted = post(&app, &ana, &club, "Hello").await;
    let on = posted.body["id"].as_str().unwrap();
    let top = comment(&app, &ana, on, None).await;
    let reply = comment(&app, &ana, on, Some(&top)).await;
    delete_comment(&app, &ana, &top).await;
    close_while_deleting(&app, &ana, &club, on, &reply).await;
}

/// The same with a reply deleted before, whose row goes with the comment
/// above it, in a group closed once already: that comment is its members'
/// since then, so the group's change doesn't wait for it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_closed_again_while_a_thread_in_it_goes(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let posted = post(&app, &ana, &club, "Hello").await;
    let on = posted.body["id"].as_str().unwrap();
    let top = comment(&app, &ana, on, None).await;
    for visibility in ["closed", "public"] {
        let path = format!("/api/v1/groups/{club}");
        let change = json!({ "visibility": visibility });
        app.patch(&path, &ana.auth, change).await.assert_ok();
    }
    let before = comment(&app, &ana, on, Some(&top)).await;
    let reply = comment(&app, &ana, on, Some(&top)).await;
    delete_comment(&app, &ana, &before).await;
    delete_comment(&app, &ana, &top).await;
    close_while_deleting(&app, &ana, &club, on, &reply).await;
}

/// Waits until a statement waits for a row that some transaction other than
/// `conn`'s holds.
async fn blocked_by_another(conn: &mut sqlx::PgConnection) {
    for _ in 0..3_000 {
        let waits: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM pg_locks l
                 WHERE NOT l.granted AND cardinality(pg_blocking_pids(l.pid)) > 0
                   AND NOT pg_backend_pid() = ANY (pg_blocking_pids(l.pid))
                   AND l.pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database()))",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        if waits {
            return;
        }
        sqlx::query("SELECT pg_sleep(0.01)")
            .execute(&mut *conn)
            .await
            .unwrap();
    }
    panic!("a statement should be waiting for the other's row by now");
}

/// A group closed for the second time, so that the comment above two replies
/// is its members' already, while the replies go one after the other. The
/// first goes as the change waits for another post: it holds that reply's
/// row all the same once it comes to it, and then waits for the second's,
/// whose delete takes both.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_closed_again_while_the_replies_in_it_go(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let path = format!("/api/v1/groups/{club}");
    let posted = post(&app, &ana, &club, "Hello").await;
    let on = posted.body["id"].as_str().unwrap();
    let top = comment(&app, &ana, on, None).await;
    for visibility in ["closed", "public"] {
        let change = json!({ "visibility": visibility });
        app.patch(&path, &ana.auth, change).await.assert_ok();
    }
    let edited = post(&app, &ana, &club, "Edited").await;
    let edited: i64 = edited.body["id"].as_str().unwrap().parse().unwrap();
    let one = comment(&app, &ana, on, Some(&top)).await;
    let last = comment(&app, &ana, on, Some(&top)).await;
    delete_comment(&app, &ana, &top).await;

    let mut edit = pool.begin().await.unwrap();
    una_content::hold_all(&mut edit, &[edited]).await.unwrap();
    let deletes = async {
        blocked(&mut edit, 1).await;
        delete_comment(&app, &ana, &one).await;
        let mut counters = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE")
            .bind(on.parse::<i64>().unwrap())
            .execute(&mut *counters)
            .await
            .unwrap();
        let go_on = async {
            blocked(&mut counters, 2).await;
            edit.commit().await.unwrap();
            blocked_by_another(&mut counters).await;
            counters.commit().await.unwrap();
        };
        futures::join!(delete_comment(&app, &ana, &last), go_on);
    };
    let close = app.patch(&path, &ana.auth, json!({ "visibility": "closed" }));
    let (closed, ()) = futures::join!(close, deletes);
    closed.assert_ok();
}

/// A group is deleted, and what was posted in it, as the last live reply
/// under a deleted comment goes: the reply beside it that was deleted before
/// is newer, so the group's deletion comes to that one first and the delete
/// to it last.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_deleted_as_the_last_reply_in_a_thread_goes(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let posted = post(&app, &ana, &club, "Hello").await;
    let on = posted.body["id"].as_str().unwrap();
    let top = comment(&app, &ana, on, None).await;
    let last = comment(&app, &ana, on, Some(&top)).await;
    let before = comment(&app, &ana, on, Some(&top)).await;
    for id in [&before, &top] {
        delete_comment(&app, &ana, id).await;
    }
    app.kernel.run_pending().await.unwrap();

    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE")
        .bind(on.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let group_deleted = async {
        blocked(&mut gate, 1).await;
        app.delete(&format!("/api/v1/groups/{club}"), &ana.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(app.kernel.run_pending(), release).0
    };
    let ((), ran) = futures::join!(delete_comment(&app, &ana, &last), group_deleted);
    ran.unwrap();
    let failed: Vec<String> =
        sqlx::query_scalar("SELECT last_error FROM jobs WHERE last_error IS NOT NULL")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(failed.is_empty(), "{failed:?}");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// A comment is edited as the group it is in is closed, on a site with a
/// CDN: each holds the comment's shared row before it notes that the page
/// the comment is on is to be purged.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comment_edited_while_its_group_is_closed(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    let posted = post(&app, &ana, &club, "Hello").await;
    let on = posted.body["id"].as_str().unwrap();
    let said = comment(&app, &ana, on, None).await;
    app.kernel.run_pending().await.unwrap();
    for sql in [
        "UPDATE web_cdn SET enabled = true",
        "DELETE FROM web_purge_queue",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let mut gate = pool.begin().await.unwrap();
    let held = sqlx::query("SELECT 1 FROM groups WHERE id = $1 FOR UPDATE")
        .bind(club.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    assert_eq!(held.rows_affected(), 1);
    let edited = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let path = format!("/api/v1/comments/{said}");
        let edit = app.patch(&path, &ana.auth, json!({ "body": "Again" }));
        futures::join!(edit, release).0
    };
    let path = format!("/api/v1/groups/{club}");
    let close = app.patch(&path, &ana.auth, json!({ "visibility": "closed" }));
    let (closed, edited) = futures::join!(close, edited);
    closed.assert_ok();
    assert_eq!(edited.assert_ok()["body"], "Again");
    let queued: i64 = sqlx::query_scalar("SELECT count(*) FROM web_purge_queue WHERE tag = $1")
        .bind(format!("content:{on}"))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(queued, 1);
}
