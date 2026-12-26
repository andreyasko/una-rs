//! One account signed in to, and used, from several places at once: nothing
//! waits for anything else in a circle. The tests drive the overlap with a
//! lock of their own on the account's row instead of hoping for it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use axum::http::StatusCode;
use futures::future::join_all;
use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool};
use una_testkit::{Auth, TestApp};

/// Sign-ins at once: under the ten an address may try in fifteen minutes.
const SIGN_INS: usize = 8;

/// Waits until `n` statements in this test's database wait for a row
/// another transaction holds. `conn` is the one holding it, so the wait
/// takes no connection from the requests.
async fn blocked(conn: &mut PgConnection, n: usize) {
    for _ in 0..3_000 {
        // A transaction otherwise keeps seeing the activity it saw first.
        sqlx::query("SELECT pg_stat_clear_snapshot()")
            .execute(&mut *conn)
            .await
            .unwrap();
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'
               AND wait_event IN ('transactionid', 'tuple')",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        if usize::try_from(waiting).unwrap() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{n} statements should be waiting for a row by now");
}

/// Each sign-in's new session refers to the account, which holds the
/// account's key until it commits, and each then updates the account.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_account_signs_in_many_times_at_once(pool: PgPoolOptions, db: PgConnectOptions) {
    // A connection for each sign-in, the lock, and the app's own work.
    let pool = pool
        .max_connections(u32::try_from(SIGN_INS).unwrap() + 4)
        .connect_with(db)
        .await
        .unwrap();
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;

    // Lets the sessions' rows in, and holds every update of the account.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE")
        .bind(ana.account_id.get())
        .execute(&mut *gate)
        .await
        .unwrap();
    let sign_ins = join_all((0..SIGN_INS).map(|_| {
        app.post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "ana@example.com", "password": "a long passphrase", "client": "native" }),
        )
    }));
    let (replies, ()) = tokio::join!(sign_ins, async {
        blocked(&mut gate, SIGN_INS).await;
        gate.commit().await.unwrap();
    });

    let statuses: Vec<StatusCode> = replies.iter().map(|r| r.status).collect();
    assert_eq!(statuses, [StatusCode::OK; SIGN_INS]);
    for reply in replies {
        let token = reply.body["session"]["token"].as_str().unwrap().to_owned();
        app.get("/api/v1/me", &Auth::Bearer(token))
            .await
            .assert_ok();
    }
}

/// A new password, a reset and a deletion lock the account and then sign
/// its sessions out; a session used again after a while is marked as seen,
/// and its account as in use, in the same order.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_session_is_marked_seen_while_its_account_signs_it_out(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    sqlx::query("UPDATE sessions SET last_seen_at = now() - interval '30 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    una_identity::forget_sessions(app.state(), ana.account_id);

    let mut change = pool.begin().await.unwrap();
    sqlx::query("UPDATE accounts SET password_changed_at = now() WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&mut *change)
        .await
        .unwrap();
    let (reply, ()) = tokio::join!(app.get("/api/v1/me", &ana.auth), async {
        blocked(&mut change, 1).await;
        sqlx::query("UPDATE sessions SET revoked_at = now() WHERE account_id = $1")
            .bind(ana.account_id.get())
            .execute(&mut *change)
            .await
            .unwrap();
        change.commit().await.unwrap();
    });
    // It was signed in when it asked; the next request isn't.
    reply.assert_ok();
    app.get("/api/v1/me", &ana.auth)
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "invalid_token");
}
