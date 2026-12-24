//! Notification settings: the defaults kinds declare, the admin's
//! overrides and master switch, each profile's own choices, the account's
//! email switch, and the in-app list that follows them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_core::Id;
use una_kernel::{Channel, Manifest, Module, NoData, NotificationSpec, Registrar};
use una_notify::Note;
use una_testkit::{Auth, Member, TestApp};

const FOLLOWED: &str = "graph.followed";
const SETTINGS: &str = "/api/v1/me/notification-settings";
const DEFAULTS: &str = "/api/v1/admin/notifications/defaults";

/// The admin's (enabled, allowed), the profile's choice, and whether it goes out.
type Case = (Option<(bool, bool)>, Option<bool>, bool);

/// A module with a kind that's off by default everywhere it goes out
/// (`bells.quiet`), and one that goes out only in the app (`bells.rang`).
struct Bells;

impl Module for Bells {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "bells",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.notification(
            NotificationSpec::new::<NoData>(QUIET, "A quiet bell rang.")
                .in_app(false)
                .email(false),
        );
        r.notification(NotificationSpec::new::<NoData>(RANG, "A bell rang."));
        r.translations(
            "en",
            r#"{
                "bells.notification.quiet.label": "A quiet bell rings",
                "bells.notification.quiet.email.subject": "{actor} rang quietly",
                "bells.notification.quiet.email.body": "{actor} rang a quiet bell on {site}: {link}",
                "bells.notification.rang.label": "A bell rings"
            }"#,
        );
    }
}

const QUIET: &str = "bells.quiet";
const RANG: &str = "bells.rang";

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(Bells),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_admin::AdminModule),
        ],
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

async fn admin(app: &TestApp) -> Member {
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    boss
}

async fn follow(app: &TestApp, fan: &Member, star: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", star.profile_id),
            &fan.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
}

async fn bits(app: &TestApp, kind: &str, profile: Id) -> i16 {
    una_notify::prefs::resolve(app.state(), kind, &[profile])
        .await
        .unwrap()
        .get(&profile)
        .copied()
        .unwrap_or(0)
}

/// The row of `kind` in a settings answer, and its `channel`.
fn channel<'a>(settings: &'a Value, kind: &str, channel: &str) -> Option<&'a Value> {
    settings
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == kind)?["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == channel)
}

async fn set_default(pool: &PgPool, channel: &str, enabled: bool, allowed: bool) {
    sqlx::query(
        "INSERT INTO notification_defaults (kind, channel, enabled, allowed) VALUES ($1, $2, $3, $4)
         ON CONFLICT (kind, channel) DO UPDATE SET enabled = $3, allowed = $4",
    )
    .bind(FOLLOWED)
    .bind(channel)
    .bind(enabled)
    .bind(allowed)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn code_admin_and_profile_combine(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let in_app = Channel::InApp.bit();
    // (admin's (enabled, allowed), profile's choice) → in the app?
    let cases: [Case; 12] = [
        (None, None, true),
        (None, Some(false), false),
        (None, Some(true), true),
        (Some((false, true)), None, false),
        (Some((false, true)), Some(true), true),
        (Some((false, true)), Some(false), false),
        (Some((true, true)), None, true),
        (Some((true, true)), Some(false), false),
        // The admin's master switch wins over everything.
        (Some((true, false)), None, false),
        (Some((true, false)), Some(true), false),
        (Some((false, false)), Some(true), false),
        (Some((false, false)), None, false),
    ];
    for (admin, profile, expected) in cases {
        sqlx::query("DELETE FROM notification_defaults")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM notification_prefs")
            .execute(&pool)
            .await
            .unwrap();
        if let Some((enabled, allowed)) = admin {
            set_default(&pool, "in_app", enabled, allowed).await;
        }
        if let Some(enabled) = profile {
            sqlx::query(
                "INSERT INTO notification_prefs (profile_id, kind, channel, enabled) VALUES ($1, $2, 'in_app', $3)",
            )
            .bind(ana.profile_id.get())
            .bind(FOLLOWED)
            .bind(enabled)
            .execute(&pool)
            .await
            .unwrap();
        }
        app.sync().await;
        assert_eq!(
            bits(&app, FOLLOWED, ana.profile_id).await & in_app != 0,
            expected,
            "admin {admin:?}, profile {profile:?}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn email_needs_the_switch_a_confirmed_address_and_an_active_account(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let email = Channel::Email.bit();
    // Every kind offers email and push, on by default; no device takes push yet.
    assert_eq!(
        bits(&app, FOLLOWED, ana.profile_id).await,
        Channel::InApp.bit() | email
    );

    let reply = app
        .patch(
            "/api/v1/me",
            &ana.auth,
            json!({ "email_notifications": false }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["email_notifications"], false);
    assert_eq!(reply.body["email_news"], false);
    assert_eq!(bits(&app, FOLLOWED, ana.profile_id).await & email, 0);
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    let row = channel(&settings, FOLLOWED, "email").unwrap();
    assert_eq!(
        (
            row["enabled"].clone(),
            row["reachable"].clone(),
            row["delivered"].clone()
        ),
        (json!(true), json!(false), json!(false))
    );
    // No device takes push yet, whatever the profile chose.
    let push = channel(&settings, FOLLOWED, "push").unwrap();
    assert_eq!(
        (push["enabled"].clone(), push["reachable"].clone()),
        (json!(true), json!(false))
    );
    let me = app.get("/api/v1/me", &ana.auth).await.body;
    assert_eq!(me["account"]["email_notifications"], false);

    let reply = app
        .patch(
            "/api/v1/me",
            &ana.auth,
            json!({ "email_notifications": true, "email_news": true }),
        )
        .await;
    assert_eq!(reply.body["email_news"], true);
    assert_ne!(bits(&app, FOLLOWED, ana.profile_id).await & email, 0);

    for broken in [
        "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
        "UPDATE accounts SET status = 'suspended', email_verified_at = now() WHERE id = $1",
    ] {
        sqlx::query(broken)
            .bind(ana.account_id.get())
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            bits(&app, FOLLOWED, ana.profile_id).await & email,
            0,
            "{broken}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_turns_kinds_off_and_back_to_the_default(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let settings = app.get(SETTINGS, &ana.auth).await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);
    let row = channel(&settings.body, FOLLOWED, "in_app").unwrap();
    assert_eq!(
        row,
        &json!({ "channel": "in_app", "enabled": true, "site_default": true, "chosen": false, "reachable": true, "delivered": true })
    );
    // Kinds come in UNA's group order: personal first.
    assert_eq!(settings.body[0]["group"], "personal");

    // Off in the app, still by email.
    let reply = app
        .put(
            SETTINGS,
            &ana.auth,
            json!({ "changes": [{ "kind": FOLLOWED, "channel": "in_app", "enabled": false }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let row = channel(&reply.body, FOLLOWED, "in_app").unwrap();
    assert_eq!(
        (row["enabled"].clone(), row["chosen"].clone()),
        (json!(false), json!(true))
    );
    // Read after write: the next request sees it too.
    let again = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        channel(&again, FOLLOWED, "in_app").unwrap()["enabled"],
        false
    );

    follow(&app, &bob, &ana).await;
    let list = app.get("/api/v1/notifications", &ana.auth).await.body;
    assert!(list["items"].as_array().unwrap().is_empty(), "{list}");
    assert_eq!(
        app.get("/api/v1/notifications/unread-count", &ana.auth)
            .await
            .body["unread"],
        0
    );
    // The row stays for email to go out from.
    let kept: Vec<i16> =
        sqlx::query_scalar("SELECT channels FROM notifications WHERE recipient_id = $1")
            .bind(ana.profile_id.get())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(kept, [Channel::Email.bit()]);

    // With email off too, nothing is written.
    app.put(
        SETTINGS,
        &ana.auth,
        json!({ "changes": [{ "kind": FOLLOWED, "channel": "email", "enabled": false }] }),
    )
    .await;
    sqlx::query("UPDATE notifications SET read_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    follow(&app, &cyd, &ana).await;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE recipient_id = $1")
            .bind(ana.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1);

    // `null` goes back to the default; others' settings never changed.
    let reply = app
        .put(
            SETTINGS,
            &ana.auth,
            json!({ "changes": [
                { "kind": FOLLOWED, "channel": "in_app", "enabled": null },
                { "kind": FOLLOWED, "channel": "email" },
            ] }),
        )
        .await;
    let row = channel(&reply.body, FOLLOWED, "in_app").unwrap();
    assert_eq!(
        (row["enabled"].clone(), row["chosen"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notification_prefs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    follow(&app, &ana, &bob).await;
    let list = app.get("/api/v1/notifications", &bob.auth).await.body;
    assert_eq!(list["items"][0]["kind"], FOLLOWED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unknown_kinds_and_channels_are_refused(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for (change, field, code) in [
        (
            json!({ "kind": "graph.nothing", "channel": "email", "enabled": true }),
            "changes[0].kind",
            "unknown_kind",
        ),
        (
            json!({ "kind": FOLLOWED, "channel": "fax", "enabled": true }),
            "",
            "",
        ),
    ] {
        let reply = app
            .put(SETTINGS, &ana.auth, json!({ "changes": [change] }))
            .await;
        assert!(reply.status.is_client_error(), "{}", reply.body);
        if !code.is_empty() {
            assert_eq!(reply.body["errors"][0]["field"], field);
            assert_eq!(reply.body["errors"][0]["code"], code);
        }
    }
    let many: Vec<Value> = (0..201)
        .map(|_| json!({ "kind": FOLLOWED, "channel": "email", "enabled": true }))
        .collect();
    let reply = app
        .put(SETTINGS, &ana.auth, json!({ "changes": many }))
        .await;
    assert_eq!(reply.body["errors"][0]["code"], "too_many");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_are_refused_and_each_profile_has_its_own(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    assert_eq!(
        app.get(SETTINGS, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let change =
        json!({ "changes": [{ "kind": FOLLOWED, "channel": "in_app", "enabled": false }] });
    assert_eq!(
        app.put(SETTINGS, &Auth::None, change.clone()).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.get(DEFAULTS, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Not an admin.
    assert_eq!(
        app.get(DEFAULTS, &ana.auth).await.status,
        StatusCode::FORBIDDEN
    );
    let reply = app
        .put(
            DEFAULTS,
            &ana.auth,
            json!({ "changes": [{ "kind": FOLLOWED, "channel": "in_app", "enabled": false, "allowed": false }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    // Ana's organization keeps its own settings.
    let org = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana Co" }),
        )
        .await;
    assert_eq!(org.status, StatusCode::CREATED, "{}", org.body);
    app.put(SETTINGS, &ana.auth, change).await;
    let reply = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": org.body["id"] }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        channel(&settings, FOLLOWED, "in_app").unwrap()["enabled"],
        true
    );
    let org_id: Id = serde_json::from_value(org.body["id"].clone()).unwrap();
    assert_ne!(bits(&app, FOLLOWED, org_id).await & Channel::InApp.bit(), 0);
    assert_eq!(
        bits(&app, FOLLOWED, ana.profile_id).await & Channel::InApp.bit(),
        0
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_replayed_change_answers_as_the_first_time(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let put = |enabled: bool| {
        let (app, ana) = (&app, &ana);
        async move {
            app.call_with(
                Method::PUT,
                SETTINGS,
                &ana.auth,
                Some(json!({ "changes": [{ "kind": FOLLOWED, "channel": "push", "enabled": enabled }] })),
                &[("idempotency-key", "push-off")],
            )
            .await
        }
    };
    let (first, headers) = put(false).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert!(headers.get("idempotent-replayed").is_none());
    // Changed again in between.
    app.put(
        SETTINGS,
        &ana.auth,
        json!({ "changes": [{ "kind": FOLLOWED, "channel": "push", "enabled": true }] }),
    )
    .await;
    let (again, headers) = put(false).await;
    assert_eq!(headers.get("idempotent-replayed").unwrap(), "true");
    assert_eq!(again.body, first.body);
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        channel(&settings, FOLLOWED, "push").unwrap()["enabled"],
        true
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_set_defaults_and_switch_channels_off(pool: PgPool) {
    let app = app(&pool).await;
    let (boss, ana, bob) = (
        admin(&app).await,
        app.member("ana").await,
        app.member("bob").await,
    );
    let list = app.get(DEFAULTS, &boss.auth).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let followed = list
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["kind"] == FOLLOWED)
        .unwrap();
    assert_eq!(followed["module"], "graph");
    assert_eq!(
        followed["channels"][0],
        json!({ "channel": "in_app", "declared": true, "enabled": true, "allowed": true })
    );

    // Ana wants them in the app; the admin switches the app off for this kind.
    app.put(
        SETTINGS,
        &ana.auth,
        json!({ "changes": [{ "kind": FOLLOWED, "channel": "in_app", "enabled": true }] }),
    )
    .await;
    let reply = app
        .put(
            DEFAULTS,
            &boss.auth,
            json!({ "changes": [
                { "kind": FOLLOWED, "channel": "in_app", "enabled": true, "allowed": false },
                { "kind": FOLLOWED, "channel": "email", "enabled": false, "allowed": true },
            ] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'notify.defaults_changed'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);

    // Read after write, through every server's copy of the defaults.
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert!(
        channel(&settings, FOLLOWED, "in_app").is_none(),
        "{settings}"
    );
    let email = channel(&settings, FOLLOWED, "email").unwrap();
    assert_eq!(
        (email["site_default"].clone(), email["enabled"].clone()),
        (json!(false), json!(false))
    );
    let refused = app
        .put(
            SETTINGS,
            &ana.auth,
            json!({ "changes": [{ "kind": FOLLOWED, "channel": "in_app", "enabled": true }] }),
        )
        .await;
    assert_eq!(
        refused.body["errors"][0]["code"], "not_offered",
        "{}",
        refused.body
    );
    follow(&app, &bob, &ana).await;
    let list = app.get("/api/v1/notifications", &ana.auth).await.body;
    assert!(list["items"].as_array().unwrap().is_empty(), "{list}");

    // Back to what the module declares: the overrides go.
    let reply = app
        .put(
            DEFAULTS,
            &boss.auth,
            json!({ "changes": [
                { "kind": FOLLOWED, "channel": "in_app", "enabled": true, "allowed": true },
                { "kind": FOLLOWED, "channel": "email", "enabled": true, "allowed": true },
            ] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notification_defaults")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        channel(&settings, FOLLOWED, "in_app").unwrap()["enabled"],
        true
    );

    // A channel the kind doesn't offer can't be set.
    let reply = app
        .put(
            DEFAULTS,
            &boss.auth,
            json!({ "changes": [{ "kind": "graph.nothing", "channel": "email", "enabled": true, "allowed": true }] }),
        )
        .await;
    assert_eq!(reply.body["errors"][0]["code"], "unknown_kind");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admin_changes_need_a_recent_confirmation(pool: PgPool) {
    let app = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    assert_eq!(app.get(DEFAULTS, &boss.auth).await.status, StatusCode::OK);
    let reply = app
        .put(
            DEFAULTS,
            &boss.auth,
            json!({ "changes": [{ "kind": FOLLOWED, "channel": "in_app", "enabled": false, "allowed": true }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.body["code"], "confirmation_required");
}

/// Ana's notifications as rows: (id, channels, actors, actor, read).
async fn rows(pool: &PgPool, profile: Id) -> Vec<(i64, i16, i32, Option<i64>, bool)> {
    sqlx::query_as(
        "SELECT id, channels, actors, actor_id, read_at IS NOT NULL FROM notifications
         WHERE recipient_id = $1 ORDER BY id",
    )
    .bind(profile.get())
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn choose(app: &TestApp, who: &Member, kind: &str, channel: &str, enabled: Value) {
    let reply = app
        .put(
            SETTINGS,
            &who.auth,
            json!({ "changes": [{ "kind": kind, "channel": channel, "enabled": enabled }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_the_app_doesnt_show_never_merge_with_ones_it_shows(pool: PgPool) {
    let app = app(&pool).await;
    let [ana, bob, cyd, dan, eve, fay] = [
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
        app.member("eve").await,
        app.member("fay").await,
    ];
    let (in_app, email) = (Channel::InApp.bit(), Channel::Email.bit());
    let actor = |m: &Member| Some(m.profile_id.get());
    // Every follow of Ana is one group.
    follow(&app, &bob, &ana).await;
    let shown = rows(&pool, ana.profile_id).await;
    assert_eq!(shown.len(), 1);
    let (shown_id, ..) = shown[0];
    let updated: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT updated_at FROM notifications WHERE id = $1")
            .bind(shown_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    // Off in the app: Cyd's follow is a row of its own, and Bob's row is
    // as it was, neither bumped nor counted twice.
    choose(&app, &ana, FOLLOWED, "in_app", json!(false)).await;
    follow(&app, &cyd, &ana).await;
    let now = rows(&pool, ana.profile_id).await;
    assert_eq!(
        now.iter().map(|r| (r.1, r.2, r.3)).collect::<Vec<_>>(),
        [(in_app | email, 1, actor(&bob)), (email, 1, actor(&cyd))],
        "{now:?}"
    );
    let still: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT updated_at FROM notifications WHERE id = $1")
            .bind(shown_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(still, updated);
    let list = app.get("/api/v1/notifications", &ana.auth).await.body;
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["items"][0]["actors"], 1);

    // Back on: Dan's follow joins the shown row, not the hidden one.
    choose(&app, &ana, FOLLOWED, "in_app", Value::Null).await;
    follow(&app, &dan, &ana).await;
    let now = rows(&pool, ana.profile_id).await;
    assert_eq!(
        now.iter().map(|r| (r.1, r.2, r.3)).collect::<Vec<_>>(),
        [(in_app | email, 2, actor(&dan)), (email, 1, actor(&cyd))],
        "{now:?}"
    );

    // With nothing unread in the app, a hidden row gathers Eve's follow;
    // back in the app, Fay's starts a fresh row instead of bringing the
    // hidden one (and Cyd and Eve) back.
    let reply = app
        .post("/api/v1/notifications/read", &ana.auth, json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    choose(&app, &ana, FOLLOWED, "in_app", json!(false)).await;
    follow(&app, &eve, &ana).await;
    choose(&app, &ana, FOLLOWED, "in_app", Value::Null).await;
    follow(&app, &fay, &ana).await;
    let now = rows(&pool, ana.profile_id).await;
    assert_eq!(
        now.iter().map(|r| (r.1, r.2, r.3, r.4)).collect::<Vec<_>>(),
        [
            (in_app | email, 2, actor(&dan), true),
            (email, 2, actor(&eve), false),
            (in_app | email, 1, actor(&fay), false),
        ],
        "{now:?}"
    );
    let list = app
        .get("/api/v1/notifications?unread_only=true", &ana.auth)
        .await
        .body;
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["items"][0]["id"], now[2].0.to_string());
    assert_eq!(list["items"][0]["actors"], 1);
    assert_eq!(
        app.get("/api/v1/notifications/unread-count", &ana.auth)
            .await
            .body["unread"],
        1
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn marking_read_leaves_rows_the_app_doesnt_show(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    choose(&app, &ana, FOLLOWED, "in_app", json!(false)).await;
    follow(&app, &bob, &ana).await;
    let (hidden, ..) = rows(&pool, ana.profile_id).await[0];
    // Neither by id nor all at once: email still goes out from it.
    for body in [json!({ "ids": [hidden.to_string()] }), json!({})] {
        let reply = app
            .post("/api/v1/notifications/read", &ana.auth, body)
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        assert!(!rows(&pool, ana.profile_id).await[0].4);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn resolve_answers_each_recipient_once(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    choose(&app, &bob, FOLLOWED, "in_app", json!(false)).await;
    let nobody = app.state().new_id().unwrap();
    let answer = una_notify::prefs::resolve(
        app.state(),
        FOLLOWED,
        &[ana.profile_id, bob.profile_id, ana.profile_id, nobody],
    )
    .await
    .unwrap();
    let email = Channel::Email.bit();
    assert_eq!(answer.len(), 2, "{answer:?}");
    assert_eq!(answer[&ana.profile_id], Channel::InApp.bit() | email);
    assert_eq!(answer[&bob.profile_id], email);
    assert!(
        una_notify::prefs::resolve(app.state(), FOLLOWED, &[])
            .await
            .unwrap()
            .is_empty()
    );
}

/// Someone who is gone is told nothing, though what they wrote stays and
/// others go on answering it: nobody would read the row, nor delete it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_recipient_gets_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    // Ana's profile alone, her account going on; Bob's with his account.
    for (sql, id) in [
        (
            "UPDATE profiles SET status = 'deleted' WHERE id = $1",
            ana.profile_id,
        ),
        (
            "UPDATE accounts SET status = 'deleted' WHERE id = $1",
            bob.account_id,
        ),
        (
            "UPDATE profiles SET status = 'suspended' WHERE id = $1",
            bob.profile_id,
        ),
    ] {
        sqlx::query(sql)
            .bind(id.get())
            .execute(&pool)
            .await
            .unwrap();
    }
    let everyone = [ana.profile_id, bob.profile_id, cyd.profile_id];
    let answer = una_notify::prefs::resolve(app.state(), FOLLOWED, &everyone)
        .await
        .unwrap();
    assert_eq!(answer.keys().collect::<Vec<_>>(), [&cyd.profile_id]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_fan_out_writes_each_recipient_once_on_its_own_channels(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    choose(&app, &bob, FOLLOWED, "in_app", json!(false)).await;
    let note = |to: &Member| {
        Note::new(
            to.profile_id,
            "graph.followed",
            cyd.profile_id,
            "graph.followed".into(),
        )
    };
    let event = app.state().new_id().unwrap();
    // Ana twice, and the actor, who is never told about itself.
    let notes = vec![note(&ana), note(&bob), note(&ana), note(&cyd)];
    una_notify::deliver_all(app.state(), event, notes)
        .await
        .unwrap();
    // A retried delivery counts nothing twice.
    una_notify::deliver_all(app.state(), event, vec![note(&ana), note(&bob)])
        .await
        .unwrap();
    let (in_app, email) = (Channel::InApp.bit(), Channel::Email.bit());
    let got = |rows: Vec<(i64, i16, i32, Option<i64>, bool)>| {
        rows.into_iter().map(|r| (r.1, r.2)).collect::<Vec<_>>()
    };
    assert_eq!(
        got(rows(&pool, ana.profile_id).await),
        [(in_app | email, 1)]
    );
    assert_eq!(got(rows(&pool, bob.profile_id).await), [(email, 1)]);
    assert!(rows(&pool, cyd.profile_id).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_kind_off_by_default_and_one_that_doesnt_offer_a_channel(pool: PgPool) {
    let app = app(&pool).await;
    let (boss, ana, bob) = (
        admin(&app).await,
        app.member("ana").await,
        app.member("bob").await,
    );
    let ring = |kind: &'static str, to: &Member| {
        let (app, event) = (&app, app.state().new_id().unwrap());
        let note = Note::new(to.profile_id, kind, boss.profile_id, kind.to_owned());
        async move { una_notify::deliver(app.state(), event, note).await.unwrap() }
    };

    // Off by default: nothing goes out, and the page says so.
    assert_eq!(bits(&app, QUIET, ana.profile_id).await, 0);
    ring(QUIET, &ana).await;
    assert!(rows(&pool, ana.profile_id).await.is_empty());
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    for c in ["in_app", "email"] {
        assert_eq!(
            channel(&settings, QUIET, c).unwrap(),
            &json!({ "channel": c, "enabled": false, "site_default": false, "chosen": false, "reachable": true, "delivered": false })
        );
    }
    assert!(channel(&settings, QUIET, "push").is_none());
    // Ana turns it on in the app.
    choose(&app, &ana, QUIET, "in_app", json!(true)).await;
    assert_eq!(
        bits(&app, QUIET, ana.profile_id).await,
        Channel::InApp.bit()
    );
    ring(QUIET, &ana).await;
    assert_eq!(rows(&pool, ana.profile_id).await.len(), 1);
    // The admin turns it on for everyone who didn't choose.
    let reply = app
        .put(
            DEFAULTS,
            &boss.auth,
            json!({ "changes": [{ "kind": QUIET, "channel": "email", "enabled": true, "allowed": true }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let quiet = reply
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["kind"] == QUIET)
        .unwrap();
    assert_eq!(
        quiet["channels"][1],
        json!({ "channel": "email", "declared": false, "enabled": true, "allowed": true })
    );
    // Once every server has read the defaults again.
    app.sync().await;
    assert_eq!(
        bits(&app, QUIET, bob.profile_id).await,
        Channel::Email.bit()
    );

    // Only in the app: no email or push row, and neither can be chosen.
    assert_eq!(bits(&app, RANG, ana.profile_id).await, Channel::InApp.bit());
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    let rang = settings
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == RANG)
        .unwrap();
    assert_eq!(rang["channels"].as_array().unwrap().len(), 1, "{rang}");
    assert_eq!(rang["channels"][0]["channel"], "in_app");
    for c in ["email", "push"] {
        let reply = app
            .put(
                SETTINGS,
                &ana.auth,
                json!({ "changes": [{ "kind": RANG, "channel": c, "enabled": true }] }),
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        assert_eq!(reply.body["errors"][0]["field"], "changes[0].channel");
        assert_eq!(reply.body["errors"][0]["code"], "not_offered");
        let reply = app
            .put(
                DEFAULTS,
                &boss.auth,
                json!({ "changes": [{ "kind": RANG, "channel": c, "enabled": true, "allowed": true }] }),
            )
            .await;
        assert_eq!(
            reply.body["errors"][0]["code"], "not_offered",
            "{}",
            reply.body
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notification_prefs WHERE kind = $1")
            .bind(RANG)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_change_of_a_channel_wins(pool: PgPool) {
    let app = app(&pool).await;
    let (boss, ana) = (admin(&app).await, app.member("ana").await);
    let reply = app
        .put(
            SETTINGS,
            &ana.auth,
            json!({ "changes": [
                { "kind": FOLLOWED, "channel": "in_app", "enabled": false },
                { "kind": FOLLOWED, "channel": "email", "enabled": false },
                { "kind": FOLLOWED, "channel": "in_app", "enabled": true },
                { "kind": FOLLOWED, "channel": "email", "enabled": null },
                { "kind": FOLLOWED, "channel": "push", "enabled": null },
                { "kind": FOLLOWED, "channel": "push", "enabled": false },
            ] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let chosen: Vec<(String, bool)> = sqlx::query_as(
        "SELECT channel, enabled FROM notification_prefs WHERE profile_id = $1 ORDER BY channel",
    )
    .bind(ana.profile_id.get())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        chosen,
        [("in_app".to_owned(), true), ("push".to_owned(), false)]
    );

    let reply = app
        .put(
            DEFAULTS,
            &boss.auth,
            json!({ "changes": [
                { "kind": FOLLOWED, "channel": "in_app", "enabled": false, "allowed": true },
                { "kind": FOLLOWED, "channel": "email", "enabled": true, "allowed": false },
                { "kind": FOLLOWED, "channel": "in_app", "enabled": true, "allowed": true },
                { "kind": FOLLOWED, "channel": "email", "enabled": false, "allowed": true },
            ] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let overrides: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT channel, enabled, allowed FROM notification_defaults ORDER BY channel",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(overrides, [("email".to_owned(), false, true)]);
}
