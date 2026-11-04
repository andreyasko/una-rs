//! Signed-in sessions answered from memory, and forgotten on every server
//! as soon as something changes what they may do.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use una_kernel::Roles;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> (TestApp, CancellationToken) {
    let app = TestApp::with_config(pool, vec![Arc::new(una_admin::AdminModule)], |config| {
        config
            .sections
            .insert("sessions".into(), json!({ "cache_seconds": 60 }));
    })
    .await;
    let shutdown = CancellationToken::new();
    // The change listener; dropping its tasks would stop it, so they're leaked
    // for the test's lifetime and stopped through `shutdown`.
    std::mem::forget(app.kernel.spawn(Roles { worker: false }, shutdown.clone()));
    // Wait until it listens and has caught up (which forgets everything).
    for _ in 0..100 {
        let listening: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                            WHERE datname = current_database() AND query ILIKE '%LISTEN%' AND state = 'idle')",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if listening {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    (app, shutdown)
}

/// Asks `/me` until `done` holds, for at most two seconds.
async fn eventually(
    app: &TestApp,
    member: &Member,
    done: impl Fn(StatusCode, &Value) -> bool,
) -> bool {
    for _ in 0..100 {
        let me = app.get("/api/v1/me", &member.auth).await;
        if done(me.status, &me.body) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

fn has_role(body: &Value, role: &str) -> bool {
    body["roles"]
        .as_array()
        .is_some_and(|r| r.iter().any(|x| x == role))
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sessions_come_from_memory_until_they_change(pool: PgPool) {
    let (app, shutdown) = app(&pool).await;
    let ann = app.member("ann").await;
    let bob = app.member("bob").await;
    // Verifying their emails announced both accounts; let that arrive first.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        app.get("/api/v1/me", &ann.auth).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/me", &bob.auth).await.status,
        StatusCode::OK
    );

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
    let me = app.get("/api/v1/me", &ann.auth).await;
    assert!(!has_role(&me.body, "moderator"), "{}", me.body);

    // Once announced, only that account is forgotten.
    sqlx::query("SELECT pg_notify('una_changes', 'ext:identity.sessions:' || $1)")
        .bind(ann.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(eventually(&app, &ann, |_, body| has_role(body, "moderator")).await);

    // Granting, removing and suspending announce themselves.
    app.grant(&bob, "moderator").await;
    assert!(eventually(&app, &bob, |_, body| has_role(body, "moderator")).await);
    sqlx::query("DELETE FROM account_roles WHERE account_id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(eventually(&app, &bob, |_, body| !has_role(body, "moderator")).await);
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(eventually(&app, &bob, |_, body| has_role(body, "suspended")).await);

    // Signing out ends the session at once on this server, without waiting
    // for the database to say so.
    let out = app.post("/api/v1/auth/logout", &ann.auth, json!({})).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT, "{}", out.body);
    assert_eq!(
        app.get("/api/v1/me", &ann.auth).await.status,
        StatusCode::UNAUTHORIZED
    );

    shutdown.cancel();
}
