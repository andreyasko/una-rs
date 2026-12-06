#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Member, TestApp};

async fn setup(pool: &PgPool) -> (TestApp, Member) {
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
    app.grant_studio(&boss, "owner").await;
    (app, boss)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_jobs_inspect_retry_forget_pause_and_audit(pool: PgPool) {
    let (app, boss) = setup(&pool).await;
    let member = app.member("member").await;

    // Non-Studio users are refused.
    assert_eq!(
        app.get("/api/v1/admin/jobs", &member.auth).await.status,
        StatusCode::FORBIDDEN
    );

    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, status, attempts, max_attempts, unique_key, locked_by, last_error) VALUES
         (201, 'admin.remind_role_expiry', '{\"step\":1}', 'dead',    5, 5, 'k:1', NULL, 'timeout'),
         (202, 'admin.remind_role_expiry', '{\"step\":2}', 'dead',    5, 5, 'k:2', NULL, 'broken'),
         (203, 'kernel.prune_sessions',    '{\"step\":3}', 'dead',    3, 3, NULL,  NULL, 'db err'),
         (204, 'admin.remind_role_expiry', '{\"step\":4}', 'running', 1, 5, 'k:3', 'w-1', NULL),
         (205, 'admin.remind_role_expiry', '{\"step\":5}', 'dead',    5, 5, 'k:3', NULL, 'dup key')",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Overview reports counts, paused kinds and registered kinds.
    let overview = app.get("/api/v1/admin/jobs/overview", &boss.auth).await;
    assert_eq!(overview.status, StatusCode::OK, "{}", overview.body);
    assert_eq!(overview.body["dead"], 4);
    assert_eq!(overview.body["running"], 1);
    assert!(
        overview.body["registered_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "admin.remind_role_expiry")
    );

    // Filtered keyset pagination.
    let page1 = app
        .get(
            "/api/v1/admin/jobs?status=dead&kind=admin.remind_role_expiry&limit=2",
            &boss.auth,
        )
        .await;
    assert_eq!(page1.status, StatusCode::OK, "{}", page1.body);
    let ids1: Vec<&str> = page1.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids1, ["205", "202"]);
    let cursor = page1.body["next_cursor"].as_str().unwrap();
    let page2 = app
        .get(
            &format!(
                "/api/v1/admin/jobs?status=dead&kind=admin.remind_role_expiry&limit=2&cursor={cursor}"
            ),
            &boss.auth,
        )
        .await;
    let ids2: Vec<&str> = page2.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids2, ["201"]);
    assert!(page2.body["next_cursor"].is_null());

    // Show returns full payload and error.
    let detail = app.get("/api/v1/admin/jobs/201", &boss.auth).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    let payload: serde_json::Value =
        serde_json::from_str(detail.body["payload_json"].as_str().unwrap()).unwrap();
    assert_eq!(payload, json!({ "step": 1 }));
    assert_eq!(detail.body["last_error"], "timeout");
    assert_eq!(
        app.get("/api/v1/admin/jobs/999999", &boss.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Mutations require recent confirmation (`POST /me/confirm`).
    let unconfirmed = app
        .post("/api/v1/admin/jobs/201/retry", &boss.auth, json!({}))
        .await;
    assert_eq!(
        (unconfirmed.status, unconfirmed.code()),
        (StatusCode::FORBIDDEN, Some("confirmation_required"))
    );
    app.confirm(&boss).await;

    // Single retry: refuses running and unique-key collision, succeeds on 201.
    let running = app
        .post("/api/v1/admin/jobs/204/retry", &boss.auth, json!({}))
        .await;
    assert_eq!(
        (running.status, running.code()),
        (StatusCode::CONFLICT, Some("job_running"))
    );
    let collision = app
        .post("/api/v1/admin/jobs/205/retry", &boss.auth, json!({}))
        .await;
    assert_eq!(
        (collision.status, collision.code()),
        (StatusCode::CONFLICT, Some("job_unique_key_taken"))
    );
    assert_eq!(
        app.post("/api/v1/admin/jobs/201/retry", &boss.auth, json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    // Bulk retry dead by kind: retries 202, skips 205 (unique_key held by running 204).
    let bulk_retry = app
        .post(
            "/api/v1/admin/jobs/retry-dead",
            &boss.auth,
            json!({ "kind": "admin.remind_role_expiry" }),
        )
        .await;
    assert_eq!(bulk_retry.status, StatusCode::OK, "{}", bulk_retry.body);
    assert_eq!(bulk_retry.body["retried"], 1);
    assert_eq!(bulk_retry.body["skipped_conflict"], 1);

    // Single forget refuses running, deletes 203; bulk forget removes remaining dead (205).
    let del_run = app.delete("/api/v1/admin/jobs/204", &boss.auth).await;
    assert_eq!(
        (del_run.status, del_run.code()),
        (StatusCode::CONFLICT, Some("job_running"))
    );
    assert_eq!(
        app.delete("/api/v1/admin/jobs/203", &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let bulk_forget = app
        .post("/api/v1/admin/jobs/forget-dead", &boss.auth, json!({}))
        .await;
    assert_eq!(bulk_forget.status, StatusCode::OK, "{}", bulk_forget.body);
    assert_eq!(bulk_forget.body["deleted"], 1);

    // Pause rejects unknown kinds, persists valid kinds, and resume clears it.
    assert_eq!(
        app.put(
            "/api/v1/admin/jobs/paused/no.such_kind",
            &boss.auth,
            json!({})
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.put(
            "/api/v1/admin/jobs/paused/admin.remind_role_expiry",
            &boss.auth,
            json!({})
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let overview2 = app.get("/api/v1/admin/jobs/overview", &boss.auth).await;
    assert_eq!(
        overview2.body["paused_kinds"][0]["kind"],
        "admin.remind_role_expiry"
    );
    assert_eq!(
        app.delete(
            "/api/v1/admin/jobs/paused/admin.remind_role_expiry",
            &boss.auth
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );

    // Audit log captured every mutation.
    let actions: Vec<(String, String)> =
        sqlx::query_as("SELECT action, target FROM admin_audit ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        actions,
        vec![
            ("jobs.retry".into(), "201".into()),
            ("jobs.retry".into(), "admin.remind_role_expiry".into()),
            ("jobs.forget".into(), "203".into()),
            ("jobs.forget".into(), "all_dead".into()),
            ("jobs.pause".into(), "admin.remind_role_expiry".into()),
            ("jobs.resume".into(), "admin.remind_role_expiry".into()),
        ]
    );
}
