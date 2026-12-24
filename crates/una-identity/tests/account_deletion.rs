//! What an account's deletion leaves of its ways in: nothing that signs in
//! or stands for a second factor, whatever was mailed or opened before.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, TestApp};

const PASSWORD: &str = "a long passphrase";

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_account_keeps_no_recovery_codes_or_open_links(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let mut links = Vec::new();
    for who in ["ana", "bob"] {
        let email = format!("{who}@example.com");
        app.post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": email }),
        )
        .await
        .assert_status(StatusCode::ACCEPTED);
        let mail = app
            .emails()
            .await
            .into_iter()
            .rev()
            .find(|e| e.to == email && e.body.contains("token="))
            .unwrap();
        let token = mail.body.split("token=").nth(1).unwrap();
        let end = token
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
            .unwrap_or(token.len());
        links.push(token[..end].to_owned());
    }
    // Codes of an authenticator that was turned on; a code's hash is all
    // that is kept of one.
    for member in [&ana, &bob] {
        sqlx::query(
            "INSERT INTO recovery_codes (account_id, code_hash) VALUES ($1, 'x'), ($1, 'y')",
        )
        .bind(member.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    }

    app.post(
        "/api/v1/me/delete",
        &ana.auth,
        json!({ "current_password": PASSWORD }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);

    let reset = async |token: &str| {
        app.post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "another long passphrase" }),
        )
        .await
    };
    reset(&links[0])
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "invalid_token");
    let codes = async |account: una_core::Id| {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM recovery_codes WHERE account_id = $1")
            .bind(account.get())
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(codes(ana.account_id).await, 0);

    // Another account's are its own.
    assert_eq!(codes(bob.account_id).await, 2);
    reset(&links[1]).await.assert_status(StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deletion_that_is_refused_changes_none_of_them(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    sqlx::query("INSERT INTO recovery_codes (account_id, code_hash) VALUES ($1, 'x')")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let delete = async |auth: &Auth, password: &str| {
        app.post(
            "/api/v1/me/delete",
            auth,
            json!({ "current_password": password }),
        )
        .await
    };
    delete(&Auth::None, PASSWORD)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    delete(&ana.auth, "not the passphrase")
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "invalid_credentials");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM recovery_codes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}
