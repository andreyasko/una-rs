//! One account signed in to, and used, from several places at once: nothing
//! waits for anything else in a circle. The tests drive the overlap with a
//! lock of their own on the account's row instead of hoping for it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use futures::future::join_all;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use sqlx::PgPool;
use una_core::Clock;
use una_testkit::{Auth, Member, Reply, TestApp, blocked, racing};

const PASSWORD: &str = "a long passphrase";

/// Sign-ins at once: under the ten an address may try in fifteen minutes.
const SIGN_INS: i64 = 8;

/// Each sign-in's new session refers to the account, which holds the
/// account's key until it commits, and each then updates the account.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_account_signs_in_many_times_at_once(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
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
            json!({ "email": "ana@example.com", "password": PASSWORD, "client": "native" }),
        )
    }));
    let (replies, ()) = tokio::join!(sign_ins, async {
        blocked(&mut gate, SIGN_INS).await;
        gate.commit().await.unwrap();
    });

    let statuses: Vec<StatusCode> = replies.iter().map(|r| r.status).collect();
    assert_eq!(statuses, [StatusCode::OK; SIGN_INS as usize]);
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
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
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

/// Holds the member's account.
const ACCOUNT: &str = "SELECT 1 FROM accounts WHERE id = $1 FOR NO KEY UPDATE";
/// Holds the member's recovery codes, which a second step spends one of
/// between its challenge and its session.
const CODES: &str = "SELECT 1 FROM recovery_codes WHERE account_id = $1 FOR UPDATE";

/// Holds the member's authenticator.
const AUTHENTICATOR: &str = "SELECT 1 FROM totp_credentials WHERE account_id = $1 FOR UPDATE";

/// Runs `first` until it waits for the rows `lock` holds, then `second`
/// until it waits too, for them or for `first`, and lets both go on.
async fn overlap<A, B>(
    pool: &PgPool,
    lock: &'static str,
    member: &Member,
    first: A,
    second: B,
) -> (Reply, Reply)
where
    A: Future<Output = Reply>,
    B: Future<Output = Reply>,
{
    let mut gate = pool.begin().await.unwrap();
    let held = sqlx::query(lock)
        .bind(member.account_id.get())
        .execute(&mut *gate)
        .await
        .unwrap();
    assert!(held.rows_affected() > 0, "nothing to hold");
    let rest = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        tokio::join!(second, release).0
    };
    tokio::join!(first, rest)
}

/// Turns two-factor on for the member, whose session has just confirmed it's
/// them, and answers a recovery code.
async fn two_factor(app: &TestApp, member: &Member) -> Value {
    app.confirm(member).await;
    let setup = app
        .post("/api/v1/me/2fa/totp", &member.auth, json!({}))
        .await;
    let secret = data_encoding::BASE32_NOPAD
        .decode(setup.assert_ok()["secret"].as_str().unwrap().as_bytes())
        .unwrap();
    let on = app
        .post(
            "/api/v1/me/2fa/totp/confirm",
            &member.auth,
            json!({ "code": totp(&secret, app.clock.now().timestamp()) }),
        )
        .await;
    on.assert_ok()["codes"][0].clone()
}

/// Turns two-factor on for the member and starts a sign-in that waits for
/// its code: the body that finishes it, with a recovery code.
async fn second_step(app: &TestApp, member: &Member) -> Value {
    let code = two_factor(app, member).await;
    let asked = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "ana@example.com", "password": PASSWORD, "client": "native" }),
        )
        .await;
    json!({ "challenge": asked.assert_ok()["challenge"], "code": code })
}

fn totp(secret: &[u8], unix: i64) -> String {
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(secret).unwrap();
    mac.update(&(unix / 30).to_be_bytes());
    let d = mac.finalize().into_bytes();
    let o = (d[19] & 0x0f) as usize;
    let n = u32::from_be_bytes([d[o] & 0x7f, d[o + 1], d[o + 2], d[o + 3]]) % 1_000_000;
    format!("{n:06}")
}

/// The token in the last mail whose subject starts with `subject`.
async fn mailed_token(app: &TestApp, subject: &str) -> String {
    let sent = app.emails().await;
    let body = &sent
        .iter()
        .rfind(|e| e.subject.starts_with(subject))
        .unwrap()
        .body;
    let start = body.find("token=").unwrap() + "token=".len();
    body[start..].split_whitespace().next().unwrap().to_owned()
}

/// The session a second step started, if it did, has been signed out.
async fn assert_signed_out(app: &TestApp, finished: &Reply) {
    let token = finished.assert_ok()["session"]["token"].as_str().unwrap();
    app.get("/api/v1/me", &Auth::Bearer(token.to_owned()))
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "invalid_token");
}

/// A new password retires the second steps held open and signs out the
/// other sessions: one being finished meanwhile is done first, and what it
/// started is signed out.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_step_finishes_while_the_password_changes(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
    let ana = app.member("ana").await;
    let step = second_step(&app, &ana).await;
    let (finished, changed) = overlap(
        &pool,
        CODES,
        &ana,
        app.post("/api/v1/auth/2fa/verify", &Auth::None, step),
        app.post(
            "/api/v1/me/password",
            &ana.auth,
            json!({ "current_password": PASSWORD, "new_password": "another long passphrase" }),
        ),
    )
    .await;
    changed.assert_status(StatusCode::NO_CONTENT);
    assert_signed_out(&app, &finished).await;
}

/// So does a reset by mail, which spends a token of its own first.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_step_finishes_while_the_password_is_reset(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
    let ana = app.member("ana").await;
    let step = second_step(&app, &ana).await;
    app.post(
        "/api/v1/auth/password/forgot",
        &Auth::None,
        json!({ "email": "ana@example.com" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
    let token = mailed_token(&app, "Reset").await;
    let (finished, reset) = overlap(
        &pool,
        CODES,
        &ana,
        app.post("/api/v1/auth/2fa/verify", &Auth::None, step),
        app.post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "another long passphrase" }),
        ),
    )
    .await;
    reset.assert_status(StatusCode::NO_CONTENT);
    assert_signed_out(&app, &finished).await;
}

/// The link mailed for a change of address, opened as the change is
/// cancelled, finds it cancelled.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_address_is_proved_while_its_change_is_cancelled(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
    let ana = app.member("ana").await;
    app.post(
        "/api/v1/me/email",
        &ana.auth,
        json!({ "email": "ana.new@example.com", "current_password": PASSWORD }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    let token = mailed_token(&app, "Confirm").await;
    let (cancelled, proved) = overlap(
        &pool,
        ACCOUNT,
        &ana,
        app.delete("/api/v1/me/email/pending", &ana.auth),
        app.post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": token }),
        ),
    )
    .await;
    cancelled.assert_status(StatusCode::NO_CONTENT);
    proved.assert_problem(StatusCode::UNAUTHORIZED, "invalid_token");
}

/// A recovery code is spent before the authenticator goes, and new codes
/// are made with the authenticator held.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_factor_goes_off_while_its_codes_are_renewed(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
    let ana = app.member("ana").await;
    let code = two_factor(&app, &ana).await;
    let (renewed, off) = overlap(
        &pool,
        AUTHENTICATOR,
        &ana,
        app.post("/api/v1/me/2fa/recovery-codes", &ana.auth, json!({})),
        app.post(
            "/api/v1/me/2fa/totp/disable",
            &ana.auth,
            json!({ "code": code }),
        ),
    )
    .await;
    renewed.assert_ok();
    // The code it was sent with was replaced first.
    off.assert_problem(StatusCode::UNAUTHORIZED, "invalid_code");
}

/// New codes refer to the account, whose address its deletion changes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_is_deleted_while_its_codes_are_renewed(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
    let ana = app.member("ana").await;
    two_factor(&app, &ana).await;
    let (renewed, deleted) = overlap(
        &pool,
        CODES,
        &ana,
        app.post("/api/v1/me/2fa/recovery-codes", &ana.auth, json!({})),
        app.post("/api/v1/me/delete", &ana.auth, json!({})),
    )
    .await;
    renewed.assert_ok();
    assert!(deleted.status.is_success(), "{}", deleted.body);
    app.get("/api/v1/me", &ana.auth)
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "invalid_token");
}

/// Confirming spends a code and then marks its session. A reset that finds a
/// provider's link to drop signs the sessions out and then turns two-factor
/// off, codes and all.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_owner_confirms_while_the_password_is_reset(pool: PgPool) {
    let app = TestApp::new(&racing(&pool), Vec::new()).await;
    let ana = app.member("ana").await;
    let code = two_factor(&app, &ana).await;
    sqlx::query(
        "INSERT INTO external_identities (id, account_id, provider, subject) VALUES (1, $1, 'idp', 'x')",
    )
    .bind(ana.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.post(
        "/api/v1/auth/password/forgot",
        &Auth::None,
        json!({ "email": "ana@example.com" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
    let token = mailed_token(&app, "Reset").await;
    let (confirmed, reset) = overlap(
        &pool,
        CODES,
        &ana,
        app.post(
            "/api/v1/me/confirm",
            &ana.auth,
            json!({ "password": PASSWORD, "code": code }),
        ),
        app.post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "another long passphrase" }),
        ),
    )
    .await;
    confirmed.assert_ok();
    reset.assert_status(StatusCode::NO_CONTENT);
    let codes: i64 = sqlx::query_scalar("SELECT count(*) FROM recovery_codes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(codes, 0, "the reset turned two-factor off");
}
