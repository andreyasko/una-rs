//! Blocks between profiles: who may block whom, the list of one's blocks
//! and its bound, and what each side of a block gets of the other's
//! profile, its connections and the lists it is in.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, Reply, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![Arc::new(una_graph::GraphModule)]).await
}

async fn block(app: &TestApp, who: &Member, whom: &str) -> Reply {
    app.post(
        &format!("/api/v1/profiles/{whom}/block"),
        &who.auth,
        json!({}),
    )
    .await
}

async fn blocks_of(app: &TestApp, who: &Member, query: &str) -> Value {
    let reply = app
        .get(&format!("/api/v1/me/blocks{query}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

fn handles(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["profile"]["handle"].as_str().unwrap())
        .collect()
}

/// A profile can't block itself, another profile of its account, a
/// moderator or an admin, nor a group; a guest can't block at all.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn some_profiles_cant_be_blocked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moderator, admin) = (
        app.member("ana").await,
        app.member("mod").await,
        app.member("boss").await,
    );
    app.grant(&moderator, "moderator").await;
    app.grant(&admin, "admin").await;

    let me = block(&app, &ana, &ana.profile_id.to_string()).await;
    assert_eq!(me.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", me.body);
    assert_eq!(me.body["errors"][0]["code"], "self", "{}", me.body);

    let org = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Boats", "handle": "boats" }),
        )
        .await;
    assert_eq!(org.status, StatusCode::CREATED, "{}", org.body);
    let own = block(&app, &ana, org.body["id"].as_str().unwrap()).await;
    assert_eq!(own.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", own.body);
    assert_eq!(own.body["errors"][0]["code"], "own_profile", "{}", own.body);

    for staff in [&moderator, &admin] {
        let reply = block(&app, &ana, &staff.profile_id.to_string()).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("staff_profile")),
            "{}",
            reply.body
        );
    }
    let nobody = block(&app, &ana, "1").await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);

    let guest = app
        .post(
            &format!("/api/v1/profiles/{}/block", moderator.profile_id),
            &Auth::None,
            json!({}),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    assert_eq!(blocks_of(&app, &ana, "").await["items"], json!([]));
}

/// Suspending a moderator's account, or only its profile, leaves it
/// exempt from blocks: the roles granted to the account count apart from
/// the standing, which holds no permission while suspended.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn suspended_staff_cant_be_blocked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, by_account, by_profile) = (
        app.member("ana").await,
        app.member("mod1").await,
        app.member("mod2").await,
    );
    app.grant(&by_account, "moderator").await;
    app.grant(&by_profile, "moderator").await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(by_account.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(by_profile.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    for staff in [&by_account, &by_profile] {
        let reply = block(&app, &ana, &staff.profile_id.to_string()).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("staff_profile")),
            "{}",
            reply.body
        );
    }
    // A suspended member is no staff and may be blocked.
    let member = app.member("cyd").await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(member.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let reply = block(&app, &ana, &member.profile_id.to_string()).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}

/// A site decides who is exempt. Both askings count: a site that exempts
/// members exempts a suspended one too (its account's roles are asked
/// with `member`), and one that exempts profiles under review exempts a
/// pending profile, which only its standing holds.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_decides_who_is_exempt(pool: PgPool) {
    let app = app(&pool).await;
    let acl = app.state().ext::<una_acl::Acl>();
    let (ana, active, suspended, pending) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    let exempt = una_acl::Grant {
        allowed: true,
        quota: None,
    };
    acl.set_grant(
        app.state().db(),
        "member",
        "graph.block_exempt",
        Some(exempt),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(suspended.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    for member in [&active, &suspended] {
        let reply = block(&app, &ana, &member.profile_id.to_string()).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("staff_profile")),
            "{}",
            reply.body
        );
    }

    acl.set_grant(app.state().db(), "member", "graph.block_exempt", None)
        .await
        .unwrap();
    acl.set_grant(
        app.state().db(),
        "pending",
        "graph.block_exempt",
        Some(exempt),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE profiles SET status = 'pending' WHERE id = $1")
        .bind(pending.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let reply = block(&app, &ana, &pending.profile_id.to_string()).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("staff_profile")),
        "{}",
        reply.body
    );
    // Members are no longer exempt.
    let reply = block(&app, &ana, &active.profile_id.to_string()).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}

/// `GET /me/blocks` pages the acting profile's blocks, newest first, with
/// when; an account blocks `graph.max_blocks` profiles at most, its
/// profiles together, and blocking again is no new block.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_are_listed_and_bounded(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.state()
        .settings()
        .update(app.state().db(), una_graph::GraphSettings { max_blocks: 3 })
        .await
        .unwrap();
    let mut others = Vec::new();
    for name in ["bob", "cyd", "dan", "eve"] {
        others.push(app.member(name).await);
    }
    for other in &others[..2] {
        let reply = block(&app, &ana, &other.profile_id.to_string()).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    // Again: no new block, nothing counted twice.
    let again = block(&app, &ana, &others[0].profile_id.to_string()).await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);

    // Another profile of the account counts toward the same bound.
    let org = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Boats", "handle": "boats" }),
        )
        .await;
    let org_id = org.body["id"].as_str().unwrap().to_owned();
    let switched = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": org_id }),
        )
        .await;
    assert!(switched.status.is_success(), "{}", switched.body);
    let as_org = block(&app, &ana, &others[2].profile_id.to_string()).await;
    assert_eq!(as_org.status, StatusCode::NO_CONTENT, "{}", as_org.body);
    // A block is the acting profile's: the organization lists its own.
    assert_eq!(handles(&blocks_of(&app, &ana, "").await), ["dan"]);

    let over = block(&app, &ana, &others[3].profile_id.to_string()).await;
    assert_eq!(
        (over.status, over.code()),
        (StatusCode::CONFLICT, Some("block_limit")),
        "{}",
        over.body
    );
    // Unblocking makes room.
    let lifted = app
        .delete(
            &format!("/api/v1/profiles/{}/block", others[2].profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(lifted.status, StatusCode::NO_CONTENT);
    assert_eq!(
        block(&app, &ana, &others[3].profile_id.to_string())
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    let back = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": ana.profile_id }),
        )
        .await;
    assert!(back.status.is_success(), "{}", back.body);
    let first = blocks_of(&app, &ana, "?limit=1").await;
    assert_eq!(handles(&first), ["cyd"]);
    assert!(first["items"][0]["since"].is_string());
    let cursor = first["next_cursor"].as_str().unwrap();
    let rest = blocks_of(&app, &ana, &format!("?limit=1&cursor={cursor}")).await;
    assert_eq!(handles(&rest), ["bob"]);
    assert!(rest["next_cursor"].is_null());

    // Nobody else sees them.
    assert_eq!(blocks_of(&app, &others[0], "").await["items"], json!([]));
    assert_eq!(
        app.get("/api/v1/me/blocks", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Bob blocks ana. Each sees the other as a private profile: restricted,
/// counts 0, lists `403 profile_restricted`, and nothing says who blocks
/// whom. Ana's ways to reach bob are `404`, as for a profile that isn't
/// there; bob is told `blocked`. Each may block the other. Staff and
/// guests see both as before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn each_side_gets_what_it_may_know(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, staff) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("staff").await,
    );
    app.grant(&staff, "moderator").await;
    for who in [&ana, &bob] {
        let about = app
            .patch(
                &format!("/api/v1/profiles/{}", who.profile_id),
                &who.auth,
                json!({ "about": "Hello." }),
            )
            .await;
        assert_eq!(about.status, StatusCode::OK, "{}", about.body);
    }
    let reply = block(&app, &bob, &ana.profile_id.to_string()).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);

    // The one blocked: a private profile, no word of a block.
    let bob_at = |rest: &str| format!("/api/v1/profiles/{}{rest}", bob.profile_id);
    for uri in [bob_at(""), "/api/v1/profiles/by-handle/bob".to_owned()] {
        let reply = app.get(&uri, &ana.auth).await;
        assert_eq!(reply.status, StatusCode::OK, "{uri}");
        assert_eq!(
            (&reply.body["restricted"], &reply.body["about"]),
            (&json!(true), &json!("")),
            "{uri}: {}",
            reply.body
        );
    }
    let ties = app.get(&bob_at("/connections"), &ana.auth).await.body;
    assert_eq!(
        (
            &ties["followers"],
            &ties["can_contact"],
            &ties["viewer"]["blocking"]
        ),
        (&json!(0), &json!(false), &json!(false)),
        "{ties}"
    );
    assert!(!ties.to_string().contains("block\""), "{ties}");
    for list in ["followers", "following", "friends"] {
        let reply = app.get(&bob_at(&format!("/{list}")), &ana.auth).await;
        assert_eq!(reply.code(), Some("profile_restricted"), "{list}");
    }
    for action in ["follow", "friend", "mute"] {
        let reply = app
            .post(&bob_at(&format!("/{action}")), &ana.auth, json!({}))
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::NOT_FOUND, Some("not_found")),
            "{action}: {}",
            reply.body
        );
    }

    // The one who blocks.
    let ana_at = |rest: &str| format!("/api/v1/profiles/{}{rest}", ana.profile_id);
    let seen = app.get(&ana_at(""), &bob.auth).await;
    assert_eq!(seen.status, StatusCode::OK);
    assert_eq!(
        (&seen.body["restricted"], &seen.body["about"]),
        (&json!(true), &json!("")),
        "{}",
        seen.body
    );
    let ties = app.get(&ana_at("/connections"), &bob.auth).await.body;
    assert_eq!(ties["viewer"]["blocking"], true, "{ties}");
    assert_eq!(ties["can_contact"], false, "{ties}");
    assert!(ties["viewer"].get("blocked_by").is_none());
    for list in ["followers", "following", "friends"] {
        let reply = app.get(&ana_at(&format!("/{list}")), &bob.auth).await;
        assert_eq!(reply.code(), Some("profile_restricted"), "{list}");
    }
    for action in ["follow", "friend"] {
        let reply = app
            .post(&ana_at(&format!("/{action}")), &bob.auth, json!({}))
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("blocked")),
            "{action}"
        );
    }
    // Muting someone one blocks is allowed, if idle.
    assert_eq!(
        app.post(&ana_at("/mute"), &bob.auth, json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    // Neither one is the business of anyone else.
    for auth in [&Auth::None, &staff.auth] {
        for uri in [ana_at(""), bob_at("")] {
            let reply = app.get(&uri, auth).await;
            assert_eq!(reply.status, StatusCode::OK, "{uri}");
            assert_eq!(reply.body["restricted"], false, "{uri}");
            assert_eq!(reply.body["about"], "Hello.", "{uri}");
        }
    }
    // Staff see through: bob's lists as ever.
    let lists = app.get(&bob_at("/followers"), &staff.auth).await;
    assert_eq!(lists.status, StatusCode::OK);

    // Ana may block bob back; each block stands alone.
    let back = block(&app, &ana, &bob.profile_id.to_string()).await;
    assert_eq!(back.status, StatusCode::NO_CONTENT, "{}", back.body);
    app.delete(&ana_at("/block"), &bob.auth).await;
    let still = app.get(&bob_at(""), &ana.auth).await;
    assert_eq!(still.body["restricted"], true, "ana's own block holds");
    let reply = app.post(&ana_at("/follow"), &bob.auth, json!({})).await;
    assert_eq!(
        reply.status,
        StatusCode::NOT_FOUND,
        "bob is ana's blocked now"
    );
}

/// Lists of anyone's connections leave out the profiles the viewer
/// blocks or is blocked by, for that viewer alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn connection_lists_leave_out_profiles_across_a_block(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, staff) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("staff").await,
    );
    app.grant(&staff, "moderator").await;
    for who in [&ana, &bob] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/follow", cyd.profile_id),
                &who.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }
    block(&app, &bob, &ana.profile_id.to_string()).await;
    let followers = |who: Auth| {
        let app = &app;
        let uri = format!("/api/v1/profiles/{}/followers", cyd.profile_id);
        async move {
            let mut seen: Vec<String> = handles(&app.get(&uri, &who).await.body)
                .into_iter()
                .map(str::to_owned)
                .collect();
            seen.sort();
            seen
        }
    };
    assert_eq!(followers(ana.auth.clone()).await, ["ana"]);
    assert_eq!(followers(bob.auth.clone()).await, ["bob"]);
    for who in [Auth::None, cyd.auth.clone(), staff.auth.clone()] {
        assert_eq!(followers(who).await, ["ana", "bob"]);
    }
}

/// A block stays through a rename and while a profile is suspended, and
/// goes with either profile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_block_lasts_as_long_as_both_profiles(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    block(&app, &ana, &bob.profile_id.to_string()).await;
    block(&app, &ana, &cyd.profile_id.to_string()).await;
    let renamed = app
        .patch(
            &format!("/api/v1/profiles/{}", bob.profile_id),
            &bob.auth,
            json!({ "display_name": "Robert", "handle": "robert" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(cyd.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let mut listed = handles(&blocks_of(&app, &ana, "").await)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    listed.sort();
    assert_eq!(listed, ["cyd", "robert"]);
    let still = app
        .post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(
        still.status,
        StatusCode::NOT_FOUND,
        "the renamed bob is still blocked"
    );

    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM blocks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}

/// A block withdraws friend requests between the two, either way, and
/// tells no one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_block_withdraws_friend_requests_either_way(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    for (from, to) in [(&bob, &ana), (&ana, &cyd)] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/friend", to.profile_id),
                &from.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.body["status"], "requested", "{}", reply.body);
    }
    for whom in [&bob, &cyd] {
        let reply = block(&app, &ana, &whom.profile_id.to_string()).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }
    for who in [&ana, &cyd] {
        let waiting = app.get("/api/v1/me/friend-requests", &who.auth).await;
        assert_eq!(waiting.body["items"], json!([]), "{}", waiting.body);
    }
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM friend_requests")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
