//! The whole of una-rs's catalogs, every module's, goes through the
//! translator's round trip: what a language lacks comes out as one file
//! and goes back in as one request. A built-in key or message the
//! site's wording couldn't store (a key the table refuses, a message
//! past its bound) fails here, and so does a catalog that outgrew the
//! request body.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::StatusCode;
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use una_testkit::TestApp;

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_modules_catalog_is_translated_with_one_file(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::AdminSettings {
                require_two_factor: false,
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.confirm(&boss).await;
    let added = app
        .post(
            "/api/v1/admin/i18n/languages",
            &boss.auth,
            json!({ "locale": "ru" }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let total = added.body["total"].as_u64().unwrap() as usize;
    assert!(total > 500, "every module's keys: {total}");

    let file = app
        .get("/api/v1/admin/i18n/ru/export?missing=true", &boss.auth)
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
        .put("/api/v1/admin/i18n/ru/import", &boss.auth, file.clone())
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(
        done.body,
        json!({ "set": total, "removed": 0, "unchanged": 0 })
    );

    // Nothing is left to translate, and it comes out as it went in.
    let left = app
        .get(
            "/api/v1/admin/i18n/keys?locale=ru&state=missing",
            &boss.auth,
        )
        .await;
    assert_eq!(left.body["items"], json!([]));
    let out = app.get("/api/v1/admin/i18n/ru/export", &boss.auth).await;
    assert_eq!(out.body, file);
    let list = app.get("/api/v1/admin/i18n/languages", &boss.auth).await;
    let russian = list.body["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["locale"] == "ru")
        .unwrap();
    assert_eq!(russian["translated"], total);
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
