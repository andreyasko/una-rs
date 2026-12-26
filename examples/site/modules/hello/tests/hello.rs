//! The guestbook, through the API as clients call it, on a database with
//! the platform's migrations and the module's own.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, LazyLock};

use hello::HelloModule;
use serde_json::json;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use una_testkit::{Auth, TestApp, racing};

static MIGRATOR: LazyLock<Migrator> =
    LazyLock::new(|| una_testkit::migrator(&[Arc::new(HelloModule)]));

const GREETINGS: &str = "/api/v1/hello/greetings";

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![Arc::new(HelloModule)]).await
}

/// The bodies of a page of greetings, in the order they came.
fn bodies(page: &serde_json::Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["body"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn members_greet_and_anyone_reads_them_newest_first(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    for (who, body) in [(&ana, "Hi"), (&bob, "Hello"), (&ana, "  Bye  ")] {
        let reply = app
            .post(GREETINGS, &who.auth, json!({ "body": body }))
            .await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        assert_eq!(reply.body["profile_id"], json!(who.profile_id));
    }

    let first = app.get(&format!("{GREETINGS}?limit=2"), &Auth::None).await;
    assert_eq!(first.status, 200, "{}", first.body);
    assert_eq!(bodies(&first.body), ["Bye", "Hello"]);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let rest = app
        .get(&format!("{GREETINGS}?limit=2&cursor={cursor}"), &Auth::None)
        .await;
    assert_eq!(bodies(&rest.body), ["Hi"]);
    assert!(rest.body["next_cursor"].is_null());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn guests_read_but_do_not_greet(pool: PgPool) {
    let app = app(&pool).await;
    let reply = app
        .post(GREETINGS, &Auth::None, json!({ "body": "Hi" }))
        .await;
    assert_eq!(reply.status, 401);
    assert_eq!(reply.code(), Some("unauthenticated"));
    let page = app.get(GREETINGS, &Auth::None).await;
    assert_eq!(page.status, 200);
    assert!(bodies(&page.body).is_empty());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_greeting_says_something_short(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for body in ["   ".to_owned(), "a".repeat(281)] {
        let reply = app
            .post(GREETINGS, &ana.auth, json!({ "body": body }))
            .await;
        assert_eq!(reply.status, 422, "{}", reply.body);
    }
    let longest = app
        .post(GREETINGS, &ana.auth, json!({ "body": "é".repeat(280) }))
        .await;
    assert_eq!(longest.status, 201, "{}", longest.body);
}

/// `[hello] max_greetings` caps what one profile keeps, and taking one
/// back makes room.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_profile_keeps_at_most_the_configured_greetings(pool: PgPool) {
    let app = TestApp::with_config(&pool, vec![Arc::new(HelloModule)], |config| {
        config
            .sections
            .insert("hello".into(), json!({ "max_greetings": 2 }));
    })
    .await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let mut kept = Vec::new();
    for body in ["One", "Two"] {
        let reply = app
            .post(GREETINGS, &ana.auth, json!({ "body": body }))
            .await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        kept.push(reply.body["id"].as_str().unwrap().to_owned());
    }
    let third = app
        .post(GREETINGS, &ana.auth, json!({ "body": "Three" }))
        .await;
    assert_eq!(third.status, 409);
    assert_eq!(third.code(), Some(hello::LIMIT_REACHED));
    // The limit is each profile's own.
    let bobs = app
        .post(GREETINGS, &bob.auth, json!({ "body": "Mine" }))
        .await;
    assert_eq!(bobs.status, 201, "{}", bobs.body);

    let taken_back = app
        .delete(&format!("{GREETINGS}/{}", kept[0]), &ana.auth)
        .await;
    assert_eq!(taken_back.status, 204);
    let again = app
        .post(GREETINGS, &ana.auth, json!({ "body": "Three" }))
        .await;
    assert_eq!(again.status, 201, "{}", again.body);
}

/// Requests that arrive together take turns: five at once from a profile
/// allowed three leave exactly three.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_limit_holds_for_requests_at_once(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let greet = || app.post(GREETINGS, &ana.auth, json!({ "body": "Hi" }));
    let replies = tokio::join!(greet(), greet(), greet(), greet(), greet());
    let statuses = [replies.0, replies.1, replies.2, replies.3, replies.4].map(|r| r.status);
    assert_eq!(
        statuses.iter().filter(|s| **s == 201).count(),
        3,
        "{statuses:?}"
    );
    assert_eq!(
        statuses.iter().filter(|s| **s == 409).count(),
        2,
        "{statuses:?}"
    );
    let page = app.get(GREETINGS, &Auth::None).await;
    assert_eq!(bodies(&page.body).len(), 3);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_its_author_takes_a_greeting_back(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let reply = app
        .post(GREETINGS, &ana.auth, json!({ "body": "Hi" }))
        .await;
    let greeting = format!("{GREETINGS}/{}", reply.body["id"].as_str().unwrap());

    let guest = app.delete(&greeting, &Auth::None).await;
    assert_eq!(guest.status, 401);
    let not_hers = app.delete(&greeting, &bob.auth).await;
    assert_eq!(not_hers.status, 403);
    assert_eq!(not_hers.code(), Some("not_author"));
    let missing = app.delete(&format!("{GREETINGS}/1"), &ana.auth).await;
    assert_eq!(missing.status, 404);
    assert_eq!(bodies(&app.get(GREETINGS, &Auth::None).await.body), ["Hi"]);

    let hers = app.delete(&greeting, &ana.auth).await;
    assert_eq!(hers.status, 204);
    assert!(bodies(&app.get(GREETINGS, &Auth::None).await.body).is_empty());
}

/// Greeting is a member's permission: an account that hasn't confirmed its
/// address yet has only the `unconfirmed` role, which doesn't grant it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn an_unconfirmed_account_does_not_greet(pool: PgPool) {
    let app = app(&pool).await;
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": "new@example.com",
                "password": "a long passphrase",
                "display_name": "New",
                "handle": "new",
                "client": "native",
            }),
        )
        .await;
    assert_eq!(joined.status, 201, "{}", joined.body);
    let auth = Auth::Bearer(joined.body["session"]["token"].as_str().unwrap().to_owned());
    let reply = app.post(GREETINGS, &auth, json!({ "body": "Hi" })).await;
    assert_eq!(reply.status, 403, "{}", reply.body);
    // Refused for the account's standing, which the code says, so clients can say what to do.
    assert_eq!(reply.code(), Some("email_unverified"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_export_has_the_members_own_greetings(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    for (who, body) in [(&ana, "Hi"), (&bob, "Hello")] {
        let reply = app
            .post(GREETINGS, &who.auth, json!({ "body": body }))
            .await;
        assert_eq!(reply.status, 201, "{}", reply.body);
    }
    let scope = una_identity::export::scope(app.state(), ana.account_id)
        .await
        .unwrap();
    let sources = app
        .state()
        .ext::<una_identity::export::ExportSources>()
        .all();
    let hello = sources.iter().find(|s| s.name() == "hello").unwrap();
    let part = hello.export(app.state(), &scope).await.unwrap();
    let greetings = part.data["greetings"].as_array().unwrap();
    assert_eq!(greetings.len(), 1, "{}", part.data);
    assert_eq!(greetings[0]["body"], "Hi");
    assert_eq!(greetings[0]["profile"], json!(ana.profile_id));
}
