#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(pool, vec![Arc::new(una_admin::AdminModule)]).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_need_two_factor_by_default(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let member = app.member("bob").await;
    let denied = app.get("/api/v1/admin/settings", &member.auth).await;
    assert_eq!(
        (denied.status, denied.code()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    let no_2fa = app.get("/api/v1/admin/settings", &boss.auth).await;
    assert_eq!(
        (no_2fa.status, no_2fa.code()),
        (StatusCode::FORBIDDEN, Some("two_factor_required"))
    );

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
    assert_eq!(
        app.get("/api/v1/admin/settings", &boss.auth).await.status,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn settings_come_with_schemas_and_are_validated(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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

    let groups = app.get("/api/v1/admin/settings", &boss.auth).await.body;
    let identity = groups
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["key"] == "identity")
        .unwrap();
    assert_eq!(identity["module"], "identity");
    assert_eq!(identity["value"]["session_days"], 30);
    assert_eq!(
        identity["schema"]["properties"]["session_days"]["type"],
        "integer"
    );

    let updated = app
        .put(
            "/api/v1/admin/settings/identity",
            &boss.auth,
            json!({ "session_days": 7 }),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(
        (
            updated.body["value"]["session_days"].as_i64(),
            updated.body["value"]["allow_registration"].as_bool()
        ),
        (Some(7), Some(true))
    );
    let invalid = app
        .put(
            "/api/v1/admin/settings/identity",
            &boss.auth,
            json!({ "session_days": 0 }),
        )
        .await;
    assert_eq!(
        (invalid.status, invalid.body["errors"][0]["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("session_days"))
    );
    let malformed = app
        .put(
            "/api/v1/admin/settings/identity",
            &boss.auth,
            json!({ "session_days": "a week" }),
        )
        .await;
    assert_eq!(malformed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        app.put("/api/v1/admin/settings/nope", &boss.auth, json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        ["settings.update"],
        "only successful changes are logged"
    );
    assert_eq!(audit["items"][0]["details"]["value"]["session_days"], 7);
}

/// Every open page asks again when settings change, and only then.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn settings_saved_as_they_were_tell_no_pages(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool)
        .await
        .unwrap();
    listener.listen("una_realtime").await.unwrap();
    // The first one stored, the same again, and another; then one the row
    // already has, by hand, while the server answers with the one before.
    for days in [30, 30, 7, 7, 14] {
        if days == 14 {
            // The word of the save before has to be read by now: read after
            // the change by hand, it would bring that one too.
            app.sync().await;
            let by_hand = "UPDATE settings SET value = value || '{\"session_days\": 14}'
                           WHERE key = 'identity'";
            sqlx::query(by_hand).execute(&pool).await.unwrap();
        }
        let saved = app
            .put(
                "/api/v1/admin/settings/identity",
                &boss.auth,
                json!({ "session_days": days }),
            )
            .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
        sqlx::query("SELECT pg_notify('una_realtime', '{\"type\": \"saved\"}')")
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut heard = Vec::new();
    while heard.iter().filter(|kind| *kind == "saved").count() < 5 {
        let sent = tokio::time::timeout(std::time::Duration::from_secs(5), listener.recv())
            .await
            .expect("a save wasn't followed by its mark")
            .unwrap();
        let sent: serde_json::Value = serde_json::from_str(sent.payload()).unwrap();
        heard.push(sent["type"].as_str().unwrap().to_owned());
    }
    assert_eq!(
        heard,
        [
            "config.changed",
            "saved",
            "saved",
            "config.changed",
            "saved",
            "saved",
            "config.changed",
            "saved"
        ]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn modules_and_permissions(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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

    let modules = app.get("/api/v1/admin/modules", &boss.auth).await.body;
    assert!(
        modules
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["name"] == "identity" && m["core"] == true)
    );
    let core = app
        .put(
            "/api/v1/admin/modules/identity",
            &boss.auth,
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(
        (core.status, core.code()),
        (StatusCode::CONFLICT, Some("required_by"))
    );

    let permissions = app.get("/api/v1/admin/permissions", &boss.auth).await.body;
    let create = permissions
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == "identity.profiles.create")
        .unwrap();
    assert_eq!(create["module"], "identity");
    assert!(
        create["default_roles"]
            .as_array()
            .unwrap()
            .contains(&json!("member"))
    );

    let uri = "/api/v1/admin/roles/member/permissions/identity.profiles.create";
    assert_eq!(
        app.put(uri, &boss.auth, json!({ "allowed": false }))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let member = app.member("bob").await;
    let blocked = app
        .post(
            "/api/v1/profiles",
            &member.auth,
            json!({ "kind": "organization", "display_name": "Org" }),
        )
        .await;
    assert_eq!(blocked.code(), Some("permission_denied"));
    let listed = app.get("/api/v1/admin/permissions", &boss.auth).await.body;
    let create = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == "identity.profiles.create")
        .unwrap();
    assert_eq!(create["overrides"]["member"]["allowed"], false);

    assert_eq!(
        app.delete(uri, &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let allowed = app
        .post(
            "/api/v1/profiles",
            &member.auth,
            json!({ "kind": "organization", "display_name": "Org" }),
        )
        .await;
    assert_eq!(allowed.status, StatusCode::CREATED);
    let bad = app
        .put(
            "/api/v1/admin/roles/nobody/permissions/identity.profiles.create",
            &boss.auth,
            json!({ "allowed": true }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn changes_need_a_recent_confirmation(pool: PgPool) {
    let (app, _) = app(&pool).await;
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
    let ana = app.member("ana").await;
    app.grant(&ana, "admin").await;
    app.grant_studio(&ana, "owner").await;
    // Reading needs no confirmation; changing does.
    assert_eq!(
        app.get("/api/v1/admin/settings", &ana.auth).await.status,
        StatusCode::OK
    );
    let change = || {
        app.put(
            "/api/v1/admin/modules/posts",
            &ana.auth,
            json!({ "enabled": true }),
        )
    };
    assert_eq!(change().await.code(), Some("confirmation_required"));
    let wrong = app
        .post(
            "/api/v1/me/confirm",
            &ana.auth,
            json!({ "password": "not it" }),
        )
        .await;
    assert_eq!(wrong.code(), Some("invalid_credentials"));
    assert_eq!(change().await.code(), Some("confirmation_required"));
    let confirmed = app
        .post(
            "/api/v1/me/confirm",
            &ana.auth,
            json!({ "password": "a long passphrase" }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    assert!(confirmed.body["until"].is_string());
    assert_ne!(change().await.code(), Some("confirmation_required"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_assign_roles_to_accounts(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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
    let bob = app.member("bob").await;
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);

    // Members can't look accounts up or give roles.
    assert_eq!(
        app.get("/api/v1/admin/accounts", &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.put(&format!("{bobs}/admin"), &bob.auth, json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    let found = app
        .get("/api/v1/admin/accounts?q=bob@example.com", &boss.auth)
        .await
        .body;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    assert_eq!(found["items"][0]["id"], bob.account_id.to_string());
    assert_eq!(found["items"][0]["handle"], "bob");
    let by_handle = app
        .get("/api/v1/admin/accounts?q=@bob", &boss.auth)
        .await
        .body;
    assert_eq!(by_handle["items"][0]["id"], bob.account_id.to_string());

    let soon = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    assert_eq!(
        app.put(
            &format!("{bobs}/moderator"),
            &boss.auth,
            json!({ "expires_at": soon })
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let moderators = app
        .get("/api/v1/admin/accounts?role=moderator", &boss.auth)
        .await
        .body;
    assert_eq!(moderators["items"][0]["id"], bob.account_id.to_string());
    assert_eq!(moderators["items"][0]["roles"][0]["role"], "moderator");
    assert!(moderators["items"][0]["roles"][0]["expires_at"].is_string());
    let roles = app.get("/api/v1/admin/roles", &boss.auth).await.body;
    let moderator = roles
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "moderator")
        .unwrap();
    assert_eq!(
        (
            moderator["holders"].as_i64(),
            moderator["assignable"].as_bool()
        ),
        (Some(1), Some(true))
    );

    // Roles that follow from an account's state, missing roles, the past.
    let refused = app
        .put(&format!("{bobs}/member"), &boss.auth, json!({}))
        .await;
    assert_eq!(refused.code(), Some("invalid_input"));
    assert_eq!(
        app.put(&format!("{bobs}/wizard"), &boss.auth, json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let past = app
        .put(
            &format!("{bobs}/premium"),
            &boss.auth,
            json!({ "expires_at": "2020-01-01T00:00:00Z" }),
        )
        .await;
    assert_eq!(past.status, StatusCode::UNPROCESSABLE_ENTITY);

    assert_eq!(
        app.delete(&format!("{bobs}/moderator"), &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let left = app
        .get("/api/v1/admin/accounts?role=moderator", &boss.auth)
        .await
        .body;
    assert!(left["items"].as_array().unwrap().is_empty());

    // An admin can't take their own admin role.
    let own = app
        .delete(
            &format!("/api/v1/admin/accounts/{}/roles/admin", boss.account_id),
            &boss.auth,
        )
        .await;
    assert_eq!(
        (own.status, own.code()),
        (StatusCode::FORBIDDEN, Some("own_admin_role"))
    );

    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    // The search by address that found the account is recorded too.
    assert_eq!(actions, ["role.revoke", "role.grant", "account.lookup"]);
}

/// A site with a permanent admin (an active account holding `admin` with
/// no end date) keeps one: the last one's role can't be taken away or given
/// an end date (`409 last_admin`), by another admin either. Other roles,
/// and a site with only temporary admins, aren't held to it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_permanent_admin_keeps_the_role(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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
    let bob = app.member("bob").await;
    let role = |account: una_core::Id, role: &str| {
        format!("/api/v1/admin/accounts/{account}/roles/{role}")
    };
    let soon =
        json!({ "expires_at": (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339() });
    let forever = json!({});
    let last_admin = |reply: una_testkit::Reply| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::CONFLICT, Some("last_admin")),
            "{}",
            reply.body
        );
    };

    // The boss is the only permanent admin: no end date for them.
    last_admin(
        app.put(&role(boss.account_id, "admin"), &boss.auth, soon.clone())
            .await,
    );
    // A second permanent admin lets either be given one, once.
    let given = app
        .put(&role(bob.account_id, "admin"), &boss.auth, forever.clone())
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    let ending = app
        .put(&role(boss.account_id, "admin"), &boss.auth, soon.clone())
        .await;
    assert_eq!(ending.status, StatusCode::NO_CONTENT, "{}", ending.body);
    // Now Bob is the last one, and the boss, an admin until next month,
    // can't take his role or end it.
    last_admin(app.delete(&role(bob.account_id, "admin"), &boss.auth).await);
    last_admin(
        app.put(&role(bob.account_id, "admin"), &boss.auth, soon.clone())
            .await,
    );
    let roles: Vec<(String, Option<chrono::DateTime<chrono::Utc>>)> =
        sqlx::query_as("SELECT role, expires_at FROM account_roles WHERE account_id = $1")
            .bind(bob.account_id.get())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(roles, [("admin".to_owned(), None)]);
    // Other roles aren't held to it.
    for reply in [
        app.put(&role(bob.account_id, "moderator"), &boss.auth, soon.clone())
            .await,
        app.delete(&role(bob.account_id, "moderator"), &boss.auth)
            .await,
    ] {
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    // With two permanent admins again, the other one's role may go.
    let back = app
        .put(&role(boss.account_id, "admin"), &boss.auth, forever.clone())
        .await;
    assert_eq!(back.status, StatusCode::NO_CONTENT, "{}", back.body);
    let taken = app.delete(&role(bob.account_id, "admin"), &boss.auth).await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);

    // A site whose admins all have an end date isn't held to it.
    let ending = app
        .put(&role(bob.account_id, "admin"), &boss.auth, soon.clone())
        .await;
    assert_eq!(ending.status, StatusCode::NO_CONTENT, "{}", ending.body);
    sqlx::query(
        "UPDATE account_roles SET expires_at = now() + interval '1 day' WHERE account_id = $1",
    )
    .bind(boss.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let taken = app.delete(&role(bob.account_id, "admin"), &boss.auth).await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);

    // `admin` itself can't be switched off: nobody could be given it
    // again.
    let off = app
        .patch(
            "/api/v1/admin/roles/admin",
            &boss.auth,
            json!({ "active": false }),
        )
        .await;
    assert_eq!(off.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", off.body);
    assert_eq!(off.body["errors"][0]["code"], "role_required");
    let active: bool = sqlx::query_scalar("SELECT active FROM roles WHERE key = 'admin'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(active);

    // What was refused left no audit row.
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action || ' ' || (details->>'role') FROM admin_audit ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        actions,
        [
            "role.grant admin",
            "role.grant admin",
            "role.grant moderator",
            "role.revoke moderator",
            "role.grant admin",
            "role.revoke admin",
            "role.grant admin",
            "role.revoke admin",
        ]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_are_managed_and_their_holders_told(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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
    let bob = app.member("bob").await;

    let created = app
        .post(
            "/api/v1/admin/roles",
            &boss.auth,
            json!({ "key": "gold", "title": "Gold", "icon": "crown", "copy_from": "premium",
                    "storage": { "bytes": 10485760, "files": 50 } }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["storage"]["files"], 50);
    assert_eq!(
        app.post(
            "/api/v1/admin/roles",
            &boss.auth,
            json!({ "key": "gold", "title": "Again" })
        )
        .await
        .code(),
        Some("role_taken")
    );
    let bad = app
        .post(
            "/api/v1/admin/roles",
            &boss.auth,
            json!({ "key": "Gold!", "title": "" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let edited = app
        .patch(
            "/api/v1/admin/roles/gold",
            &boss.auth,
            json!({ "title": "Gold tier", "icon": null, "storage": { "files": 10 } }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(
        (
            edited.body["title"].as_str(),
            edited.body["icon"].is_null(),
            edited.body["storage"]["bytes"].is_null()
        ),
        (Some("Gold tier"), true, true)
    );

    // Giving it emails the holder; an inactive role can't be given.
    let soon = (chrono::Utc::now() + chrono::Duration::days(2)).to_rfc3339();
    let given = app
        .put(
            &format!("/api/v1/admin/accounts/{}/roles/gold", bob.account_id),
            &boss.auth,
            json!({ "expires_at": soon }),
        )
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    let emails = app.emails().await;
    let told = emails
        .iter()
        .find(|e| e.to == "bob@example.com" && e.subject.contains("Gold tier"))
        .expect("the holder is told");
    // With the day it ends, in a sentence of the catalog's own.
    assert!(
        told.body.contains(&format!(
            "You now have the Gold tier role on UNA until {}.",
            &soon[..10]
        )),
        "{}",
        told.body
    );
    // A role given for good says so by saying nothing of an end.
    let kept = app
        .put(
            &format!("/api/v1/admin/accounts/{}/roles/moderator", bob.account_id),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(kept.status, StatusCode::NO_CONTENT, "{}", kept.body);
    let emails = app.emails().await;
    let told = emails
        .iter()
        .rev()
        .find(|e| e.to == "bob@example.com" && e.subject.starts_with("You're now"))
        .expect("the holder is told");
    assert!(
        told.body.contains("role on UNA.\n") && !told.body.contains("until"),
        "{}",
        told.body
    );
    app.patch(
        "/api/v1/admin/roles/gold",
        &boss.auth,
        json!({ "active": false }),
    )
    .await;
    let off = app
        .put(
            &format!("/api/v1/admin/accounts/{}/roles/gold", boss.account_id),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(off.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", off.body);

    // A role ending within the notice days is reminded about once.
    una_kernel::Job::run(una_admin::RemindExpiring, app.state().clone())
        .await
        .unwrap();
    una_kernel::Job::run(una_admin::RemindExpiring, app.state().clone())
        .await
        .unwrap();
    let reminders = app
        .emails()
        .await
        .into_iter()
        .filter(|e| e.subject.contains("ends soon"))
        .count();
    assert_eq!(reminders, 1);

    // Held roles stay; admins' grants can't be overridden.
    assert_eq!(
        app.delete("/api/v1/admin/roles/gold", &boss.auth)
            .await
            .code(),
        Some("role_in_use")
    );
    assert_eq!(
        app.delete("/api/v1/admin/roles/premium", &boss.auth)
            .await
            .code(),
        Some("role_built_in")
    );
    app.delete(
        &format!("/api/v1/admin/accounts/{}/roles/gold", bob.account_id),
        &boss.auth,
    )
    .await;
    assert_eq!(
        app.delete("/api/v1/admin/roles/gold", &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    // Studio's powers are Studio roles' now (A3): admin's member
    // permissions can be narrowed like any role's, its storage limits set,
    // and no member role can be given a Studio permission.
    assert_eq!(
        app.put(
            "/api/v1/admin/roles/admin/permissions/studio.configuration",
            &boss.auth,
            json!({ "allowed": true })
        )
        .await
        .code(),
        Some("studio_permission")
    );
    let narrowed = app
        .put(
            "/api/v1/admin/roles/admin/permissions/admin.assign_roles",
            &boss.auth,
            json!({ "allowed": false }),
        )
        .await;
    assert_eq!(narrowed.status, StatusCode::NO_CONTENT, "{}", narrowed.body);
    let limited = app
        .patch(
            "/api/v1/admin/roles/admin",
            &boss.auth,
            json!({ "description": "Runs the site.", "storage": { "bytes": 104857600 } }),
        )
        .await;
    assert_eq!(limited.status, StatusCode::OK, "{:?}", limited.body);
    assert_eq!(limited.body["storage"]["bytes"], 104857600);
    // The owner keeps Studio whatever admin may do.
    assert_eq!(
        app.get("/api/v1/admin/permissions", &boss.auth)
            .await
            .status,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn role_assigners_leave_staff_roles_alone(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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
    let (mod_, bob) = (app.member("mia").await, app.member("bob").await);
    app.grant(&mod_, "moderator").await;
    app.put(
        "/api/v1/admin/roles/moderator/permissions/admin.assign_roles",
        &boss.auth,
        json!({ "allowed": true }),
    )
    .await;
    app.confirm(&mod_).await;
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);
    assert_eq!(
        app.put(&format!("{bobs}/premium"), &mod_.auth, json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.put(&format!("{bobs}/moderator"), &mod_.auth, json!({}))
            .await
            .code(),
        Some("staff_role")
    );
    assert_eq!(
        app.get("/api/v1/admin/accounts?q=@bob", &mod_.auth)
            .await
            .status,
        StatusCode::OK
    );
    // Assigning roles doesn't open the rest of the admin API.
    assert_eq!(
        app.get("/api/v1/admin/roles", &mod_.auth).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/admin/settings", &mod_.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.post(
            "/api/v1/admin/roles",
            &mod_.auth,
            json!({ "key": "x1", "title": "X" })
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_keeps_its_launcher_and_shows_the_site(pool: PgPool) {
    let (app, boss) = app(&pool).await;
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
    let bob = app.member("bob").await;
    assert_eq!(
        app.get("/api/v1/admin/studio/launcher", &bob.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    assert_eq!(
        app.put(
            "/api/v1/admin/studio/launcher",
            &boss.auth,
            json!({ "apps": ["settings", "module:posts", "audit"] })
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    app.put("/api/v1/admin/studio/featured/audit", &boss.auth, json!({}))
        .await;
    app.put(
        "/api/v1/admin/studio/bookmarks/module:posts",
        &boss.auth,
        json!({}),
    )
    .await;
    let launcher = app
        .get("/api/v1/admin/studio/launcher", &boss.auth)
        .await
        .body;
    assert_eq!(
        launcher["order"],
        json!(["settings", "module:posts", "audit"])
    );
    assert_eq!(launcher["featured"], json!(["audit"]));
    assert_eq!(launcher["bookmarks"], json!(["module:posts"]));
    app.put(
        "/api/v1/admin/studio/launcher",
        &boss.auth,
        json!({ "apps": ["audit", "settings"] }),
    )
    .await;
    let reordered = app
        .get("/api/v1/admin/studio/launcher", &boss.auth)
        .await
        .body;
    assert_eq!(reordered["order"][0], "audit");
    assert_eq!(
        reordered["featured"],
        json!(["audit"]),
        "reordering keeps featured apps"
    );
    assert_eq!(
        app.put(
            "/api/v1/admin/studio/bookmarks/no%20way",
            &boss.auth,
            json!({})
        )
        .await
        .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let notices = app.get("/api/v1/admin/studio/notices", &boss.auth).await;
    assert_eq!(notices.status, StatusCode::OK, "{}", notices.body);
    let dashboard = app.get("/api/v1/admin/dashboard", &boss.auth).await;
    assert_eq!(dashboard.status, StatusCode::OK, "{}", dashboard.body);
    assert_eq!(dashboard.body["users"]["accounts"], 2);
    assert_eq!(dashboard.body["users"]["new_this_week"], 2);
    assert!(dashboard.body["server"]["migrations"].as_i64().unwrap() > 10);
    assert_eq!(
        app.get("/api/v1/admin/dashboard", &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
}
