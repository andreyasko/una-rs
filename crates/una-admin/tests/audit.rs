//! The audit log as Studio reads it: filtered on the server by action,
//! actor, subject and time on keyset pages, and refused to everyone
//! without the part of Studio that opens it; written in the transaction
//! of the change it records; its retention and the elevation window are
//! owners' settings (docs/access-model.md, A6).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(pool, vec![Arc::new(una_admin::AdminModule)]).await;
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
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss)
}

fn actions(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect()
}

async fn audit(app: &TestApp, auth: &Auth, query: &str) -> Value {
    let reply = app.get(&format!("/api/v1/admin/audit?{query}"), auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{query}: {}", reply.body);
    reply.body
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_log_is_filtered_on_the_server(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for (who, role) in [(&ana, "premium"), (&bob, "premium")] {
        let reply = app
            .put(
                &format!("/api/v1/admin/accounts/{}/roles/{role}", who.account_id),
                &boss.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    let revoked = app
        .delete(
            &format!("/api/v1/admin/accounts/{}/roles/premium", ana.account_id),
            &boss.auth,
        )
        .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let set = app
        .put(
            "/api/v1/admin/settings/roles",
            &boss.auth,
            json!({ "expiry_notice_days": 5 }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);

    let all = audit(&app, &boss.auth, "").await;
    assert_eq!(
        actions(&all),
        ["settings.update", "role.revoke", "role.grant", "role.grant"]
    );
    // A whole action, and a family by the part before its first dot.
    assert_eq!(
        actions(&audit(&app, &boss.auth, "action=role.grant").await),
        ["role.grant", "role.grant"]
    );
    assert_eq!(
        actions(&audit(&app, &boss.auth, "action=role").await),
        ["role.revoke", "role.grant", "role.grant"]
    );
    assert_eq!(
        actions(&audit(&app, &boss.auth, "action=rol").await),
        Vec::<String>::new()
    );
    // Who acted.
    assert_eq!(
        actions(&audit(&app, &boss.auth, &format!("actor={}", boss.account_id)).await).len(),
        4
    );
    assert!(
        actions(&audit(&app, &boss.auth, &format!("actor={}", ana.account_id)).await).is_empty()
    );
    // Whom it is about: everything recorded about ana's account.
    let about = audit(
        &app,
        &boss.auth,
        &format!("subject_account={}", ana.account_id),
    )
    .await;
    assert_eq!(actions(&about), ["role.revoke", "role.grant"]);
    assert_eq!(
        about["items"][0]["subject_account_id"],
        ana.account_id.to_string()
    );
    assert_eq!(
        actions(
            &audit(
                &app,
                &boss.auth,
                &format!("subject_account={}&action=role.grant", ana.account_id)
            )
            .await
        ),
        ["role.grant"]
    );
    // A time range, which keeps the keyset.
    let newest = all["items"][0]["created_at"].as_str().unwrap();
    let until = format!("until={}", urlencode(newest));
    assert_eq!(
        actions(&audit(&app, &boss.auth, &until).await),
        ["role.revoke", "role.grant", "role.grant"],
        "until is before that moment"
    );
    let since = format!("since={}", urlencode(newest));
    assert_eq!(
        actions(&audit(&app, &boss.auth, &since).await),
        ["settings.update"]
    );
    let future = audit(&app, &boss.auth, "since=2100-01-01T00:00:00Z").await;
    assert!(actions(&future).is_empty());

    // Pages keep the filters through the cursor.
    let first = audit(&app, &boss.auth, "action=role&limit=2").await;
    assert_eq!(actions(&first), ["role.revoke", "role.grant"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = audit(
        &app,
        &boss.auth,
        &format!("action=role&limit=2&cursor={cursor}"),
    )
    .await;
    assert_eq!(actions(&second), ["role.grant"]);
    assert!(second["next_cursor"].is_null());

    // What it refuses.
    for bad in [
        "action=Role",
        "action=role%25",
        "subject_account=1&subject_item=2",
        "since=2026-02-01T00:00:00Z&until=2026-01-01T00:00:00Z",
    ] {
        let reply = app
            .get(&format!("/api/v1/admin/audit?{bad}"), &boss.auth)
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            reply.body
        );
    }
}

fn urlencode(s: &str) -> String {
    s.replace(':', "%3A").replace('+', "%2B")
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_its_part_of_studio_reads_the_log(pool: PgPool) {
    let (app, _boss) = app(&pool).await;
    let guest = app.get("/api/v1/admin/audit", &Auth::None).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let member = app.member("ana").await;
    let reply = app
        .get(
            &format!("/api/v1/admin/audit?subject_account={}", member.account_id),
            &member.auth,
        )
        .await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    // Nor a moderator: member staff hold no part of Studio.
    let moe = app.member("moe").await;
    app.grant(&moe, "moderator").await;
    let reply = app.get("/api/v1/admin/audit", &moe.auth).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_whose_record_fails_doesnt_commit(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    // Break the log: every insert fails from here on.
    for statement in [
        "CREATE FUNCTION refuse_audit() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN RAISE EXCEPTION 'no audit'; END $$",
        "CREATE TRIGGER refuse_audit BEFORE INSERT ON admin_audit
         FOR EACH ROW EXECUTE FUNCTION refuse_audit()",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let reply = app
        .put(
            &format!("/api/v1/admin/accounts/{}/roles/premium", ana.account_id),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    let reply = app
        .put(
            "/api/v1/admin/settings/roles",
            &boss.auth,
            json!({ "expiry_notice_days": 9 }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    let roles: i64 = sqlx::query_scalar("SELECT count(*) FROM account_roles WHERE account_id = $1")
        .bind(ana.account_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(roles, 0, "the grant rolled back with its record");
    let stored: Option<Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'roles'")
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert!(
        stored.as_ref().is_none_or(|v| v["expiry_notice_days"] != 9),
        "{stored:?}"
    );
    assert_eq!(
        app.state()
            .settings()
            .get::<una_admin::RoleSettings>()
            .expiry_notice_days,
        3
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retention_and_elevations_are_the_owners_settings(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let operator = app.member("oper").await;
    app.grant_studio(&operator, "operator").await;
    app.confirm(&operator).await;
    let listed = app.get("/api/v1/admin/settings", &operator.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let keys: Vec<&str> = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["key"].as_str().unwrap())
        .collect();
    for owners in ["studio", "audit", "elevation"] {
        assert!(!keys.contains(&owners), "{owners} in {keys:?}");
        let reply = app
            .put(
                &format!("/api/v1/admin/settings/{owners}"),
                &operator.auth,
                json!({}),
            )
            .await;
        assert_eq!(
            reply.code(),
            Some("owners_only"),
            "{owners}: {}",
            reply.body
        );
    }

    let short = app
        .put(
            "/api/v1/admin/settings/audit",
            &boss.auth,
            json!({ "retention_days": 7 }),
        )
        .await;
    assert_eq!(
        short.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        short.body
    );
    let set = app
        .put(
            "/api/v1/admin/settings/audit",
            &boss.auth,
            json!({ "retention_days": 90 }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let days: i32 = sqlx::query_scalar("SELECT audit_retention_days()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(days, 90, "the database reads what the owners set");
    let set = app
        .put(
            "/api/v1/admin/settings/elevation",
            &boss.auth,
            json!({ "minutes": 5, "reasons": ["Legal request", "Abuse report"] }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let changes = audit(&app, &boss.auth, "action=settings").await;
    let targets: Vec<&str> = changes["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["target"].as_str().unwrap())
        .collect();
    assert_eq!(targets, ["elevation", "audit"]);
}
