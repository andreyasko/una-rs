//! The whole of una-rs's catalogs, every module's, goes through the
//! translator's round trip: what a language lacks comes out as one file
//! and goes back in as one request. A built-in key or message the
//! site's wording couldn't store (a key the table refuses, a message
//! past its bound) fails here, and so does a catalog that outgrew the
//! request body.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use una_testkit::{Auth, TestApp};

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_modules_catalog_is_translated_with_one_file(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let added = app
        .post(
            "/api/v1/admin/i18n/languages",
            &boss.auth,
            json!({ "locale": "uk" }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let total = added.body["total"].as_u64().unwrap() as usize;
    assert!(total > 500, "every module's keys: {total}");

    let file = app
        .get(
            "/api/v1/admin/i18n/languages/uk/export?missing=true",
            &boss.auth,
        )
        .await;
    assert_eq!(file.status, StatusCode::OK, "{}", file.body);
    let english = file.body.as_object().unwrap();
    assert_eq!(english.len(), total);
    // Twice as long as the English: Cyrillic takes two bytes a letter.
    let translated: Map<String, Value> = english
        .iter()
        .map(|(key, text)| {
            let text = text.as_str().unwrap();
            (key.clone(), json!(format!("{text} {text}")))
        })
        .collect();
    let file = Value::Object(translated);
    let size = file.to_string().len();
    let limit = app.state().config().http.body_limit_bytes;
    assert!(
        size * 4 < limit,
        "a translated catalog ({size} bytes) should fit a request ({limit}) four times over"
    );
    let done = app
        .put(
            "/api/v1/admin/i18n/languages/uk/import",
            &boss.auth,
            file.clone(),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        done.body,
        json!({ "set": total, "removed": 0, "unchanged": 0 })
    );

    // Nothing is left to translate, and it comes out as it went in.
    let left = app
        .get(
            "/api/v1/admin/i18n/keys?locale=uk&state=missing",
            &boss.auth,
        )
        .await;
    assert_eq!(left.body["items"], json!([]));
    let out = app
        .get("/api/v1/admin/i18n/languages/uk/export", &boss.auth)
        .await;
    assert_eq!(out.body, file);
    let list = app.get("/api/v1/admin/i18n/languages", &boss.auth).await;
    let ukrainian = list.body["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["locale"] == "uk")
        .unwrap();
    assert_eq!(ukrainian["translated"], total);
    // Every module with a catalog is one to narrow the keys by.
    let modules = app.get("/api/v1/admin/i18n/modules", &boss.auth).await;
    let counted: u64 = modules
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["keys"].as_u64().unwrap())
        .sum();
    assert_eq!(counted as usize, total);
}

/// A request straight to the router, without the test kit's wait for the
/// listener before it.
async fn direct(
    app: &TestApp,
    method: Method,
    uri: &str,
    auth: &Auth,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Auth::Bearer(token) = auth {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The server that takes a change to the wording or the languages answers
/// with it at once, whenever the database's announcement reaches it: here
/// it never does, the listener being stopped. Studio reads the keys, the
/// counts and the list right after it writes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_server_that_takes_a_change_has_it_at_once(pool: PgPool) {
    const SUBJECT: &str = "identity.email.verify.subject";
    const BUILT_IN: &str = "Confirm your email for {site}";
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    app.sync().await;

    // No listener from here on. A row written now shows that: nothing
    // brings it into this server's memory.
    app.shut_down();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ('en', 'custom.probe', 'Probe', 'admin')",
    )
    .execute(&pool)
    .await
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let i18n = app.state().i18n();
    assert_eq!(
        i18n.message("en", "custom.probe"),
        None,
        "the listener is stopped"
    );
    let subject = || i18n.message("uk", SUBJECT);
    let admin = |method: Method, uri: &'static str, body: Option<Value>| {
        direct(&app, method, uri, &boss.auth, body)
    };

    // A language: added, and served by this server.
    let (status, added) = admin(
        Method::POST,
        "/api/v1/admin/i18n/languages",
        Some(json!({ "locale": "uk" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    assert!(i18n.serves("uk", "en"));

    // One message: set, set to what is built in, deleted.
    let key = "/api/v1/admin/i18n/uk/identity.email.verify.subject";
    let (status, set) = admin(
        Method::PUT,
        key,
        Some(json!({ "message": "Підтвердіть пошту на {site}" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{set}");
    assert_eq!(subject().as_deref(), Some("Підтвердіть пошту на {site}"));
    let (_, keys) = admin(
        Method::GET,
        "/api/v1/admin/i18n/keys?locale=uk&state=overridden",
        None,
    )
    .await;
    assert_eq!(keys["items"][0]["key"], SUBJECT, "what Studio reads next");
    let (status, _) = admin(Method::DELETE, key, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(subject().as_deref(), Some(BUILT_IN), "English's again");
    let english = "/api/v1/admin/i18n/en/identity.email.verify.subject";
    let (status, _) = admin(
        Method::PUT,
        english,
        Some(json!({ "message": "Nearly there on {site}" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(subject().as_deref(), Some("Nearly there on {site}"));
    let (status, _) = admin(Method::PUT, english, Some(json!({ "message": BUILT_IN }))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(subject().as_deref(), Some(BUILT_IN));

    // A file: every message of it, and the count that follows.
    let (_, missing) = admin(
        Method::GET,
        "/api/v1/admin/i18n/languages/uk/export?missing=true",
        None,
    )
    .await;
    let file: Map<String, Value> = missing
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, text)| {
            (
                key.clone(),
                json!(format!("УК: {}", text.as_str().unwrap())),
            )
        })
        .collect();
    let total = file.len();
    assert!(total > 500);
    let (status, done) = admin(
        Method::PUT,
        "/api/v1/admin/i18n/languages/uk/import",
        Some(Value::Object(file)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["set"], total);
    assert_eq!(subject(), Some(format!("УК: {BUILT_IN}")));
    assert_eq!(i18n.coverage("uk"), (total, total));
    let (_, left) = admin(
        Method::GET,
        "/api/v1/admin/i18n/keys?locale=uk&state=missing",
        None,
    )
    .await;
    // It read the table again, so it has the probe as well: the one key
    // Ukrainian still lacks.
    assert_eq!(i18n.message("en", "custom.probe").as_deref(), Some("Probe"));
    let lacking: Vec<&str> = left["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["key"].as_str().unwrap())
        .collect();
    assert_eq!(lacking, ["custom.probe"]);

    // The order, in one request.
    let (status, ordered) = admin(
        Method::PUT,
        "/api/v1/admin/i18n/languages/order",
        Some(json!({ "locales": ["uk", "en", "ru"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ordered}");
    let order = || -> Vec<String> {
        app.state()
            .languages()
            .into_iter()
            .map(|l| l.locale)
            .collect()
    };
    assert_eq!(order(), ["uk", "en", "ru"]);
    // A language this server hasn't heard of is one the list leaves out:
    // the order is checked against the table too.
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, position) VALUES ('fr', 'Français', 9)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (status, refused) = admin(
        Method::PUT,
        "/api/v1/admin/i18n/languages/order",
        Some(json!({ "locales": ["en", "uk", "ru"] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert_eq!(
        (
            &refused["errors"][0]["field"],
            &refused["errors"][0]["code"]
        ),
        (&json!("locales"), &json!("incomplete"))
    );
    assert!(
        refused["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("`fr`"),
        "{refused}"
    );
    assert_eq!(order(), ["uk", "en", "ru"], "as it was");
}

/// The English messages that carry a count read right for one and for
/// more, and Ukrainian borrows them with English's forms.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn english_counts_read_right_for_one_and_for_more(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let i18n = app.state().i18n();
    /// A key, its other arguments, the argument that counts, and what it
    /// says for 1 and for 2.
    type Counted = (
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
        &'static str,
        &'static str,
    );
    let cases: [Counted; 9] = [
        (
            "notify.email.actor_and_others",
            &[("actor", "Ana")],
            "others",
            "Ana and 1 other",
            "Ana and 2 others",
        ),
        (
            "notify.email.digest.subject",
            &[("site", "UNA")],
            "count",
            "1 new notification on UNA",
            "2 new notifications on UNA",
        ),
        (
            "notify.email.digest.body",
            &[("site", "UNA"), ("link", "L")],
            "count",
            "Hi,\n\nYou have 1 new notification on UNA.\n\nL",
            "Hi,\n\nYou have 2 new notifications on UNA.\n\nL",
        ),
        (
            "notify.email.digest.more",
            &[],
            "more",
            "And 1 more",
            "And 2 more",
        ),
        (
            "messages.notification.message.digest.subject",
            &[("site", "UNA")],
            "count",
            "New messages in 1 conversation on UNA",
            "New messages in 2 conversations on UNA",
        ),
        (
            "messages.notification.message.digest.body",
            &[("site", "UNA"), ("link", "L")],
            "count",
            "Hi,\n\nYou have new messages in 1 conversation on UNA.\n\nL",
            "Hi,\n\nYou have new messages in 2 conversations on UNA.\n\nL",
        ),
        (
            "invites.email.invite.body",
            &[("inviter", "Ana"), ("site", "UNA"), ("link", "L")],
            "days",
            "Hi,\n\nAna invited you to join UNA:\n\nL\n\nThe invitation expires in 1 day.",
            "Hi,\n\nAna invited you to join UNA:\n\nL\n\nThe invitation expires in 2 days.",
        ),
        (
            "workspaces.email.invitation.body",
            &[
                ("inviter", "Ana"),
                ("workspace", "Acme"),
                ("site", "UNA"),
                ("link", "L"),
            ],
            "days",
            "Hi,\n\nAna invited you to the workspace Acme on UNA:\n\nL\n\nThe invitation is for this address only and expires in 1 day.",
            "Hi,\n\nAna invited you to the workspace Acme on UNA:\n\nL\n\nThe invitation is for this address only and expires in 2 days.",
        ),
        (
            "invites.email.site_invite.body",
            &[("name", "Bo"), ("site", "UNA"), ("link", "L")],
            "days",
            "Hi Bo,\n\nYour request to join UNA was approved. Create your account here:\n\nL\n\nThe invitation expires in 1 day.",
            "Hi Bo,\n\nYour request to join UNA was approved. Create your account here:\n\nL\n\nThe invitation expires in 2 days.",
        ),
    ];
    for (key, rest, counted, one, two) in cases {
        let with = |n: &'static str| {
            let mut args = rest.to_vec();
            args.push((counted, n));
            args
        };
        assert_eq!(i18n.translate("en", key, &with("1")), one, "{key}");
        assert_eq!(i18n.translate("en", key, &with("2")), two, "{key}");
        // 21 is "one" in Ukrainian; the English message keeps English's.
        let many = i18n.translate("uk", key, &with("21"));
        assert_eq!(many, two.replace('2', "21"), "{key}");
    }
    // English borrows nothing, so no plural of its catalog is another
    // language's.
    let (messages, plurals) = i18n.catalog_with_plurals("en");
    assert!(plurals.is_empty());
    assert!(messages["notify.email.digest.subject"].contains(", plural,"));
}
