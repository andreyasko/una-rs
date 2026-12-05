//! Integration tests for the zero-DDL Runtime Type Kernel (`una-types`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_kernel::Module;
use una_testkit::TestApp;

fn modules() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_admin::AdminModule),
        Arc::new(una_types::TypesModule),
    ]
}

async fn setup_app(pool: &PgPool) -> (TestApp, una_testkit::Member, una_testkit::Member) {
    let app = TestApp::new(pool, modules()).await;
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
    let ana = app.member("ana").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss, ana)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn draft_validation_rejects_bad_slots_and_keys(pool: PgPool) {
    let (app, boss, _) = setup_app(&pool).await;

    // Invalid key (uppercase + hyphen)
    let bad_key = app
        .post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "Bad-Key",
                "label_en": "Bad",
                "label_ru": "Плохо",
                "plural_en": "Bads",
                "plural_ru": "Плохие",
                "fields": []
            }),
        )
        .await;
    assert_eq!(bad_key.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Slot/kind mismatch: text field assigned to num_slot_1
    let bad_slot = app
        .post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "job_listing",
                "label_en": "Job",
                "label_ru": "Вакансия",
                "plural_en": "Jobs",
                "plural_ru": "Вакансии",
                "fields": [
                    { "name": "city", "label_en": "City", "label_ru": "Город", "kind": "text", "slot": "num_slot_1" }
                ]
            }),
        )
        .await;
    assert_eq!(bad_slot.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Duplicate slot assignment
    let dup_slot = app
        .post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "job_listing",
                "label_en": "Job",
                "label_ru": "Вакансия",
                "plural_en": "Jobs",
                "plural_ru": "Вакансии",
                "fields": [
                    { "name": "city", "label_en": "City", "label_ru": "Город", "kind": "text", "slot": "text_slot_1" },
                    { "name": "team", "label_en": "Team", "label_ru": "Команда", "kind": "text", "slot": "text_slot_1" }
                ]
            }),
        )
        .await;
    assert_eq!(dup_slot.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn runtime_type_lifecycle_slots_compat_and_disable(pool: PgPool) {
    let (app, boss, ana) = setup_app(&pool).await;

    // 1. Draft v1 with indexed text_slot_1 (location) and num_slot_1 (salary)
    let draft = app
        .post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "job_listing",
                "label_en": "Job listing",
                "label_ru": "Вакансия",
                "plural_en": "Job listings",
                "plural_ru": "Вакансии",
                "description_en": "Open roles",
                "description_ru": "Открытые позиции",
                "fields": [
                    { "name": "location", "label_en": "Location", "label_ru": "Локация", "kind": "text", "slot": "text_slot_1", "required": true },
                    { "name": "salary_k", "label_en": "Salary (k)", "label_ru": "Зарплата", "kind": "number", "slot": "num_slot_1", "required": false },
                    { "name": "kind", "label_en": "Type", "label_ru": "Тип", "kind": "select", "choices": ["full_time", "contract"] }
                ]
            }),
        )
        .await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.body);
    let draft_id = draft.body["id"].as_str().unwrap().to_owned();
    let digest = draft.body["digest"].as_str().unwrap().to_owned();
    assert_eq!(draft.body["status"], "draft");

    // Wrong digest is refused
    let bad_pub = app
        .post(
            &format!("/api/v1/admin/types/{draft_id}/publish"),
            &boss.auth,
            json!({ "digest": "0".repeat(64) }),
        )
        .await;
    assert_eq!(bad_pub.status, StatusCode::CONFLICT);
    assert_eq!(bad_pub.body["code"], "type_digest_mismatch");

    // Exact digest publishes v1
    let published = app
        .post(
            &format!("/api/v1/admin/types/{draft_id}/publish"),
            &boss.auth,
            json!({ "digest": digest }),
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.body);
    assert_eq!(published.body["status"], "published");
    assert_eq!(published.body["version"], 1);

    // Public catalog lists the published type
    let public = app.get("/api/v1/types", &ana.auth).await;
    assert_eq!(public.status, StatusCode::OK);
    assert_eq!(public.body.as_array().unwrap().len(), 1);
    assert_eq!(public.body[0]["type_key"], "job_listing");

    // 2. Create items and validate fields against manifest
    let missing_required = app
        .post(
            "/api/v1/types/job_listing/items",
            &ana.auth,
            json!({ "title": "Bad role", "data_json": "{\"salary_k\":120}" }),
        )
        .await;
    assert_eq!(missing_required.status, StatusCode::UNPROCESSABLE_ENTITY);

    let unknown_field = app
        .post(
            "/api/v1/types/job_listing/items",
            &ana.auth,
            json!({ "title": "Bad role", "data_json": "{\"location\":\"Remote\",\"bogus\":true}" }),
        )
        .await;
    assert_eq!(unknown_field.status, StatusCode::UNPROCESSABLE_ENTITY);

    let role1 = app
        .post(
            "/api/v1/types/job_listing/items",
            &ana.auth,
            json!({
                "title": "Senior Rust Engineer",
                "summary": "Build una-rs kernel",
                "data_json": "{\"location\":\"Remote\",\"salary_k\":180,\"kind\":\"full_time\"}"
            }),
        )
        .await;
    assert_eq!(role1.status, StatusCode::CREATED, "{}", role1.body);
    let role1_id = role1.body["id"].as_str().unwrap().to_owned();

    let role2 = app
        .post(
            "/api/v1/types/job_listing/items",
            &ana.auth,
            json!({
                "title": "Frontend Contractor",
                "data_json": "{\"location\":\"Berlin\",\"salary_k\":110,\"kind\":\"contract\"}"
            }),
        )
        .await;
    assert_eq!(role2.status, StatusCode::CREATED, "{}", role2.body);

    // 3. Indexed slot query filtering
    let filtered = app
        .get(
            "/api/v1/types/job_listing/items?text_slot_1=Remote&num_slot_1_min=150",
            &ana.auth,
        )
        .await;
    assert_eq!(filtered.status, StatusCode::OK, "{}", filtered.body);
    let items = filtered.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], role1_id);

    // 4. Patch update updates indexed slots too
    let patched = app
        .patch(
            &format!("/api/v1/types/job_listing/items/{role1_id}"),
            &ana.auth,
            json!({
                "title": "Staff Rust Engineer",
                "data_json": "{\"location\":\"Sydney\",\"salary_k\":210,\"kind\":\"full_time\"}"
            }),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.body);
    assert_eq!(patched.body["title"], "Staff Rust Engineer");

    let sydney = app
        .get(
            "/api/v1/types/job_listing/items?text_slot_1=Sydney&num_slot_1_min=200",
            &ana.auth,
        )
        .await;
    assert_eq!(sydney.body["items"].as_array().unwrap().len(), 1);

    // 5. Backward-compatibility guard: dropping `location` while items exist is refused
    let breaking = app
        .post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "job_listing",
                "label_en": "Job listing",
                "label_ru": "Вакансия",
                "plural_en": "Job listings",
                "plural_ru": "Вакансии",
                "fields": [
                    { "name": "salary_k", "label_en": "Salary", "label_ru": "Зарплата", "kind": "number", "slot": "num_slot_1" }
                ]
            }),
        )
        .await;
    assert_eq!(breaking.status, StatusCode::CREATED);
    let breaking_pub = app
        .post(
            &format!(
                "/api/v1/admin/types/{}/publish",
                breaking.body["id"].as_str().unwrap()
            ),
            &boss.auth,
            json!({ "digest": breaking.body["digest"] }),
        )
        .await;
    assert_eq!(breaking_pub.status, StatusCode::CONFLICT);
    assert_eq!(breaking_pub.body["code"], "type_incompatible_change");

    // Additive v2 (adds optional `remote_ok` bool) succeeds and supersedes v1
    let v2 = app
        .post(
            "/api/v1/admin/types",
            &boss.auth,
            json!({
                "type_key": "job_listing",
                "label_en": "Job listing",
                "label_ru": "Вакансия",
                "plural_en": "Job listings",
                "plural_ru": "Вакансии",
                "fields": [
                    { "name": "location", "label_en": "Location", "label_ru": "Локация", "kind": "text", "slot": "text_slot_1", "required": true },
                    { "name": "salary_k", "label_en": "Salary (k)", "label_ru": "Зарплата", "kind": "number", "slot": "num_slot_1", "required": false },
                    { "name": "kind", "label_en": "Type", "label_ru": "Тип", "kind": "select", "choices": ["full_time", "contract"] },
                    { "name": "remote_ok", "label_en": "Remote OK", "label_ru": "Удалённо", "kind": "boolean" }
                ]
            }),
        )
        .await;
    let v2_pub = app
        .post(
            &format!(
                "/api/v1/admin/types/{}/publish",
                v2.body["id"].as_str().unwrap()
            ),
            &boss.auth,
            json!({ "digest": v2.body["digest"] }),
        )
        .await;
    assert_eq!(v2_pub.status, StatusCode::OK, "{}", v2_pub.body);
    assert_eq!(v2_pub.body["version"], 2);

    // 6. Disable refuses new creates while keeping existing items readable
    let disabled = app
        .put(
            "/api/v1/admin/types/job_listing/disabled",
            &boss.auth,
            json!({ "disabled": true }),
        )
        .await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.body);
    assert_eq!(disabled.body["disabled"], true);

    let refused = app
        .post(
            "/api/v1/types/job_listing/items",
            &ana.auth,
            json!({ "title": "Blocked role", "data_json": "{\"location\":\"Remote\"}" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "type_disabled");

    let still_readable = app
        .get(
            &format!("/api/v1/types/job_listing/items/{role1_id}"),
            &ana.auth,
        )
        .await;
    assert_eq!(still_readable.status, StatusCode::OK);

    // Soft-delete still works for owner
    let deleted = app
        .delete(
            &format!("/api/v1/types/job_listing/items/{role1_id}"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    // Audit records exist
    let audit = app
        .get("/api/v1/admin/audit?action=types", &boss.auth)
        .await;
    assert_eq!(audit.status, StatusCode::OK);
    let actions: Vec<&str> = audit.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["action"].as_str())
        .collect();
    assert!(actions.contains(&"types.draft"));
    assert!(actions.contains(&"types.publish"));
    assert!(actions.contains(&"types.set_disabled"));
}
