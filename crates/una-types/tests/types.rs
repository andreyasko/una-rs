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
    // The two refused above cost no use of the quota.
    let used: i64 = sqlx::query_scalar(
        "SELECT sum(used) FROM permission_usage WHERE permission = 'types.create'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(used, 2);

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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn app_packs_install_and_budgeted_signals_enforce_ceiling(pool: PgPool) {
    let (app, boss, ana) = setup_app(&pool).await;

    // 1. Starter recipes are available
    let recipes = app.get("/api/v1/admin/packs/recipes", &boss.auth).await;
    assert_eq!(recipes.status, StatusCode::OK, "{}", recipes.body);
    let recipe_list = recipes.body.as_array().unwrap();
    assert!(recipe_list.len() >= 2);
    let job_recipe = recipe_list
        .iter()
        .find(|r| r["pack_key"] == "job_board")
        .expect("job_board starter recipe");

    // 2. Stage job_board draft
    let draft = app
        .post("/api/v1/admin/packs", &boss.auth, job_recipe.clone())
        .await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.body);
    let draft_id = draft.body["id"].as_str().unwrap().to_owned();
    let digest = draft.body["digest"].as_str().unwrap().to_owned();
    assert_eq!(draft.body["status"], "draft");

    // Wrong digest is refused
    let bad_install = app
        .post(
            &format!("/api/v1/admin/packs/{draft_id}/install"),
            &boss.auth,
            json!({ "digest": "f".repeat(64) }),
        )
        .await;
    assert_eq!(bad_install.status, StatusCode::CONFLICT);
    assert_eq!(bad_install.body["code"], "pack_digest_mismatch");

    // Exact digest installs v1, publishes bundled `job_listing` type and upserts `job_listing_audit` signal
    let installed = app
        .post(
            &format!("/api/v1/admin/packs/{draft_id}/install"),
            &boss.auth,
            json!({ "digest": digest }),
        )
        .await;
    assert_eq!(installed.status, StatusCode::OK, "{}", installed.body);
    assert_eq!(installed.body["status"], "installed");
    assert_eq!(installed.body["version"], 1);

    // Public types catalog immediately serves `job_listing`
    let public_types = app.get("/api/v1/types", &ana.auth).await;
    assert_eq!(public_types.status, StatusCode::OK);
    assert!(
        public_types
            .body
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["type_key"] == "job_listing")
    );
    // Unified Hot Mode client configuration also lists `job_listing`
    let client_cfg = app
        .get("/api/v1/configuration/client", &una_testkit::Auth::None)
        .await;
    assert_eq!(client_cfg.status, StatusCode::OK, "{}", client_cfg.body);
    let cfg_types = client_cfg.body["types"].as_array().unwrap();
    assert!(
        cfg_types
            .iter()
            .any(|t| t["type_key"] == "job_listing" && t["field_count"] == 2)
    );

    // 3. Register a tight budgeted signal (daily_budget = 2) on `job_listing`
    let sig = app
        .post(
            "/api/v1/admin/signals",
            &boss.auth,
            json!({
                "signal_key": "tight_job_audit",
                "label_en": "Tight job audit",
                "label_ru": "Ограниченный аудит вакансий",
                "event_type": "types.item_created",
                "filter_type_key": "job_listing",
                "action_kind": "audit_event",
                "action_config_json": "{}",
                "daily_budget": 2
            }),
        )
        .await;
    assert_eq!(sig.status, StatusCode::CREATED, "{}", sig.body);
    let sig_id = sig.body["id"].as_str().unwrap().to_owned();

    // Create 3 job listings -> `tight_job_audit` must fire at most twice
    for n in 1..=3 {
        let created = app
            .post(
                "/api/v1/types/job_listing/items",
                &ana.auth,
                json!({
                    "title": format!("Rust Dev {n}"),
                    "data_json": "{\"location\":\"Remote\",\"salary_k\":150}"
                }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    }

    let signals = app.get("/api/v1/admin/signals", &boss.auth).await;
    assert_eq!(signals.status, StatusCode::OK);
    let list = signals.body["items"].as_array().unwrap();
    let tight = list
        .iter()
        .find(|s| s["signal_key"] == "tight_job_audit")
        .expect("tight signal present");
    assert_eq!(tight["fired_today"], 2);
    let bundled = list
        .iter()
        .find(|s| s["signal_key"] == "job_listing_audit")
        .expect("bundled pack signal present");
    assert_eq!(bundled["fired_today"], 3);

    // 4. Disabling the App Pack disables its bundled signals
    let disabled = app
        .put(
            "/api/v1/admin/packs/job_board/disabled",
            &boss.auth,
            json!({ "disabled": true }),
        )
        .await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.body);
    assert_eq!(disabled.body["disabled"], true);

    let signals_after = app.get("/api/v1/admin/signals", &boss.auth).await;
    let bundled_after = signals_after.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["signal_key"] == "job_listing_audit")
        .unwrap();
    assert_eq!(bundled_after["enabled"], false);

    // 5. Pause & delete standalone signal; discard a draft pack
    let paused = app
        .put(
            &format!("/api/v1/admin/signals/{sig_id}/enabled"),
            &boss.auth,
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(paused.status, StatusCode::OK);
    assert_eq!(paused.body["enabled"], false);

    let deleted = app
        .delete(&format!("/api/v1/admin/signals/{sig_id}"), &boss.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    let kb_recipe = recipe_list
        .iter()
        .find(|r| r["pack_key"] == "knowledge_base")
        .unwrap();
    let kb_draft = app
        .post("/api/v1/admin/packs", &boss.auth, kb_recipe.clone())
        .await;
    assert_eq!(kb_draft.status, StatusCode::CREATED);
    let discarded = app
        .post(
            &format!(
                "/api/v1/admin/packs/{}/discard",
                kb_draft.body["id"].as_str().unwrap()
            ),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(discarded.status, StatusCode::OK);
    assert_eq!(discarded.body["status"], "discarded");
}

/// An edit that read an item before it was deleted writes nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_writes_nothing_in_an_item_deleted_meanwhile(pool: PgPool) {
    let (app, boss, ana) = setup_app(&pool).await;
    let draft = json!({
        "type_key": "note", "label_en": "Note", "label_ru": "Заметка",
        "plural_en": "Notes", "plural_ru": "Заметки",
        "description_en": "Short notes", "description_ru": "Короткие заметки",
        "fields": [
            { "name": "place", "label_en": "Place", "label_ru": "Место", "kind": "text", "slot": "text_slot_1" }
        ]
    });
    let draft = app.post("/api/v1/admin/types", &boss.auth, draft).await;
    draft.assert_status(StatusCode::CREATED);
    let publish = format!(
        "/api/v1/admin/types/{}/publish",
        draft.body["id"].as_str().unwrap()
    );
    app.post(
        &publish,
        &boss.auth,
        json!({ "digest": draft.body["digest"] }),
    )
    .await
    .assert_ok();
    let items = "/api/v1/types/note/items";
    let item = json!({ "title": "Plan", "data_json": "{}" });
    let item = app.post(items, &ana.auth, item).await;
    item.assert_status(StatusCode::CREATED);
    let id = item.body["id"].as_str().unwrap();
    let path = format!("{items}/{id}");
    let edit = json!({ "title": "Again", "comments_enabled": false });
    let edit = app.patch(&path, &ana.auth, edit);
    let deleted = "UPDATE content SET state = 'deleted' WHERE id = $1";
    let edited = una_testkit::meanwhile(&pool, deleted, id, edit).await;
    edited.assert_status(StatusCode::NOT_FOUND);
    let title: String = sqlx::query_scalar("SELECT title FROM type_items WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(title, "Plan");
}
