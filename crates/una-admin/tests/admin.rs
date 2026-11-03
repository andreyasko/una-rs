#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::AdminSettings;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(pool, vec![Arc::new(una_admin::AdminModule)]).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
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
            AdminSettings {
                require_two_factor: false,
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
            AdminSettings {
                require_two_factor: false,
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn modules_and_permissions(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            AdminSettings {
                require_two_factor: false,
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
            AdminSettings {
                require_two_factor: false,
            },
        )
        .await
        .unwrap();
    let ana = app.member("ana").await;
    app.grant(&ana, "admin").await;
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
