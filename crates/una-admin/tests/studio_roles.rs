//! Studio roles (A3, docs/access-model.md): Studio's parts open to the
//! accounts whose Studio roles hold them, never to a member role; owners
//! are given and taken by other owners only, a site keeps one, and every
//! owner hears when the owners change.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

/// Declares social's `social.moderate`, held by staff, as the social module
/// does, which this crate's tests can't start.
struct Moderation;

impl una_kernel::Module for Moderation {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "social",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.permission(una_kernel::PermissionSpec {
            key: "social.moderate",
            description: "Moderate.",
            granted_to: una_kernel::roles::STAFF,
            quota: None,
        });
    }
}

async fn site(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(
        pool,
        vec![Arc::new(una_admin::AdminModule), Arc::new(Moderation)],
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
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss)
}

/// The emails sent so far about the owners, after running every job twice.
async fn owner_emails(app: &TestApp) -> Vec<una_mail::SentEmail> {
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.subject.contains("an owner of"))
        .collect()
}

fn studio_role(account: &Member, role: &str) -> String {
    format!(
        "/api/v1/admin/accounts/{}/studio-roles/{role}",
        account.account_id
    )
}

async fn permissions(app: &TestApp, who: &Member) -> Value {
    let me = app.get("/api/v1/me", &who.auth).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    me.body
}

fn studio_permissions(me: &Value) -> Vec<String> {
    me["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| p.starts_with("studio."))
        .map(str::to_owned)
        .collect()
}

/// The member role `admin` keeps its member powers but opens no part of
/// Studio by itself; Studio roles do, whichever profile acts.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_is_opened_by_studio_roles(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let ada = app.member("ada").await;
    app.grant(&ada, "admin").await;
    app.confirm(&ada).await;

    // Guests are asked to sign in; admins without a Studio role are refused.
    let guest = app.get("/api/v1/admin/settings", &Auth::None).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let refused = app.get("/api/v1/admin/settings", &ada.auth).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    let me = permissions(&app, &ada).await;
    assert!(studio_permissions(&me).is_empty(), "{me}");
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("admin.assign_roles"))
    );
    assert_eq!(me["studio_roles"], json!([]));

    // An operator gets UNA's seven categories, and not the roles.
    app.grant_studio(&ada, "operator").await;
    let me = permissions(&app, &ada).await;
    assert_eq!(me["studio_roles"], json!(["operator"]));
    assert_eq!(
        studio_permissions(&me),
        [
            "studio.appearance",
            "studio.configuration",
            "studio.content",
            "studio.extensions",
            "studio.integrations",
            "studio.structure",
            "studio.users",
        ]
    );
    assert_eq!(
        app.get("/api/v1/admin/settings", &ada.auth).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/admin/studio/roles", &ada.auth)
            .await
            .code(),
        Some("permission_denied")
    );
    let held = app
        .get("/api/v1/me/permissions/studio.configuration", &ada.auth)
        .await;
    assert_eq!(held.body["allowed"], true, "{}", held.body);
    let not = app
        .get("/api/v1/me/permissions/studio.roles", &ada.auth)
        .await;
    assert_eq!(not.body["allowed"], false, "{}", not.body);

    // The owner holds every Studio permission.
    let me = permissions(&app, &boss).await;
    assert_eq!(me["studio_roles"], json!(["owner"]));
    assert_eq!(studio_permissions(&me).len(), 9);

    // A suspended account has no Studio, whatever its roles.
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ada.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let refused = app.get("/api/v1/admin/settings", &ada.auth).await;
    assert_eq!(
        refused.code(),
        Some("permission_denied"),
        "{}",
        refused.body
    );
}

/// Two-factor, where the site asks for it, is needed for Studio
/// permissions: on, an operator without it is refused; off, let in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_permissions_need_two_factor_where_asked(pool: PgPool) {
    let (app, _boss) = site(&pool).await;
    let ada = app.member("ada").await;
    app.grant_studio(&ada, "operator").await;
    for (required, status, code) in [
        (true, StatusCode::FORBIDDEN, Some("two_factor_required")),
        (false, StatusCode::OK, None),
    ] {
        app.state()
            .settings()
            .update(
                app.state().db(),
                StudioSettings {
                    require_two_factor: required,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let reply = app.get("/api/v1/admin/settings", &ada.auth).await;
        assert_eq!(
            (reply.status, reply.code()),
            (status, code),
            "{}",
            reply.body
        );
    }
}

/// Studio roles are made, changed and deleted behind `studio.roles`, each
/// change audited; `owner` can't be narrowed and the built-in roles stay.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_roles_are_managed(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let declared = app
        .get("/api/v1/admin/studio/permissions", &boss.auth)
        .await;
    assert_eq!(declared.status, StatusCode::OK);
    assert_eq!(declared.body.as_array().unwrap().len(), 9);

    let made = app
        .post(
            "/api/v1/admin/studio/roles",
            &boss.auth,
            json!({ "key": "editor", "title": "Editor", "permissions": ["studio.content"] }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["permissions"], json!(["studio.content"]));
    assert_eq!(made.body["system"], false);
    let taken = app
        .post(
            "/api/v1/admin/studio/roles",
            &boss.auth,
            json!({ "key": "editor", "title": "Again" }),
        )
        .await;
    assert_eq!(taken.code(), Some("role_taken"));
    // Only Studio permissions.
    let member = app
        .post(
            "/api/v1/admin/studio/roles",
            &boss.auth,
            json!({ "key": "poster", "title": "Poster", "permissions": ["admin.assign_roles"] }),
        )
        .await;
    assert_eq!(member.status, StatusCode::NOT_FOUND, "{}", member.body);
    let bad = app
        .post(
            "/api/v1/admin/studio/roles",
            &boss.auth,
            json!({ "key": "9", "title": "" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let changed = app
        .patch(
            "/api/v1/admin/studio/roles/editor",
            &boss.auth,
            json!({ "permissions": ["studio.content", "studio.appearance"], "position": 5 }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    assert_eq!(
        changed.body["permissions"],
        json!(["studio.appearance", "studio.content"])
    );
    assert_eq!(changed.body["title"], "Editor");

    let owner = app
        .patch(
            "/api/v1/admin/studio/roles/owner",
            &boss.auth,
            json!({ "permissions": [] }),
        )
        .await;
    assert_eq!(owner.code(), Some("owner_holds_everything"));
    let renamed = app
        .patch(
            "/api/v1/admin/studio/roles/owner",
            &boss.auth,
            json!({ "title": "Site owner" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK);
    assert_eq!(renamed.body["permissions"].as_array().unwrap().len(), 9);

    // Held, an editor shows the parts it holds and no other.
    let ed = app.member("eddie").await;
    app.confirm(&ed).await;
    let given = app
        .put(&studio_role(&ed, "editor"), &boss.auth, json!({}))
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    assert_eq!(
        studio_permissions(&permissions(&app, &ed).await),
        ["studio.appearance", "studio.content"]
    );
    assert_eq!(
        app.get("/api/v1/admin/i18n/languages", &ed.auth)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/admin/settings", &ed.auth).await.code(),
        Some("permission_denied")
    );

    let listed = app.get("/api/v1/admin/studio/roles", &boss.auth).await;
    let keys: Vec<&str> = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["owner", "operator", "editor"]);
    assert_eq!(listed.body[2]["holders"], 1);

    for (key, code) in [
        ("operator", "role_built_in"),
        ("owner", "role_built_in"),
        ("editor", "role_in_use"),
    ] {
        let refused = app
            .delete(&format!("/api/v1/admin/studio/roles/{key}"), &boss.auth)
            .await;
        assert_eq!(refused.code(), Some(code), "{key}");
    }
    let taken = app.delete(&studio_role(&ed, "editor"), &boss.auth).await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    assert!(studio_permissions(&permissions(&app, &ed).await).is_empty());
    let gone = app
        .delete("/api/v1/admin/studio/roles/editor", &boss.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);

    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM admin_audit WHERE action LIKE 'studio_role.%' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        actions,
        [
            "studio_role.create",
            "studio_role.update",
            "studio_role.update",
            "studio_role.grant",
            "studio_role.revoke",
            "studio_role.delete",
        ]
    );

    // Without `studio.roles`, none of it; without a recent confirmation,
    // no change.
    let op = app.member("opal").await;
    app.grant_studio(&op, "operator").await;
    app.confirm(&op).await;
    let refused = app
        .post(
            "/api/v1/admin/studio/roles",
            &op.auth,
            json!({ "key": "mine", "title": "Mine" }),
        )
        .await;
    assert_eq!(refused.code(), Some("permission_denied"));
    let fresh = app.member("fresh").await;
    app.grant_studio(&fresh, "owner").await;
    let unconfirmed = app
        .post(
            "/api/v1/admin/studio/roles",
            &fresh.auth,
            json!({ "key": "mine", "title": "Mine" }),
        )
        .await;
    assert_eq!(unconfirmed.code(), Some("confirmation_required"));
}

/// `owner` is given and taken by owners only: a holder of `studio.roles`
/// who isn't one may give other Studio roles, not it. The site's last
/// owner can't lose it or be given an end date, and an owner can't take
/// their own. Every owner, and the account, is emailed once each time the
/// owners change, also when the email's job runs twice.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn owners_are_changed_by_owners(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let (ada, bob) = (app.member("ada").await, app.member("bob").await);
    // Ada may manage Studio roles, through a role of the site's.
    let made = app
        .post(
            "/api/v1/admin/studio/roles",
            &boss.auth,
            json!({ "key": "keeper", "title": "Keeper", "permissions": ["studio.roles"] }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    app.grant_studio(&ada, "keeper").await;
    app.confirm(&ada).await;
    let not_owner = app
        .put(&studio_role(&bob, "owner"), &ada.auth, json!({}))
        .await;
    assert_eq!(not_owner.code(), Some("owners_only"));
    let operator = app
        .put(&studio_role(&bob, "operator"), &ada.auth, json!({}))
        .await;
    assert_eq!(operator.status, StatusCode::NO_CONTENT, "{}", operator.body);
    let not_owner = app.delete(&studio_role(&boss, "owner"), &ada.auth).await;
    assert_eq!(not_owner.code(), Some("owners_only"));

    // The last owner keeps it, with no end date; nor can it take its own.
    let own = app.delete(&studio_role(&boss, "owner"), &boss.auth).await;
    assert_eq!(own.code(), Some("owners_only"));
    let ending = app
        .put(
            &studio_role(&boss, "owner"),
            &boss.auth,
            json!({ "expires_at": "2099-01-01T00:00:00Z" }),
        )
        .await;
    assert_eq!(ending.code(), Some("last_owner"));
    assert!(owner_emails(&app).await.is_empty());

    // Bob becomes one: he and Boss hear of it, once each.
    let given = app
        .put(&studio_role(&bob, "owner"), &boss.auth, json!({}))
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    let emails = owner_emails(&app).await;
    let mut told: Vec<&str> = emails.iter().map(|e| e.to.as_str()).collect();
    told.sort_unstable();
    assert_eq!(told, ["bob@example.com", "boss@example.com"]);
    assert!(
        emails[0]
            .subject
            .contains("bob@example.com is now an owner"),
        "{}",
        emails[0].subject
    );
    // Giving it again is no change of the owners, and tells nobody.
    let again = app
        .put(&studio_role(&bob, "owner"), &boss.auth, json!({}))
        .await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);
    assert_eq!(owner_emails(&app).await.len(), 2);

    // Bob takes it from Boss: both hear.
    app.confirm(&bob).await;
    let taken = app.delete(&studio_role(&boss, "owner"), &bob.auth).await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    let emails = owner_emails(&app).await;
    assert_eq!(emails.len(), 4);
    let removed: Vec<&str> = emails[2..]
        .iter()
        .filter(|e| e.subject.contains("boss@example.com is no longer an owner"))
        .map(|e| e.to.as_str())
        .collect();
    assert_eq!(removed.len(), 2, "{removed:?}");
    // Now Bob is the last one; Boss, no longer an owner, can't take it.
    let refused = app.delete(&studio_role(&bob, "owner"), &boss.auth).await;
    assert_eq!(refused.code(), Some("permission_denied"));

    // Where the site asks for a passkey, owners change from the command
    // line only: una-rs has no passkeys yet.
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                owner_changes_need_passkey: true,
            },
        )
        .await
        .unwrap();
    let passkey = app
        .put(&studio_role(&ada, "owner"), &bob.auth, json!({}))
        .await;
    assert_eq!(passkey.code(), Some("passkey_required"));
    let other = app
        .put(&studio_role(&ada, "operator"), &bob.auth, json!({}))
        .await;
    assert_eq!(other.status, StatusCode::NO_CONTENT, "{}", other.body);

    let grants: Vec<(String, Value)> = sqlx::query_as(
        "SELECT action, details FROM admin_audit WHERE action LIKE 'studio_role.%' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let owner_changes = grants.iter().filter(|(_, d)| d["role"] == "owner").count();
    assert_eq!(owner_changes, 3, "{grants:?}");
}

/// The last owner can't delete their account; another owner can, and the
/// owners left hear of it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_owner_keeps_their_account(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let delete = json!({ "current_password": "a long passphrase" });
    let refused = app
        .post("/api/v1/me/delete", &boss.auth, delete.clone())
        .await;
    assert_eq!(refused.code(), Some("last_owner"), "{}", refused.body);
    let bob = app.member("bob").await;
    app.grant_studio(&bob, "owner").await;
    let deleted = app.post("/api/v1/me/delete", &bob.auth, delete).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    let emails = owner_emails(&app).await;
    let mut told: Vec<&str> = emails.iter().map(|e| e.to.as_str()).collect();
    told.sort_unstable();
    assert_eq!(told, ["bob@example.com", "boss@example.com"]);
    assert!(
        emails
            .iter()
            .all(|e| e.subject.contains("no longer an owner"))
    );
}

/// How Studio is guarded is the owners' to change: an operator with the
/// settings app can't switch two-factor or the owners' passkey.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_settings_are_the_owners(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let ada = app.member("ada").await;
    app.grant_studio(&ada, "operator").await;
    app.confirm(&ada).await;
    let value = json!({ "require_two_factor": false, "owner_changes_need_passkey": false });
    let refused = app
        .put("/api/v1/admin/settings/studio", &ada.auth, value.clone())
        .await;
    assert_eq!(refused.code(), Some("owners_only"), "{}", refused.body);
    let other = app
        .put(
            "/api/v1/admin/settings/roles",
            &ada.auth,
            json!({ "expiry_notice_days": 5 }),
        )
        .await;
    assert_eq!(other.status, StatusCode::OK, "{}", other.body);
    let owned = app
        .put("/api/v1/admin/settings/studio", &boss.auth, value)
        .await;
    assert_eq!(owned.status, StatusCode::OK, "{}", owned.body);
}

/// Moderators keep Studio's frame for the moderation app, with no Studio
/// role and, as before, whether or not they have two-factor on; nothing
/// else of Studio opens to them, nor the frame to a member.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn moderators_keep_studios_frame(pool: PgPool) {
    let (app, _boss) = site(&pool).await;
    app.state()
        .settings()
        .update(app.state().db(), StudioSettings::default())
        .await
        .unwrap();
    let mia = app.member("mia").await;
    app.grant(&mia, "moderator").await;
    let launcher = app.get("/api/v1/admin/studio/launcher", &mia.auth).await;
    assert_eq!(launcher.status, StatusCode::OK, "{}", launcher.body);
    let notices = app.get("/api/v1/admin/studio/notices", &mia.auth).await;
    assert_eq!(notices.status, StatusCode::OK, "{}", notices.body);
    assert_eq!(notices.body["failed_jobs"], 0);
    let dashboard = app.get("/api/v1/admin/dashboard", &mia.auth).await;
    assert_eq!(dashboard.code(), Some("permission_denied"));
    let member = app.member("bob").await;
    let frame = app.get("/api/v1/admin/studio/launcher", &member.auth).await;
    assert_eq!(frame.code(), Some("permission_denied"));
}
