//! Every message key, searchable; the site's own keys; and a translator's
//! file out and back in (UNA's Polyglot, server side).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::http::{Method, StatusCode, header};
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

const SUBJECT: &str = "identity.email.verify.subject";
const BUILT_IN: &str = "Confirm your email for {site}";
const KEYS: &str = "/api/v1/admin/i18n/keys";

/// A module that words labels through an API of its own, as the fields
/// module does for custom profile fields.
struct Boats;

impl una_kernel::Module for Boats {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "boats",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.labels("form.fields.");
        r.labels("list.");
    }
}

async fn server(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![Arc::new(una_admin::AdminModule), Arc::new(Boats)],
    )
    .await;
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
    app
}

/// A site with Ukrainian added.
async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = server(pool).await;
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
    (app, boss)
}

fn path(locale: &str, key: &str) -> String {
    format!("/api/v1/admin/i18n/{locale}/{key}")
}

async fn set(app: &TestApp, boss: &Member, locale: &str, key: &str, message: &str) -> Value {
    let reply = app
        .put(
            &path(locale, key),
            &boss.auth,
            json!({ "message": message }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

/// Percent-encodes a query value.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Every key a query lists, walking its pages `limit` at a time.
async fn keys(app: &TestApp, boss: &Member, query: &str, limit: u32) -> Vec<Value> {
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut uri = format!("{KEYS}?{query}&limit={limit}");
        if let Some(cursor) = &cursor {
            uri.push_str(&format!("&cursor={cursor}"));
        }
        let page = app.get(&uri, &boss.auth).await;
        assert_eq!(page.status, StatusCode::OK, "{uri}: {}", page.body);
        let items = page.body["items"].as_array().unwrap();
        assert!(items.len() <= limit as usize);
        found.extend(items.iter().cloned());
        match page.body["next_cursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => return found,
        }
    }
}

fn names(keys: &[Value]) -> Vec<&str> {
    keys.iter().map(|k| k["key"].as_str().unwrap()).collect()
}

async fn total(app: &TestApp, boss: &Member) -> usize {
    let list = app
        .get("/api/v1/admin/i18n/languages", &boss.auth)
        .await
        .body;
    list["languages"][0]["total"].as_u64().unwrap() as usize
}

async fn stored(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM i18n_messages")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_key_is_listed_searched_and_paged(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let total = total(&app, &boss).await;

    // Every built-in key, by key, none twice, whatever the page size.
    let all = keys(&app, &boss, "locale=en", 100).await;
    assert_eq!(all.len(), total);
    let sorted: Vec<&str> = names(&all);
    assert!(sorted.windows(2).all(|w| w[0] < w[1]), "by key, none twice");
    assert_eq!(names(&keys(&app, &boss, "locale=en", 7).await), sorted);
    let subject = all.iter().find(|k| k["key"] == SUBJECT).unwrap();
    assert_eq!(
        *subject,
        json!({
            "locale": "en", "key": SUBJECT, "module": "identity", "arguments": ["site"],
            "english": BUILT_IN, "builtin": BUILT_IN, "message": null, "source": null,
            "updated_at": null, "editable": true, "orphaned": false, "stale": false,
        })
    );

    // In Ukrainian nothing is worded yet: all of it is missing.
    let ukrainian = keys(&app, &boss, "locale=uk", 100).await;
    assert_eq!(names(&ukrainian), sorted);
    assert!(
        ukrainian
            .iter()
            .all(|k| k["builtin"].is_null() && k["message"].is_null() && !k["english"].is_null())
    );
    assert_eq!(
        keys(&app, &boss, "locale=uk&state=missing", 100)
            .await
            .len(),
        total
    );
    assert!(
        keys(&app, &boss, "locale=en&state=missing", 100)
            .await
            .is_empty()
    );
    assert!(
        keys(&app, &boss, "locale=uk&state=overridden", 100)
            .await
            .is_empty()
    );

    set(&app, &boss, "uk", SUBJECT, "Підтвердіть пошту на {site}").await;
    set(&app, &boss, "en", SUBJECT, "Nearly there on {site}").await;
    let worded = keys(&app, &boss, "locale=uk&state=overridden", 100).await;
    assert_eq!(names(&worded), [SUBJECT]);
    assert_eq!(
        (
            &worded[0]["message"],
            &worded[0]["source"],
            &worded[0]["english"],
            &worded[0]["builtin"]
        ),
        (
            &json!("Підтвердіть пошту на {site}"),
            &json!("admin"),
            &json!(BUILT_IN),
            &Value::Null
        )
    );
    assert!(worded[0]["updated_at"].is_string());
    let left = keys(&app, &boss, "locale=uk&state=missing", 50).await;
    assert_eq!(left.len(), total - 1);
    assert!(!names(&left).contains(&SUBJECT));
    // English has its own wording of it, and still shows the built-in.
    let english = keys(&app, &boss, "locale=en&state=overridden", 100).await;
    assert_eq!(
        (&english[0]["message"], &english[0]["builtin"]),
        (&json!("Nearly there on {site}"), &json!(BUILT_IN))
    );

    // Search: the key, the English message, the language's own words.
    let search = |locale: &'static str, q: &'static str| {
        let app = &app;
        let boss = &boss;
        async move {
            let query = format!("locale={locale}&q={}", encoded(q));
            let found = keys(app, boss, &query, 100).await;
            found
                .iter()
                .map(|k| k["key"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(search("uk", "email.VERIFY.subject").await, [SUBJECT]);
    assert_eq!(search("uk", "confirm your email for").await, [SUBJECT]);
    assert_eq!(search("uk", "ПІДТВЕРДІТЬ пошту").await, [SUBJECT]);
    assert_eq!(search("en", "nearly THERE").await, [SUBJECT]);
    assert!(
        search("en", "Підтвердіть").await.is_empty(),
        "Ukrainian's words"
    );
    assert!(
        search("uk", "nearly there").await.is_empty(),
        "English's own wording"
    );
    assert!(search("uk", "no such words anywhere").await.is_empty());
    let many = search("uk", "email").await;
    assert!(many.len() > 3 && many.contains(&SUBJECT.to_owned()));
    // With a state, and paged.
    let query = format!("locale=uk&state=missing&q={}", encoded("email"));
    let missing = keys(&app, &boss, &query, 2).await;
    assert_eq!(missing.len(), many.len() - 1);

    // By module, with the modules to choose from.
    let modules = app.get("/api/v1/admin/i18n/modules", &boss.auth).await;
    assert_eq!(modules.status, StatusCode::OK, "{}", modules.body);
    let modules: BTreeMap<String, usize> = modules
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["module"].as_str().unwrap().to_owned(),
                m["keys"].as_u64().unwrap() as usize,
            )
        })
        .collect();
    assert_eq!(modules.values().sum::<usize>(), total);
    assert!(
        modules.contains_key("identity") && modules.contains_key("admin"),
        "{modules:?}"
    );
    assert!(!modules.contains_key("custom"), "none yet");
    for (module, count) in &modules {
        let of = keys(&app, &boss, &format!("locale=uk&module={module}"), 100).await;
        assert_eq!(of.len(), *count, "{module}");
        assert!(of.iter().all(|k| k["module"] == module.as_str()));
    }
    assert!(
        keys(&app, &boss, "locale=uk&module=nope", 100)
            .await
            .is_empty()
    );

    // A region that isn't a language of the site's has no keys to word.
    let british = app.get(&format!("{KEYS}?locale=en-GB"), &boss.auth).await;
    assert_eq!(british.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(british.body["errors"][0]["code"], "unserved_locale");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn keys_are_for_admins_and_languages_the_site_has(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    for uri in [
        format!("{KEYS}?locale=en"),
        "/api/v1/admin/i18n/modules".to_owned(),
        "/api/v1/admin/i18n/languages/en/export".to_owned(),
    ] {
        assert_eq!(
            app.get(&uri, &Auth::None).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
        assert_eq!(
            app.get(&uri, &ana.auth).await.code(),
            Some("permission_denied"),
            "{uri}"
        );
        assert_eq!(app.get(&uri, &boss.auth).await.status, StatusCode::OK);
    }
    let refused = |uri: String| {
        let app = &app;
        let boss = &boss;
        async move {
            let reply = app.get(&uri, &boss.auth).await;
            assert_eq!(
                reply.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{uri}: {}",
                reply.body
            );
            reply.body["errors"][0]["code"].as_str().unwrap().to_owned()
        }
    };
    assert_eq!(
        refused(format!("{KEYS}?locale=fr")).await,
        "unserved_locale"
    );
    assert_eq!(
        refused(format!("{KEYS}?locale=nonsense")).await,
        "invalid_locale"
    );
    assert_eq!(
        refused(format!("{KEYS}?locale=en&q={}", "x".repeat(201))).await,
        "too_long"
    );
    assert_eq!(
        refused("/api/v1/admin/i18n/languages/fr/export".into()).await,
        "unserved_locale"
    );
    // No locale, or a state that isn't one, isn't a query.
    assert!(app.get(KEYS, &boss.auth).await.status.is_client_error());
    assert!(
        app.get(&format!("{KEYS}?locale=en&state=nope"), &boss.auth)
            .await
            .status
            .is_client_error()
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_makes_up_keys_under_custom(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let total = total(&app, &boss).await;

    let made = set(&app, &boss, "en", "custom.pages.about", "About us").await;
    assert_eq!(
        (&made["key"], &made["builtin"], &made["source"]),
        (&json!("custom.pages.about"), &Value::Null, &json!("admin"))
    );
    // In every catalog at once, by the fallbacks.
    for locale in ["en", "uk", "uk-UA"] {
        let catalog = app
            .get(&format!("/api/v1/i18n/{locale}"), &Auth::None)
            .await;
        assert_eq!(
            catalog.body["messages"]["custom.pages.about"], "About us",
            "{locale}"
        );
    }
    // Listed with the built-in keys, under `custom`, and to be translated.
    let listed = keys(&app, &boss, "locale=uk&module=custom", 100).await;
    assert_eq!(
        listed,
        [json!({
            "locale": "uk", "key": "custom.pages.about", "module": "custom", "arguments": [],
            "english": "About us", "builtin": null, "message": null, "source": null,
            "updated_at": null, "editable": true, "orphaned": false, "stale": false,
        })]
    );
    assert_eq!(keys(&app, &boss, "locale=uk", 100).await.len(), total + 1);
    assert!(
        names(&keys(&app, &boss, "locale=uk&state=missing", 100).await)
            .contains(&"custom.pages.about")
    );
    assert_eq!(
        names(&keys(&app, &boss, "locale=en&q=about+us", 100).await),
        ["custom.pages.about"]
    );
    set(&app, &boss, "uk", "custom.pages.about", "Про нас").await;
    // One only Ukrainian words has no English to show.
    set(&app, &boss, "uk", "custom.menu.promo", "Акція").await;
    let english = keys(&app, &boss, "locale=en&module=custom", 100).await;
    assert_eq!(names(&english), ["custom.menu.promo", "custom.pages.about"]);
    assert_eq!(
        (&english[0]["english"], &english[0]["message"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(
        names(&keys(&app, &boss, "locale=en&state=missing", 100).await),
        ["custom.menu.promo"]
    );
    // The file of what English lacks has it, with the wording there is:
    // English's where it has one, else another language's.
    assert_eq!(
        Value::Object(export(&app, &boss, "en", true).await),
        json!({ "custom.menu.promo": "Акція" })
    );
    let ukrainian = export(&app, &boss, "uk", true).await;
    assert!(!ukrainian.contains_key("custom.pages.about"), "worded");
    set(&app, &boss, "en", "custom.pages.contact", "Contact us").await;
    assert_eq!(
        export(&app, &boss, "uk", true).await["custom.pages.contact"],
        "Contact us"
    );
    assert_eq!(
        app.delete(&path("en", "custom.pages.contact"), &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let modules = app.get("/api/v1/admin/i18n/modules", &boss.auth).await.body;
    let custom = modules
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["module"] == "custom")
        .unwrap();
    assert_eq!(custom["keys"], 2);
    // They aren't the catalogs': a language's count is of built-in keys.
    let list = app
        .get("/api/v1/admin/i18n/languages", &boss.auth)
        .await
        .body;
    let ukrainian = list["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["locale"] == "uk")
        .unwrap();
    assert_eq!(
        (&ukrainian["translated"], &ukrainian["total"]),
        (&json!(0), &json!(total))
    );

    // A custom message takes no arguments, and its key is a plain name.
    let refused = |key: &'static str, message: &'static str| {
        let app = &app;
        let boss = &boss;
        async move {
            let reply = app
                .put(&path("en", key), &boss.auth, json!({ "message": message }))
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
        refused("custom.greeting", "Hello, {name}").await,
        pair("message", "invalid_placeholder")
    );
    assert_eq!(
        refused("custom.greeting", "").await,
        pair("message", "required")
    );
    assert_eq!(
        refused("custom.", "Empty").await,
        pair("key", "invalid_key")
    );
    assert_eq!(
        refused("custom.a%20b", "Spaced").await,
        pair("key", "invalid_key")
    );
    assert_eq!(
        refused("customs.duty", "Not ours").await,
        pair("key", "unknown_key")
    );
    let braces = set(&app, &boss, "en", "custom.code", "Use {{braces}}").await;
    assert_eq!(braces["message"], "Use {{braces}}");

    // Deleted like any other; nothing is left behind it.
    assert_eq!(
        app.delete(&path("uk", "custom.menu.promo"), &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        names(&keys(&app, &boss, "locale=en&module=custom", 100).await),
        ["custom.code", "custom.pages.about"]
    );
}

/// Labels a module words through its own API (those of custom profile
/// fields) are listed, and neither set nor deleted here.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_modules_labels_are_listed_and_left_alone(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES
            ('en', 'form.fields.boat', 'Boat', 'admin'), ('uk', 'list.Boats.1', 'Шлюп', 'import')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let boat = keys(&app, &boss, "locale=uk&q=form.fields.boat", 100).await;
    assert_eq!(
        boat,
        [json!({
            "locale": "uk", "key": "form.fields.boat", "module": "boats", "arguments": [],
            "english": "Boat", "builtin": null, "message": null, "source": null,
            "updated_at": null, "editable": false, "orphaned": false, "stale": false,
        })]
    );
    let sloop = keys(&app, &boss, "locale=uk&state=overridden", 100).await;
    assert_eq!(names(&sloop), ["list.Boats.1"]);
    assert_eq!(
        (
            &sloop[0]["editable"],
            &sloop[0]["source"],
            &sloop[0]["orphaned"]
        ),
        (&json!(false), &json!("import"), &json!(false))
    );
    assert_eq!(
        names(&keys(&app, &boss, "locale=uk&module=boats", 100).await),
        ["form.fields.boat", "list.Boats.1"]
    );
    // Not the translator's to word: neither missing nor in a file. Nor
    // orphans: clients are served them.
    assert!(
        !names(&keys(&app, &boss, "locale=uk&state=missing", 100).await)
            .contains(&"form.fields.boat")
    );
    assert!(keys(&app, &boss, "state=orphaned", 100).await.is_empty());
    let file = app
        .get("/api/v1/admin/i18n/languages/uk/export", &boss.auth)
        .await;
    assert_eq!(file.body, json!({}));
    let catalog = app.get("/api/v1/i18n/uk", &Auth::None).await;
    assert_eq!(
        (
            &catalog.body["messages"]["form.fields.boat"],
            &catalog.body["messages"]["list.Boats.1"]
        ),
        (&json!("Boat"), &json!("Шлюп"))
    );

    let before = stored(&pool).await;
    for (locale, key) in [("en", "form.fields.boat"), ("uk", "list.Boats.1")] {
        let set = app
            .put(
                &path(locale, key),
                &boss.auth,
                json!({ "message": "Ours now" }),
            )
            .await;
        assert_eq!(set.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(set.body["errors"][0]["code"], "unknown_key");
        let deleted = app.delete(&path(locale, key), &boss.auth).await;
        assert_eq!(deleted.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(deleted.body["errors"][0]["code"], "unknown_key");
        let imported = app
            .put(
                &format!("/api/v1/admin/i18n/languages/{locale}/import"),
                &boss.auth,
                json!({ key: "Ours now" }),
            )
            .await;
        assert_eq!(imported.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            (
                &imported.body["errors"][0]["field"],
                &imported.body["errors"][0]["code"]
            ),
            (&json!(key), &json!("unknown_key"))
        );
    }
    assert_eq!(stored(&pool).await, before);
    let label: String = sqlx::query_scalar(
        "SELECT message FROM i18n_messages WHERE locale = 'en' AND key = 'form.fields.boat'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(label, "Boat");
}

/// A stored message nothing answers with (its key was renamed by a
/// release, its locale isn't a language of the site's) is listed as an
/// orphan, kept out of catalogs, and deleted like any other.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn orphans_are_listed_left_out_of_catalogs_and_deleted(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    set(&app, &boss, "en", "custom.motto", "Fair winds").await;
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES
            ('en', 'identity.email.renamed.subject', 'An old subject', 'admin'),
            ('uk', '_bx_legacy_key', 'Старе', 'import'),
            ('en-zz0', $1, 'Made up on {site}', 'admin'),
            ('pt', 'custom.motto', 'Bons ventos', 'admin'),
            ('pt', 'form.fields.boat', 'Barco', 'import')",
    )
    .bind(SUBJECT)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;

    // Every locale's, by locale and key; paged without repeats.
    let at = |orphans: &[Value]| -> Vec<(String, String)> {
        orphans
            .iter()
            .map(|k| {
                assert_eq!(
                    (&k["orphaned"], &k["editable"]),
                    (&json!(true), &json!(false)),
                    "{k}"
                );
                (
                    k["locale"].as_str().unwrap().to_owned(),
                    k["key"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let pair = |l: &str, k: &str| (l.to_owned(), k.to_owned());
    let everywhere = [
        pair("en", "identity.email.renamed.subject"),
        pair("en-zz0", SUBJECT),
        pair("pt", "custom.motto"),
        pair("pt", "form.fields.boat"),
        pair("uk", "_bx_legacy_key"),
    ];
    assert_eq!(
        at(&keys(&app, &boss, "state=orphaned", 100).await),
        everywhere
    );
    assert_eq!(
        at(&keys(&app, &boss, "state=orphaned", 2).await),
        everywhere
    );
    assert_eq!(
        at(&keys(&app, &boss, "state=orphaned", 1).await),
        everywhere
    );
    // One locale's, a language of the site's or not.
    assert_eq!(
        at(&keys(&app, &boss, "state=orphaned&locale=en", 100).await),
        [pair("en", "identity.email.renamed.subject")]
    );
    assert_eq!(
        at(&keys(&app, &boss, "state=orphaned&locale=PT", 100).await),
        [pair("pt", "custom.motto"), pair("pt", "form.fields.boat")]
    );
    // A language's keys show its own, flagged; the rest of it is not.
    let english = keys(&app, &boss, "locale=en&state=overridden", 100).await;
    let flagged: Vec<(&str, bool)> = english
        .iter()
        .map(|k| (k["key"].as_str().unwrap(), k["orphaned"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        flagged,
        [
            ("custom.motto", false),
            ("identity.email.renamed.subject", true)
        ]
    );
    // Not to be translated, not in a file, not counted as custom keys.
    for locale in ["en", "uk"] {
        let missing = keys(&app, &boss, &format!("locale={locale}&state=missing"), 100).await;
        assert!(missing.iter().all(|k| k["orphaned"] == false));
        assert!(!names(&missing).contains(&"identity.email.renamed.subject"));
        let file = export(&app, &boss, locale, false).await;
        assert!(
            !file.contains_key("identity.email.renamed.subject")
                && !file.contains_key("_bx_legacy_key")
        );
    }

    // No catalog carries one.
    for locale in ["en", "uk"] {
        let catalog = app
            .get(&format!("/api/v1/i18n/{locale}"), &Auth::None)
            .await;
        let messages = catalog.body["messages"].as_object().unwrap();
        assert!(
            !messages.contains_key("identity.email.renamed.subject")
                && !messages.contains_key("_bx_legacy_key"),
            "{locale}"
        );
        assert_eq!(messages["custom.motto"], "Fair winds", "{locale}");
        assert_eq!(messages[SUBJECT], BUILT_IN, "{locale}");
    }
    for locale in ["en-zz0", "pt"] {
        let made_up = app
            .get(&format!("/api/v1/i18n/{locale}"), &Auth::None)
            .await;
        assert!(
            made_up.status == StatusCode::NOT_FOUND
                || made_up.body["messages"][SUBJECT] == BUILT_IN,
            "{locale}"
        );
    }

    // They can't be written, one at a time or in a file.
    let before = stored(&pool).await;
    for (locale, key, code) in [
        ("en", "identity.email.renamed.subject", "unknown_key"),
        ("uk", "_bx_legacy_key", "unknown_key"),
        ("en-zz0", SUBJECT, "unserved_locale"),
        ("pt", "custom.motto", "unserved_locale"),
    ] {
        let set = app
            .put(
                &path(locale, key),
                &boss.auth,
                json!({ "message": "Again" }),
            )
            .await;
        assert_eq!(
            set.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{locale} {key}"
        );
        assert_eq!(set.body["errors"][0]["code"], code, "{locale} {key}");
        let file = import(&app, &boss, locale, &json!({ key: "Again" })).await;
        assert_eq!(
            file.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{locale} {key}"
        );
        assert_eq!(file.body["errors"][0]["code"], code, "{locale} {key}");
    }
    assert_eq!(stored(&pool).await, before);

    // Only confirmed admins delete them, and each deletion is recorded.
    let ana = app.member("ana").await;
    assert_eq!(
        app.delete(&path("uk", "_bx_legacy_key"), &ana.auth)
            .await
            .code(),
        Some("permission_denied")
    );
    assert_eq!(
        app.get(&format!("{KEYS}?state=orphaned"), &ana.auth)
            .await
            .code(),
        Some("permission_denied")
    );
    for (locale, key) in &everywhere {
        let deleted = app.delete(&path(locale, key), &boss.auth).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{locale} {key}");
    }
    assert!(keys(&app, &boss, "state=orphaned", 100).await.is_empty());
    assert_eq!(stored(&pool).await, 1, "the custom key stays");
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT target FROM admin_audit WHERE action = 'i18n.delete' ORDER BY target",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [
            format!("en-zz0:{SUBJECT}"),
            "en:identity.email.renamed.subject".to_owned(),
            "pt:custom.motto".to_owned(),
            "pt:form.fields.boat".to_owned(),
            "uk:_bx_legacy_key".to_owned(),
        ]
    );
}

/// Every orphan can be deleted, whatever its key: `export` and `import`,
/// which were routes once, and `.` and `..`, which a URL's path can't
/// carry, by the key in the query.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn orphans_with_awkward_keys_are_deleted_too(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES
            ('en', 'export', 'Export', 'import'), ('en', 'import', 'Import', 'import'),
            ('en', '.', 'A dot', 'import'), ('en', '..', 'Two dots', 'import'),
            ('en', 'form.fields.boat', 'Boat', 'admin')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(
        names(&keys(&app, &boss, "state=orphaned", 100).await),
        [".", "..", "export", "import"]
    );
    // By the path where a path can say it.
    for key in ["export", "import"] {
        let deleted = app.delete(&path("en", key), &boss.auth).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{key}");
    }
    // By the query where it can't. Only confirmed admins, as by the path.
    let ana = app.member("ana").await;
    let fresh = app.member("fresh").await;
    app.grant(&fresh, "admin").await;
    app.grant_studio(&fresh, "owner").await;
    let by_key = |key: &str| format!("/api/v1/admin/i18n/en?key={}", encoded(key));
    for (who, status, code) in [
        (&Auth::None, StatusCode::UNAUTHORIZED, "unauthenticated"),
        (&ana.auth, StatusCode::FORBIDDEN, "permission_denied"),
        (&fresh.auth, StatusCode::FORBIDDEN, "confirmation_required"),
    ] {
        let reply = app.delete(&by_key("."), who).await;
        assert_eq!((reply.status, reply.code()), (status, Some(code)));
    }
    assert_eq!(stored(&pool).await, 3);
    for key in [".", ".."] {
        let deleted = app.delete(&by_key(key), &boss.auth).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{key}");
    }
    assert!(keys(&app, &boss, "state=orphaned", 100).await.is_empty());
    // The same rules as by the path: a module's label stays its module's,
    // a key is needed, and any other key works.
    let label = app.delete(&by_key("form.fields.boat"), &boss.auth).await;
    assert_eq!(label.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(label.body["errors"][0]["code"], "unknown_key");
    assert!(
        app.delete("/api/v1/admin/i18n/en", &boss.auth)
            .await
            .status
            .is_client_error()
    );
    set(&app, &boss, "en", SUBJECT, "Nearly there on {site}").await;
    assert_eq!(
        app.delete(&by_key(SUBJECT), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(stored(&pool).await, 1, "the label");
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT target FROM admin_audit WHERE action = 'i18n.delete' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [
            "en:export".to_owned(),
            "en:import".to_owned(),
            "en:.".to_owned(),
            "en:..".to_owned(),
            format!("en:{SUBJECT}"),
        ]
    );
    // The file routes are where the languages are.
    let moved = app.get("/api/v1/admin/i18n/en/export", &boss.auth).await;
    assert_ne!(moved.status, StatusCode::OK);
}

/// A stored message that names an argument its key doesn't take (a
/// release changed the built-in message under it) is flagged: nothing
/// checks stored rows again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn stale_wording_is_flagged(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    set(
        &app,
        &boss,
        "uk",
        "identity.email.reset.subject",
        "Скидання на {site}",
    )
    .await;
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES
            ('uk', $1, 'Підтвердіть, {name}, пошту на {site}', 'admin'),
            ('uk', 'custom.motto', 'Девіз {year}', 'admin'),
            ('uk', 'problem.email_taken', 'Зайнято {', 'import')",
    )
    .bind(SUBJECT)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ukrainian = keys(&app, &boss, "locale=uk&state=overridden", 100).await;
    let stale: Vec<(&str, bool)> = ukrainian
        .iter()
        .map(|k| (k["key"].as_str().unwrap(), k["stale"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        stale,
        [
            ("custom.motto", true),
            ("identity.email.reset.subject", false),
            (SUBJECT, true),
            ("problem.email_taken", true),
        ]
    );
    // Set again through the API, it is checked and no longer stale.
    set(&app, &boss, "uk", SUBJECT, "Підтвердіть пошту на {site}").await;
    let subject = keys(&app, &boss, &format!("locale=uk&q={SUBJECT}"), 100).await;
    assert_eq!(subject[0]["stale"], false);
}

async fn export(app: &TestApp, boss: &Member, locale: &str, missing: bool) -> Map<String, Value> {
    let uri = format!(
        "/api/v1/admin/i18n/languages/{locale}/export{}",
        if missing { "?missing=true" } else { "" }
    );
    let reply = app.get(&uri, &boss.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body.as_object().unwrap().clone()
}

async fn import(app: &TestApp, boss: &Member, locale: &str, file: &Value) -> una_testkit::Reply {
    app.put(
        &format!("/api/v1/admin/i18n/languages/{locale}/import"),
        &boss.auth,
        file.clone(),
    )
    .await
}

/// A translator takes the file of what a language lacks, fills it in and
/// sends it back: the whole catalog in one request, on every server.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_translators_file_goes_out_and_comes_back(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let other = server(&pool).await;
    let total = total(&app, &boss).await;

    // English words everything itself; Ukrainian nothing yet.
    let english = export(&app, &boss, "en", false).await;
    assert_eq!(english.len(), total);
    assert_eq!(english[SUBJECT], BUILT_IN);
    assert!(export(&app, &boss, "en", true).await.is_empty());
    assert!(export(&app, &boss, "uk", false).await.is_empty());
    let to_translate = export(&app, &boss, "uk", true).await;
    assert_eq!(Value::Object(to_translate.clone()), Value::Object(english));

    // "Translated": every message keeps its arguments. With some keys of
    // the site's own, so that the file is more than servers are told of
    // one message at a time, whatever the catalogs' size.
    let mut translated: Map<String, Value> = to_translate
        .iter()
        .map(|(key, english)| {
            (
                key.clone(),
                json!(format!("УК: {}", english.as_str().unwrap())),
            )
        })
        .collect();
    for n in 0..120 {
        translated.insert(format!("custom.bulk.{n}"), json!(format!("Свій {n}")));
    }
    let entries = translated.len();
    assert!(entries > 200);
    let file = Value::Object(translated.clone());
    let done = import(&app, &boss, "UK", &file).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        done.body,
        json!({ "set": entries, "removed": 0, "unchanged": 0 })
    );
    // Both servers serve it, the one that didn't take the request too.
    for server in [&app, &other] {
        let catalog = server.get("/api/v1/i18n/uk", &Auth::None).await;
        assert_eq!(
            (
                &catalog.body["messages"][SUBJECT],
                &catalog.body["messages"]["custom.bulk.119"]
            ),
            (&json!(format!("УК: {BUILT_IN}")), &json!("Свій 119"))
        );
        assert_eq!(
            server
                .state()
                .i18n()
                .translate("uk", SUBJECT, &[("site", "UNA")]),
            "УК: Confirm your email for UNA"
        );
    }
    assert_eq!(
        Value::Object(export(&app, &boss, "uk", false).await),
        file,
        "what went in comes out"
    );
    assert!(export(&app, &boss, "uk", true).await.is_empty());
    let list = app
        .get("/api/v1/admin/i18n/languages", &boss.auth)
        .await
        .body;
    let ukrainian = list["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["locale"] == "uk")
        .unwrap();
    assert_eq!(ukrainian["translated"], total);

    // The same file again changes nothing.
    let again = import(&app, &boss, "uk", &file).await;
    assert_eq!(
        again.body,
        json!({ "set": 0, "removed": 0, "unchanged": entries })
    );
    // A file names only what it changes; the rest stays.
    let one = import(
        &app,
        &boss,
        "uk",
        &json!({ SUBJECT: "Підтвердіть пошту на {site}", "custom.motto": "Сім футів під кілем" }),
    )
    .await;
    assert_eq!(one.body, json!({ "set": 2, "removed": 0, "unchanged": 0 }));
    let catalog = other.get("/api/v1/i18n/uk", &Auth::None).await;
    assert_eq!(
        (
            &catalog.body["messages"][SUBJECT],
            &catalog.body["messages"]["custom.motto"],
            &catalog.body["messages"]["identity.email.reset.subject"]
        ),
        (
            &json!("Підтвердіть пошту на {site}"),
            &json!("Сім футів під кілем"),
            &json!("УК: Reset your {site} password")
        )
    );
    assert_eq!(export(&app, &boss, "uk", false).await.len(), entries + 1);
    assert_eq!(stored(&pool).await, entries as i64 + 1);

    // One audit entry per file, with counts and no words.
    let audited: Vec<Value> = sqlx::query_scalar(
        "SELECT details FROM admin_audit WHERE action = 'i18n.import' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [
            json!({ "locale": "uk", "entries": entries, "set": entries, "removed": 0, "unchanged": 0 }),
            json!({ "locale": "uk", "entries": entries, "set": 0, "removed": 0, "unchanged": entries }),
            json!({ "locale": "uk", "entries": 2, "set": 2, "removed": 0, "unchanged": 0 }),
        ]
    );
}

/// What says the built-in message needs no override, and takes one away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_file_that_says_the_built_in_message_stores_nothing(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    set(&app, &boss, "en", SUBJECT, "Nearly there on {site}").await;
    set(
        &app,
        &boss,
        "en",
        "identity.email.reset.subject",
        "New password for {site}",
    )
    .await;
    assert_eq!(stored(&pool).await, 2);

    // English as built, in full: only the two overrides go.
    let mut file = export(&app, &boss, "en", false).await;
    assert_eq!(file[SUBJECT], "Nearly there on {site}");
    file.insert(SUBJECT.into(), json!(BUILT_IN));
    file.insert(
        "identity.email.reset.subject".into(),
        json!("Reset your {site} password"),
    );
    let entries = file.len();
    let done = import(&app, &boss, "en", &Value::Object(file)).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        done.body,
        json!({ "set": 0, "removed": 2, "unchanged": entries - 2 })
    );
    assert_eq!(stored(&pool).await, 0);
    let catalog = app.get("/api/v1/i18n/en", &Auth::None).await;
    assert_eq!(catalog.body["messages"][SUBJECT], BUILT_IN);

    // One message at a time follows the same rule: what says the
    // built-in message is not stored, and takes the override away.
    set(&app, &boss, "en", SUBJECT, "Nearly there on {site}").await;
    for _ in 0..2 {
        let same = app
            .put(
                &path("en", SUBJECT),
                &boss.auth,
                json!({ "message": BUILT_IN }),
            )
            .await;
        assert_eq!(same.status, StatusCode::NO_CONTENT, "{}", same.body);
        assert_eq!(stored(&pool).await, 0);
    }
    let catalog = app.get("/api/v1/i18n/en", &Auth::None).await;
    assert_eq!(catalog.body["messages"][SUBJECT], BUILT_IN);
    let removals: i64 =
        sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action = 'i18n.delete'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(removals, 1, "the one that removed something");
    // So what a language exports goes back in without a change.
    set(&app, &boss, "en", SUBJECT, "Nearly there on {site}").await;
    let out = Value::Object(export(&app, &boss, "en", false).await);
    let back = import(&app, &boss, "en", &out).await;
    assert_eq!(
        (&back.body["set"], &back.body["removed"]),
        (&json!(0), &json!(0)),
        "{}",
        back.body
    );
    assert_eq!(stored(&pool).await, 1);
    assert_eq!(
        app.delete(&path("en", SUBJECT), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );

    // Ukrainian has no built-in message: the English words are its own
    // wording once a translator says so.
    let done = import(&app, &boss, "uk", &json!({ SUBJECT: BUILT_IN })).await;
    assert_eq!(done.body, json!({ "set": 1, "removed": 0, "unchanged": 0 }));
    // An empty file is a file.
    let done = import(&app, &boss, "uk", &json!({})).await;
    assert_eq!(done.body, json!({ "set": 0, "removed": 0, "unchanged": 0 }));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_file_is_stored_whole_or_not_at_all(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    set(&app, &boss, "uk", SUBJECT, "Як було на {site}").await;
    let before = stored(&pool).await;

    // Good entries among bad ones: every bad key is named, none stored.
    let file = json!({
        SUBJECT: "Підтвердіть пошту на {site}",
        "identity.email.reset.subject": "Скидання пароля на {sait}",
        "identity.email.verify.body": "Відкрита { дужка",
        "identity.email.verify.action": "   ",
        "problem.email_taken": "x".repeat(10_001),
        "identity.no_such_key": "Нічого",
        "custom.with.argument": "Привіт, {name}",
        "custom.bad key": "Пробіл",
        "custom.fine": "Добре",
        "problem.handle_taken": "Зайнято\u{0}",
        "custom.bell": "Дзинь\u{7}",
        "custom.lines": "Одна\nдруга\tтретя",
    });
    let refused = import(&app, &boss, "uk", &file).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_input")),
        "{}",
        refused.body
    );
    let problems: Vec<(&str, &str)> = refused.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
        .collect();
    assert_eq!(
        problems,
        [
            ("custom.bad key", "invalid_key"),
            ("custom.bell", "invalid_characters"),
            ("custom.with.argument", "invalid_placeholder"),
            ("identity.email.reset.subject", "unknown_argument"),
            ("identity.email.verify.action", "required"),
            ("identity.email.verify.body", "invalid_placeholder"),
            ("identity.no_such_key", "unknown_key"),
            ("problem.email_taken", "too_long"),
            ("problem.handle_taken", "invalid_characters"),
        ]
    );
    // One at a time the same: a NUL is refused, not a fault of the
    // server's.
    for (key, message) in [
        (SUBJECT, "Пошта\u{0} на {site}"),
        ("custom.bell", "\u{1b}[31m"),
    ] {
        let one = app
            .put(&path("uk", key), &boss.auth, json!({ "message": message }))
            .await;
        assert_eq!(one.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", one.body);
        assert_eq!(
            (
                &one.body["errors"][0]["field"],
                &one.body["errors"][0]["code"]
            ),
            (&json!("message"), &json!("invalid_characters"))
        );
    }
    assert_eq!(stored(&pool).await, before);
    let catalog = app.get("/api/v1/i18n/uk", &Auth::None).await;
    assert_eq!(catalog.body["messages"][SUBJECT], "Як було на {site}");
    assert!(catalog.body["messages"].get("custom.fine").is_none());

    // At most 5000 entries; a language the site serves; an object of
    // strings.
    let big: Map<String, Value> = (0..5_001)
        .map(|n| (format!("custom.n{n}"), json!("x")))
        .collect();
    let too_many = import(&app, &boss, "uk", &Value::Object(big)).await;
    assert_eq!(too_many.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        (
            &too_many.body["errors"][0]["field"],
            &too_many.body["errors"][0]["code"]
        ),
        (&json!("messages"), &json!("too_many_entries")),
        "the file's bound, before any entry is looked at"
    );
    // Exactly 5000 is a file: these are refused for what they are.
    let full: Map<String, Value> = (0..5_000)
        .map(|n| (format!("no.such.key{n}"), json!("x")))
        .collect();
    let refused = import(&app, &boss, "uk", &Value::Object(full)).await;
    assert_eq!(refused.body["errors"].as_array().unwrap().len(), 5_000);
    assert_eq!(refused.body["errors"][0]["code"], "unknown_key");
    // More custom keys than a locale holds, in a file small enough.
    let custom: Map<String, Value> = (0..2_001)
        .map(|n| (format!("custom.n{n}"), json!("x")))
        .collect();
    let too_many = import(&app, &boss, "uk", &Value::Object(custom)).await;
    assert_eq!(too_many.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        (
            &too_many.body["errors"][0]["field"],
            &too_many.body["errors"][0]["code"]
        ),
        (&json!("custom"), &json!("too_many"))
    );
    // A language of the site's, exactly: not a region of one.
    for locale in ["fr", "nonsense", "uk-UA", "en-GB"] {
        let unserved = import(&app, &boss, locale, &json!({ SUBJECT: "Salut {site}" })).await;
        assert_eq!(unserved.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(unserved.body["errors"][0]["field"], "locale");
    }
    for malformed in [json!([1, 2]), json!({ SUBJECT: 5 }), json!("text")] {
        let reply = import(&app, &boss, "uk", &malformed).await;
        assert!(reply.status.is_client_error(), "{}", reply.body);
    }
    assert_eq!(stored(&pool).await, before);

    // Only confirmed admins.
    let ana = app.member("ana").await;
    let fresh = app.member("fresh").await;
    app.grant(&fresh, "admin").await;
    app.grant_studio(&fresh, "owner").await;
    let file = json!({ SUBJECT: "Чуже на {site}" });
    for (who, status, code) in [
        (&Auth::None, StatusCode::UNAUTHORIZED, "unauthenticated"),
        (&ana.auth, StatusCode::FORBIDDEN, "permission_denied"),
        (&fresh.auth, StatusCode::FORBIDDEN, "confirmation_required"),
    ] {
        let reply = app
            .put("/api/v1/admin/i18n/languages/uk/import", who, file.clone())
            .await;
        assert_eq!((reply.status, reply.code()), (status, Some(code)));
    }
    assert_eq!(
        app.get("/api/v1/i18n/uk", &Auth::None).await.body["messages"][SUBJECT],
        "Як було на {site}"
    );
    let audited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action = 'i18n.import'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audited, 0, "nothing was stored");
}

/// A locale holds at most 2000 custom keys, one at a time too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn custom_keys_are_bounded(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let custom: Map<String, Value> = (0..2_000)
        .map(|n| (format!("custom.n{n}"), json!("x")))
        .collect();
    let done = import(&app, &boss, "en", &Value::Object(custom)).await;
    assert_eq!(done.body["set"], 2_000, "{}", done.body);
    let one_more = app
        .put(
            &path("en", "custom.one_more"),
            &boss.auth,
            json!({ "message": "x" }),
        )
        .await;
    assert_eq!(one_more.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        (
            &one_more.body["errors"][0]["field"],
            &one_more.body["errors"][0]["code"]
        ),
        (&json!("key"), &json!("too_many"))
    );
    // One that is there is still reworded, and another locale has room.
    set(&app, &boss, "en", "custom.n7", "y").await;
    set(&app, &boss, "uk", "custom.one_more", "x").await;
    let reworded = import(&app, &boss, "en", &json!({ "custom.n8": "z" })).await;
    assert_eq!(reworded.body["set"], 1, "{}", reworded.body);
}

/// A plural is checked like any wording, one message or a file of them,
/// and a catalog says whose rules choose the form of one it borrowed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn plurals_are_checked_and_catalogs_name_their_language(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let catalog = |locale: &'static str| {
        let app = &app;
        async move {
            let reply = app
                .get(&format!("/api/v1/i18n/{locale}"), &Auth::None)
                .await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
            reply.body
        }
    };
    // Always there, and empty for a language that borrows nothing.
    assert_eq!(catalog("en").await["plurals"], json!({}));
    assert!(catalog("uk").await["plurals"].get(SUBJECT).is_none());

    for (message, said) in [
        ("{site, plural, one {a}}", "`other`"),
        ("{site, plural, one {a} one {b} other {c}}", "twice"),
        (
            "{site, plural, lots {a} other {c}}",
            "`zero`, `one`, `two`, `few`, `many`, `other`",
        ),
        ("{site, plural, other {a } b}}", "can't hold a `}`"),
        (
            "{site, plural, other {{site, plural, other {a}}}}",
            "another plural",
        ),
        ("{site, plural, =01 {a} other {b}}", "`=1`"),
        // Still a plural as read, with a `}` left over after it.
        (
            "{site, plural, other {a {{b}} c}}",
            "on its own after the plural",
        ),
    ] {
        let refused = app
            .put(
                &path("uk", SUBJECT),
                &boss.auth,
                json!({ "message": message }),
            )
            .await;
        assert_eq!(
            (refused.status, refused.code()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_input")),
            "{message}: {}",
            refused.body
        );
        let error = &refused.body["errors"][0];
        assert_eq!(
            (&error["field"], &error["code"]),
            (&json!("message"), &json!("invalid_plural")),
            "{message}"
        );
        assert!(
            error["message"].as_str().unwrap().contains(said),
            "{message}: {error}"
        );
    }
    // A plural chooses by an argument the key takes.
    let unknown = app
        .put(
            &path("uk", SUBJECT),
            &boss.auth,
            json!({ "message": "{count, plural, other {#}}" }),
        )
        .await;
    assert_eq!(unknown.body["errors"][0]["code"], "unknown_argument");
    // A key of the site's own takes no arguments, so no plural.
    let custom = app
        .put(
            &path("uk", "custom.count"),
            &boss.auth,
            json!({ "message": "{count, plural, other {#}}" }),
        )
        .await;
    assert_eq!(custom.body["errors"][0]["code"], "invalid_placeholder");
    assert_eq!(stored(&pool).await, 0);

    // English's own plural is no one's but English's; Ukrainian borrows it
    // and is told so.
    let english = "{site, plural, one {One for {site}} other {Confirm your email for {site}}}";
    set(&app, &boss, "en", SUBJECT, english).await;
    let en = catalog("en").await;
    assert_eq!(en["messages"][SUBJECT], english);
    assert_eq!(en["plurals"], json!({}));
    let uk = catalog("uk").await;
    assert_eq!(uk["messages"][SUBJECT], english);
    assert_eq!(uk["plurals"][SUBJECT], "en");
    assert_eq!(catalog("uk-UA").await["plurals"][SUBJECT], "en");

    // The same words stored as Ukrainian's own are chosen by Ukrainian's
    // rules: the messages are as they were, `plurals` is not, and the
    // catalog's `ETag` says so.
    let tagged = |locale: &'static str| {
        let app = &app;
        async move {
            let (reply, headers) = app
                .call_with(
                    Method::GET,
                    &format!("/api/v1/i18n/{locale}"),
                    &Auth::None,
                    None,
                    &[],
                )
                .await;
            (
                reply.body,
                headers[header::ETAG].to_str().unwrap().to_owned(),
            )
        }
    };
    let (borrowed, borrowed_tag) = tagged("uk").await;
    set(&app, &boss, "uk", SUBJECT, english).await;
    let (own, own_tag) = tagged("uk").await;
    assert_eq!(own["messages"], borrowed["messages"]);
    assert!(own["plurals"].get(SUBJECT).is_none());
    assert_ne!(own_tag, borrowed_tag);

    // A file with a plural that lacks `other` is refused whole.
    let ukrainian = "{site, plural, one {Одне для {site}} few {Два для {site}} many {Багато для {site}} other {Пошта на {site}}}";
    let refused = import(
        &app,
        &boss,
        "uk",
        &json!({
            SUBJECT: ukrainian,
            "identity.email.reset.subject": "{site, plural, one {a} few {b}}",
        }),
    )
    .await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_input")),
        "{}",
        refused.body
    );
    let errors = refused.body["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        (&errors[0]["field"], &errors[0]["code"]),
        (
            &json!("identity.email.reset.subject"),
            &json!("invalid_plural")
        )
    );
    assert_eq!(stored(&pool).await, 2);
    assert_eq!(catalog("uk").await["messages"][SUBJECT], english);

    // Ukrainian's own wording is chosen by Ukrainian's rules: not listed.
    let taken = import(&app, &boss, "uk", &json!({ SUBJECT: ukrainian })).await;
    assert_eq!(taken.status, StatusCode::OK, "{}", taken.body);
    let uk = catalog("uk").await;
    assert_eq!(uk["messages"][SUBJECT], ukrainian);
    assert!(uk["plurals"].get(SUBJECT).is_none(), "{}", uk["plurals"]);
    assert_eq!(
        app.state()
            .i18n()
            .translate("uk", SUBJECT, &[("site", "21")]),
        "Одне для 21"
    );
    assert_eq!(
        app.state()
            .i18n()
            .translate("uk", SUBJECT, &[("site", "Кафе")]),
        "Пошта на Кафе"
    );
    // A language's row says which forms its plurals are written with, by
    // the server's rules: wherever a row is answered, whatever the
    // language's script.
    let forms = |row: &Value| row["plural_forms"].clone();
    let list = app
        .get("/api/v1/admin/i18n/languages", &boss.auth)
        .await
        .body;
    let rows = list["languages"].as_array().unwrap();
    assert_eq!(forms(&rows[0]), json!(["one", "other"]));
    assert_eq!(forms(&rows[1]), json!(["one", "few", "many", "other"]));
    for (locale, expected) in [
        ("sr-Latn", json!(["one", "few", "other"])),
        ("ar", json!(["zero", "one", "two", "few", "many", "other"])),
        ("pt-PT", json!(["one", "many", "other"])),
        ("ja", json!(["other"])),
        ("qqq", json!(["other"])),
    ] {
        let added = app
            .post(
                "/api/v1/admin/i18n/languages",
                &boss.auth,
                json!({ "locale": locale, "title": "Added", "enabled": false }),
            )
            .await;
        assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
        assert_eq!(forms(&added.body), expected, "{locale}");
    }
    let renamed = app
        .patch(
            "/api/v1/admin/i18n/languages/sr-latn",
            &boss.auth,
            json!({ "title": "Srpski" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(forms(&renamed.body), json!(["one", "few", "other"]));

    // The key's arguments are the plural's own too.
    let row = &keys(&app, &boss, &format!("locale=uk&q={SUBJECT}"), 10).await[0];
    assert_eq!(row["arguments"], json!(["site"]));
    assert_eq!(row["stale"], false);
}
