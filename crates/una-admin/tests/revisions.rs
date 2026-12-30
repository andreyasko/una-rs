#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::json;
use sqlx::PgPool;
use una_admin::{AdminModule, FeatureSwitches, SettingsChecks, StudioSettings};
use una_kernel::{AppState, Manifest, Module, Registrar, SettingsGroup};
use una_realtime::RealtimeModule;
use una_testkit::{TestApp, blocked};

struct SampleOptionalModule;

impl Module for SampleOptionalModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "sample_opt",
            version: "0.1.0",
            core: false,
            depends_on: &[],
        }
    }

    /// Checks the feature switches as modules check settings: by asking
    /// the database.
    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<SettingsChecks>();
        r.install(|state: AppState| async move {
            let check = |state: AppState, _| {
                Box::pin(async move {
                    sqlx::query("SELECT 1").execute(state.db().rw()).await?;
                    Ok(())
                }) as BoxFuture<'static, una_core::Result<()>>
            };
            state
                .ext::<SettingsChecks>()
                .install(FeatureSwitches::KEY, Arc::new(check));
            Ok(())
        });
    }
}

async fn boot(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(RealtimeModule),
            Arc::new(AdminModule),
            Arc::new(SampleOptionalModule),
        ],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..StudioSettings::default()
            },
        )
        .await
        .unwrap();
    app
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn draft_diff_publish_conflict_and_rollback(pool: PgPool) {
    let app = boot(&pool).await;
    let owner = app.member("owner").await;
    app.grant_studio(&owner, "owner").await;
    app.confirm(&owner).await;

    // 1. Draft a revision changing feature switches and disabling an optional module.
    let reply = app
        .post(
            "/api/v1/admin/revisions",
            &owner.auth,
            json!({
                "title": "Pause uploads and the sample module",
                "summary": "Tighten onboarding for beta",
                "operations": [
                    {
                        "kind": "set_setting",
                        "group": "feature_switches",
                        "value_json": json!({
                            "comments_enabled": true,
                            "reactions_enabled": true,
                            "uploads_enabled": false,
                            "reports_enabled": true
                        }).to_string()
                    },
                    {
                        "kind": "set_module",
                        "name": "sample_opt",
                        "enabled": false
                    }
                ]
            }),
        )
        .await;
    let draft = &reply.body;
    assert_eq!(reply.status, StatusCode::CREATED, "{draft}");
    assert_eq!(draft["status"], "draft");
    assert_eq!(draft["base_revision"], 0);
    assert!(draft["rehearsal"]["valid"].as_bool().unwrap());
    assert!(!draft["rehearsal"]["stale"].as_bool().unwrap());
    assert_eq!(draft["diff"].as_array().unwrap().len(), 2);
    let draft_id = draft["id"].as_str().unwrap().to_owned();
    let digest = draft["digest"].as_str().unwrap().to_owned();
    assert_eq!(digest.len(), 64);

    // 2. Stage a second competing draft anchored at base_revision 0.
    let reply = app
        .post(
            "/api/v1/admin/revisions",
            &owner.auth,
            json!({
                "title": "Pause reports",
                "operations": [
                    {
                        "kind": "set_setting",
                        "group": "feature_switches",
                        "value_json": json!({ "reports_enabled": false }).to_string()
                    }
                ]
            }),
        )
        .await;
    let second = &reply.body;
    assert_eq!(reply.status, StatusCode::CREATED, "{second}");
    let second_id = second["id"].as_str().unwrap().to_owned();
    let second_digest = second["digest"].as_str().unwrap().to_owned();

    // 3. Wrong digest is refused with 409 revision_digest_mismatch.
    let reply = app
        .post(
            &format!("/api/v1/admin/revisions/{draft_id}/publish"),
            &owner.auth,
            json!({ "digest": "f".repeat(64) }),
        )
        .await;
    let bad = &reply.body;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{bad}");
    assert_eq!(bad["code"], "revision_digest_mismatch");

    // 4. Publish first draft with matching digest.
    let reply = app
        .post(
            &format!("/api/v1/admin/revisions/{draft_id}/publish"),
            &owner.auth,
            json!({ "digest": digest }),
        )
        .await;
    let published = &reply.body;
    assert_eq!(reply.status, StatusCode::OK, "{published}");
    assert_eq!(published["status"], "published");
    assert_eq!(published["revision"], 1);
    assert!(
        !app.state()
            .settings()
            .get::<FeatureSwitches>()
            .uploads_enabled
    );
    assert!(!app.state().modules().is_enabled("sample_opt"));

    // 5. Competing draft now shows stale in rehearsal and fails publish with revision_conflict.
    let reply = app
        .get(&format!("/api/v1/admin/revisions/{second_id}"), &owner.auth)
        .await;
    let detail = &reply.body;
    assert_eq!(reply.status, StatusCode::OK, "{detail}");
    assert!(detail["rehearsal"]["stale"].as_bool().unwrap());

    let reply = app
        .post(
            &format!("/api/v1/admin/revisions/{second_id}/publish"),
            &owner.auth,
            json!({ "digest": second_digest }),
        )
        .await;
    let conflict = &reply.body;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(conflict["code"], "revision_conflict");

    // 6. Discard the stale draft.
    let reply = app
        .post(
            &format!("/api/v1/admin/revisions/{second_id}/discard"),
            &owner.auth,
            json!({}),
        )
        .await;
    let discarded = &reply.body;
    assert_eq!(reply.status, StatusCode::OK, "{discarded}");
    assert_eq!(discarded["status"], "discarded");

    // 7. One-click rollback appends revision 2 restoring both feature switch and module.
    let reply = app
        .post(
            &format!("/api/v1/admin/revisions/{draft_id}/rollback"),
            &owner.auth,
            json!({}),
        )
        .await;
    let rolled = &reply.body;
    assert_eq!(reply.status, StatusCode::CREATED, "{rolled}");
    assert_eq!(rolled["status"], "published");
    assert_eq!(rolled["revision"], 2);
    assert_eq!(rolled["rolled_back_from"], 1);
    assert!(
        app.state()
            .settings()
            .get::<FeatureSwitches>()
            .uploads_enabled
    );
    assert!(app.state().modules().is_enabled("sample_opt"));

    // 8. Overview and paginated list reflect current revision 2, 0 drafts, 2 published, 1 discarded.
    let reply = app
        .get("/api/v1/admin/revisions/overview", &owner.auth)
        .await;
    let overview = &reply.body;
    assert_eq!(reply.status, StatusCode::OK, "{overview}");
    assert_eq!(overview["current_revision"], 2);
    assert_eq!(overview["drafts"], 0);
    assert_eq!(overview["published"], 2);
    assert_eq!(overview["discarded"], 1);

    let reply = app
        .get("/api/v1/admin/revisions?limit=2", &owner.auth)
        .await;
    let page = &reply.body;
    assert_eq!(reply.status, StatusCode::OK, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert!(page["next_cursor"].is_string());

    // 9. Audit log recorded create, publish, discard and rollback entries.
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM admin_audit WHERE action LIKE 'config_revision.%' ORDER BY id",
    )
    .fetch_all(app.state().db().ro())
    .await
    .unwrap();
    assert_eq!(
        actions,
        vec![
            "config_revision.create",
            "config_revision.create",
            "config_revision.publish",
            "config_revision.discard",
            "config_revision.rollback",
        ]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn permission_boundaries_are_enforced_in_revisions(pool: PgPool) {
    let app = boot(&pool).await;
    let owner = app.member("owner2").await;
    app.grant_studio(&owner, "owner").await;
    app.confirm(&owner).await;
    let operator = app.member("operator").await;

    // Create a Studio role holding ONLY studio.configuration (not owner, not studio.apps).
    let created = app
        .post(
            "/api/v1/admin/studio/roles",
            &owner.auth,
            json!({
                "key": "config_only",
                "title": "Config Only",
                "permissions": ["studio.configuration"]
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    app.grant_studio(&operator, "config_only").await;
    app.confirm(&operator).await;

    // Cannot stage an owners-only settings group (studio).
    let reply = app
        .post(
            "/api/v1/admin/revisions",
            &operator.auth,
            json!({
                "title": "Try touching studio settings",
                "operations": [{
                    "kind": "set_setting",
                    "group": "studio",
                    "value_json": "{\"require_two_factor\":false}"
                }]
            }),
        )
        .await;
    let body = &reply.body;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "owners_only");

    // Cannot stage a module toggle without studio.apps.
    let reply = app
        .post(
            "/api/v1/admin/revisions",
            &operator.auth,
            json!({
                "title": "Try toggling module",
                "operations": [{
                    "kind": "set_module",
                    "name": "sample_opt",
                    "enabled": false
                }]
            }),
        )
        .await;
    let body = &reply.body;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "permission_denied");

    // Can stage a non-owner settings group (feature_switches).
    let reply = app
        .post(
            "/api/v1/admin/revisions",
            &operator.auth,
            json!({
                "title": "Pause uploads",
                "operations": [{
                    "kind": "set_setting",
                    "group": "feature_switches",
                    "value_json": "{\"uploads_enabled\":false}"
                }]
            }),
        )
        .await;
    let draft = &reply.body;
    assert_eq!(reply.status, StatusCode::CREATED, "{draft}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn client_configuration_tracks_revisions_and_feature_switches(pool: PgPool) {
    let app = boot(&pool).await;
    let boss = app.member("owner").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;

    // Guest reads baseline revision 0 with default feature switches.
    let before = app
        .get("/api/v1/configuration/client", &una_testkit::Auth::None)
        .await;
    assert_eq!(before.status, StatusCode::OK, "{}", before.body);
    assert_eq!(before.body["revision"], 0);
    assert_eq!(before.body["features"]["comments_enabled"], true);
    assert_eq!(before.body["site"]["name"], "UNA");

    // Stage & publish a revision disabling comments.
    let draft = app
        .post(
            "/api/v1/admin/revisions",
            &boss.auth,
            json!({
                "title": "Pause comments",
                "operations": [{
                    "kind": "set_setting",
                    "group": "feature_switches",
                    "value_json": "{\"comments_enabled\":false}"
                }]
            }),
        )
        .await;
    assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.body);
    let published = app
        .post(
            &format!(
                "/api/v1/admin/revisions/{}/publish",
                draft.body["id"].as_str().unwrap()
            ),
            &boss.auth,
            json!({ "digest": draft.body["digest"] }),
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.body);

    // Client configuration immediately reflects revision 1 and updated switches.
    let after = app
        .get("/api/v1/configuration/client", &una_testkit::Auth::None)
        .await;
    assert_eq!(after.status, StatusCode::OK, "{}", after.body);
    assert_eq!(after.body["revision"], 1);
    assert_eq!(after.body["features"]["comments_enabled"], false);
}

/// Two switches that enforced nothing are other modules' settings: turning
/// one on is refused with where it is, by the settings and by a revision,
/// and a revision from when one was on can still be rolled back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_switch_that_moved_is_refused_and_rolled_back_over(pool: PgPool) {
    let app = boot(&pool).await;
    let boss = app.member("owner").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let settings = "/api/v1/admin/settings/feature_switches";
    for moved in ["invite_only_signup", "member_agents_enabled"] {
        let put = app.put(settings, &boss.auth, json!({ moved: true })).await;
        assert_eq!(put.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", put.body);
        assert_eq!(put.body["errors"][0]["field"], moved);
        assert_eq!(put.body["errors"][0]["code"], "moved");
        // Off is what it always did: a form that still sends it goes through.
        let off = app.put(settings, &boss.auth, json!({ moved: false })).await;
        assert!(off.status.is_success(), "{}", off.body);
    }
    let staged = json!({
        "title": "Invite only",
        "operations": [{ "kind": "set_setting", "group": "feature_switches", "value_json": "{\"invite_only_signup\":true}" }]
    });
    let refused = app
        .post("/api/v1/admin/revisions", &boss.auth, staged)
        .await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.body
    );

    let draft = app
        .post(
            "/api/v1/admin/revisions",
            &boss.auth,
            json!({
                "title": "Pause comments",
                "operations": [{ "kind": "set_setting", "group": "feature_switches", "value_json": "{\"comments_enabled\":false}" }]
            }),
        )
        .await;
    let id = draft.body["id"].as_str().unwrap().to_owned();
    let published = app
        .post(
            &format!("/api/v1/admin/revisions/{id}/publish"),
            &boss.auth,
            json!({ "digest": draft.body["digest"] }),
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.body);
    // As published before the switch moved.
    sqlx::query(
        "UPDATE config_revisions SET before_snapshot =
             jsonb_set(before_snapshot, '{settings,feature_switches,invite_only_signup}', 'true')",
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    let rolled = app
        .post(
            &format!("/api/v1/admin/revisions/{id}/rollback"),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(rolled.status, StatusCode::CREATED, "{}", rolled.body);
    assert!(
        app.state()
            .settings()
            .get::<FeatureSwitches>()
            .comments_enabled
    );
}

/// Another admin's publish holds the site's revisions while a rollback and
/// a discard wait for it: each then finds what it was about changed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_revision_published_meanwhile_is_heeded(pool: PgPool) {
    let app = boot(&pool).await;
    let boss = app.member("owner").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let draft = async |title: &str| {
        let body = json!({
            "title": title,
            "operations": [{ "kind": "set_setting", "group": "feature_switches", "value_json": "{\"comments_enabled\":false}" }]
        });
        let draft = app.post("/api/v1/admin/revisions", &boss.auth, body).await;
        assert_eq!(draft.status, StatusCode::CREATED, "{}", draft.body);
        let id = draft.body["id"].as_str().unwrap().to_owned();
        (id, draft.body["digest"].clone())
    };
    let (first, digest) = draft("First").await;
    let publish = format!("/api/v1/admin/revisions/{first}/publish");
    let published = app
        .post(&publish, &boss.auth, json!({ "digest": digest }))
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.body);
    let (second, _) = draft("Second").await;
    // `act` on a revision, let go of once the second is published by hand.
    let while_published = async |act: String| {
        let mut other = pool.begin().await.unwrap();
        for sql in [
            "SELECT pg_advisory_xact_lock(hashtext('una.config_revisions'))",
            "UPDATE config_revisions SET status = 'published', published_at = now(),
                 revision = (SELECT max(revision) + 1 FROM config_revisions)
             WHERE title = 'Second'",
        ] {
            sqlx::query(sql).execute(&mut *other).await.unwrap();
        }
        let release = async {
            blocked(&mut other, 1).await;
            other.commit().await.unwrap();
        };
        tokio::join!(app.post(&act, &boss.auth, json!({})), release).0
    };
    while_published(format!("/api/v1/admin/revisions/{first}/rollback"))
        .await
        .assert_problem(StatusCode::CONFLICT, "revision_conflict");
    assert!(
        !app.state()
            .settings()
            .get::<FeatureSwitches>()
            .comments_enabled
    );
    sqlx::query("UPDATE config_revisions SET status = 'draft', revision = NULL, published_at = NULL WHERE title = 'Second'")
        .execute(&pool)
        .await
        .unwrap();
    while_published(format!("/api/v1/admin/revisions/{second}/discard"))
        .await
        .assert_problem(StatusCode::CONFLICT, "revision_not_draft");
    let status: String =
        sqlx::query_scalar("SELECT status::text FROM config_revisions WHERE title = 'Second'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "published");
}
