//! Signed-in sessions answered from memory, and forgotten on every server
//! as soon as something changes what they may do.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

fn has_role(body: &Value, role: &str) -> bool {
    body["roles"]
        .as_array()
        .is_some_and(|r| r.iter().any(|x| x == role))
}

async fn me(app: &TestApp, member: &Member) -> (StatusCode, Value) {
    let reply = app.get("/api/v1/me", &member.auth).await;
    (reply.status, reply.body)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sessions_come_from_memory_until_they_change(pool: PgPool) {
    let app = TestApp::with_config(&pool, vec![Arc::new(una_admin::AdminModule)], |config| {
        config.cache.sessions_seconds = 60;
    })
    .await;
    let live = app.listen().await;
    let ann = app.member("ann").await;
    let bob = app.member("bob").await;
    // Verifying their emails announced both accounts; let that arrive first.
    live.settle().await;
    assert_eq!(me(&app, &ann).await.0, StatusCode::OK);
    assert_eq!(me(&app, &bob).await.0, StatusCode::OK);

    // A change that announces nothing isn't seen: the session is in memory.
    sqlx::query("ALTER TABLE account_roles DISABLE TRIGGER account_roles_inserted")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO account_roles (account_id, role) VALUES ($1, 'moderator')")
        .bind(ann.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE account_roles ENABLE TRIGGER account_roles_inserted")
        .execute(&pool)
        .await
        .unwrap();
    let (_, body) = me(&app, &ann).await;
    assert!(!has_role(&body, "moderator"), "{body}");

    // Once announced, only that account is forgotten.
    sqlx::query("SELECT pg_notify('una_changes', 'ext:identity.sessions:' || $1)")
        .bind(ann.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        live.until(|| async { has_role(&me(&app, &ann).await.1, "moderator") })
            .await
    );

    // Granting, removing and suspending announce themselves.
    app.grant(&bob, "moderator").await;
    assert!(
        live.until(|| async { has_role(&me(&app, &bob).await.1, "moderator") })
            .await
    );
    sqlx::query("DELETE FROM account_roles WHERE account_id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        live.until(|| async { !has_role(&me(&app, &bob).await.1, "moderator") })
            .await
    );
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        live.until(|| async { has_role(&me(&app, &bob).await.1, "suspended") })
            .await
    );

    // Signing out ends the session at once on this server, without waiting
    // for the database to say so.
    let out = app.post("/api/v1/auth/logout", &ann.auth, json!({})).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT, "{}", out.body);
    assert_eq!(me(&app, &ann).await.0, StatusCode::UNAUTHORIZED);
}
