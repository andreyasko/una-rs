//! Changes to how an account signs in (docs/web-member-settings.md, server
//! slice S1): turning two-factor on and off and new recovery codes need a
//! recent confirmation, each change is mailed once and recorded, other
//! sessions sign out in one request, a mailed confirmation carries a code
//! for the session that asked, and a new address waits until it is proved.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use sqlx::PgPool;
use una_core::Clock;
use una_testkit::{Auth, Member, Reply, TestApp};

fn totp(secret_b32: &str, unix: i64) -> String {
    let secret = data_encoding::BASE32_NOPAD
        .decode(secret_b32.as_bytes())
        .unwrap();
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&secret).unwrap();
    mac.update(&(unix / 30).to_be_bytes());
    let d = mac.finalize().into_bytes();
    let o = (d[19] & 0x0f) as usize;
    let n = u32::from_be_bytes([d[o] & 0x7f, d[o + 1], d[o + 2], d[o + 3]]) % 1_000_000;
    format!("{n:06}")
}

const PASSWORD: &str = "a long passphrase";

async fn site(pool: &PgPool) -> TestApp {
    TestApp::new(pool, Vec::new()).await
}

fn refused(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(
        (reply.status, reply.code()),
        (status, Some(code)),
        "{}",
        reply.body
    );
}

/// The mails to `to` whose subject starts with `subject`. Reading them runs
/// every queued job twice, so a mail counted once was sent once.
async fn mails(app: &TestApp, to: &str, subject: &str) -> Vec<String> {
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.to == to && e.subject.starts_with(subject))
        .map(|e| e.body)
        .collect()
}

/// The audit log's rows of `action` about `member`'s account, by it.
async fn audited(app: &TestApp, member: &Member, action: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit
         WHERE action = $1 AND subject_account_id = $2 AND account_id = $2",
    )
    .bind(action)
    .bind(member.account_id.get())
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
}

async fn sign_in(app: &TestApp, email: &str) -> Auth {
    let reply = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": email, "password": PASSWORD, "client": "native" }),
        )
        .await;
    assert_eq!(reply.body["status"], "signed_in", "{}", reply.body);
    Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned())
}

/// Moves the member's confirmations `minutes` into the past.
async fn age_confirmations(app: &TestApp, member: &Member, minutes: i32) {
    sqlx::query(
        "UPDATE sessions SET confirmed_at = confirmed_at - make_interval(mins => $2)
         WHERE account_id = $1",
    )
    .bind(member.account_id.get())
    .bind(minutes)
    .execute(app.state().db().rw())
    .await
    .unwrap();
}

/// Starts and finishes turning two-factor on; answers the secret and the
/// recovery codes.
async fn turn_on(app: &TestApp, auth: &Auth) -> (String, Vec<String>) {
    let setup = app.post("/api/v1/me/2fa/totp", auth, json!({})).await;
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
    let secret = setup.body["secret"].as_str().unwrap().to_owned();
    let code = totp(&secret, app.clock.now().timestamp());
    let on = app
        .post("/api/v1/me/2fa/totp/confirm", auth, json!({ "code": code }))
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);
    app.clock.advance(chrono::Duration::seconds(30));
    let codes = on.body["codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .collect();
    (secret, codes)
}

/// Someone holding a session, and nothing else, can't put their own
/// authenticator in front of the owner: every step of turning two-factor on
/// asks for this session's recent confirmation, as turning it off and new
/// recovery codes do. Each change is mailed once and recorded.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_factor_changes_need_a_recent_confirmation(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    let other_session = sign_in(&app, "ana@example.com").await;
    let bob = app.member("bob").await;

    // Guests are asked to sign in.
    let guest = app
        .post("/api/v1/me/2fa/totp", &Auth::None, json!({}))
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    // A session that never confirmed, at each step.
    for path in ["/api/v1/me/2fa/totp", "/api/v1/me/2fa/recovery-codes"] {
        let reply = app.post(path, &ana.auth, json!({})).await;
        refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    }
    let reply = app
        .post(
            "/api/v1/me/2fa/totp/confirm",
            &ana.auth,
            json!({ "code": "123456" }),
        )
        .await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["confirmed_until"], Value::Null);
    assert_eq!(me.body["account"]["recovery_codes_left"], Value::Null);

    // Another account's confirmation, or another session's of the same
    // account, is no confirmation of this one.
    app.confirm(&bob).await;
    app.confirm(&Member {
        auth: other_session.clone(),
        ..ana.clone()
    })
    .await;
    let reply = app.post("/api/v1/me/2fa/totp", &ana.auth, json!({})).await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");

    // One that confirmed ten minutes ago and more is asked again.
    app.confirm(&ana).await;
    age_confirmations(&app, &ana, 11).await;
    let reply = app.post("/api/v1/me/2fa/totp", &ana.auth, json!({})).await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");

    // Confirmed: on, mailed once, recorded, and /me says until when.
    app.confirm(&ana).await;
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert!(me.body["confirmed_until"].is_string(), "{}", me.body);
    let (secret, codes) = turn_on(&app, &ana.auth).await;
    assert_eq!(codes.len(), 10);
    let on = mails(
        &app,
        "ana@example.com",
        "Two-factor authentication was turned on",
    )
    .await;
    assert_eq!(on.len(), 1);
    assert!(
        on[0].contains("https://app.example/settings/security"),
        "{}",
        on[0]
    );
    assert_eq!(audited(&app, &ana, "account.two_factor_on").await, 1);
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["two_factor"], true);
    assert_eq!(me.body["account"]["recovery_codes_left"], 10);

    // A recovery code used to confirm is one fewer.
    let used = app
        .post(
            "/api/v1/me/confirm",
            &ana.auth,
            json!({ "password": PASSWORD, "code": codes[0] }),
        )
        .await;
    assert_eq!(used.status, StatusCode::OK, "{}", used.body);
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["recovery_codes_left"], 9);

    // New recovery codes: the old ones stop working, the new ten are
    // answered once, mailed and recorded.
    age_confirmations(&app, &ana, 11).await;
    let reply = app
        .post("/api/v1/me/2fa/recovery-codes", &ana.auth, json!({}))
        .await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    let code = totp(&secret, app.clock.now().timestamp());
    app.post(
        "/api/v1/me/confirm",
        &ana.auth,
        json!({ "password": PASSWORD, "code": code }),
    )
    .await;
    app.clock.advance(chrono::Duration::seconds(30));
    let renewed = app
        .post("/api/v1/me/2fa/recovery-codes", &ana.auth, json!({}))
        .await;
    assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.body);
    let new_codes = renewed.body["codes"].as_array().unwrap().clone();
    assert_eq!(new_codes.len(), 10);
    assert_ne!(new_codes[0].as_str().unwrap(), codes[1]);
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["recovery_codes_left"], 10);
    let old = app
        .post(
            "/api/v1/me/2fa/totp/disable",
            &ana.auth,
            json!({ "code": codes[1] }),
        )
        .await;
    refused(&old, StatusCode::UNAUTHORIZED, "invalid_code");
    assert_eq!(
        mails(&app, "ana@example.com", "New recovery codes")
            .await
            .len(),
        1
    );
    assert_eq!(audited(&app, &ana, "account.recovery_codes").await, 1);

    // Turning it off: a code, and the recent confirmation in place of the
    // password (tests below: without one, the password).
    let off = app
        .post(
            "/api/v1/me/2fa/totp/disable",
            &ana.auth,
            json!({ "password": "not the passphrase", "code": new_codes[0] }),
        )
        .await;
    assert_eq!(off.status, StatusCode::NO_CONTENT, "{}", off.body);
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["two_factor"], false);
    assert_eq!(me.body["account"]["recovery_codes_left"], Value::Null);
    let off = mails(
        &app,
        "ana@example.com",
        "Two-factor authentication was turned off",
    )
    .await;
    assert_eq!(off.len(), 1);
    assert_eq!(audited(&app, &ana, "account.two_factor_off").await, 1);

    // Off, there are no recovery codes to renew.
    let reply = app
        .post("/api/v1/me/2fa/recovery-codes", &ana.auth, json!({}))
        .await;
    refused(&reply, StatusCode::CONFLICT, "totp_not_enabled");

    // Bob's own confirmation changed nothing of Ana's, and his account
    // was told nothing.
    assert!(
        mails(&app, "bob@example.com", "Two-factor")
            .await
            .is_empty()
    );
}

/// Turning two-factor off without a recent confirmation takes the password
/// and a code, as before; a wrong password is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn turning_two_factor_off_unconfirmed_takes_the_password(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let (secret, _) = turn_on(&app, &ana.auth).await;
    age_confirmations(&app, &ana, 11).await;
    let code = totp(&secret, app.clock.now().timestamp());
    let wrong = app
        .post(
            "/api/v1/me/2fa/totp/disable",
            &ana.auth,
            json!({ "password": "not the passphrase", "code": code }),
        )
        .await;
    refused(&wrong, StatusCode::UNAUTHORIZED, "invalid_credentials");
    let right = app
        .post(
            "/api/v1/me/2fa/totp/disable",
            &ana.auth,
            json!({ "password": PASSWORD, "code": code }),
        )
        .await;
    assert_eq!(right.status, StatusCode::NO_CONTENT, "{}", right.body);
}

/// A new password is mailed to the account's address, once, and recorded.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_password_is_mailed_once(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    let reply = app
        .post(
            "/api/v1/me/password",
            &ana.auth,
            json!({ "current_password": PASSWORD, "new_password": "another long passphrase" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    let sent = mails(&app, "ana@example.com", "Your UNA password was changed").await;
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("https://app.example/settings/security"));
    // Running every job again sends nothing more.
    assert_eq!(
        mails(&app, "ana@example.com", "Your UNA password was changed")
            .await
            .len(),
        1
    );
    assert_eq!(audited(&app, &ana, "account.password_change").await, 1);
}

/// Every session of the account but this one signs out in one request,
/// with what would let one back in; other accounts' sessions stay.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn other_sessions_sign_out_in_one_request(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    let second = sign_in(&app, "ana@example.com").await;
    let third = sign_in(&app, "ana@example.com").await;
    let bob = app.member("bob").await;

    let guest = app
        .post("/api/v1/me/sessions/revoke-others", &Auth::None, json!({}))
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    let reply = app
        .post("/api/v1/me/sessions/revoke-others", &second, json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["revoked"], 2);
    for gone in [&ana.auth, &third] {
        assert_eq!(
            app.get("/api/v1/me", gone).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    let sessions = app.get("/api/v1/me/sessions", &second).await;
    assert_eq!(sessions.body.as_array().unwrap().len(), 1);
    assert_eq!(sessions.body[0]["current"], true);
    assert_eq!(
        app.get("/api/v1/me", &bob.auth).await.status,
        StatusCode::OK
    );
    assert_eq!(
        audited(
            &app,
            &Member {
                auth: second.clone(),
                ..ana.clone()
            },
            "account.sessions_revoke"
        )
        .await,
        1
    );
    // Nothing left to sign out: nothing recorded.
    let again = app
        .post("/api/v1/me/sessions/revoke-others", &second, json!({}))
        .await;
    assert_eq!(again.body["revoked"], 0);
    assert_eq!(audited(&app, &ana, "account.sessions_revoke").await, 1);
}

async fn confirm_code(app: &TestApp, auth: &Auth, code: &str) -> Reply {
    app.post("/api/v1/me/confirm", auth, json!({ "email_code": code }))
        .await
}

async fn change_email(app: &TestApp, auth: &Auth, email: &str) -> Reply {
    app.post(
        "/api/v1/me/email",
        auth,
        json!({ "email": email, "current_password": PASSWORD }),
    )
    .await
}

/// The code the mail beside the link carries, as the mail writes it.
fn code_in(mail: &str) -> String {
    let at = mail.find("asked:\n\n").unwrap() + "asked:\n\n".len();
    mail[at..].lines().next().unwrap().trim().to_owned()
}

/// An account without a password confirms from a mail: the code in it
/// works for the session that asked alone, once, within its 15 minutes, and
/// five wrong codes spend it. Tries count with the password's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mailed_code_confirms_the_session_that_asked(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    let other_session = sign_in(&app, "ana@example.com").await;
    let bob = app.member("bob").await;
    // Ana signs in only through a provider now.
    sqlx::query("UPDATE accounts SET password_hash = NULL WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
    let ask = || app.post("/api/v1/me/confirm/email", &ana.auth, json!({}));
    let latest = || async {
        let sent = mails(&app, "ana@example.com", "Confirm it's you").await;
        code_in(sent.last().unwrap())
    };

    // Nothing asked: no code works.
    refused(
        &confirm_code(&app, &ana.auth, "ABCD-EFGH").await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );
    assert_eq!(ask().await.status, StatusCode::ACCEPTED);
    let sent = mails(&app, "ana@example.com", "Confirm it's you").await;
    assert_eq!(sent.len(), 1, "one mail, however often its job runs");
    assert!(sent[0].contains("https://app.example/confirm?token="));
    let code = latest().await;
    assert_eq!(code.len(), 9, "{code}");

    // Wrong, another session's, another account's: refused alike.
    refused(
        &confirm_code(&app, &ana.auth, "0000-0000").await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );
    refused(
        &confirm_code(&app, &other_session, &code).await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );
    let bobs = app
        .post(
            "/api/v1/me/confirm",
            &bob.auth,
            json!({ "password": PASSWORD, "email_code": code }),
        )
        .await;
    assert_eq!(
        bobs.status,
        StatusCode::OK,
        "Bob confirms with his password"
    );
    assert_eq!(
        app.get("/api/v1/me", &other_session).await.body["confirmed_until"],
        Value::Null
    );

    // Typed loosely, it confirms this session, once.
    let typed = code.to_lowercase().replace('-', " ");
    let ok = confirm_code(&app, &ana.auth, &typed).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    assert!(app.get("/api/v1/me", &ana.auth).await.body["confirmed_until"].is_string());
    refused(
        &confirm_code(&app, &ana.auth, &code).await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );

    // Five wrong codes spend it: the right one fails after.
    sqlx::query("DELETE FROM rate_limits")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(ask().await.status, StatusCode::ACCEPTED);
    let code = latest().await;
    for _ in 0..5 {
        refused(
            &confirm_code(&app, &ana.auth, "0000-0000").await,
            StatusCode::UNAUTHORIZED,
            "invalid_email_code",
        );
    }
    refused(
        &confirm_code(&app, &ana.auth, &code).await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );

    // Past its 15 minutes, likewise; a new mail replaces the one before.
    assert_eq!(ask().await.status, StatusCode::ACCEPTED);
    let first = latest().await;
    assert_eq!(ask().await.status, StatusCode::ACCEPTED);
    let second = latest().await;
    refused(
        &confirm_code(&app, &ana.auth, &first).await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );
    sqlx::query(
        "UPDATE auth_tokens SET expires_at = now() - interval '1 second'
         WHERE account_id = $1 AND purpose = 'email_confirm'",
    )
    .bind(ana.account_id.get())
    .execute(app.state().db().rw())
    .await
    .unwrap();
    refused(
        &confirm_code(&app, &ana.auth, &second).await,
        StatusCode::UNAUTHORIZED,
        "invalid_email_code",
    );
    // Ten tries in 15 minutes, counted with the password's.
    for _ in 0..2 {
        refused(
            &confirm_code(&app, &ana.auth, &second).await,
            StatusCode::UNAUTHORIZED,
            "invalid_email_code",
        );
    }
    assert_eq!(
        confirm_code(&app, &ana.auth, &second).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

/// The token a mail to `to` links to, the last one sent.
async fn link_to(app: &TestApp, to: &str, subject: &str) -> String {
    let sent = mails(app, to, subject).await;
    let body = sent.last().unwrap();
    let start = body.find("token=").unwrap() + "token=".len();
    body[start..].split_whitespace().next().unwrap().to_owned()
}

/// A confirmed address stays the account's until the new one is proved:
/// sign-in and mail keep using it, it is told of the change while it can
/// still be stopped, and of the change once made. Cancelling drops the
/// change and its link.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_address_waits_until_it_is_proved(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    let guest = app
        .post(
            "/api/v1/me/email",
            &Auth::None,
            json!({ "email": "x@example.com", "current_password": PASSWORD }),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let cancel = app.delete("/api/v1/me/email/pending", &Auth::None).await;
    assert_eq!(cancel.status, StatusCode::UNAUTHORIZED);

    // A reset link mailed to the address in use before the change.
    app.post(
        "/api/v1/auth/password/forgot",
        &Auth::None,
        json!({ "email": "ana@example.com" }),
    )
    .await;
    let reset = link_to(&app, "ana@example.com", "Reset your").await;

    assert_eq!(
        change_email(&app, &ana.auth, "ana@new.example")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let email = app.get("/api/v1/me/email", &ana.auth).await;
    assert_eq!(email.body["email"], "ana@example.com");
    assert_eq!(email.body["email_verified"], true);
    assert_eq!(email.body["pending"], "ana@new.example");
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["email"], "ana@example.com");
    assert_eq!(me.body["roles"], json!(["member"]), "still confirmed");
    // The address in use still signs in, and was told where the change goes.
    sign_in(&app, "ana@example.com").await;
    let told = mails(&app, "ana@example.com", "A change of your UNA account").await;
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("ana@new.example"));
    assert!(told[0].contains("https://app.example/settings/account"));
    assert_eq!(audited(&app, &ana, "account.email_change_request").await, 1);

    // Cancelled, its link opens nothing.
    let link = link_to(&app, "ana@new.example", "Confirm your email").await;
    assert_eq!(
        app.delete("/api/v1/me/email/pending", &ana.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get("/api/v1/me/email", &ana.auth).await.body["pending"],
        Value::Null
    );
    let opened = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": link }),
        )
        .await;
    refused(&opened, StatusCode::UNAUTHORIZED, "invalid_token");
    assert_eq!(audited(&app, &ana, "account.email_change_cancel").await, 1);

    // Asked again, the link resent goes to the new address; opened, the
    // new address is the account's, confirmed.
    assert_eq!(
        change_email(&app, &ana.auth, "ana@new.example")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.post("/api/v1/auth/email/resend", &ana.auth, json!({}))
            .await
            .status,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        mails(&app, "ana@new.example", "Confirm your email")
            .await
            .len(),
        3
    );
    let link = link_to(&app, "ana@new.example", "Confirm your email").await;
    let opened = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": link }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::NO_CONTENT, "{}", opened.body);
    let email = app.get("/api/v1/me/email", &ana.auth).await;
    assert_eq!(email.body["email"], "ana@new.example");
    assert_eq!(email.body["email_verified"], true);
    assert_eq!(email.body["pending"], Value::Null);
    let changed = mails(
        &app,
        "ana@example.com",
        "Your UNA account's email address was changed",
    )
    .await;
    assert_eq!(changed.len(), 1);
    assert!(changed[0].contains("ana@new.example"));
    assert_eq!(audited(&app, &ana, "account.email_change").await, 1);
    // Opened again, nothing.
    let again = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": link }),
        )
        .await;
    refused(&again, StatusCode::UNAUTHORIZED, "invalid_token");
    // The old address signs in no more, and its reset link is spent.
    let old = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "ana@example.com", "password": PASSWORD, "client": "native" }),
        )
        .await;
    refused(&old, StatusCode::UNAUTHORIZED, "invalid_credentials");
    sign_in(&app, "ana@new.example").await;
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": reset, "password": "another long passphrase" }),
        )
        .await;
    refused(&reset, StatusCode::UNAUTHORIZED, "invalid_token");
}

/// Someone else may take the new address while the change waits: the link
/// then answers that it's taken, and the account keeps its address. Asking
/// for the address in use drops the change. An address nobody confirmed is
/// replaced at once, and isn't told.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_waiting_address_can_be_taken_or_dropped(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    assert_eq!(
        change_email(&app, &ana.auth, "shared@example.com")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let link = link_to(&app, "shared@example.com", "Confirm your email").await;
    // Bob signs up with it meanwhile.
    let bob = app.member("shared").await;
    let opened = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": link }),
        )
        .await;
    refused(&opened, StatusCode::CONFLICT, "email_taken");
    let email = app.get("/api/v1/me/email", &ana.auth).await;
    assert_eq!(email.body["email"], "ana@example.com");
    // Asking for it now is refused at once.
    refused(
        &change_email(&app, &ana.auth, "shared@example.com").await,
        StatusCode::CONFLICT,
        "email_taken",
    );

    // The address in use, asked for again, drops a change that waits.
    assert_eq!(
        change_email(&app, &ana.auth, "ana@later.example")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        change_email(&app, &ana.auth, "ANA@example.com")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get("/api/v1/me/email", &ana.auth).await.body["pending"],
        Value::Null
    );

    // An unconfirmed address: replaced at once, nothing told to it.
    sqlx::query("UPDATE accounts SET email_verified_at = NULL WHERE id = $1")
        .bind(bob.account_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        change_email(&app, &bob.auth, "bob@example.com")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let email = app.get("/api/v1/me/email", &bob.auth).await;
    assert_eq!(email.body["email"], "bob@example.com");
    assert_eq!(email.body["email_verified"], false);
    assert_eq!(email.body["pending"], Value::Null);
    assert!(
        mails(&app, "shared@example.com", "A change of your")
            .await
            .is_empty()
    );
}

/// A password set from a reset link is told to the address too, once
/// however often its job runs, and recorded.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_password_reset_by_mail_is_told_once(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    app.post(
        "/api/v1/auth/password/forgot",
        &Auth::None,
        json!({ "email": "ana@example.com" }),
    )
    .await;
    let token = link_to(&app, "ana@example.com", "Reset your").await;
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "another long passphrase" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.body);
    let told = mails(&app, "ana@example.com", "Your UNA password was changed").await;
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("https://app.example/settings/security"));
    assert_eq!(
        mails(&app, "ana@example.com", "Your UNA password was changed")
            .await
            .len(),
        1,
        "running the jobs again sends nothing more"
    );
    let recorded: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit
         WHERE action = 'account.password_change' AND subject_account_id = $1
           AND details->>'by' = 'reset'",
    )
    .bind(ana.account_id.get())
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(recorded, 1);
}

/// Deleting an account takes this session's recent confirmation, which
/// asks for the authenticator's code when two-factor is on; a password
/// alone deletes only an account without two-factor.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_an_account_with_two_factor_takes_a_confirmation(pool: PgPool) {
    let app = site(&pool).await;
    let ana = app.member("ana").await;
    let other_session = sign_in(&app, "ana@example.com").await;
    app.confirm(&ana).await;
    let (secret, _) = turn_on(&app, &ana.auth).await;
    age_confirmations(&app, &ana, 11).await;
    // With two-factor on, a confirmation takes the authenticator's code.
    let confirm = |auth: Auth| {
        let app = &app;
        let secret = secret.clone();
        async move {
            app.clock.advance(chrono::Duration::seconds(30));
            let code = totp(&secret, app.clock.now().timestamp());
            let reply = app
                .post(
                    "/api/v1/me/confirm",
                    &auth,
                    json!({ "password": PASSWORD, "code": code }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        }
    };

    // The right password, two-factor on, nothing confirmed: not enough.
    let reply = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": PASSWORD }),
        )
        .await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    // Another session's confirmation is no confirmation of this one.
    confirm(other_session).await;
    let reply = app.post("/api/v1/me/delete", &ana.auth, json!({})).await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");

    // This session's confirmation deletes it with no password sent.
    confirm(ana.auth.clone()).await;
    let reply = app.post("/api/v1/me/delete", &ana.auth, json!({})).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);

    // Without two-factor a password still deletes an account, and sending
    // none asks for a confirmation rather than calling it wrong.
    let bob = app.member("bob").await;
    let reply = app.post("/api/v1/me/delete", &bob.auth, json!({})).await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    let reply = app
        .post(
            "/api/v1/me/delete",
            &bob.auth,
            json!({ "current_password": PASSWORD }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}
