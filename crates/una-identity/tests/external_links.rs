//! Linking a provider to a signed-in account and removing a link
//! (docs/sign-in-providers.md, O4), with the stand-in provider of
//! `idp`: who may link, whose session finishes a link, which link stays
//! as the last way in, and what the account's address is told.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_identity::external::{ProviderSwitches, SignInSettings};
use una_testkit::{Auth, Member, Reply, TestApp};

mod idp;
use idp::*;

const LIST: &str = "/api/v1/me/external-identities";
const ADDED: &str = "A new way to sign in";
const REMOVED: &str = "A way to sign in";

fn refused(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(
        (reply.status, reply.code()),
        (status, Some(code)),
        "{}",
        reply.body
    );
}

/// The mails to `to` whose subject starts with `subject`. Reading them
/// runs every queued job twice, so a mail counted once was sent once.
async fn mails(app: &TestApp, to: &str, subject: &str) -> Vec<String> {
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.to == to && e.subject.starts_with(subject))
        .map(|e| e.body)
        .collect()
}

async fn link_as(app: &TestApp, idp: &Idp, provider: &str, auth: &Auth, extra: Value) -> Reply {
    let started = start(app, provider, auth, json!({ "purpose": "link" })).await;
    let code = idp.approve(&started, extra);
    callback(app, provider, auth, &code, &started).await
}

/// Another session of the member's account, signed in with its password.
async fn another_session(app: &TestApp, name: &str) -> Auth {
    let reply = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": format!("{name}@example.com"), "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    bearer(&reply)
}

async fn links(pool: &PgPool, account: una_core::Id) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT provider, subject FROM external_identities WHERE account_id = $1 ORDER BY provider",
    )
    .bind(account.get())
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Makes the session's confirmation older than its ten minutes.
async fn confirmation_lapses(app: &TestApp, pool: &PgPool, member: &Member) {
    sqlx::query(
        "UPDATE sessions SET confirmed_at = now() - interval '11 minutes' WHERE account_id = $1",
    )
    .bind(member.account_id.get())
    .execute(pool)
    .await
    .unwrap();
    app.sync().await;
}

/// Two providers served by one stand-in each: `idp`, whose word on an
/// email is taken, and `loose`, whose isn't.
async fn two_providers(pool: &PgPool) -> (TestApp, Arc<Idp>, Arc<Idp>) {
    let idp = serve("{base}").await;
    let loose = serve("{base}").await;
    let app = app_with(
        pool,
        json!({
            "idp": { "kind": "oidc", "name": "Stand-in", "issuer": idp.base, "client_id": CLIENT, "client_secret": SECRET },
            "loose": { "kind": "oidc", "name": "Loose", "issuer": loose.base, "client_id": CLIENT, "client_secret": SECRET, "trust_email": false },
        }),
    )
    .await;
    idp.at(&app);
    loose.at(&app);
    (app, idp, loose)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_links_a_provider_from_a_confirmed_session(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    assert_eq!(app.get(LIST, &ana.auth).await.body, json!([]));
    assert_eq!(
        app.get(LIST, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );

    // A guest links nothing, and neither does a session that hasn't just
    // confirmed it's the owner's.
    let guest = start_as(&app, "idp", &Auth::None, json!({ "purpose": "link" })).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "{}", guest.body);
    let unconfirmed = start_as(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    refused(&unconfirmed, StatusCode::FORBIDDEN, "confirmation_required");
    app.confirm(&ana).await;
    confirmation_lapses(&app, &pool, &ana).await;
    let stale = start_as(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    refused(&stale, StatusCode::FORBIDDEN, "confirmation_required");
    assert_eq!(count(&pool, "SELECT count(*) FROM external_flows").await, 0);

    app.confirm(&ana).await;
    let sessions = count(&pool, "SELECT count(*) FROM sessions").await;
    let started = start(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    // A link asks for no fresh sign-in at the provider: the session was
    // confirmed here.
    assert!(!started.query.contains_key("prompt"));
    assert!(!started.query.contains_key("max_age"));
    // Whoever the provider says, whatever their email.
    let code = idp.approve(
        &started,
        json!({ "sub": "ana-there", "email": "someone@elsewhere.example" }),
    );
    let linked = callback(&app, "idp", &ana.auth, &code, &started).await;
    assert_eq!(linked.status, StatusCode::OK, "{}", linked.body);
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
    let identity = &linked.body["identity"];
    assert_eq!(identity["provider"], "idp");
    assert_eq!(identity["name"], "Stand-in");
    assert_eq!(identity["kind"], "oidc");
    assert_eq!(identity["offered"], true);
    assert_eq!(identity["email"], "someone@elsewhere.example");
    // Its address isn't the account's: it doesn't vouch for it.
    assert_eq!(identity["vouches"], false);
    // The account has a password, so the link may go again.
    assert_eq!(identity["can_remove"], true);
    // No session was made, and the answer holds none.
    assert!(linked.body.get("session").is_none());
    assert_eq!(
        count(&pool, "SELECT count(*) FROM sessions").await,
        sessions
    );
    assert_eq!(
        links(&pool, ana.account_id).await,
        [("idp".to_owned(), "ana-there".to_owned())]
    );
    let listed = app.get(LIST, &ana.auth).await;
    assert_eq!(listed.body, json!([identity]), "{}", listed.body);

    // The address hears of it once, however often the job runs.
    let told = mails(&app, "ana@example.com", ADDED).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Stand-in"), "{}", told[0]);
    assert_eq!(mails(&app, "ana@example.com", ADDED).await.len(), 1);

    // The person at the provider now signs in to the account.
    let back = sign_in(&app, &idp, json!({ "sub": "ana-there" })).await;
    let through = bearer(&back);
    assert_eq!(app.get(LIST, &through).await.body[0]["provider"], "idp");
    assert_eq!(
        count(&pool, "SELECT count(*) FROM accounts").await,
        1,
        "nobody signed up"
    );

    // One link to a provider: a second is refused before the provider is
    // asked.
    let again = start_as(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    refused(&again, StatusCode::CONFLICT, "external_provider_linked");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_flows_started_together_make_one_link(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let first = start(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    let second = start(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    let code = idp.approve(&first, json!({ "sub": "one" }));
    let linked = callback(&app, "idp", &ana.auth, &code, &first).await;
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
    // The flow started before the link was made finds it at its callback,
    // whoever it names at the provider.
    let code = idp.approve(&second, json!({ "sub": "two" }));
    let late = callback(&app, "idp", &ana.auth, &code, &second).await;
    refused(&late, StatusCode::CONFLICT, "external_provider_linked");
    assert_eq!(
        links(&pool, ana.account_id).await,
        [("idp".to_owned(), "one".to_owned())]
    );
    assert_eq!(mails(&app, "ana@example.com", ADDED).await.len(), 1);
}

/// A link is finished by the session that started it and by no other:
/// not a guest, not another account, not the account's own other session,
/// and not without the secret the starting client kept. So nobody plants
/// their own provider account on someone else's account by sending their
/// browser to a callback.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_is_finished_only_by_the_session_that_started_it(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    let bo = app.member("bob").await;
    app.confirm(&ana).await;
    app.confirm(&bo).await;
    let elsewhere = another_session(&app, "ana").await;
    let confirmed = app
        .post(
            "/api/v1/me/confirm",
            &elsewhere,
            json!({ "password": "a long passphrase" }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);

    // Bo starts a link and approves it as himself at the provider, then
    // gets Ana's browser to post his code, state and secret.
    let planted = start(&app, "idp", &bo.auth, json!({ "purpose": "link" })).await;
    let code = idp.approve(&planted, json!({ "sub": "bo-there" }));
    let reply = callback(&app, "idp", &ana.auth, &code, &planted).await;
    refused(&reply, StatusCode::UNAUTHORIZED, "external_state_invalid");
    // The state is spent: his own callback doesn't finish it either.
    let reply = callback(&app, "idp", &bo.auth, &code, &planted).await;
    refused(&reply, StatusCode::UNAUTHORIZED, "external_state_invalid");

    // Ana's link, posted by anyone but the session that started it.
    for (case, auth) in [
        ("a guest", &Auth::None),
        ("another account", &bo.auth),
        ("the account's other session", &elsewhere),
    ] {
        let started = start(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
        let code = idp.approve(&started, json!({ "sub": "ana-there" }));
        let reply = callback(&app, "idp", auth, &code, &started).await;
        refused(&reply, StatusCode::UNAUTHORIZED, "external_state_invalid");
        // And once tried, not by its own session either.
        let reply = callback(&app, "idp", &ana.auth, &code, &started).await;
        assert_eq!(reply.code(), Some("external_state_invalid"), "{case}");
    }
    // The right session without the secret its client kept.
    let started = start(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    let code = idp.approve(&started, json!({ "sub": "ana-there" }));
    let mut other = started.clone();
    other.flow = planted.flow.clone();
    let reply = callback(&app, "idp", &ana.auth, &code, &other).await;
    refused(&reply, StatusCode::UNAUTHORIZED, "external_state_invalid");

    // A link's flow doesn't sign anyone in, and a sign-in's flow links
    // nobody to the session that posts it: the purpose is the flow's.
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(
        &started,
        json!({ "sub": "cy-there", "email": "cy@example.com" }),
    );
    let reply = callback(&app, "idp", &ana.auth, &code, &started).await;
    assert_eq!(reply.body["status"], "signed_in", "{}", reply.body);
    assert_eq!(reply.body["new_account"], true);

    // No code of a refused callback reached the provider, and nobody was
    // linked or told anything.
    assert_eq!(idp.token_calls(), 1);
    assert!(links(&pool, ana.account_id).await.is_empty());
    assert!(links(&pool, bo.account_id).await.is_empty());
    for address in ["ana@example.com", "bob@example.com"] {
        assert!(mails(&app, address, ADDED).await.is_empty());
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_linked_to_another_account_is_never_moved(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    // Bo signed up through the provider; Cy has an account with a password
    // and an address the provider will name.
    let bo = bearer(
        &sign_in(
            &app,
            &idp,
            json!({ "sub": "bo-there", "email": "bo@example.com" }),
        )
        .await,
    );
    let ana = app.member("ana").await;
    let cy = app.member("cyd").await;
    app.confirm(&ana).await;

    let taken = link_as(&app, &idp, "idp", &ana.auth, json!({ "sub": "bo-there" })).await;
    refused(&taken, StatusCode::CONFLICT, "external_identity_taken");
    // Nothing in the answer says whose it is.
    assert!(!taken.body.to_string().contains("bo@example.com"));
    assert!(links(&pool, ana.account_id).await.is_empty());
    assert_eq!(app.get(LIST, &bo).await.body[0]["provider"], "idp");
    assert!(mails(&app, "ana@example.com", ADDED).await.is_empty());
    assert!(mails(&app, "bo@example.com", ADDED).await.is_empty());

    // An email that is another account's links nobody to that account:
    // the link is the signed-in account's, by who the provider says.
    let linked = link_as(
        &app,
        &idp,
        "idp",
        &ana.auth,
        json!({ "sub": "ana-there", "email": "cyd@example.com" }),
    )
    .await;
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
    assert_eq!(linked.body["identity"]["vouches"], false);
    assert_eq!(
        links(&pool, ana.account_id).await,
        [("idp".to_owned(), "ana-there".to_owned())]
    );
    assert!(links(&pool, cy.account_id).await.is_empty());
    assert!(mails(&app, "cyd@example.com", ADDED).await.is_empty());
    assert_eq!(mails(&app, "ana@example.com", ADDED).await.len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_is_removed_from_a_confirmed_session_and_the_address_told(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    let bo = app.member("bob").await;
    app.confirm(&ana).await;
    let linked = link_as(&app, &idp, "idp", &ana.auth, json!({ "sub": "ana-there" })).await;
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
    let elsewhere = another_session(&app, "ana").await;
    let through = bearer(&sign_in(&app, &idp, json!({ "sub": "ana-there" })).await);
    let path = format!("{LIST}/idp");

    assert_eq!(
        app.delete(&path, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Another account has no such link: Ana's isn't its to remove.
    app.confirm(&bo).await;
    let reply = app.delete(&path, &bo.auth).await;
    refused(&reply, StatusCode::NOT_FOUND, "not_found");
    // A session that didn't confirm, or did too long ago.
    let reply = app.delete(&path, &elsewhere).await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    confirmation_lapses(&app, &pool, &ana).await;
    let reply = app.delete(&path, &ana.auth).await;
    refused(&reply, StatusCode::FORBIDDEN, "confirmation_required");
    app.confirm(&ana).await;
    for unknown in [
        "loose",
        "Not-An-Id",
        "an_id_longer_than_any_provider_could_have",
    ] {
        let reply = app.delete(&format!("{LIST}/{unknown}"), &ana.auth).await;
        refused(&reply, StatusCode::NOT_FOUND, "not_found");
    }
    assert_eq!(links(&pool, ana.account_id).await.len(), 1);
    assert!(mails(&app, "ana@example.com", REMOVED).await.is_empty());

    let removed = app.delete(&path, &ana.auth).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    assert!(links(&pool, ana.account_id).await.is_empty());
    assert_eq!(app.get(LIST, &ana.auth).await.body, json!([]));
    // Every other session ends, the one that came through the link too.
    for ended in [&elsewhere, &through] {
        assert_eq!(app.get(LIST, ended).await.status, StatusCode::UNAUTHORIZED);
    }
    let told = mails(&app, "ana@example.com", REMOVED).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Stand-in"), "{}", told[0]);
    assert!(!told[0].contains("administrators"), "{}", told[0]);
    // Gone: a second removal finds nothing and mails nothing.
    let reply = app.delete(&path, &ana.auth).await;
    refused(&reply, StatusCode::NOT_FOUND, "not_found");
    assert_eq!(mails(&app, "ana@example.com", REMOVED).await.len(), 1);

    // The person at the provider no longer reaches the account.
    let back = sign_in(
        &app,
        &idp,
        json!({ "sub": "ana-there", "email": "ana@example.com" }),
    )
    .await;
    refused(&back, StatusCode::CONFLICT, "external_link_required");
}

/// An account keeps its last way in: a link to a provider the site offers
/// goes only while a password that signs in, or a link to another
/// provider offered, is left.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_way_in_stays(pool: PgPool) {
    let (app, idp, loose) = two_providers(&pool).await;
    // Ana signed up through the provider: no password.
    let ana = bearer(&sign_in(&app, &idp, json!({})).await);
    let confirm_through = async |provider: &str, at: &Idp, sub: &str| {
        let started = start(&app, provider, &ana, json!({ "purpose": "confirm" })).await;
        let code = at.approve(&started, json!({ "sub": sub }));
        let reply = callback(&app, provider, &ana, &code, &started).await;
        assert_eq!(reply.body["status"], "confirmed", "{}", reply.body);
    };
    confirm_through("idp", &idp, "person-1").await;
    let only = app.get(LIST, &ana).await;
    assert_eq!(only.body[0]["can_remove"], false, "{}", only.body);
    let reply = app.delete(&format!("{LIST}/idp"), &ana).await;
    refused(&reply, StatusCode::CONFLICT, "last_sign_in_method");
    assert!(mails(&app, "ana@example.com", REMOVED).await.is_empty());

    // A second provider: either link may go, not both.
    let linked = link_as(&app, &loose, "loose", &ana, json!({ "sub": "ana-loose" })).await;
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
    let both = app.get(LIST, &ana).await;
    assert_eq!(
        both.body
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l["provider"].as_str().unwrap(), l["can_remove"] == true))
            .collect::<Vec<_>>(),
        [("idp", true), ("loose", true)]
    );
    // While the other isn't offered, it is no way in: the offered one
    // stays, and the one switched off may go.
    update(
        &app,
        switches(
            "loose",
            ProviderSwitches {
                enabled: false,
                ..ProviderSwitches::default()
            },
        ),
    )
    .await;
    let reply = app.delete(&format!("{LIST}/idp"), &ana).await;
    refused(&reply, StatusCode::CONFLICT, "last_sign_in_method");
    let listed = app.get(LIST, &ana).await;
    assert_eq!(listed.body[0]["can_remove"], false, "{}", listed.body);
    assert_eq!(listed.body[1]["offered"], false, "{}", listed.body);
    assert_eq!(listed.body[1]["can_remove"], true, "{}", listed.body);
    update(&app, SignInSettings::default()).await;

    let removed = app.delete(&format!("{LIST}/idp"), &ana).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let reply = app.delete(&format!("{LIST}/loose"), &ana).await;
    refused(&reply, StatusCode::CONFLICT, "last_sign_in_method");

    // A first password is another way in, where passwords sign in.
    let set = app
        .post(
            "/api/v1/me/password",
            &ana,
            json!({ "new_password": "a first long passphrase" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::NO_CONTENT, "{}", set.body);
    assert_eq!(app.get(LIST, &ana).await.body[0]["can_remove"], true);
    update(
        &app,
        SignInSettings {
            password: false,
            ..SignInSettings::default()
        },
    )
    .await;
    assert_eq!(app.get(LIST, &ana).await.body[0]["can_remove"], false);
    let reply = app.delete(&format!("{LIST}/loose"), &ana).await;
    refused(&reply, StatusCode::CONFLICT, "last_sign_in_method");
    update(&app, SignInSettings::default()).await;
    let removed = app.delete(&format!("{LIST}/loose"), &ana).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    assert_eq!(mails(&app, "ana@example.com", REMOVED).await.len(), 2);
}

/// A link to a provider the site no longer configures is no way in: it is
/// listed by its id, may always go, and never counts as the other way.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_removed_providers_link_is_no_way_in(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = bearer(&sign_in(&app, &idp, json!({})).await);
    let account: i64 = sqlx::query_scalar("SELECT id FROM accounts")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO external_identities (id, account_id, provider, subject) VALUES (1, $1, 'gone', 'x')",
    )
    .bind(account)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, json!({}));
    callback(&app, "idp", &ana, &code, &started).await;

    let listed = app.get(LIST, &ana).await;
    assert_eq!(listed.body[0]["provider"], "gone", "{}", listed.body);
    assert_eq!(listed.body[0]["name"], "gone");
    assert_eq!(listed.body[0]["kind"], Value::Null);
    assert_eq!(listed.body[0]["offered"], false);
    assert_eq!(listed.body[0]["can_remove"], true);
    assert_eq!(listed.body[1]["provider"], "idp");
    assert_eq!(listed.body[1]["can_remove"], false);
    let reply = app.delete(&format!("{LIST}/idp"), &ana).await;
    refused(&reply, StatusCode::CONFLICT, "last_sign_in_method");
    let removed = app.delete(&format!("{LIST}/gone"), &ana).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let told = mails(&app, "ana@example.com", REMOVED).await;
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("gone"), "{}", told[0]);
}

/// A link verifies the account's address only when its provider vouches
/// for that very address: verified there, its word taken, the same
/// mailbox.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_that_vouches_verifies_the_address(pool: PgPool) {
    let (app, idp, loose) = two_providers(&pool).await;
    let unverify = async |member: &Member| {
        sqlx::query("UPDATE accounts SET email_verified_at = NULL WHERE id = $1")
            .bind(member.account_id.get())
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    let verified =
        async |auth: &Auth| app.get("/api/v1/me/email", auth).await.body["email_verified"] == true;
    let ana = app.member("ana").await;
    unverify(&ana).await;
    app.confirm(&ana).await;

    // A provider whose word isn't taken, saying the very address.
    let linked = link_as(
        &app,
        &loose,
        "loose",
        &ana.auth,
        json!({ "sub": "a", "email": "ana@example.com", "email_verified": true }),
    )
    .await;
    assert_eq!(linked.body["identity"]["vouches"], false, "{}", linked.body);
    assert!(!verified(&ana.auth).await);

    // A trusted one that didn't verify it, or verified another address,
    // or one that only looks the same (U+212A KELVIN SIGN folds to `k`).
    for (n, claims) in [
        json!({ "email": "ana@example.com", "email_verified": false }),
        json!({ "email": "ana2@example.com", "email_verified": true }),
    ]
    .into_iter()
    .enumerate()
    {
        let mut claims = claims;
        claims["sub"] = json!(format!("b{n}"));
        let linked = link_as(&app, &idp, "idp", &ana.auth, claims).await;
        assert_eq!(linked.body["identity"]["vouches"], false, "{}", linked.body);
        assert!(!verified(&ana.auth).await);
        let removed = app.delete(&format!("{LIST}/idp"), &ana.auth).await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    }
    let kate = app.member("kate").await;
    unverify(&kate).await;
    app.confirm(&kate).await;
    let linked = link_as(
        &app,
        &idp,
        "idp",
        &kate.auth,
        json!({ "sub": "k", "email": "\u{212A}ate@example.com", "email_verified": true }),
    )
    .await;
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
    assert_eq!(linked.body["identity"]["vouches"], false, "{}", linked.body);
    assert!(!verified(&kate.auth).await);

    // The trusted provider verified the account's address, in another
    // case: the address is the account's verified, and the link vouches.
    let linked = link_as(
        &app,
        &idp,
        "idp",
        &ana.auth,
        json!({ "sub": "c", "email": "Ana@Example.com", "email_verified": true }),
    )
    .await;
    assert_eq!(linked.body["identity"]["vouches"], true, "{}", linked.body);
    assert!(verified(&ana.auth).await);

    // A linked person signing in when the provider has come to vouch for
    // the account's address verifies it too.
    let bo = sign_in(
        &app,
        &idp,
        json!({ "sub": "bo", "email": "bo@example.com", "email_verified": false }),
    )
    .await;
    let bo = bearer(&bo);
    assert!(!verified(&bo).await);
    let again = sign_in(
        &app,
        &idp,
        json!({ "sub": "bo", "email": "bo@example.com", "email_verified": true }),
    )
    .await;
    let bo = bearer(&again);
    assert!(verified(&bo).await);
    assert_eq!(app.get(LIST, &bo).await.body[0]["vouches"], true);
}

/// A person linked to an account by a verified email at sign-in is a new
/// way in too: the address hears of it, once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_by_email_tells_the_address(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    update(
        &app,
        switches(
            "idp",
            ProviderSwitches {
                link_by_verified_email: Some(true),
                ..ProviderSwitches::default()
            },
        ),
    )
    .await;
    let ana = app.member("ana").await;
    sqlx::query("UPDATE accounts SET password_hash = NULL WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let joined = sign_in(&app, &idp, json!({})).await;
    assert_eq!(joined.body["new_account"], false, "{}", joined.body);
    assert_eq!(links(&pool, ana.account_id).await.len(), 1);
    assert_eq!(mails(&app, "ana@example.com", ADDED).await.len(), 1);
    // Signing in through the link again adds nothing.
    sign_in(&app, &idp, json!({})).await;
    assert_eq!(mails(&app, "ana@example.com", ADDED).await.len(), 1);
}

/// A link is the session's that started it for as long as that session
/// lives: ended before the callback, or while the provider answers (a
/// reset, a new password, a sign-out elsewhere), it links nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_doesnt_outlive_its_session(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;

    // Ended while the provider answers the code: the callback was let in,
    // and the link is refused where it would be made.
    let started = start(&app, "idp", &ana.auth, json!({ "purpose": "link" })).await;
    let code = idp.approve(&started, json!({ "sub": "ana-there" }));
    *idp.ends_sessions_of.lock().unwrap() = Some((pool.clone(), ana.account_id.get()));
    let reply = callback(&app, "idp", &ana.auth, &code, &started).await;
    refused(&reply, StatusCode::UNAUTHORIZED, "external_state_invalid");
    assert_eq!(idp.token_calls(), 1, "the provider was asked");
    assert!(links(&pool, ana.account_id).await.is_empty());
    assert!(mails(&app, "ana@example.com", ADDED).await.is_empty());

    // Ended before the callback: it isn't let in at all.
    let again = another_session(&app, "ana").await;
    let confirmed = app
        .post(
            "/api/v1/me/confirm",
            &again,
            json!({ "password": "a long passphrase" }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    let started = start(&app, "idp", &again, json!({ "purpose": "link" })).await;
    let code = idp.approve(&started, json!({ "sub": "ana-there" }));
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE account_id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let reply = callback(&app, "idp", &again, &code, &started).await;
    refused(&reply, StatusCode::UNAUTHORIZED, "invalid_token");
    assert_eq!(idp.token_calls(), 1, "no code was exchanged");
    assert!(links(&pool, ana.account_id).await.is_empty());
    assert!(mails(&app, "ana@example.com", ADDED).await.is_empty());
}

/// Linking and unlinking mail the account's address, which nobody may
/// have verified: an account makes five links from its settings in an
/// hour and removes five, and the next of either changes nothing and
/// mails nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn links_made_and_removed_are_counted_per_account(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let path = format!("{LIST}/idp");
    for n in 0..5 {
        let linked = link_as(
            &app,
            &idp,
            "idp",
            &ana.auth,
            json!({ "sub": format!("s{n}") }),
        )
        .await;
        assert_eq!(linked.body["status"], "linked", "{n}: {}", linked.body);
        // What is refused isn't counted: nothing was mailed for it.
        let unknown = app.delete(&format!("{LIST}/loose"), &ana.auth).await;
        refused(&unknown, StatusCode::NOT_FOUND, "not_found");
        let removed = app.delete(&path, &ana.auth).await;
        assert_eq!(
            removed.status,
            StatusCode::NO_CONTENT,
            "{n}: {}",
            removed.body
        );
    }
    let sixth = link_as(&app, &idp, "idp", &ana.auth, json!({ "sub": "s5" })).await;
    refused(&sixth, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert!(links(&pool, ana.account_id).await.is_empty());

    sqlx::query(
        "INSERT INTO external_identities (id, account_id, provider, subject) VALUES (1, $1, 'idp', 'x')",
    )
    .bind(ana.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let sixth = app.delete(&path, &ana.auth).await;
    refused(&sixth, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert_eq!(links(&pool, ana.account_id).await.len(), 1);
    // The session it would have ended others for ended none.
    assert_eq!(app.get(LIST, &ana.auth).await.status, StatusCode::OK);

    assert_eq!(mails(&app, "ana@example.com", ADDED).await.len(), 5);
    assert_eq!(mails(&app, "ana@example.com", REMOVED).await.len(), 5);

    // Another account's count is its own.
    let bob = app.member("bob").await;
    app.confirm(&bob).await;
    let linked = link_as(&app, &idp, "idp", &bob.auth, json!({ "sub": "bob-there" })).await;
    assert_eq!(linked.body["status"], "linked", "{}", linked.body);
}
