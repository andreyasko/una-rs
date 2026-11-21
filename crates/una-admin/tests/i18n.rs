//! Message overrides: the site's own wording over the built-in catalogs.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

const SUBJECT: &str = "identity.email.verify.subject";
const BUILT_IN: &str = "Confirm your email for {site}";

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(pool, vec![Arc::new(una_admin::AdminModule)]).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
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
    (app, boss)
}

fn path(locale: &str, key: &str) -> String {
    format!("/api/v1/admin/i18n/{locale}/{key}")
}

async fn catalog(app: &TestApp, locale: &str) -> (Value, String) {
    let (reply, headers) = app
        .call_with(
            Method::GET,
            &format!("/api/v1/i18n/{locale}"),
            &Auth::None,
            None,
            &[],
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let tag = headers[header::ETAG].to_str().unwrap().to_owned();
    (reply.body["messages"].clone(), tag)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_override_shows_in_the_catalog_until_it_is_deleted(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let (before, before_tag) = catalog(&app, "en").await;
    assert_eq!(before[SUBJECT], BUILT_IN);

    let set = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "Welcome to {site}" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(
        (
            set.body["locale"].as_str(),
            set.body["key"].as_str(),
            set.body["message"].as_str(),
            set.body["builtin"].as_str(),
            set.body["source"].as_str(),
        ),
        (
            Some("en"),
            Some(SUBJECT),
            Some("Welcome to {site}"),
            Some(BUILT_IN),
            Some("admin")
        )
    );

    let (after, after_tag) = catalog(&app, "en").await;
    assert_eq!(after[SUBJECT], "Welcome to {site}");
    assert_ne!(after_tag, before_tag, "the catalog's ETag must change");
    // The language's override answers for its regions too.
    assert_eq!(catalog(&app, "en-GB").await.0[SUBJECT], "Welcome to {site}");
    // Other messages are untouched.
    let mut rest = after.as_object().unwrap().clone();
    rest.remove(SUBJECT);
    let mut built = before.as_object().unwrap().clone();
    built.remove(SUBJECT);
    assert_eq!(rest, built);

    // A region is worded once it is a language of the site's, and then
    // beats its base language.
    let unknown = app
        .put(
            &path("en-GB", SUBJECT),
            &boss.auth,
            json!({ "message": "Do confirm your email for {site}" }),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(unknown.body["errors"][0]["code"], "unserved_locale");
    let added = app
        .post(
            "/api/v1/admin/i18n/languages",
            &boss.auth,
            json!({ "locale": "en-GB" }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let british = app
        .put(
            &path("en-GB", SUBJECT),
            &boss.auth,
            json!({ "message": "Do confirm your email for {site}" }),
        )
        .await;
    assert_eq!(british.status, StatusCode::OK, "{}", british.body);
    assert_eq!(british.body["locale"], "en-gb");
    assert_eq!(
        catalog(&app, "en-gb").await.0[SUBJECT],
        "Do confirm your email for {site}"
    );
    assert_eq!(catalog(&app, "en").await.0[SUBJECT], "Welcome to {site}");

    // Changing it again replaces it.
    let changed = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "Hello from {site}" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    assert_eq!(catalog(&app, "en").await.0[SUBJECT], "Hello from {site}");

    let deleted = app.delete(&path("en", SUBJECT), &boss.auth).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let (restored, restored_tag) = catalog(&app, "en").await;
    assert_eq!(restored[SUBJECT], BUILT_IN);
    assert_eq!(restored_tag, before_tag);
    // Deleting it again changes nothing.
    assert_eq!(
        app.delete(&path("en", SUBJECT), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        catalog(&app, "en-gb").await.0[SUBJECT],
        "Do confirm your email for {site}"
    );

    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    let entries: Vec<(&str, &str)> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            let action = e["action"].as_str().unwrap();
            action == "i18n.set" || action == "i18n.delete"
        })
        .map(|e| (e["action"].as_str().unwrap(), e["target"].as_str().unwrap()))
        .collect();
    let target = format!("en:{SUBJECT}");
    let british_target = format!("en-gb:{SUBJECT}");
    assert_eq!(
        entries,
        vec![
            ("i18n.delete", target.as_str()),
            ("i18n.set", target.as_str()),
            ("i18n.set", british_target.as_str()),
            ("i18n.set", target.as_str()),
        ],
        "newest first; the second delete removed nothing"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn emails_are_written_with_the_override(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let set = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "Nearly there on {site}" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    app.emails().await;
    // A new member is sent the confirmation email.
    app.member("cyd").await;
    let emails = app.emails().await;
    let last = emails.last().unwrap();
    assert_eq!(
        (last.to.as_str(), last.subject.as_str()),
        ("cyd@example.com", "Nearly there on UNA")
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_confirmed_admins_change_the_wording(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let fresh = app.member("fresh").await;
    app.grant(&fresh, "admin").await;
    app.grant_studio(&fresh, "owner").await;
    let body = json!({ "message": "Hijacked {site}" });

    let guest = app
        .put(&path("en", SUBJECT), &Auth::None, body.clone())
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    for (who, code) in [
        (&ana, "permission_denied"),
        (&fresh, "confirmation_required"),
    ] {
        let set = app.put(&path("en", SUBJECT), &who.auth, body.clone()).await;
        assert_eq!(
            (set.status, set.code()),
            (StatusCode::FORBIDDEN, Some(code))
        );
    }
    assert_eq!(
        app.get("/api/v1/admin/i18n", &ana.auth).await.code(),
        Some("permission_denied")
    );
    assert_eq!(
        app.get("/api/v1/admin/i18n", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(catalog(&app, "en").await.0[SUBJECT], BUILT_IN);

    // One that is there can't be taken away by them either.
    let set = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "Ours on {site}" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(
        app.delete(&path("en", SUBJECT), &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    for (who, code) in [
        (&ana, "permission_denied"),
        (&fresh, "confirmation_required"),
    ] {
        let deleted = app.delete(&path("en", SUBJECT), &who.auth).await;
        assert_eq!(
            (deleted.status, deleted.code()),
            (StatusCode::FORBIDDEN, Some(code))
        );
    }
    assert_eq!(catalog(&app, "en").await.0[SUBJECT], "Ours on {site}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn overrides_are_checked_before_they_are_stored(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let refused = |locale: &'static str, key: &'static str, message: Value| {
        let app = &app;
        let boss = &boss;
        async move {
            let reply = app
                .put(
                    &path(locale, key),
                    &boss.auth,
                    json!({ "message": message }),
                )
                .await;
            assert_eq!(
                reply.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{}",
                reply.body
            );
            (
                reply.body["errors"][0]["field"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
                reply.body["errors"][0]["code"].as_str().unwrap().to_owned(),
            )
        }
    };
    let pair = |f: &str, c: &str| (f.to_owned(), c.to_owned());
    assert_eq!(
        refused("en", SUBJECT, json!("Confirm on {site")).await,
        pair("message", "invalid_placeholder")
    );
    assert_eq!(
        refused("en", SUBJECT, json!("Confirm on {stie}")).await,
        pair("message", "unknown_argument")
    );
    assert_eq!(
        refused("en", SUBJECT, json!("")).await,
        pair("message", "required")
    );
    assert_eq!(
        refused("en", SUBJECT, json!("x".repeat(10_001))).await,
        pair("message", "too_long")
    );
    assert_eq!(
        refused("en", "identity.email.no_such", json!("Hi")).await,
        pair("key", "unknown_key")
    );
    assert_eq!(
        refused("fr", SUBJECT, json!("Salut")).await,
        pair("locale", "unserved_locale")
    );
    assert_eq!(
        refused("english", SUBJECT, json!("Hi")).await,
        pair("locale", "invalid_locale")
    );

    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM i18n_messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
    // Escaped braces are text, not arguments.
    let escaped = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "{{Confirm}} on {site}" }),
        )
        .await;
    assert_eq!(escaped.status, StatusCode::OK, "{}", escaped.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn overrides_are_listed_by_locale_and_key(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let added = app
        .post(
            "/api/v1/admin/i18n/languages",
            &boss.auth,
            json!({ "locale": "en-GB" }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let keys = [
        ("en", "identity.email.verify.subject"),
        ("en", "identity.email.reset.subject"),
        ("en-gb", "identity.email.reset.subject"),
        ("en", "problem.email_taken"),
    ];
    for (locale, key) in keys {
        let set = app
            .put(
                &path(locale, key),
                &boss.auth,
                json!({ "message": format!("{locale} {key}") }),
            )
            .await;
        assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    }
    // Imported rows may name keys no catalog defines; they are listed too.
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ('en', '_bx_custom_label', 'Hobby', 'import')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let uri = match &cursor {
            Some(c) => format!("/api/v1/admin/i18n?limit=2&cursor={c}"),
            None => "/api/v1/admin/i18n?limit=2".into(),
        };
        let page = app.get(&uri, &boss.auth).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        for item in page.body["items"].as_array().unwrap() {
            seen.push((
                item["locale"].as_str().unwrap().to_owned(),
                item["key"].as_str().unwrap().to_owned(),
                item["source"].as_str().unwrap().to_owned(),
                item["builtin"].as_str().map(str::to_owned),
            ));
        }
        match page.body["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_owned()),
            None => break,
        }
    }
    let own = |l: &str, k: &str, built: &str| {
        (
            l.to_owned(),
            k.to_owned(),
            "admin".to_owned(),
            Some(built.to_owned()),
        )
    };
    assert_eq!(
        seen,
        vec![
            (
                "en".to_owned(),
                "_bx_custom_label".to_owned(),
                "import".to_owned(),
                None
            ),
            own(
                "en",
                "identity.email.reset.subject",
                "Reset your {site} password"
            ),
            own("en", "identity.email.verify.subject", BUILT_IN),
            own(
                "en",
                "problem.email_taken",
                "An account with that email already exists."
            ),
            own(
                "en-gb",
                "identity.email.reset.subject",
                "Reset your {site} password"
            ),
        ]
    );

    let british = app.get("/api/v1/admin/i18n?locale=en_GB", &boss.auth).await;
    let items = british.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["message"], "en-gb identity.email.reset.subject");
    let first = app
        .get("/api/v1/admin/i18n?locale=en&limit=1", &boss.auth)
        .await;
    let next = first.body["next_cursor"].as_str().unwrap();
    let second = app
        .get(
            &format!("/api/v1/admin/i18n?locale=en&limit=3&cursor={next}"),
            &boss.auth,
        )
        .await;
    let keys: Vec<&str> = second.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "identity.email.reset.subject",
            "identity.email.verify.subject",
            "problem.email_taken"
        ]
    );
    assert!(second.body["next_cursor"].is_null());
    // No catalog carries it, though: nothing looks that key up.
    assert!(
        catalog(&app, "en")
            .await
            .0
            .get("_bx_custom_label")
            .is_none()
    );
}

/// Changes made with SQL, outside the API, reach the catalog through the
/// triggers: one row at a time, and many at once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn changes_made_in_the_database_reach_the_catalog(pool: PgPool) {
    let (app, _boss) = app(&pool).await;
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ('en', $1, 'Imported {site}', 'import')",
    )
    .bind(SUBJECT)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(catalog(&app, "en").await.0[SUBJECT], "Imported {site}");
    sqlx::query("UPDATE i18n_messages SET message = 'Updated {site}'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(catalog(&app, "en").await.0[SUBJECT], "Updated {site}");
    // Moving a row to another key announces both.
    sqlx::query("UPDATE i18n_messages SET key = 'identity.email.reset.subject'")
        .execute(&pool)
        .await
        .unwrap();
    let messages = catalog(&app, "en").await.0;
    assert_eq!(
        (
            messages[SUBJECT].as_str(),
            messages["identity.email.reset.subject"].as_str()
        ),
        (Some(BUILT_IN), Some("Updated {site}"))
    );
    sqlx::query("DELETE FROM i18n_messages")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        catalog(&app, "en").await.0["identity.email.reset.subject"],
        "Reset your {site} password"
    );

    // More rows than are announced one by one: servers read them all.
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source)
         SELECT 'en', 'custom.bulk.' || n, 'Bulk ' || n, 'import' FROM generate_series(1, 150) n
         UNION ALL SELECT 'en', $1, 'Bulk {site}', 'import'",
    )
    .bind(SUBJECT)
    .execute(&pool)
    .await
    .unwrap();
    let messages = catalog(&app, "en").await.0;
    assert_eq!(
        (
            messages[SUBJECT].as_str(),
            messages["custom.bulk.150"].as_str()
        ),
        (Some("Bulk {site}"), Some("Bulk 150"))
    );
    sqlx::query("TRUNCATE i18n_messages")
        .execute(&pool)
        .await
        .unwrap();
    let messages = catalog(&app, "en").await.0;
    assert_eq!(messages[SUBJECT], BUILT_IN);
    assert!(messages.get("custom.bulk.1").is_none());
}

/// Another server, which loaded the overrides before the change, learns of
/// it from the database's announcement.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_server_sees_a_change(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let other = TestApp::new(&pool, vec![Arc::new(una_admin::AdminModule)]).await;
    assert_eq!(catalog(&other, "en").await.0[SUBJECT], BUILT_IN);

    let set = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "Seen everywhere on {site}" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(
        catalog(&other, "en").await.0[SUBJECT],
        "Seen everywhere on {site}"
    );

    assert_eq!(
        app.delete(&path("en", SUBJECT), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(catalog(&other, "en").await.0[SUBJECT], BUILT_IN);

    // A server started after the change reads it at start.
    let set = app
        .put(
            &path("en", SUBJECT),
            &boss.auth,
            json!({ "message": "Kept on {site}" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let late = TestApp::new(&pool, vec![Arc::new(una_admin::AdminModule)]).await;
    assert_eq!(
        late.state()
            .i18n()
            .translate("en", SUBJECT, &[("site", "UNA")]),
        "Kept on UNA"
    );
}
