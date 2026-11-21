//! The site's languages: admins add and manage them, every server serves
//! the same ones, clients list them, and members choose theirs.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

const SUBJECT: &str = "identity.email.verify.subject";
const BUILT_IN: &str = "Confirm your email for {site}";
const LANGUAGES: &str = "/api/v1/admin/i18n/languages";

async fn server(pool: &PgPool) -> TestApp {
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
    app
}

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = server(pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss)
}

fn language(locale: &str) -> String {
    format!("{LANGUAGES}/{locale}")
}

/// The public list: the default, and `(locale, title, direction)` of each.
async fn served(app: &TestApp) -> (String, Vec<(String, String, String)>) {
    let reply = app.get("/api/v1/i18n", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    (
        text(&reply.body["default"]),
        reply.body["languages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (text(&l["locale"]), text(&l["title"]), text(&l["direction"])))
            .collect(),
    )
}

async fn served_locales(app: &TestApp) -> Vec<String> {
    served(app).await.1.into_iter().map(|l| l.0).collect()
}

/// The admin list's entry for `locale`.
async fn listed(app: &TestApp, boss: &Member, locale: &str) -> Option<Value> {
    let reply = app.get(LANGUAGES, &boss.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["locale"] == locale)
        .cloned()
}

async fn add(app: &TestApp, boss: &Member, body: Value) -> Value {
    let reply = app.post(LANGUAGES, &boss.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body
}

async fn catalog(app: &TestApp, locale: &str) -> una_testkit::Reply {
    app.get(&format!("/api/v1/i18n/{locale}"), &Auth::None)
        .await
}

async fn audited(app: &TestApp, boss: &Member) -> Vec<(String, String)> {
    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"].as_str().unwrap().starts_with("i18n."))
        .map(|e| {
            (
                e["action"].as_str().unwrap().to_owned(),
                e["target"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_adds_words_switches_off_and_deletes_a_language(pool: PgPool) {
    let (app, boss) = app(&pool).await;

    // As built: English alone is served. The Russian catalog the server
    // ships makes Russian known, for the site to switch on.
    let list = app.get(LANGUAGES, &boss.auth).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert_eq!(
        (&list.body["default"], &list.body["configured_default"]),
        (&json!("en"), &json!("en"))
    );
    let all = list.body["languages"].as_array().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(
        (&all[1]["locale"], &all[1]["builtin"], &all[1]["enabled"]),
        (&json!("ru"), &json!(true), &json!(false))
    );
    let english = &all[0];
    let total = english["total"].as_u64().unwrap();
    assert!(total > 50, "every built-in English key: {total}");
    assert_eq!(
        *english,
        json!({
            "locale": "en", "title": "English", "direction": "ltr", "enabled": true,
            "position": 0, "builtin": true, "taken": true, "default": true, "translated": total, "total": total,
            "plural_forms": ["one", "other"],
        })
    );
    assert_eq!(
        served(&app).await,
        (
            "en".to_owned(),
            vec![("en".to_owned(), "English".to_owned(), "ltr".to_owned())]
        )
    );
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::NOT_FOUND);
    let english = catalog(&app, "en").await;
    assert_eq!(english.body["direction"], "ltr");

    // Adding one: named and directed by its tag unless the request says.
    let ukrainian = add(&app, &boss, json!({ "locale": "UK" })).await;
    assert_eq!(
        ukrainian,
        json!({
            "locale": "uk", "title": "Українська", "direction": "ltr", "enabled": true,
            "position": 1, "builtin": false, "taken": true, "default": false, "translated": 0, "total": total,
            "plural_forms": ["one", "few", "many", "other"],
        })
    );
    let arabic = add(&app, &boss, json!({ "locale": "ar_EG" })).await;
    assert_eq!(
        (
            &arabic["locale"],
            &arabic["title"],
            &arabic["direction"],
            &arabic["position"]
        ),
        (
            &json!("ar-eg"),
            &json!("العربية (EG)"),
            &json!("rtl"),
            &json!(2)
        )
    );
    let klingon = add(
        &app,
        &boss,
        json!({ "locale": "tlh", "title": "  tlhIngan Hol ", "direction": "rtl" }),
    )
    .await;
    assert_eq!(
        (&klingon["title"], &klingon["direction"]),
        (&json!("tlhIngan Hol"), &json!("rtl"))
    );
    assert_eq!(served_locales(&app).await, ["en", "uk", "ar-eg", "tlh"]);
    assert_eq!(
        served(&app).await.1[2],
        (
            "ar-eg".to_owned(),
            "العربية (EG)".to_owned(),
            "rtl".to_owned()
        )
    );

    // Served at once, in English until it is worded; a region of it is
    // answered as the language.
    let ukrainian = catalog(&app, "uk").await;
    assert_eq!(ukrainian.status, StatusCode::OK);
    assert_eq!(
        (
            &ukrainian.body["locale"],
            &ukrainian.body["direction"],
            &ukrainian.body["messages"][SUBJECT]
        ),
        (&json!("uk"), &json!("ltr"), &json!(BUILT_IN))
    );
    let regional = catalog(&app, "uk-UA").await;
    assert_eq!(
        (regional.status, &regional.body["locale"]),
        (StatusCode::OK, &json!("uk")),
        "the language it was answered in"
    );
    let egyptian = catalog(&app, "ar-EG").await;
    assert_eq!(egyptian.body["direction"], "rtl");
    assert_eq!(catalog(&app, "ar").await.status, StatusCode::NOT_FOUND);
    assert_eq!(catalog(&app, "fr").await.status, StatusCode::NOT_FOUND);

    // Worded like any other, and counted.
    let worded = app
        .put(
            &format!("/api/v1/admin/i18n/uk/{SUBJECT}"),
            &boss.auth,
            json!({ "message": "Підтвердіть пошту на {site}" }),
        )
        .await;
    assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    assert_eq!(worded.body["builtin"], BUILT_IN, "the fallback's");
    assert_eq!(
        catalog(&app, "uk-UA").await.body["messages"][SUBJECT],
        "Підтвердіть пошту на {site}"
    );
    assert_eq!(listed(&app, &boss, "uk").await.unwrap()["translated"], 1);

    // Renamed and moved to the front of the others.
    let changed = app
        .patch(
            &language("UK"),
            &boss.auth,
            json!({ "title": "Українська мова", "position": 0 }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    assert_eq!(
        (
            &changed.body["title"],
            &changed.body["position"],
            &changed.body["enabled"]
        ),
        (&json!("Українська мова"), &json!(0), &json!(true))
    );
    // English first at a position, and the default first anyway.
    assert_eq!(served_locales(&app).await, ["en", "uk", "ar-eg", "tlh"]);
    let moved = app
        .patch(&language("tlh"), &boss.auth, json!({ "position": 0 }))
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
    assert_eq!(served_locales(&app).await, ["en", "tlh", "uk", "ar-eg"]);

    // Switched off: listed for admins, served to no one, its words kept.
    let off = app
        .patch(&language("uk"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    assert_eq!(
        (&off.body["enabled"], &off.body["title"]),
        (&json!(false), &json!("Українська мова"))
    );
    assert_eq!(served_locales(&app).await, ["en", "tlh", "ar-eg"]);
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::NOT_FOUND);
    assert_eq!(catalog(&app, "uk-UA").await.status, StatusCode::NOT_FOUND);
    // It is still worded, to be ready when it goes back on.
    let reworded = app
        .put(
            &format!("/api/v1/admin/i18n/uk/{SUBJECT}"),
            &boss.auth,
            json!({ "message": "Ще раз на {site}" }),
        )
        .await;
    assert_eq!(reworded.status, StatusCode::OK, "{}", reworded.body);
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::NOT_FOUND);
    let kept = listed(&app, &boss, "uk").await.unwrap();
    assert_eq!(
        (&kept["enabled"], &kept["translated"]),
        (&json!(false), &json!(1))
    );
    // Its keys can still be read, for wording it before it goes back on.
    let keys = app
        .get(
            "/api/v1/admin/i18n/keys?locale=uk&state=overridden",
            &boss.auth,
        )
        .await;
    assert_eq!(keys.status, StatusCode::OK, "{}", keys.body);
    assert_eq!(keys.body["items"][0]["key"], SUBJECT);
    let on = app
        .patch(&language("uk"), &boss.auth, json!({ "enabled": true }))
        .await;
    assert_eq!(on.status, StatusCode::OK);
    assert_eq!(
        catalog(&app, "uk").await.body["messages"][SUBJECT],
        "Ще раз на {site}"
    );

    // A built-in language is changed the same way.
    let renamed = app
        .patch(
            &language("en"),
            &boss.auth,
            json!({ "title": "English (UK)" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(
        (
            &renamed.body["title"],
            &renamed.body["builtin"],
            &renamed.body["default"]
        ),
        (&json!("English (UK)"), &json!(true), &json!(true))
    );
    assert_eq!(served(&app).await.1[0].1, "English (UK)");
    // Nothing to change changes nothing.
    let same = app.patch(&language("en"), &boss.auth, json!({})).await;
    assert_eq!(same.body["title"], "English (UK)");

    // Deleted with its words.
    let deleted = app.delete(&language("uk"), &boss.auth).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(served_locales(&app).await, ["en", "tlh", "ar-eg"]);
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::NOT_FOUND);
    assert!(listed(&app, &boss, "uk").await.is_none());
    let words: i64 = sqlx::query_scalar("SELECT count(*) FROM i18n_messages WHERE locale = 'uk'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(words, 0);
    assert_eq!(
        app.delete(&language("uk"), &boss.auth).await.status,
        StatusCode::NOT_FOUND
    );
    // Added again, it starts over.
    let again = add(&app, &boss, json!({ "locale": "uk" })).await;
    assert_eq!(
        (&again["title"], &again["translated"]),
        (&json!("Українська"), &json!(0))
    );

    let pair = |a: &str, t: &str| (a.to_owned(), t.to_owned());
    assert_eq!(
        audited(&app, &boss).await,
        [
            pair("i18n.language_add", "uk"),
            pair("i18n.language_delete", "uk"),
            pair("i18n.language_update", "en"),
            pair("i18n.language_update", "uk"),
            pair("i18n.set", "uk:identity.email.verify.subject"),
            pair("i18n.language_update", "uk"),
            pair("i18n.language_update", "tlh"),
            pair("i18n.language_update", "uk"),
            pair("i18n.set", "uk:identity.email.verify.subject"),
            pair("i18n.language_add", "tlh"),
            pair("i18n.language_add", "ar-eg"),
            pair("i18n.language_add", "uk"),
        ],
        "newest first"
    );
    // The audit says what changed, and how many words went.
    let details: Value =
        sqlx::query_scalar("SELECT details FROM admin_audit WHERE action = 'i18n.language_delete'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(details, json!({ "locale": "uk", "messages": 1 }));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn languages_are_refused_where_they_must_be(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "uk" })).await;
    let ana = app.member("ana").await;
    let fresh = app.member("fresh").await;
    app.grant(&fresh, "admin").await;
    app.grant_studio(&fresh, "owner").await;

    // Guests, members and admins who haven't confirmed it's them.
    for (who, status, code) in [
        (&Auth::None, StatusCode::UNAUTHORIZED, "unauthenticated"),
        (&ana.auth, StatusCode::FORBIDDEN, "permission_denied"),
        (&fresh.auth, StatusCode::FORBIDDEN, "confirmation_required"),
    ] {
        let added = app.post(LANGUAGES, who, json!({ "locale": "de" })).await;
        let changed = app
            .patch(&language("uk"), who, json!({ "enabled": false }))
            .await;
        let deleted = app.delete(&language("uk"), who).await;
        for reply in [added, changed, deleted] {
            assert_eq!(
                (reply.status, reply.code()),
                (status, Some(code)),
                "{}",
                reply.body
            );
        }
    }
    assert_eq!(
        app.get(LANGUAGES, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.get(LANGUAGES, &ana.auth).await.code(),
        Some("permission_denied")
    );
    // Reading needs no confirmation.
    assert_eq!(app.get(LANGUAGES, &fresh.auth).await.status, StatusCode::OK);
    assert_eq!(served_locales(&app).await, ["en", "uk"]);

    // A language the site has, built in or added, isn't added again.
    for locale in ["en", "EN", "uk"] {
        let again = app
            .post(LANGUAGES, &boss.auth, json!({ "locale": locale }))
            .await;
        assert_eq!(
            (again.status, again.code()),
            (StatusCode::CONFLICT, Some("language_exists")),
            "{locale}"
        );
    }
    let invalid = |body: Value| {
        let app = &app;
        let boss = &boss;
        async move {
            let reply = app.post(LANGUAGES, &boss.auth, body).await;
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
    for locale in ["english", "e", "de-", "de/at", ""] {
        assert_eq!(
            invalid(json!({ "locale": locale })).await,
            pair("locale", "invalid_locale"),
            "{locale}"
        );
    }
    for title in [
        "",
        "   ",
        &"x".repeat(61),
        "Tab\tbed",
        // Format characters: a direction override that would reorder what
        // is beside the name in a list, an isolate, a zero-width space.
        "<img src=x>\u{202E}",
        "\u{2067}English",
        "Eng\u{200B}lish",
    ] {
        assert_eq!(
            invalid(json!({ "locale": "de", "title": title })).await,
            pair("title", "invalid_length"),
            "{title:?}"
        );
    }
    add(
        &app,
        &boss,
        json!({ "locale": "de", "title": "ü".repeat(60) }),
    )
    .await;
    // The same for a change.
    let bidi = app
        .patch(
            &language("de"),
            &boss.auth,
            json!({ "title": "Deutsch\u{202E}" }),
        )
        .await;
    assert_eq!(bidi.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bidi.body["errors"][0]["field"], "title");

    // Changes are checked too, and a language the site lacks isn't there.
    for (body, field) in [
        (json!({ "title": "" }), "title"),
        (json!({ "position": -1 }), "position"),
        (json!({ "position": 10_001 }), "position"),
    ] {
        let reply = app.patch(&language("uk"), &boss.auth, body).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.body["errors"][0]["field"], field);
    }
    for missing in ["fr", "uk-UA", "nonsense"] {
        assert_eq!(
            app.patch(&language(missing), &boss.auth, json!({ "title": "X" }))
                .await
                .status,
            StatusCode::NOT_FOUND,
            "{missing}"
        );
        assert_eq!(
            app.delete(&language(missing), &boss.auth).await.status,
            StatusCode::NOT_FOUND,
            "{missing}"
        );
    }

    // The default language stays on, and a built-in one is never deleted.
    let off = app
        .patch(&language("en"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(
        (off.status, off.code()),
        (StatusCode::CONFLICT, Some("language_is_default"))
    );
    let deleted = app.delete(&language("en"), &boss.auth).await;
    assert_eq!(
        (deleted.status, deleted.code()),
        (StatusCode::CONFLICT, Some("language_builtin"))
    );

    // The default is one the site serves.
    let set_default = |locale: &'static str| {
        let app = &app;
        let boss = &boss;
        async move {
            app.put(
                "/api/v1/admin/settings/site",
                &boss.auth,
                json!({ "name": "UNA", "default_locale": locale }),
            )
            .await
        }
    };
    for unserved in ["fr", "uk-UA", "not a locale"] {
        let reply = set_default(unserved).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{unserved}");
        assert_eq!(
            (
                &reply.body["errors"][0]["field"],
                &reply.body["errors"][0]["code"]
            ),
            (&json!("default_locale"), &json!("locale_not_served"))
        );
    }
    let saved = set_default("UK").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["value"]["default_locale"], "uk", "as served");
    app.sync().await;
    assert_eq!(
        served(&app).await,
        (
            "uk".to_owned(),
            vec![
                ("uk".to_owned(), "Українська".to_owned(), "ltr".to_owned()),
                ("en".to_owned(), "English".to_owned(), "ltr".to_owned()),
                ("de".to_owned(), "ü".repeat(60), "ltr".to_owned()),
            ]
        )
    );
    let ukrainian = listed(&app, &boss, "uk").await.unwrap();
    assert_eq!(ukrainian["default"], true);
    // Now Ukrainian is the one that stays.
    let off = app
        .patch(&language("uk"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.code(), Some("language_is_default"));
    let deleted = app.delete(&language("uk"), &boss.auth).await;
    assert_eq!(
        (deleted.status, deleted.code()),
        (StatusCode::CONFLICT, Some("language_is_default"))
    );
    // And English may go off: its catalog still answers where Ukrainian has
    // no words.
    let off = app
        .patch(&language("en"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    assert_eq!(served_locales(&app).await, ["uk", "de"]);
    assert_eq!(catalog(&app, "en").await.status, StatusCode::NOT_FOUND);
    assert_eq!(catalog(&app, "en-GB").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        catalog(&app, "uk").await.body["messages"][SUBJECT],
        BUILT_IN
    );
    // Nor can it be the default while it is off.
    let reply = set_default("en").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.body["errors"][0]["code"], "locale_not_served");
    // A request that doesn't name the default keeps the one stored: the
    // site's name is saved without turning the site to English.
    let renamed = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "Harbour" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(
        renamed.body["value"],
        json!({ "name": "Harbour", "default_locale": "uk" })
    );
    app.sync().await;
    assert_eq!(served(&app).await.0, "uk");
    // Other settings are stored as before.
    let other = app
        .put(
            "/api/v1/admin/settings/studio",
            &boss.auth,
            json!({ "require_two_factor": false, "default_locale": "zz" }),
        )
        .await;
    assert_eq!(other.status, StatusCode::OK, "{}", other.body);
}

/// A default language the site stopped serving (only SQL gets there) is
/// English's place, and the admin list says both.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_default_that_isnt_served_reads_as_english(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "uk" })).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_kernel::SiteSettings {
                name: "UNA".into(),
                default_locale: "fr".into(),
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let list = app.get(LANGUAGES, &boss.auth).await.body;
    assert_eq!(
        (&list["default"], &list["configured_default"]),
        (&json!("en"), &json!("fr"))
    );
    assert_eq!(listed(&app, &boss, "en").await.unwrap()["default"], true);
    assert_eq!(
        served(&app).await.0,
        "en",
        "what clients are told is the default"
    );
    assert_eq!(served_locales(&app).await, ["en", "uk"]);
    // So English is what can't be switched off.
    let off = app
        .patch(&language("en"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.code(), Some("language_is_default"));
    // A member who registers without a language gets it.
    let reply = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": "new@example.com", "password": "a long passphrase",
                "display_name": "New", "handle": "new", "client": "native",
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let locale: String =
        sqlx::query_scalar("SELECT locale FROM accounts WHERE email = 'new@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(locale, "en");

    // English switched off as well (the API refuses it; SQL doesn't): the
    // default is the first language the site does serve, everywhere.
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, enabled) VALUES ('en', 'English', false)",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(
        served(&app).await,
        (
            "uk".to_owned(),
            vec![("uk".to_owned(), "Українська".to_owned(), "ltr".to_owned())]
        )
    );
    let list = app.get(LANGUAGES, &boss.auth).await.body;
    assert_eq!(
        (&list["default"], &list["configured_default"]),
        (&json!("uk"), &json!("fr"))
    );
    assert_eq!(listed(&app, &boss, "uk").await.unwrap()["default"], true);
    assert_eq!(catalog(&app, "en").await.status, StatusCode::NOT_FOUND);
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::OK);
    let english = app
        .patch("/api/v1/me", &boss.auth, json!({ "locale": "en" }))
        .await;
    assert_eq!(english.code(), Some("locale_not_served"));
    let me = app.get("/api/v1/me", &boss.auth).await;
    assert_eq!(me.body["account"]["locale"], "uk", "what he is worded in");
    let reply = register(&app, "newer", Some("en-US")).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(stored_locale(&pool, "newer").await, "uk");
    // The last language served stays on, default or not.
    let off = app
        .patch(&language("uk"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(
        (off.status, off.code()),
        (StatusCode::CONFLICT, Some("language_is_default"))
    );
    assert_eq!(
        app.delete(&language("uk"), &boss.auth).await.code(),
        Some("language_is_default")
    );
    // English is worded all the same: it is what every language falls
    // back to.
    let worded = app
        .put(
            &format!("/api/v1/admin/i18n/en/{SUBJECT}"),
            &boss.auth,
            json!({ "message": "Nearly there on {site}" }),
        )
        .await;
    assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    assert_eq!(
        catalog(&app, "uk").await.body["messages"][SUBJECT],
        "Nearly there on {site}"
    );

    // With every language switched off, English is served.
    sqlx::query("UPDATE i18n_languages SET enabled = false")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        served(&app).await,
        (
            "en".to_owned(),
            vec![("en".to_owned(), "English".to_owned(), "ltr".to_owned())]
        )
    );
    assert_eq!(catalog(&app, "en").await.status, StatusCode::OK);
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::NOT_FOUND);
    let me = app.get("/api/v1/me", &boss.auth).await;
    assert_eq!(me.body["account"]["locale"], "en");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_holds_fifty_languages(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    // 49 by SQL, as an import would bring them: `aa` to `bw`.
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, position)
         SELECT chr(97 + n / 26) || chr(97 + n % 26), 'Language ' || n, n + 1
         FROM generate_series(0, 48) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(served_locales(&app).await.len(), 50);
    add(&app, &boss, json!({ "locale": "zu" })).await;
    let full = app
        .post(LANGUAGES, &boss.auth, json!({ "locale": "zh" }))
        .await;
    assert_eq!(
        (full.status, full.code()),
        (StatusCode::CONFLICT, Some("language_limit"))
    );
    // A built-in language isn't one the site added: changing it makes a
    // row all the same, and so does putting the lot in order.
    let changed = app
        .patch(&language("en"), &boss.auth, json!({ "title": "British" }))
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    sqlx::query("DELETE FROM i18n_languages WHERE locale = 'en'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let mut all: Vec<String> = app.get(LANGUAGES, &boss.auth).await.body["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["locale"].as_str().unwrap().to_owned())
        .collect();
    // English, the fifty, and after them the built-in Russian nobody
    // took.
    assert_eq!(all.len(), 52);
    assert_eq!((all[0].as_str(), all[51].as_str()), ("en", "ru"));
    all.reverse();
    let ordered = app
        .put(
            &format!("{LANGUAGES}/order"),
            &boss.auth,
            json!({ "locales": all }),
        )
        .await;
    assert_eq!(ordered.status, StatusCode::OK, "{}", ordered.body);
    assert_eq!(ordered.body["languages"][50]["locale"], "en");
    // Russian was named first and is still last: it has no place to
    // change, and ordering the others doesn't take it.
    assert_eq!(
        (
            &ordered.body["languages"][51]["locale"],
            &ordered.body["languages"][51]["enabled"]
        ),
        (&json!("ru"), &json!(false))
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM i18n_languages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 51, "English's row beside the fifty");
    let russian: i64 =
        sqlx::query_scalar("SELECT count(*) FROM i18n_languages WHERE locale = 'ru'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(russian, 0, "no row was written for Russian");
    assert_eq!(served_locales(&app).await.len(), 51);
    // The bound on what a site adds holds as before.
    let full = app
        .post(LANGUAGES, &boss.auth, json!({ "locale": "zh" }))
        .await;
    assert_eq!(full.code(), Some("language_limit"));
    // One that has its row is changed as before, and deleting makes room.
    let renamed = app
        .patch(&language("zu"), &boss.auth, json!({ "title": "isiZulu" }))
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(
        app.delete(&language("aa"), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    add(&app, &boss, json!({ "locale": "zh" })).await;
    assert_eq!(served_locales(&app).await.len(), 51);
}

/// Another server, which read the languages before the change, learns of
/// it from the database's announcement: through the API and by SQL.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_server_serves_the_same_languages(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let other = server(&pool).await;
    assert_eq!(served_locales(&other).await, ["en"]);

    add(&app, &boss, json!({ "locale": "uk" })).await;
    assert_eq!(served_locales(&other).await, ["en", "uk"]);
    assert_eq!(catalog(&other, "uk").await.status, StatusCode::OK);
    // What the other server checks against is the same list.
    other.sync().await;
    assert_eq!(other.state().resolve_locale("uk-UA").as_deref(), Some("uk"));

    let off = app
        .patch(&language("uk"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK);
    assert_eq!(served_locales(&other).await, ["en"]);
    assert_eq!(catalog(&other, "uk").await.status, StatusCode::NOT_FOUND);

    assert_eq!(
        app.delete(&language("uk"), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    // Read from the other server's memory once it has heard of it, as a
    // request to it would.
    other.sync().await;
    assert!(other.state().language("uk").is_none());

    // Rows written outside the API reach both.
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, direction, position) VALUES ('he', 'עברית', 'rtl', 1), ('de', 'Deutsch', 'ltr', 2)",
    )
    .execute(&pool)
    .await
    .unwrap();
    for server in [&app, &other] {
        assert_eq!(served_locales(server).await, ["en", "he", "de"]);
        assert_eq!(catalog(server, "he").await.body["direction"], "rtl");
    }
    sqlx::query("UPDATE i18n_languages SET enabled = false WHERE locale = 'he'")
        .execute(&pool)
        .await
        .unwrap();
    for server in [&app, &other] {
        assert_eq!(served_locales(server).await, ["en", "de"]);
    }
    // A server started now reads them at start.
    let late = server(&pool).await;
    assert_eq!(late.state().i18n().locales("en"), ["en", "de"]);
    // English, the two rows, and the Russian the server ships a catalog
    // for: known to every site, served by none that didn't ask.
    assert_eq!(late.state().languages().len(), 4);
    sqlx::query("DELETE FROM i18n_languages WHERE locale = 'de'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(served_locales(&other).await, ["en"]);
    sqlx::query("TRUNCATE i18n_languages")
        .execute(&pool)
        .await
        .unwrap();
    for server in [&app, &other, &late] {
        assert_eq!(served_locales(server).await, ["en"]);
        let known: Vec<(String, bool)> = server
            .state()
            .languages()
            .into_iter()
            .map(|l| (l.locale, l.enabled))
            .collect();
        assert_eq!(known, [("en".to_owned(), true), ("ru".to_owned(), false)]);
    }
}

async fn my_locale(app: &TestApp, who: &Member) -> String {
    let me = app.get("/api/v1/me", &who.auth).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    me.body["account"]["locale"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_chooses_a_language_the_site_serves(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "de" })).await;
    add(&app, &boss, json!({ "locale": "pt-BR" })).await;
    let ana = app.member("ana").await;
    assert_eq!(my_locale(&app, &ana).await, "en", "the site's default");

    // Exactly, or as the language of a region the site has no words of.
    for (sent, stored) in [
        ("de", "de"),
        ("pt_BR", "pt-br"),
        ("de-AT", "de"),
        ("DE_ch", "de"),
        ("en-GB", "en"),
    ] {
        let reply = app
            .patch("/api/v1/me", &ana.auth, json!({ "locale": sent }))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(reply.body["locale"], stored, "{sent}");
        // The next request, by the same session, is in it.
        assert_eq!(my_locale(&app, &ana).await, stored);
    }
    // Not one the site doesn't serve, itself or by its language.
    for unserved in ["fr", "pt", "pt-PT", "xx-YY", "not a locale", ""] {
        let reply = app
            .patch("/api/v1/me", &ana.auth, json!({ "locale": unserved }))
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("locale_not_served")),
            "{unserved}: {}",
            reply.body
        );
        assert_eq!(reply.body["errors"][0]["field"], "locale");
    }
    assert_eq!(my_locale(&app, &ana).await, "en");
    // The other switches change without it, and it without them.
    let reply = app
        .patch(
            "/api/v1/me",
            &ana.auth,
            json!({ "locale": "de", "email_news": true }),
        )
        .await;
    assert_eq!(
        (&reply.body["locale"], &reply.body["email_news"]),
        (&json!("de"), &json!(true))
    );
    let reply = app
        .patch("/api/v1/me", &ana.auth, json!({ "email_news": false }))
        .await;
    assert_eq!(
        (&reply.body["locale"], &reply.body["email_news"]),
        (&json!("de"), &json!(false))
    );
    // Guests have no account to set it on.
    assert_eq!(
        app.patch("/api/v1/me", &Auth::None, json!({ "locale": "de" }))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    // A language switched off can't be chosen.
    let off = app
        .patch(&language("de"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK);
    let reply = app
        .patch("/api/v1/me", &boss.auth, json!({ "locale": "de" }))
        .await;
    assert_eq!(reply.code(), Some("locale_not_served"));
    // Ana, who chose it before, keeps her choice, and is told the
    // language she is worded in meanwhile: the default.
    assert_eq!(my_locale(&app, &ana).await, "en");
    assert_eq!(stored_locale(&pool, "ana").await, "de");
    let on = app
        .patch(&language("de"), &boss.auth, json!({ "enabled": true }))
        .await;
    assert_eq!(on.status, StatusCode::OK);
    assert_eq!(my_locale(&app, &ana).await, "de");

    // An account from before languages were checked holds whatever the
    // device said. It is answered, and worded, as the site serves it.
    for (stored, served) in [
        ("en-us", "en"),
        ("de-AT", "de"),
        ("fr-CA", "en"),
        ("", "en"),
    ] {
        sqlx::query("UPDATE accounts SET locale = $1 WHERE email = 'ana@example.com'")
            .bind(stored)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
        assert_eq!(my_locale(&app, &ana).await, served, "{stored}");
    }
}

async fn register(app: &TestApp, name: &str, locale: Option<&str>) -> una_testkit::Reply {
    let mut body = json!({
        "email": format!("{name}@example.com"),
        "password": "a long passphrase",
        "display_name": name,
        "handle": name,
        "client": "native",
    });
    if let Some(locale) = locale {
        body["locale"] = json!(locale);
    }
    app.post("/api/v1/auth/register", &Auth::None, body).await
}

async fn stored_locale(pool: &PgPool, name: &str) -> String {
    sqlx::query_scalar("SELECT locale FROM accounts WHERE email = $1::text::citext")
        .bind(format!("{name}@example.com"))
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Clients send the device's language at sign-up: one the site serves is
/// kept, any other becomes the site's default.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_member_gets_a_language_the_site_serves(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "de" })).await;
    add(&app, &boss, json!({ "locale": "uk" })).await;
    for (name, sent, stored) in [
        ("exact", Some("de"), "de"),
        ("regional", Some("de-AT"), "de"),
        ("unserved", Some("fr-CA"), "en"),
        ("absent", None, "en"),
    ] {
        let reply = register(&app, name, sent).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        assert_eq!(stored_locale(&pool, name).await, stored, "{name}");
    }
    // The shape is still checked.
    let malformed = register(&app, "malformed", Some("not a locale!")).await;
    assert_eq!(malformed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(malformed.body["errors"][0]["code"], "invalid_locale");

    // With another default, that is what the others get.
    let saved = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "UNA", "default_locale": "uk" }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    for (name, sent, stored) in [
        ("later", Some("fr"), "uk"),
        ("silent", None, "uk"),
        ("english", Some("en-US"), "en"),
    ] {
        let reply = register(&app, name, sent).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        assert_eq!(stored_locale(&pool, name).await, stored, "{name}");
    }
}

/// Asks for Dora's password reset and answers the subject of the one
/// email that goes out for it.
async fn forgot(app: &TestApp, pool: &PgPool) -> String {
    // Three an hour per address otherwise, and then silence.
    sqlx::query("DELETE FROM rate_limits")
        .execute(pool)
        .await
        .unwrap();
    let before = app.emails().await.len();
    let reply = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "dora@example.com" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    let emails = app.emails().await;
    assert_eq!(emails.len(), before + 1, "one email went out");
    let last = emails.last().unwrap();
    assert_eq!(last.to, "dora@example.com");
    last.subject.clone()
}

/// An account whose language the site stopped serving keeps its choice
/// and is worded in the site's default language meanwhile, not in the one
/// switched off: by email as everywhere.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn emails_are_in_the_default_when_a_members_language_is_gone(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "de" })).await;
    add(&app, &boss, json!({ "locale": "uk" })).await;
    for (locale, subject) in [
        ("de", "Neues Passwort für {site}"),
        ("uk", "Скидання пароля на {site}"),
    ] {
        let worded = app
            .put(
                &format!("/api/v1/admin/i18n/{locale}/identity.email.reset.subject"),
                &boss.auth,
                json!({ "message": subject }),
            )
            .await;
        assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    }
    // Ukrainian is the default, so that it shows apart from English, the
    // last fallback of every language.
    let saved = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "UNA", "default_locale": "uk" }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let reply = register(&app, "dora", Some("de-AT")).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let dora = Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned());
    app.emails().await;

    assert_eq!(forgot(&app, &pool).await, "Neues Passwort für UNA");

    // Switched off: the account keeps its language, and is written to in
    // the default one, not in German.
    let off = app
        .patch(&language("de"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK);
    let me = app.get("/api/v1/me", &dora).await;
    assert_eq!(me.body["account"]["locale"], "uk");
    assert_eq!(stored_locale(&pool, "dora").await, "de");
    assert_eq!(forgot(&app, &pool).await, "Скидання пароля на UNA");
    // Switched on again, German is hers again.
    let on = app
        .patch(&language("de"), &boss.auth, json!({ "enabled": true }))
        .await;
    assert_eq!(on.status, StatusCode::OK);
    assert_eq!(forgot(&app, &pool).await, "Neues Passwort für UNA");

    // Deleted, with its words: the default again, and nothing fails.
    assert_eq!(
        app.delete(&language("de"), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let me = app.get("/api/v1/me", &dora).await;
    assert_eq!(
        (me.status, &me.body["account"]["locale"]),
        (StatusCode::OK, &json!("uk"))
    );
    assert_eq!(stored_locale(&pool, "dora").await, "de");
    assert_eq!(forgot(&app, &pool).await, "Скидання пароля на UNA");
    // A raw device tag stored before languages were checked is read the
    // same way: a region as its language, an unknown one as the default.
    for (stored, subject) in [
        ("en-US", "Reset your UNA password"),
        ("uk_UA", "Скидання пароля на UNA"),
        ("xx", "Скидання пароля на UNA"),
    ] {
        sqlx::query("UPDATE accounts SET locale = $1 WHERE email = 'dora@example.com'")
            .bind(stored)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(forgot(&app, &pool).await, subject, "{stored}");
    }
    // And she can choose one the site has.
    let chosen = app
        .patch("/api/v1/me", &dora, json!({ "locale": "en" }))
        .await;
    assert_eq!(chosen.body["locale"], "en");
}

/// An email says how its language is written, for mail clients that lay
/// it out by that.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn emails_say_which_way_their_language_is_written(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "he" })).await;
    // A row's direction, not the tag's.
    add(&app, &boss, json!({ "locale": "tlh", "direction": "rtl" })).await;
    for (name, locale, opening) in [
        ("hanna", "he-IL", r#"<html lang="he" dir="rtl">"#),
        ("worf", "tlh", r#"<html lang="tlh" dir="rtl">"#),
        ("erin", "en", r#"<html lang="en" dir="ltr">"#),
    ] {
        app.emails().await;
        let reply = register(&app, name, Some(locale)).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        let emails = app.emails().await;
        let last = emails.last().expect("the confirmation email");
        assert!(last.html.contains(opening), "{name}: {}", &last.html[..120]);
    }
}

/// A language is added switched off, worded, and then switched on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_language_is_worded_before_it_goes_public(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let staged = add(&app, &boss, json!({ "locale": "uk", "enabled": false })).await;
    assert_eq!(
        (&staged["enabled"], &staged["title"]),
        (&json!(false), &json!("Українська"))
    );
    assert_eq!(served_locales(&app).await, ["en"]);
    assert_eq!(catalog(&app, "uk").await.status, StatusCode::NOT_FOUND);
    assert_eq!(listed(&app, &boss, "uk").await.unwrap()["enabled"], false);
    let ana = app.member("ana").await;
    let early = app
        .patch("/api/v1/me", &ana.auth, json!({ "locale": "uk" }))
        .await;
    assert_eq!(early.code(), Some("locale_not_served"));

    // One message, a file, a custom key, the keys and the export: all of
    // the wording works on it.
    let worded = app
        .put(
            &format!("/api/v1/admin/i18n/uk/{SUBJECT}"),
            &boss.auth,
            json!({ "message": "Підтвердіть пошту на {site}" }),
        )
        .await;
    assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    let file = app
        .put(
            "/api/v1/admin/i18n/languages/uk/import",
            &boss.auth,
            json!({
                "identity.email.reset.subject": "Скидання пароля на {site}",
                "custom.motto": "Сім футів під кілем",
            }),
        )
        .await;
    assert_eq!(file.status, StatusCode::OK, "{}", file.body);
    assert_eq!(file.body["set"], 2);
    let keys = app
        .get(
            "/api/v1/admin/i18n/keys?locale=uk&state=overridden",
            &boss.auth,
        )
        .await;
    assert_eq!(keys.body["items"].as_array().unwrap().len(), 3);
    let out = app
        .get("/api/v1/admin/i18n/languages/uk/export", &boss.auth)
        .await;
    assert_eq!(out.body.as_object().unwrap().len(), 3);
    assert_eq!(listed(&app, &boss, "uk").await.unwrap()["translated"], 2);
    // Nobody is shown it or written to in it yet.
    assert!(
        catalog(&app, "en").await.body["messages"]
            .get("custom.motto")
            .is_none(),
        "Ukrainian's words aren't English's"
    );

    let on = app
        .patch(&language("uk"), &boss.auth, json!({ "enabled": true }))
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);
    let ukrainian = catalog(&app, "uk").await;
    assert_eq!(
        (
            &ukrainian.body["messages"][SUBJECT],
            &ukrainian.body["messages"]["custom.motto"]
        ),
        (
            &json!("Підтвердіть пошту на {site}"),
            &json!("Сім футів під кілем")
        )
    );
    let now = app
        .patch("/api/v1/me", &ana.auth, json!({ "locale": "uk-UA" }))
        .await;
    assert_eq!(now.body["locale"], "uk");
}

/// A language's direction is what its row says, whatever its tag would:
/// in the admin's list, the public one and its catalog.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_language_is_written_the_way_its_row_says(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    // Against their tags: Hebrew left to right, German right to left.
    let hebrew = add(&app, &boss, json!({ "locale": "he", "direction": "ltr" })).await;
    let german = add(&app, &boss, json!({ "locale": "de", "direction": "rtl" })).await;
    assert_eq!(
        (&hebrew["direction"], &german["direction"]),
        (&json!("ltr"), &json!("rtl"))
    );
    let directions = |list: Vec<(String, String, String)>| -> Vec<(String, String)> {
        list.into_iter().map(|l| (l.0, l.2)).collect()
    };
    let pair = |l: &str, d: &str| (l.to_owned(), d.to_owned());
    let expected = [pair("en", "ltr"), pair("he", "ltr"), pair("de", "rtl")];
    assert_eq!(directions(served(&app).await.1), expected);
    for (locale, direction) in &expected {
        assert_eq!(
            listed(&app, &boss, locale).await.unwrap()["direction"],
            direction.as_str()
        );
    }
    for (asked, answered, direction) in [
        ("he", "he", "ltr"),
        ("he-IL", "he", "ltr"),
        ("de", "de", "rtl"),
        ("de-AT", "de", "rtl"),
        ("en", "en", "ltr"),
    ] {
        let catalog = catalog(&app, asked).await;
        assert_eq!(
            (&catalog.body["locale"], &catalog.body["direction"]),
            (&json!(answered), &json!(direction)),
            "{asked}"
        );
    }
    // Changed, it is the other way at once.
    let changed = app
        .patch(&language("he"), &boss.auth, json!({ "direction": "rtl" }))
        .await;
    assert_eq!(changed.body["direction"], "rtl");
    assert_eq!(catalog(&app, "he-IL").await.body["direction"], "rtl");
    assert_eq!(served(&app).await.1[1].2, "rtl");
}

/// A region that is a language of its own has its own catalog; switched
/// off, its tag is answered as its base language, without its words.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_switched_off_region_is_answered_as_its_language(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "de" })).await;
    add(
        &app,
        &boss,
        json!({ "locale": "de-AT", "direction": "rtl" }),
    )
    .await;
    for (locale, message) in [("de", "Hallo auf {site}"), ("de-at", "Servus auf {site}")] {
        let worded = app
            .put(
                &format!("/api/v1/admin/i18n/{locale}/{SUBJECT}"),
                &boss.auth,
                json!({ "message": message }),
            )
            .await;
        assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    }
    let austrian = catalog(&app, "de-AT").await;
    assert_eq!(
        (
            &austrian.body["locale"],
            &austrian.body["direction"],
            &austrian.body["messages"][SUBJECT]
        ),
        (&json!("de-at"), &json!("rtl"), &json!("Servus auf {site}"))
    );
    let off = app
        .patch(&language("de-at"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    let austrian = catalog(&app, "de-AT").await;
    assert_eq!(
        (
            austrian.status,
            &austrian.body["locale"],
            &austrian.body["direction"],
            &austrian.body["messages"][SUBJECT]
        ),
        (
            StatusCode::OK,
            &json!("de"),
            &json!("ltr"),
            &json!("Hallo auf {site}")
        )
    );
    // And a member whose language it is is worded in German.
    let reply = register(&app, "sepp", Some("de-AT")).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(stored_locale(&pool, "sepp").await, "de");
    // With German off too, the tag is nobody's.
    let off = app
        .patch(&language("de"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK);
    assert_eq!(catalog(&app, "de-AT").await.status, StatusCode::NOT_FOUND);
    assert_eq!(catalog(&app, "de").await.status, StatusCode::NOT_FOUND);
}

/// Deleting a language takes the words of its regions that aren't
/// languages themselves, and leaves those that are.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_a_language_takes_its_regions_words(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    add(&app, &boss, json!({ "locale": "uk" })).await;
    add(&app, &boss, json!({ "locale": "uk-PL" })).await;
    for locale in ["uk", "uk-pl"] {
        let worded = app
            .put(
                &format!("/api/v1/admin/i18n/{locale}/{SUBJECT}"),
                &boss.auth,
                json!({ "message": "Підтвердіть пошту на {site}" }),
            )
            .await;
        assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    }
    // Rows of regions that are no language: stored before regions were
    // refused, or by SQL. And of a language that only starts alike.
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES
            ('uk-ua', $1, 'Старе на {site}', 'admin'),
            ('uk-ua', 'custom.motto', 'Девиз', 'admin'),
            ('uk-ca', $1, 'Ещё на {site}', 'import'),
            ('ukr', $1, 'Alike', 'import')",
    )
    .bind(SUBJECT)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(
        app.delete(&language("uk"), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let left: Vec<(String, String)> =
        sqlx::query_as("SELECT locale, key FROM i18n_messages ORDER BY locale, key")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        left,
        [
            ("uk-pl".to_owned(), SUBJECT.to_owned()),
            ("ukr".to_owned(), SUBJECT.to_owned())
        ]
    );
    let details: Value =
        sqlx::query_scalar("SELECT details FROM admin_audit WHERE action = 'i18n.language_delete'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(details, json!({ "locale": "uk", "messages": 4 }));
    // Nothing answers in them any more.
    app.sync().await;
    assert_eq!(
        app.state()
            .i18n()
            .translate("uk-ua", SUBJECT, &[("site", "UNA")]),
        "Confirm your email for UNA"
    );
    assert_eq!(
        catalog(&app, "uk-PL").await.body["messages"][SUBJECT],
        "Підтвердіть пошту на {site}"
    );
}

/// A server that lost its listening connection hears nothing meanwhile:
/// when it has one again, it reads the languages as they are.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_reads_the_languages_again_when_its_listener_is_back(pool: PgPool) {
    let (app, _boss) = app(&pool).await;
    assert_eq!(served_locales(&app).await, ["en"]);
    // A row nothing announces, as one written while the listener was away.
    let mut tx = pool.begin().await.unwrap();
    for statement in [
        "ALTER TABLE i18n_languages DISABLE TRIGGER USER",
        "INSERT INTO i18n_languages (locale, title, position) VALUES ('uk', 'Українська', 1)",
        "ALTER TABLE i18n_languages ENABLE TRIGGER USER",
    ] {
        sqlx::query(statement).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    app.sync().await;
    assert_eq!(
        app.state().i18n().locales("en"),
        ["en"],
        "nothing told this server"
    );

    // Its listening connection is cut.
    let cut: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
             SELECT pg_terminate_backend(pid) FROM pg_stat_activity
             WHERE datname = current_database() AND pid <> pg_backend_pid()
               AND query ILIKE 'LISTEN%') AS cut",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(cut >= 1, "the listener's connection was found");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        app.sync().await;
        if app.state().i18n().locales("en") == ["en", "uk"] {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the languages weren't read again after the listener reconnected"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(served_locales(&app).await, ["en", "uk"]);
}

/// The admin list's locales, in its order.
async fn listed_order(app: &TestApp, boss: &Member) -> Vec<String> {
    app.get(LANGUAGES, &boss.auth).await.body["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["locale"].as_str().unwrap().to_owned())
        .collect()
}

/// The languages are put in order with one request: every one named
/// once, one transaction, one audit entry, on every server.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn languages_are_put_in_order_at_once(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let other = server(&pool).await;
    for locale in ["uk", "he", "de"] {
        add(&app, &boss, json!({ "locale": locale })).await;
    }
    let off = app
        .patch(&language("de"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK);
    // Russian, built in and not taken by the site, is listed after the
    // site's own.
    assert_eq!(
        listed_order(&app, &boss).await,
        ["en", "uk", "he", "de", "ru"]
    );
    let order = format!("{LANGUAGES}/order");

    // Switched-off ones too, in whatever case the tags come. Russian may
    // be named: it stays where it is, off and without a row.
    let done = app
        .put(
            &order,
            &boss.auth,
            json!({ "locales": ["he", "DE", "en", "uk", "ru"] }),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let answered: Vec<(&str, i64, bool)> = done.body["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["locale"].as_str().unwrap(),
                l["position"].as_i64().unwrap(),
                l["enabled"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        answered,
        [
            ("he", 0, true),
            ("de", 1, false),
            ("en", 2, true),
            ("uk", 3, true),
            ("ru", 4, false)
        ]
    );
    assert_eq!(
        (&done.body["default"], &done.body["configured_default"]),
        (&json!("en"), &json!("en"))
    );
    assert_eq!(
        listed_order(&app, &boss).await,
        ["he", "de", "en", "uk", "ru"]
    );
    // Members are listed the default first, then the order.
    assert_eq!(served_locales(&app).await, ["en", "he", "uk"]);
    // The other server lists them the same way.
    assert_eq!(
        listed_order(&other, &boss).await,
        ["he", "de", "en", "uk", "ru"]
    );
    assert_eq!(served_locales(&other).await, ["en", "he", "uk"]);
    // English, built in, has its place in a row now; the rest of it is as
    // the server describes it.
    let english: (String, String, bool, i32) = sqlx::query_as(
        "SELECT title, direction, enabled, position FROM i18n_languages WHERE locale = 'en'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(english, ("English".into(), "ltr".into(), true, 2));
    let ukrainian = listed(&app, &boss, "uk").await.unwrap();
    assert_eq!(
        (&ukrainian["title"], &ukrainian["position"]),
        (&json!("Українська"), &json!(3))
    );

    // One audit entry for the lot.
    let audited: Vec<(String, Value)> = sqlx::query_as(
        "SELECT target, details FROM admin_audit WHERE action = 'i18n.language_order'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [(
            "languages".to_owned(),
            json!({ "locales": ["he", "de", "en", "uk"] })
        )]
    );
    let updates: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'i18n.language_update'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(updates, 1, "German switched off, and no more");

    // A list that isn't every language once changes nothing.
    let refused = |locales: Value| {
        let app = &app;
        let boss = &boss;
        let order = &order;
        async move {
            let reply = app
                .put(order, &boss.auth, json!({ "locales": locales }))
                .await;
            assert_eq!(
                (reply.status, reply.code()),
                (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_input")),
                "{}",
                reply.body
            );
            reply.body["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    (
                        e["field"].as_str().unwrap().to_owned(),
                        e["code"].as_str().unwrap().to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        }
    };
    let pair = |f: &str, c: &str| (f.to_owned(), c.to_owned());
    assert_eq!(
        refused(json!(["uk", "en", "he", "ru"])).await,
        [pair("locales", "incomplete")],
        "German is left out"
    );
    assert_eq!(refused(json!([])).await, [pair("locales", "incomplete")]);
    assert_eq!(
        refused(json!(["uk", "en", "uk", "he", "de", "ru"])).await,
        [pair("locales.2", "duplicate")]
    );
    assert_eq!(
        refused(json!(["ru", "uk", "en", "RU", "he", "de"])).await,
        [pair("locales.3", "duplicate")],
        "named once at most, taken or not"
    );
    assert_eq!(
        refused(json!(["uk", "en", "UK", "he"])).await,
        [
            pair("locales.2", "duplicate"),
            pair("locales", "incomplete")
        ]
    );
    assert_eq!(
        refused(json!(["uk", "en", "fr", "he", "de", "ru"])).await,
        [pair("locales.2", "unserved_locale")]
    );
    assert_eq!(
        refused(json!(["uk", "en-GB", "en", "he", "de", "ru"])).await,
        [pair("locales.1", "unserved_locale")],
        "a region isn't a language"
    );
    assert_eq!(
        refused(json!(["uk", "english", "en", "he", "de", "ru"])).await,
        [pair("locales.1", "invalid_locale")]
    );
    // However long the list, no more names are read than could be right.
    let long: Vec<&str> = std::iter::repeat_n("uk", 10_000).collect();
    assert_eq!(refused(json!(long)).await.len(), 6);
    assert_eq!(
        listed_order(&app, &boss).await,
        ["he", "de", "en", "uk", "ru"]
    );

    // Only confirmed admins.
    let ana = app.member("ana").await;
    let fresh = app.member("fresh").await;
    app.grant(&fresh, "admin").await;
    app.grant_studio(&fresh, "owner").await;
    let body = json!({ "locales": ["uk", "en", "he", "de", "ru"] });
    for (who, status, code) in [
        (&Auth::None, StatusCode::UNAUTHORIZED, "unauthenticated"),
        (&ana.auth, StatusCode::FORBIDDEN, "permission_denied"),
        (&fresh.auth, StatusCode::FORBIDDEN, "confirmation_required"),
    ] {
        let reply = app.put(&order, who, body.clone()).await;
        assert_eq!((reply.status, reply.code()), (status, Some(code)));
    }
    assert_eq!(
        listed_order(&app, &boss).await,
        ["he", "de", "en", "uk", "ru"]
    );
    // `order` is a route of its own, not a language to change or delete.
    assert_ne!(
        app.patch(&order, &boss.auth, json!({ "title": "Order" }))
            .await
            .status,
        StatusCode::OK
    );
    assert_ne!(
        app.delete(&order, &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );

    // The same order again writes no row, and is recorded as asked.
    let before: Vec<(String, String)> =
        sqlx::query_as("SELECT locale, xmin::text FROM i18n_languages ORDER BY locale")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(before.len(), 4, "the site's four");
    let again = app
        .put(
            &order,
            &boss.auth,
            json!({ "locales": ["he", "de", "en", "uk", "ru"] }),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    let rows = || async {
        sqlx::query_as::<_, (String, String)>(
            "SELECT locale, xmin::text FROM i18n_languages ORDER BY locale",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(rows().await, before);
    // Russian left out or put first is the same order: it isn't the
    // site's to place until the site takes it.
    for locales in [
        json!(["he", "de", "en", "uk"]),
        json!(["ru", "he", "de", "en", "uk"]),
    ] {
        let same = app
            .put(&order, &boss.auth, json!({ "locales": locales }))
            .await;
        assert_eq!(same.status, StatusCode::OK, "{}", same.body);
        assert_eq!(same.body["languages"][4]["locale"], "ru");
        assert_eq!(rows().await, before);
    }
    assert!(before.iter().all(|(locale, _)| locale != "ru"));
    // Nor does a place of its own take it.
    let placed = app
        .patch(&language("ru"), &boss.auth, json!({ "position": 0 }))
        .await;
    assert_eq!(placed.status, StatusCode::OK, "{}", placed.body);
    assert_eq!(
        (&placed.body["position"], &placed.body["enabled"]),
        (&json!(4), &json!(false))
    );
    assert_eq!(rows().await, before);
    // And another order is another.
    let moved = app.put(&order, &boss.auth, body).await;
    assert_eq!(moved.status, StatusCode::OK);
    assert_eq!(
        listed_order(&other, &boss).await,
        ["uk", "en", "he", "de", "ru"]
    );
    assert_eq!(served_locales(&other).await, ["en", "uk", "he"]);
    // After all that ordering Russian is as it was on a fresh site: the
    // default language can still take it.
    let russian = listed(&app, &boss, "ru").await.unwrap();
    assert_eq!(
        (&russian["enabled"], &russian["position"]),
        (&json!(false), &json!(4))
    );
    let saved = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "UNA", "default_locale": "ru" }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let taken: (bool, i32) =
        sqlx::query_as("SELECT enabled, position FROM i18n_languages WHERE locale = 'ru'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(taken, (true, 4), "after the others, where it was listed");
}

/// Russian ships with the server, and a site is offered it, not given it:
/// the site knows it throughout, and serves it once an admin switches it
/// on or names it the default language.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_built_in_language_is_offered_until_the_site_takes_it(pool: PgPool) {
    const RUSSIAN: &str = "Подтвердите ваш email на сайте {site}";
    let (app, boss) = app(&pool).await;
    let other = server(&pool).await;
    let rows = || async {
        sqlx::query_as::<_, (String, bool)>("SELECT locale, enabled FROM i18n_languages")
            .fetch_all(&pool)
            .await
            .unwrap()
    };
    let english_alone = (
        "en".to_owned(),
        vec![("en".to_owned(), "English".to_owned(), "ltr".to_owned())],
    );

    // A fresh site: English alone is served, to guests and members.
    assert_eq!(served(&app).await, english_alone);
    assert_eq!(catalog(&app, "ru").await.status, StatusCode::NOT_FOUND);
    assert_eq!(catalog(&app, "ru-RU").await.status, StatusCode::NOT_FOUND);
    let choice = app
        .patch("/api/v1/me", &boss.auth, json!({ "locale": "ru" }))
        .await;
    assert_eq!(choice.code(), Some("locale_not_served"));
    let early = register(&app, "early", Some("ru-RU")).await;
    assert_eq!(early.status, StatusCode::CREATED, "{}", early.body);
    assert_eq!(stored_locale(&pool, "early").await, "en");
    // The admin list has it all the same: known, worded in full, off.
    let known = listed(&app, &boss, "ru").await.unwrap();
    let total = known["total"].as_u64().unwrap();
    assert_eq!(
        known,
        json!({
            "locale": "ru", "title": "Русский", "direction": "ltr", "enabled": false,
            "position": 1, "builtin": true, "taken": false, "default": false, "translated": total, "total": total,
            "plural_forms": ["one", "few", "many", "other"],
        })
    );
    assert!(rows().await.is_empty(), "no row says so: the binary does");

    // It is the site's already, so it isn't added, and it is worded
    // before it goes public like any language that is off.
    let added = app
        .post(LANGUAGES, &boss.auth, json!({ "locale": "ru" }))
        .await;
    assert_eq!(
        (added.status, added.code()),
        (StatusCode::CONFLICT, Some("language_exists"))
    );
    let keys = app
        .get(
            &format!("/api/v1/admin/i18n/keys?locale=ru&q={SUBJECT}"),
            &boss.auth,
        )
        .await;
    assert_eq!(keys.status, StatusCode::OK, "{}", keys.body);
    let key = &keys.body["items"][0];
    assert_eq!(
        (&key["builtin"], &key["message"], &key["editable"]),
        (&json!(RUSSIAN), &json!(null), &json!(true))
    );
    let worded = app
        .put(
            &format!("/api/v1/admin/i18n/ru/{SUBJECT}"),
            &boss.auth,
            json!({ "message": "Подтвердите адрес на {site}" }),
        )
        .await;
    assert_eq!(worded.status, StatusCode::OK, "{}", worded.body);
    assert_eq!(worded.body["builtin"], RUSSIAN, "the server's own Russian");
    assert_eq!(catalog(&app, "ru").await.status, StatusCode::NOT_FOUND);
    // Never deleted, off or on.
    let deleted = app.delete(&language("ru"), &boss.auth).await;
    assert_eq!(
        (deleted.status, deleted.code()),
        (StatusCode::CONFLICT, Some("language_builtin"))
    );

    // Switched on: the change makes its row, and every server serves it
    // with the catalog under the site's own wording.
    let on = app
        .patch(&language("ru"), &boss.auth, json!({ "enabled": true }))
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);
    assert_eq!(
        (&on.body["enabled"], &on.body["builtin"], &on.body["title"]),
        (&json!(true), &json!(true), &json!("Русский"))
    );
    assert_eq!(rows().await, [("ru".to_owned(), true)]);
    for server in [&app, &other] {
        assert_eq!(served_locales(server).await, ["en", "ru"]);
        let russian = catalog(server, "ru").await;
        assert_eq!(russian.status, StatusCode::OK, "{}", russian.body);
        assert_eq!(
            (
                &russian.body["locale"],
                &russian.body["direction"],
                &russian.body["messages"][SUBJECT],
                &russian.body["messages"]["problem.permission_denied"],
                &russian.body["plurals"],
            ),
            (
                &json!("ru"),
                &json!("ltr"),
                &json!("Подтвердите адрес на {site}"),
                &json!("У вас нет прав на это действие."),
                &json!({}),
            )
        );
        let regional = catalog(server, "ru-RU").await;
        assert_eq!(
            (regional.status, &regional.body["locale"]),
            (StatusCode::OK, &json!("ru"))
        );
    }
    let choice = app
        .patch("/api/v1/me", &boss.auth, json!({ "locale": "ru-RU" }))
        .await;
    assert_eq!(choice.status, StatusCode::OK, "{}", choice.body);
    assert_eq!(choice.body["locale"], "ru");
    let late = register(&app, "late", Some("ru-RU")).await;
    assert_eq!(late.status, StatusCode::CREATED, "{}", late.body);
    assert_eq!(stored_locale(&pool, "late").await, "ru");

    // Switched off again: known, served to no one, the choice kept.
    let off = app
        .patch(&language("ru"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    for server in [&app, &other] {
        assert_eq!(served(server).await, english_alone);
        assert_eq!(catalog(server, "ru").await.status, StatusCode::NOT_FOUND);
    }
    let known = listed(&app, &boss, "ru").await.unwrap();
    assert_eq!(
        (
            &known["enabled"],
            &known["builtin"],
            &known["taken"],
            &known["translated"]
        ),
        (&json!(false), &json!(true), &json!(true), &json!(total)),
        "switched off is a decision: taken, and not served"
    );
    assert_eq!(my_locale(&app, &boss).await, "en");
    assert_eq!(stored_locale(&pool, "boss").await, "ru");
    let deleted = app.delete(&language("ru"), &boss.auth).await;
    assert_eq!(deleted.code(), Some("language_builtin"));
    // A row that says off holds against the default: an admin decided.
    let set_default = |locale: &'static str| {
        let app = &app;
        let boss = &boss;
        async move {
            app.put(
                "/api/v1/admin/settings/site",
                &boss.auth,
                json!({ "name": "UNA", "default_locale": locale }),
            )
            .await
        }
    };
    let refused = set_default("ru").await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.body["errors"][0]["code"], "locale_not_served");

    // A site that never touched it (no row) takes it by making it the
    // default language: its row is written with the setting, switched on.
    sqlx::query("DELETE FROM i18n_languages")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(served(&app).await, english_alone);
    let russian_first = (
        "ru".to_owned(),
        vec![
            ("ru".to_owned(), "Русский".to_owned(), "ltr".to_owned()),
            ("en".to_owned(), "English".to_owned(), "ltr".to_owned()),
        ],
    );
    let saved = set_default("RU").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["value"]["default_locale"], "ru");
    assert_eq!(rows().await, [("ru".to_owned(), true)]);
    for server in [&app, &other] {
        assert_eq!(served(server).await, russian_first);
        assert_eq!(catalog(server, "ru-RU").await.status, StatusCode::OK);
    }
    let list = app.get(LANGUAGES, &boss.auth).await.body;
    assert_eq!(
        (&list["default"], &list["configured_default"]),
        (&json!("ru"), &json!("ru"))
    );
    let known = listed(&app, &boss, "ru").await.unwrap();
    assert_eq!(
        (&known["enabled"], &known["default"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(my_locale(&app, &boss).await, "ru");
    // Both are in the audit: the language taken, and the setting.
    let trail = audited(&app, &boss).await;
    assert_eq!(
        trail[0],
        ("i18n.language_update".to_owned(), "ru".to_owned()),
        "{trail:?}"
    );
    // The default stays on.
    let off = app
        .patch(&language("ru"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(
        (off.status, off.code()),
        (StatusCode::CONFLICT, Some("language_is_default"))
    );

    // English switched off beside it isn't brought back by a settings
    // write: named, it is refused as any language that is off; left out,
    // the default stays the one stored.
    let off = app
        .patch(&language("en"), &boss.auth, json!({ "enabled": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    assert_eq!(served_locales(&app).await, ["ru"]);
    let refused = set_default("en").await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.body["errors"][0]["code"], "locale_not_served");
    let renamed = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "Гавань" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(
        renamed.body["value"],
        json!({ "name": "Гавань", "default_locale": "ru" })
    );
    for server in [&app, &other] {
        assert_eq!(served_locales(server).await, ["ru"]);
        assert_eq!(catalog(server, "en").await.status, StatusCode::NOT_FOUND);
    }
    let on = app
        .patch(&language("en"), &boss.auth, json!({ "enabled": true }))
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);

    // The default moves back to English: Russian was taken, and stays.
    // Members who chose it are still worded in it.
    let saved = set_default("en").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    for server in [&app, &other] {
        assert_eq!(served_locales(server).await, ["en", "ru"]);
        assert_eq!(catalog(server, "ru-RU").await.body["locale"], "ru");
    }
    assert_eq!(my_locale(&app, &boss).await, "ru");
    assert_eq!(app.state().resolve_locale("ru-RU").as_deref(), Some("ru"));
    let known = listed(&app, &boss, "ru").await.unwrap();
    assert_eq!(
        (&known["enabled"], &known["default"]),
        (&json!(true), &json!(false))
    );

    // A default written past the API (SQL, an older build) with no row
    // behind it is served all the same: a site's default is never a
    // language it lacks.
    sqlx::query("DELETE FROM i18n_languages")
        .execute(&pool)
        .await
        .unwrap();
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_kernel::SiteSettings {
                name: "UNA".into(),
                default_locale: "ru".into(),
            },
        )
        .await
        .unwrap();
    app.sync().await;
    assert!(rows().await.is_empty());
    for server in [&app, &other] {
        assert_eq!(served(server).await, russian_first);
    }
    // And only while it is: nothing took it.
    app.state()
        .settings()
        .update(app.state().db(), una_kernel::SiteSettings::default())
        .await
        .unwrap();
    app.sync().await;
    for server in [&app, &other] {
        assert_eq!(served(server).await, english_alone);
        assert_eq!(catalog(server, "ru").await.status, StatusCode::NOT_FOUND);
    }
}
