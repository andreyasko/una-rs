//! Custom Launcher categories, app-to-category placement, and Studio-role
//! visibility filtering (PR 3). Category visibility shapes what appears in
//! Studio's Launcher and App Switcher; API authorization stays strictly on
//! each route's `x-una-permission`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Member, TestApp};

async fn site(pool: &PgPool) -> (TestApp, Member) {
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
    app.grant_studio(&boss, "owner").await;
    (app, boss)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn create_update_delete_and_assign_categories(pool: PgPool) {
    let (app, boss) = site(&pool).await;

    // Fresh launcher has no custom categories, overrides, or hidden keys.
    let initial = app.get("/api/v1/admin/studio/launcher", &boss.auth).await;
    assert_eq!(initial.status, StatusCode::OK, "{}", initial.body);
    assert_eq!(initial.body["categories"], json!([]));
    assert_eq!(initial.body["app_categories"], json!([]));
    assert_eq!(initial.body["hidden_categories"], json!([]));

    // Category changes require recent confirmation.
    let unconfirmed = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({ "key": "operations", "title": "Operations", "position": 10 }),
        )
        .await;
    assert_eq!(
        (unconfirmed.status, unconfirmed.code()),
        (StatusCode::FORBIDDEN, Some("confirmation_required"))
    );

    app.confirm(&boss).await;

    // Custom categories require a title; unknown Studio roles are rejected.
    let missing_title = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({ "key": "operations", "position": 10 }),
        )
        .await;
    assert_eq!(missing_title.status, StatusCode::UNPROCESSABLE_ENTITY);

    let unknown_role = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({
                "key": "operations",
                "title": "Operations",
                "visible_to_roles": ["does_not_exist"],
            }),
        )
        .await;
    assert_eq!(unknown_role.status, StatusCode::NOT_FOUND);

    // Create a custom category.
    let created = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({
                "key": "operations",
                "title": " Operations ",
                "position": 10,
                "visible_to_roles": ["operator", "operator"],
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(
        created.body,
        json!({
            "key": "operations",
            "title": "Operations",
            "position": 10,
            "visible_to_roles": ["operator"],
        })
    );

    // Duplicate key returns 409 category_taken.
    let dup = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({ "key": "operations", "title": "Duplicate" }),
        )
        .await;
    assert_eq!(
        (dup.status, dup.code()),
        (StatusCode::CONFLICT, Some("category_taken"))
    );

    // Update custom category title, position, and visibility.
    let updated = app
        .patch(
            "/api/v1/admin/studio/categories/operations",
            &boss.auth,
            json!({
                "title": "Daily Ops",
                "position": 2,
                "visible_to_roles": [],
            }),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(
        updated.body,
        json!({
            "key": "operations",
            "title": "Daily Ops",
            "position": 2,
            "visible_to_roles": [],
        })
    );

    // Clearing title on a custom category is rejected.
    let clear_custom_title = app
        .patch(
            "/api/v1/admin/studio/categories/operations",
            &boss.auth,
            json!({ "title": null }),
        )
        .await;
    assert_eq!(clear_custom_title.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Assign an app to the custom category, and another to a built-in category
    // that doesn't have an explicit row yet.
    let moved_custom = app
        .put(
            "/api/v1/admin/studio/apps/jobs/category",
            &boss.auth,
            json!({ "category": "operations" }),
        )
        .await;
    assert_eq!(moved_custom.status, StatusCode::NO_CONTENT);

    let moved_builtin = app
        .put(
            "/api/v1/admin/studio/apps/settings/category",
            &boss.auth,
            json!({ "category": "actors" }),
        )
        .await;
    assert_eq!(moved_builtin.status, StatusCode::NO_CONTENT);

    // Assigning to a non-existent category returns 404.
    let missing_cat = app
        .put(
            "/api/v1/admin/studio/apps/jobs/category",
            &boss.auth,
            json!({ "category": "ghost" }),
        )
        .await;
    assert_eq!(missing_cat.status, StatusCode::NOT_FOUND);

    let after_move = app.get("/api/v1/admin/studio/launcher", &boss.auth).await;
    assert_eq!(after_move.status, StatusCode::OK);
    assert_eq!(
        after_move.body["categories"],
        json!([
            {
                "key": "operations",
                "title": "Daily Ops",
                "position": 2,
                "visible_to_roles": [],
            },
            {
                "key": "actors",
                "title": null,
                "position": 3,
                "visible_to_roles": [],
            },
        ])
    );
    assert_eq!(
        after_move.body["app_categories"],
        json!([
            { "app": "jobs", "category": "operations" },
            { "app": "settings", "category": "actors" },
        ])
    );

    // Reset settings back to its built-in default with null.
    let reset = app
        .put(
            "/api/v1/admin/studio/apps/settings/category",
            &boss.auth,
            json!({ "category": null }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT);

    // Deleting `operations` clears `jobs`'s override via ON DELETE SET NULL.
    let deleted = app
        .delete("/api/v1/admin/studio/categories/operations", &boss.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    let after_delete = app.get("/api/v1/admin/studio/launcher", &boss.auth).await;
    assert_eq!(after_delete.body["app_categories"], json!([]));
    assert_eq!(
        after_delete.body["categories"],
        json!([{ "key": "actors", "title": null, "position": 3, "visible_to_roles": [] }])
    );

    // Every write is recorded in the audit log.
    let actions: Vec<String> = sqlx::query_scalar!(
        "SELECT action FROM admin_audit
         WHERE action LIKE 'studio_category.%' OR action = 'studio_app.categorize'
         ORDER BY id"
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        actions,
        [
            "studio_category.create",
            "studio_category.update",
            "studio_app.categorize",
            "studio_app.categorize",
            "studio_app.categorize",
            "studio_category.delete",
        ]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn role_visibility_filters_launcher_without_changing_api_permissions(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;

    // Create a custom `designer` Studio role with appearance + configuration (not studio.apps).
    let role = app
        .post(
            "/api/v1/admin/studio/roles",
            &boss.auth,
            json!({
                "key": "designer",
                "title": "Designer",
                "permissions": ["studio.appearance", "studio.configuration"],
            }),
        )
        .await;
    assert_eq!(role.status, StatusCode::CREATED, "{}", role.body);

    let ops_user = app.member("ops").await;
    app.grant_studio(&ops_user, "operator").await;
    app.confirm(&ops_user).await;

    let designer = app.member("designer").await;
    app.grant_studio(&designer, "designer").await;

    // Create a custom category visible only to `operator`, and restrict built-in
    // `system` (keeping its localized null title) to `owner`.
    let ops_cat = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({
                "key": "ops",
                "title": "Ops",
                "position": 1,
                "visible_to_roles": ["operator"],
            }),
        )
        .await;
    assert_eq!(ops_cat.status, StatusCode::CREATED, "{}", ops_cat.body);

    let sys_cat = app
        .post(
            "/api/v1/admin/studio/categories",
            &boss.auth,
            json!({
                "key": "system",
                "title": null,
                "position": 4,
                "visible_to_roles": ["owner"],
            }),
        )
        .await;
    assert_eq!(sys_cat.status, StatusCode::CREATED, "{}", sys_cat.body);

    // Owner (`studio.apps`) sees every category so they can manage them.
    let boss_launcher = app.get("/api/v1/admin/studio/launcher", &boss.auth).await;
    assert_eq!(boss_launcher.status, StatusCode::OK);
    assert_eq!(boss_launcher.body["hidden_categories"], json!([]));
    assert_eq!(
        boss_launcher.body["categories"].as_array().unwrap().len(),
        2
    );

    // Operator (no `studio.apps`) sees `ops` and has `system` hidden.
    let ops_launcher = app
        .get("/api/v1/admin/studio/launcher", &ops_user.auth)
        .await;
    assert_eq!(ops_launcher.status, StatusCode::OK);
    assert_eq!(ops_launcher.body["hidden_categories"], json!(["system"]));
    assert_eq!(
        ops_launcher.body["categories"],
        json!([{ "key": "ops", "title": "Ops", "position": 1, "visible_to_roles": ["operator"] }])
    );

    // Designer sees neither `ops` nor `system` in the Launcher.
    let designer_launcher = app
        .get("/api/v1/admin/studio/launcher", &designer.auth)
        .await;
    assert_eq!(designer_launcher.status, StatusCode::OK);
    assert_eq!(designer_launcher.body["categories"], json!([]));
    assert_eq!(
        designer_launcher.body["hidden_categories"],
        json!(["ops", "system"])
    );

    // Category visibility never changes API permissions: Designer still opens
    // settings because `designer` holds `studio.configuration`.
    let settings = app.get("/api/v1/admin/settings", &designer.auth).await;
    assert_eq!(settings.status, StatusCode::OK);

    // Operator (without `studio.apps`) cannot manage categories or app placement.
    let denied = app
        .post(
            "/api/v1/admin/studio/categories",
            &ops_user.auth,
            json!({ "key": "nope", "title": "Nope" }),
        )
        .await;
    assert_eq!(
        (denied.status, denied.code()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
}
