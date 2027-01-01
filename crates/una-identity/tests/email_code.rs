//! Signing in and up with a code sent by email.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Clock;
use una_identity::IdentitySettings;
use una_identity::external::{ProviderSwitches, SignInSettings};
use una_testkit::{Auth, Reply, TestApp};

mod idp;
use idp::{app, bearer, callback, count, start, totp, two_factor_on, update};

const SEND: &str = "/api/v1/auth/email-code";
const VERIFY: &str = "/api/v1/auth/email-code/verify";

async fn on(pool: &PgPool) -> (TestApp, std::sync::Arc<idp::Idp>) {
    let (app, idp) = app(pool).await;
    let settings = SignInSettings {
        email_code: true,
        ..Default::default()
    };
    update(&app, settings).await;
    (app, idp)
}

/// Asks for a code for `email`; the flow's secret.
async fn ask(app: &TestApp, email: &str) -> String {
    let asked = app.post(SEND, &Auth::None, json!({ "email": email })).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    asked.body["flow"].as_str().unwrap().to_owned()
}

/// The code last mailed to `email`.
async fn mailed(app: &TestApp, email: &str) -> Option<String> {
    let mails = app.emails().await;
    let mail = mails
        .iter()
        .rfind(|m| m.to == email && m.subject.contains("code to sign in"))?;
    let line = mail.body.lines().find(|l| {
        l.len() == 9
            && l.chars().enumerate().all(|(i, c)| {
                if i == 4 {
                    c == '-'
                } else {
                    c.is_ascii_alphanumeric()
                }
            })
    });
    Some(line.unwrap().to_owned())
}

async fn enter(app: &TestApp, flow: &str, code: &str, extra: Value) -> Reply {
    let mut body = json!({ "flow": flow, "code": code, "client": "native" });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    app.post(VERIFY, &Auth::None, body).await
}

fn refused(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(
        (reply.status, reply.code()),
        (status, Some(code)),
        "{}",
        reply.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_code_makes_an_account_and_signs_it_in_again(pool: PgPool) {
    let (app, _) = on(&pool).await;
    let flow = ask(&app, "ana@example.com").await;
    let code = mailed(&app, "ana@example.com").await.unwrap();

    // Asked for a name only once the code is right, and it still works.
    let nameless = enter(&app, &flow, &code, json!({})).await;
    assert_eq!(nameless.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(nameless.body["errors"][0]["field"], "display_name");
    assert_eq!(nameless.body["errors"][0]["code"], "required");

    let typed = code.to_lowercase().replace('-', " ");
    let made = enter(&app, &flow, &typed, json!({ "display_name": "Ana" })).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.body["new_account"], true);
    let me = app.get("/api/v1/me", &bearer(&made)).await;
    assert_eq!(me.body["account"]["email_verified"], true, "{}", me.body);
    assert_eq!(me.body["account"]["has_password"], false);
    assert_eq!(me.body["profiles"][0]["display_name"], "Ana");

    let again = enter(&app, &flow, &code, json!({ "display_name": "Ana" })).await;
    refused(&again, StatusCode::UNAUTHORIZED, "invalid_token");

    let flow = ask(&app, "ANA@example.com").await;
    let code = mailed(&app, "ana@example.com").await.unwrap();
    let back = enter(&app, &flow, &code, json!({})).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.body);
    assert_eq!(back.body["new_account"], false);
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 1);
    // What was mailed is kept as a MAC, and nothing once it's used.
    assert_eq!(count(&pool, "SELECT count(*) FROM sign_in_codes").await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_code_works_only_where_it_was_asked_for_and_not_for_long(pool: PgPool) {
    let (app, _) = on(&pool).await;
    let ana = app.member("ana").await;
    let mine = ask(&app, "ana@example.com").await;
    let code = mailed(&app, "ana@example.com").await.unwrap();
    // Someone else asked too, in their own browser: what reached the mailbox
    // for one flow is nothing to the other.
    let theirs = ask(&app, "ana@example.com").await;
    let other = enter(&app, &theirs, &code, json!({})).await;
    refused(&other, StatusCode::UNAUTHORIZED, "invalid_code");
    let made_up = enter(&app, "nothing", &code, json!({})).await;
    refused(&made_up, StatusCode::UNAUTHORIZED, "invalid_token");

    // Five wrong ones end a flow, also for the right code.
    for _ in 0..4 {
        let wrong = enter(&app, &theirs, "0000-0000", json!({})).await;
        refused(&wrong, StatusCode::UNAUTHORIZED, "invalid_code");
    }
    let code_of_theirs = mailed(&app, "ana@example.com").await.unwrap();
    let late = enter(&app, &theirs, &code_of_theirs, json!({})).await;
    refused(&late, StatusCode::UNAUTHORIZED, "invalid_token");

    // The first one still works, and isn't changed by theirs; not once it is
    // over.
    sqlx::query("UPDATE sign_in_codes SET expires_at = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    let over = enter(&app, &mine, &code, json!({})).await;
    refused(&over, StatusCode::UNAUTHORIZED, "invalid_token");
    let sessions = app.get("/api/v1/me/sessions", &ana.auth).await;
    assert_eq!(sessions.body.as_array().map(Vec::len), Some(1));
}

/// The database finds `kim` by a Kelvin sign, which is another mailbox.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_code_goes_to_the_accounts_address_not_to_one_like_it(pool: PgPool) {
    let (app, _) = on(&pool).await;
    let like = "\u{212a}im@example.com";
    // Asked for before the account was there: it isn't signed in to.
    let early = ask(&app, like).await;
    let early_code = mailed(&app, like).await;
    app.member("kim").await;
    let found: i64 =
        sqlx::query_scalar("SELECT count(*) FROM accounts WHERE email = ($1::text)::citext")
            .bind(like)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(found, 1, "the case this is about");
    let before = app.emails().await.len();
    ask(&app, like).await;
    let sent = app.emails().await;
    let to: Vec<_> = sent[before..].iter().map(|m| m.to.as_str()).collect();
    assert_eq!(to, ["kim@example.com"]);
    let late = enter(&app, &early, &early_code.unwrap(), json!({})).await;
    refused(&late, StatusCode::UNAUTHORIZED, "invalid_token");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn asking_tells_nothing_about_an_address(pool: PgPool) {
    let (app, _) = on(&pool).await;
    app.member("ana").await;
    let gone = app.member("gone").await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(gone.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let closed = IdentitySettings {
        allow_registration: false,
        ..Default::default()
    };
    update(&app, closed).await;
    let mut answers = Vec::new();
    for who in ["ana", "gone", "nobody"] {
        let email = format!("{who}@example.com");
        let asked = app.post(SEND, &Auth::None, json!({ "email": email })).await;
        let flow = asked.body["flow"].as_str().unwrap().to_owned();
        let mut statuses = vec![asked.status.as_u16().to_string()];
        for _ in 0..6 {
            let wrong = enter(&app, &flow, "0000-0000", json!({})).await;
            statuses.push(wrong.code().unwrap().to_owned());
        }
        answers.push(statuses);
        let sent = mailed(&app, &email).await.is_some();
        assert_eq!(sent, who == "ana", "{who}");
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0], answers[2]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_that_does_not_use_codes_sends_none(pool: PgPool) {
    let (app, _) = on(&pool).await;
    app.member("ana").await;
    let flow = ask(&app, "ana@example.com").await;
    let code = mailed(&app, "ana@example.com").await.unwrap();
    update(&app, SignInSettings::default()).await;
    let asked = app
        .post(SEND, &Auth::None, json!({ "email": "ana@example.com" }))
        .await;
    refused(&asked, StatusCode::FORBIDDEN, "email_code_off");
    // One mailed before it was switched off doesn't sign in either.
    let late = enter(&app, &flow, &code, json!({})).await;
    refused(&late, StatusCode::FORBIDDEN, "email_code_off");
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(discovery.body["sign_in"]["email_code"], false);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_factor_is_asked_for_after_the_code(pool: PgPool) {
    let (app, _) = on(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let secret = two_factor_on(&app, &ana.auth).await;
    let flow = ask(&app, "ana@example.com").await;
    let code = mailed(&app, "ana@example.com").await.unwrap();
    let asked = enter(&app, &flow, &code, json!({})).await;
    assert_eq!(
        asked.body["status"], "two_factor_required",
        "{}",
        asked.body
    );
    assert!(asked.body.get("session").is_none());
    app.clock.advance(chrono::Duration::seconds(60));
    let second = json!({ "challenge": asked.body["challenge"],
        "code": totp(&secret, app.clock.now().timestamp()) });
    let done = app
        .post("/api/v1/auth/2fa/verify", &Auth::None, second)
        .await;
    assert_eq!(done.body["status"], "signed_in", "{}", done.body);
}

/// Whoever signed up with someone else's address keeps nothing once its
/// owner comes in with a code.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_mailbox_takes_an_account_nobody_had_confirmed(pool: PgPool) {
    let (app, _) = on(&pool).await;
    let squatter = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({ "email": "ana@example.com", "password": "a long passphrase",
                "display_name": "Not Ana", "client": "native" }),
        )
        .await;
    let squatter = Auth::Bearer(squatter.body["session"]["token"].as_str().unwrap().into());
    let flow = ask(&app, "ana@example.com").await;
    let code = mailed(&app, "ana@example.com").await.unwrap();
    let ana = enter(&app, &flow, &code, json!({})).await;
    assert_eq!(ana.status, StatusCode::OK, "{}", ana.body);
    app.sync().await;
    let me = app.get("/api/v1/me", &bearer(&ana)).await;
    assert_eq!(me.body["account"]["has_password"], false);
    assert_eq!(me.body["account"]["email_verified"], true);
    let out = app.get("/api/v1/me", &squatter).await;
    assert_eq!(out.status, StatusCode::UNAUTHORIZED);
    let login = json!({ "email": "ana@example.com", "password": "a long passphrase" });
    let login = app.post("/api/v1/auth/login", &Auth::None, login).await;
    refused(&login, StatusCode::UNAUTHORIZED, "invalid_credentials");
    let told = app.emails().await;
    assert!(told.iter().any(|m| m.subject.contains("was removed")));

    // A confirmed account keeps its password.
    app.member("bob").await;
    let flow = ask(&app, "bob@example.com").await;
    let code = mailed(&app, "bob@example.com").await.unwrap();
    enter(&app, &flow, &code, json!({})).await;
    let kept = count(
        &pool,
        "SELECT count(*) FROM accounts WHERE email = 'bob@example.com' AND password_hash IS NOT NULL",
    )
    .await;
    assert_eq!(kept, 1);
}

/// With passwords off, a mailbox doesn't stand for the provider that signs
/// its account in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_provider_that_vouches_is_not_gone_around(pool: PgPool) {
    let (app, idp) = on(&pool).await;
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, json!({}));
    callback(&app, "idp", &Auth::None, &code, &started).await;
    // Asked while passwords sign in, entered once they don't.
    let early = ask(&app, "ana@example.com").await;
    let early_code = mailed(&app, "ana@example.com").await.unwrap();
    let only_providers = SignInSettings {
        password: false,
        email_code: true,
        providers: std::collections::BTreeMap::from([("idp".into(), ProviderSwitches::default())]),
    };
    update(&app, only_providers).await;
    let before = app.emails().await.len();
    let flow = ask(&app, "ana@example.com").await;
    let sent = app.emails().await;
    assert_eq!(sent.len(), before + 1);
    assert!(
        sent[before].body.contains("signs in with"),
        "{}",
        sent[before].body
    );
    let guess = enter(&app, &flow, "0000-0000", json!({})).await;
    refused(&guess, StatusCode::UNAUTHORIZED, "invalid_code");
    let late = enter(&app, &early, &early_code, json!({})).await;
    refused(&late, StatusCode::FORBIDDEN, "sign_in_with_provider");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn codes_are_sent_so_often_and_no_more(pool: PgPool) {
    let (app, _) = on(&pool).await;
    for _ in 0..5 {
        ask(&app, "ana@example.com").await;
    }
    let sixth = app
        .post(SEND, &Auth::None, json!({ "email": "Ana@example.com" }))
        .await;
    refused(&sixth, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    ask(&app, "bob@example.com").await;
    let bad = app
        .post(SEND, &Auth::None, json!({ "email": "nobody" }))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}
