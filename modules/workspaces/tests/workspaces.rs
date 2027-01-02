//! Making workspaces and who may do what in them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{
    accept, act_as, app, call, closed, enable, group, joined, link, owner, remove, roles, set_role,
    text,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_kernel::Job;
use una_testkit::{Auth, racing};
use una_workspaces::{CountUsage, PruneInvitations};

const MIB: i64 = 1 << 20;

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_has_one_workspace_until_it_lets_people_make_them(pool: PgPool) {
    let app = closed(&pool).await;
    let ana = app.member("ana").await;
    let config = call(
        &app,
        Method::GET,
        "/configuration/client",
        &Auth::None,
        None,
    )
    .await;
    assert_eq!(config.body["features"]["workspaces_enabled"], json!(false));
    let new = json!({ "name": "Acme", "display_name": "Ana" });
    let made = call(
        &app,
        Method::POST,
        "/workspaces",
        &ana.auth,
        Some(new.clone()),
    )
    .await;
    assert_eq!(
        (made.status, made.code()),
        (StatusCode::FORBIDDEN, Some("workspaces_off"))
    );
    let mine = call(&app, Method::GET, "/workspaces", &ana.auth, None).await;
    assert_eq!(mine.body, json!([]), "the site's own isn't one of them");
    let home = call(&app, Method::GET, "/workspaces/1", &ana.auth, None).await;
    assert_eq!(home.status, StatusCode::NOT_FOUND);
    for path in ["/workspaces/1/members", "/workspaces/1/usage"] {
        let reply = call(&app, Method::GET, path, &ana.auth, None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }

    enable(&app, true).await;
    let config = call(
        &app,
        Method::GET,
        "/configuration/client",
        &Auth::None,
        None,
    )
    .await;
    assert_eq!(config.body["features"]["workspaces_enabled"], json!(true));
    let made = call(
        &app,
        Method::POST,
        "/workspaces",
        &Auth::None,
        Some(new.clone()),
    )
    .await;
    assert_eq!(made.status, StatusCode::UNAUTHORIZED);
    let made = call(&app, Method::POST, "/workspaces", &ana.auth, Some(new)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(text(&made.body, "slug"), "acme");
    assert_eq!(text(&made.body, "role"), "owner");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_acts_in_one_workspace_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let second = json!({ "name": "Acme, Inc.", "display_name": "Ana of Acme" });
    let second = call(
        &app,
        Method::POST,
        "/workspaces",
        &ana.member.auth,
        Some(second),
    )
    .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.body);
    assert_eq!(text(&second.body, "slug"), "acme-inc");
    let (id, profile) = (text(&second.body, "id"), text(&second.body, "profile_id"));

    // The session acts where it did, and reaches only that.
    let first = format!("/workspaces/{}", ana.workspace);
    let second = format!("/workspaces/{id}");
    let status = async |path: &str| {
        call(&app, Method::GET, path, &ana.member.auth, None)
            .await
            .status
    };
    assert_eq!(status(&first).await, StatusCode::OK);
    assert_eq!(status(&second).await, StatusCode::NOT_FOUND);
    assert_eq!(
        act_as(&app, &ana.member, &profile).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(status(&first).await, StatusCode::NOT_FOUND);
    assert_eq!(status(&second).await, StatusCode::OK);
    assert_eq!(status(&format!("{second}/members")).await, StatusCode::OK);
    assert_eq!(
        status(&format!("{first}/members")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        roles(&app, &ana.member, &id).await,
        [("Ana of Acme".to_owned(), "owner".to_owned())]
    );
    let mine = call(&app, Method::GET, "/workspaces", &ana.member.auth, None).await;
    assert_eq!(
        mine.body.as_array().unwrap().len(),
        2,
        "both, wherever one acts"
    );
    let bob = owner(&app, "bob").await;
    let theirs = call(&app, Method::GET, &second, &bob.member.auth, None).await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_name_and_its_address(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let make = async |body: Value| {
        call(
            &app,
            Method::POST,
            "/workspaces",
            &ana.member.auth,
            Some(body),
        )
        .await
    };
    let first = make(json!({ "name": "Acme", "slug": "ACME", "display_name": "A" })).await;
    assert_eq!(text(&first.body, "slug"), "acme");
    let taken = make(json!({ "name": "Other", "slug": "acme", "display_name": "A" })).await;
    assert_eq!(
        (taken.status, taken.code()),
        (StatusCode::CONFLICT, Some("slug_taken"))
    );
    let same = make(json!({ "name": "Acme", "display_name": "A" })).await;
    assert!(
        text(&same.body, "slug").starts_with("acme-"),
        "{}",
        same.body
    );
    let cyrillic = make(json!({ "name": "Кафе", "display_name": "A" })).await;
    assert!(
        text(&cyrillic.body, "slug").starts_with("w-"),
        "{}",
        cyrillic.body
    );
    let bad = make(json!({ "name": " ", "slug": "api", "display_name": "" })).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.body["errors"].as_array().unwrap().len(), 3);

    let path = format!("/workspaces/{}", ana.workspace);
    let rename =
        async |body: Value| call(&app, Method::PATCH, &path, &ana.member.auth, Some(body)).await;
    let renamed = rename(json!({ "name": "Ana & co", "slug": "ana-co" })).await;
    assert_eq!(
        (text(&renamed.body, "name"), text(&renamed.body, "slug")),
        ("Ana & co".into(), "ana-co".into())
    );
    let taken = rename(json!({ "slug": "acme" })).await;
    assert_eq!(taken.code(), Some("slug_taken"));
    let bad = rename(json!({ "slug": "www" })).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_signs_up_gets_a_workspace_of_their_own(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let bob = owner(&app, "bob").await;
    assert_ne!(ana.workspace, bob.workspace);
    let seen = call(
        &app,
        Method::GET,
        &format!("/profiles/{}", ana.member.profile_id),
        &bob.member.auth,
        None,
    )
    .await;
    assert_eq!(seen.status, StatusCode::NOT_FOUND);
    // One profile each there, and none among the site's own people.
    let another = json!({ "kind": "person", "display_name": "Another" });
    let another = call(
        &app,
        Method::POST,
        "/profiles",
        &ana.member.auth,
        Some(another),
    )
    .await;
    assert_eq!(
        (another.status, another.code()),
        (StatusCode::CONFLICT, Some("one_profile"))
    );
    let invite = json!({ "email": "eve@example.com" });
    let invite = call(
        &app,
        Method::POST,
        "/invites",
        &ana.member.auth,
        Some(invite),
    )
    .await;
    assert_eq!(
        (invite.status, invite.code()),
        (StatusCode::FORBIDDEN, Some("home_only"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_say_who_runs_whom(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let admin = joined(&app, &ana, "admin", "admin", &[]).await;
    let other = joined(&app, &ana, "other", "admin", &[]).await;
    let member = joined(&app, &ana, "member", "member", &[]).await;
    let peer = joined(&app, &ana, "peer", "member", &[]).await;
    let outsider = owner(&app, "outsider").await.member;
    let w = ana.workspace.as_str();

    let denied = async |by, of, role| set_role(&app, by, w, of, role).await.status;
    assert_eq!(denied(&member, &peer, "guest").await, StatusCode::FORBIDDEN);
    assert_eq!(
        denied(&member, &member, "admin").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(denied(&admin, &admin, "owner").await, StatusCode::FORBIDDEN);
    assert_eq!(
        denied(&admin, &other, "member").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        denied(&admin, &ana.member, "member").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(denied(&admin, &peer, "admin").await, StatusCode::FORBIDDEN);
    assert_eq!(
        denied(&outsider, &peer, "guest").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        denied(&ana.member, &outsider, "guest").await,
        StatusCode::NOT_FOUND
    );
    for (by, who) in [(&member, &peer), (&admin, &other), (&admin, &ana.member)] {
        assert_eq!(remove(&app, by, w, who).await.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(
        remove(&app, &outsider, w, &peer).await.status,
        StatusCode::NOT_FOUND
    );

    // Running it is theirs who run it.
    for (method, path, body) in [
        (Method::PATCH, "", Some(json!({ "name": "Mine" }))),
        (
            Method::POST,
            "/invitations",
            Some(json!({ "role": "member" })),
        ),
        (Method::GET, "/invitations", None),
        (Method::GET, "/usage", None),
    ] {
        let path = format!("/workspaces/{w}{path}");
        let by = async |who: &Auth| {
            call(&app, method.clone(), &path, who, body.clone())
                .await
                .status
        };
        assert_eq!(by(&member.auth).await, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(by(&outsider.auth).await, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(by(&Auth::None).await, StatusCode::UNAUTHORIZED, "{path}");
        assert!(by(&admin.auth).await.is_success(), "{path}");
    }
    let path = format!("/workspaces/{w}/invitations");
    for role in ["owner", "admin"] {
        let body = Some(json!({ "role": role }));
        let asked = call(&app, Method::POST, &path, &admin.auth, body).await;
        assert_eq!(asked.status, StatusCode::FORBIDDEN, "{role}");
    }

    // What each may do.
    let ok = StatusCode::NO_CONTENT;
    assert_eq!(denied(&ana.member, &other, "member").await, ok);
    assert_eq!(denied(&ana.member, &peer, "owner").await, ok);
    assert_eq!(denied(&peer, &ana.member, "member").await, ok);
    assert_eq!(remove(&app, &admin, w, &other).await.status, ok);
    let now = roles(&app, &member, w).await;
    let now: Vec<_> = now.iter().map(|(n, r)| (n.as_str(), r.as_str())).collect();
    assert_eq!(
        now,
        [
            ("admin", "admin"),
            ("ana", "member"),
            ("member", "member"),
            ("peer", "owner")
        ]
    );
    // And it holds from the next request on.
    let path = format!("/workspaces/{w}/usage");
    let usage = call(&app, Method::GET, &path, &ana.member.auth, None).await;
    assert_eq!(usage.status, StatusCode::FORBIDDEN);

    let logged: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT action FROM admin_audit WHERE action LIKE 'workspace.%' ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for action in [
        "workspace.invite",
        "workspace.join",
        "workspace.remove",
        "workspace.role",
        "workspace.update",
    ] {
        assert!(logged.iter().any(|a| a == action), "{action}: {logged:?}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_workspace_keeps_an_owner(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = owner(&app, "ana").await;
    let w = ana.workspace.as_str();
    let alone = set_role(&app, &ana.member, w, &ana.member, "member").await;
    assert_eq!(alone.code(), Some("last_owner"));
    let bob = joined(&app, &ana, "bob", "member", &[]).await;
    for refused in [
        set_role(&app, &ana.member, w, &ana.member, "admin").await,
        remove(&app, &ana.member, w, &ana.member).await,
    ] {
        assert_eq!(
            (refused.status, refused.code()),
            (StatusCode::CONFLICT, Some("last_owner"))
        );
    }
    let gone = call(
        &app,
        Method::DELETE,
        &format!("/profiles/{}", ana.member.profile_id),
        &ana.member.auth,
        None,
    )
    .await;
    assert!(!gone.status.is_success(), "{}", gone.body);

    // Two owners who step down at once: one of them stays.
    set_role(&app, &ana.member, w, &bob, "owner")
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let (one, two) = tokio::join!(
        set_role(&app, &ana.member, w, &ana.member, "member"),
        set_role(&app, &bob, w, &bob, "member"),
    );
    let mut statuses = [one.status, two.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::NO_CONTENT, StatusCode::CONFLICT]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_owners_workspace_passes_on(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let member = joined(&app, &ana, "member", "member", &[]).await;
    joined(&app, &ana, "admin", "admin", &[]).await;
    let pending = link(&app, &ana, "member", &[]).await;
    let body = json!({ "current_password": "a long passphrase" });
    let gone = call(
        &app,
        Method::POST,
        "/me/delete",
        &ana.member.auth,
        Some(body),
    )
    .await;
    assert!(gone.status.is_success(), "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    assert_eq!(
        roles(&app, &member, &ana.workspace).await,
        [
            ("admin".to_owned(), "owner".to_owned()),
            ("member".to_owned(), "member".to_owned())
        ]
    );
    let late = common::sign_up(&app, "late", &pending).await;
    assert_eq!(late.code(), Some("invitation_ended"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn leaving_ends_it_and_coming_back_resumes(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let w = ana.workspace.as_str();
    // Bob has his own, and joins ana's.
    let bob = owner(&app, "bob").await;
    let code = link(&app, &ana, "member", &[]).await;
    let there = accept(&app, &bob.member, &code).await;
    assert_eq!(there.status, StatusCode::OK, "{}", there.body);
    let profile = text(&there.body, "profile_id");
    assert_eq!(
        act_as(&app, &bob.member, &profile).await,
        StatusCode::NO_CONTENT
    );
    let bob_there = una_testkit::Member {
        profile_id: serde_json::from_value(there.body["profile_id"].clone()).unwrap(),
        auth: bob.member.auth.clone(),
        account_id: bob.member.account_id,
    };

    let owned = group(
        &app,
        &bob_there,
        json!({ "display_name": "Owned", "join_policy": "open" }),
    )
    .await;
    let refused = remove(&app, &bob_there, w, &bob_there).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::CONFLICT, Some("owns_groups"))
    );
    let joining = format!("/groups/{owned}/membership");
    let ana_in = call(
        &app,
        Method::POST,
        &joining,
        &ana.member.auth,
        Some(json!({})),
    )
    .await;
    assert!(ana_in.status.is_success(), "{}", ana_in.body);

    // Taken out, his group is ana's, and he acts in his own again.
    let gone = remove(&app, &ana.member, w, &bob_there).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.sync().await;
    let owner: String = sqlx::query_scalar(
        "SELECT role::text FROM group_members WHERE group_id = $1 AND profile_id = $2",
    )
    .bind(owned.parse::<i64>().unwrap())
    .bind(ana.member.profile_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owner, "owner");
    let members: i64 = sqlx::query_scalar("SELECT count(*) FROM group_members WHERE group_id = $1")
        .bind(owned.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(members, 1);
    let path = format!("/workspaces/{w}");
    let seen = call(&app, Method::GET, &path, &bob.member.auth, None).await;
    assert_eq!(seen.status, StatusCode::NOT_FOUND);
    assert_eq!(
        act_as(&app, &bob.member, &profile).await,
        StatusCode::NOT_FOUND
    );
    let mine = call(&app, Method::GET, "/workspaces", &bob.member.auth, None).await;
    let left: Vec<_> = mine
        .body
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["left"] == json!(true))
        .map(|w| text(w, "profile_id"))
        .collect();
    assert_eq!(left, std::slice::from_ref(&profile));
    assert_eq!(roles(&app, &ana.member, w).await.len(), 1);

    // Asked back, he has the profile he had.
    let code = link(&app, &ana, "admin", &[]).await;
    let back = accept(&app, &bob.member, &code).await;
    assert_eq!(text(&back.body, "profile_id"), profile);
    assert_eq!(text(&back.body, "role"), "admin");
    let again = link(&app, &ana, "member", &[]).await;
    let again = accept(&app, &bob.member, &again).await;
    assert_eq!(
        (again.status, again.code()),
        (StatusCode::CONFLICT, Some("already_member"))
    );

    // He may leave himself too, and may then delete what is left of him.
    assert_eq!(
        act_as(&app, &bob.member, &profile).await,
        StatusCode::NO_CONTENT
    );
    remove(&app, &bob_there, w, &bob_there)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.confirm(&bob.member).await;
    let path = format!("/profiles/{profile}");
    let gone = call(&app, Method::DELETE, &path, &bob.member.auth, None).await;
    assert!(gone.status.is_success(), "{} {}", gone.status, gone.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_suspension_and_a_ban_outlast_leaving(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let room = group(
        &app,
        &ana.member,
        json!({ "display_name": "Room", "join_policy": "open" }),
    )
    .await;
    let bob = joined(&app, &ana, "bob", "member", &[&room]).await;
    sqlx::query("UPDATE group_members SET status = 'banned' WHERE profile_id = $1")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    remove(&app, &ana.member, &ana.workspace, &bob)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    let code = link(&app, &ana, "member", &[&room]).await;
    let back = accept(&app, &bob, &code).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.body);
    let (status, member): (String, String) = sqlx::query_as(
        "SELECT p.status::text, m.status::text FROM profiles p
         JOIN group_members m ON m.profile_id = p.id WHERE p.id = $1",
    )
    .bind(bob.profile_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((status.as_str(), member.as_str()), ("suspended", "banned"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_workspace_uses_is_counted(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let bob = owner(&app, "bob").await;
    let eve = joined(&app, &ana, "eve", "member", &[]).await;
    let path = format!("/workspaces/{}/usage", ana.workspace);
    let usage = async || {
        let used = call(&app, Method::GET, &path, &ana.member.auth, None).await;
        assert_eq!(used.status, StatusCode::OK, "{}", used.body);
        used.body
    };
    app.post_by(&ana.member).create().await;
    app.post_by(&eve).create().await;
    app.post_by(&bob.member).create().await;
    sqlx::query(
        "INSERT INTO media (id, account_id, owner_id, kind, mime, size, storage_key, state)
         VALUES (1, $1, $2, 'image', 'image/png', $3, 'k', 'ready')",
    )
    .bind(eve.account_id.get())
    .bind(eve.profile_id.get())
    .bind(3 * MIB)
    .execute(&pool)
    .await
    .unwrap();
    let before = usage().await;
    assert_eq!(
        (
            &before["items"],
            &before["members"],
            &before["guests"],
            &before["storage_bytes"]
        ),
        (&json!(2), &json!(2), &json!(0), &json!(3 * MIB))
    );
    // The second run finds nothing left to add.
    for _ in 0..2 {
        CountUsage.run(app.state().clone()).await.unwrap();
    }
    assert_eq!(usage().await, before, "the same once added up");
    sqlx::query("DELETE FROM media WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(usage().await["storage_bytes"], json!(0));

    let month = format!("{path}?month=2020-02-10");
    let old = call(&app, Method::GET, &month, &ana.member.auth, None).await;
    assert_eq!(text(&old.body, "month"), "2020-02-01");
    assert_eq!(old.body["items"], json!(0));
    let bad = format!("{path}?month=%2B99999-01-01");
    let bad = call(&app, Method::GET, &bad, &ana.member.auth, None).await;
    assert!(bad.status.is_client_error(), "{}", bad.status);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_invitations_are_deleted(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    for days in [89, 91] {
        link(&app, &ana, "member", &[]).await;
        sqlx::query(
            "UPDATE workspace_invitations SET expires_at = now() - make_interval(days => $1)
             WHERE expires_at > now()",
        )
        .bind(days)
        .execute(&pool)
        .await
        .unwrap();
    }
    PruneInvitations.run(app.state().clone()).await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM workspace_invitations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}
