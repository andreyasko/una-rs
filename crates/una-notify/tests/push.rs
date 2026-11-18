//! Push notifications: devices registered by sessions, and pushes sent to
//! them at once, worded in the device's language, once however often the
//! job runs, and only while the recipient still wants them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_kernel::{Config, Manifest, Module, Registrar};
use una_notify::push::{Pusher, SentPush};
use una_testkit::{Auth, Member, TestApp};

const DEVICES: &str = "/api/v1/me/push-devices";
const SETTINGS: &str = "/api/v1/me/notification-settings";
const APNS_TOKEN: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

/// German wording of a follow, so a device's language can be told.
struct German;

impl Module for German {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "german",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.translations(
            "de",
            r#"{
                "graph.notification.followed.push.title": "Neuer Follower",
                "graph.notification.followed.push.body": "{actor} folgt dir jetzt"
            }"#,
        );
    }
}

fn modules() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(German),
        Arc::new(una_admin::AdminModule),
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_posts::PostsModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
    ]
}

async fn app(pool: &PgPool) -> TestApp {
    app_with(pool, |_| {}).await
}

async fn app_with(pool: &PgPool, configure: impl FnOnce(&mut Config)) -> TestApp {
    TestApp::with_config(pool, modules(), configure).await
}

fn pushes(app: &TestApp) -> Vec<SentPush> {
    app.state().ext::<Pusher>().captured()
}

async fn register(app: &TestApp, member: &Member, body: Value) -> Value {
    let reply = app.post(DEVICES, &member.auth, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

async fn register_apns(app: &TestApp, member: &Member) -> Id {
    let device = register(
        app,
        member,
        json!({ "provider": "apns", "token": APNS_TOKEN, "app": "com.example.app" }),
    )
    .await;
    serde_json::from_value(device["id"].clone()).unwrap()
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

/// Another session of `member`'s account.
async fn sign_in(app: &TestApp, name: &str) -> Auth {
    let reply = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": format!("{name}@example.com"), "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned())
}

async fn device_count(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM push_devices")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

fn push_channel<'a>(settings: &'a Value, kind: &str) -> &'a Value {
    settings
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == kind)
        .and_then(|row| {
            row["channels"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["channel"] == "push")
        })
        .unwrap()
}

/// The notification row a push is about, as the job reads it.
async fn notification(app: &TestApp, recipient: Id) -> (Id, Id) {
    let row: (i64, i64) = sqlx::query_as(
        "SELECT id, last_event FROM notifications WHERE recipient_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(recipient.get())
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    (Id::from_raw(row.0), Id::from_raw(row.1))
}

/// Queues the push job for `notification` again, as a retry would: what it
/// finds when it runs decides whether anything goes out.
async fn push_again(app: &TestApp, recipient: Id, device: Id, attempt: u32) {
    let (id, last_event) = notification(app, recipient).await;
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, 'notify.push', $2)")
        .bind(app.state().new_id().unwrap().get())
        .bind(json!({
            "notification": id.to_string(),
            "last_event": last_event.to_string(),
            "device": device.to_string(),
            "attempt": attempt,
        }))
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_follow_is_pushed_once_to_the_accounts_device(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    // Without a device push can't reach her.
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        push_channel(&settings, "graph.followed")["reachable"],
        false
    );

    register_apns(&app, &ana).await;
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        (
            push_channel(&settings, "graph.followed")["reachable"].clone(),
            push_channel(&settings, "graph.followed")["delivered"].clone(),
        ),
        (json!(true), json!(true))
    );

    follow(&app, &bob, &ana).await;
    // The test kit ran the job twice: one push.
    let sent = pushes(&app);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let push = &sent[0];
    let (id, _) = notification(&app, ana.profile_id).await;
    assert_eq!(push.token, APNS_TOKEN);
    assert_eq!(push.message.title, "New follower");
    assert_eq!(push.message.body, "bob started following you");
    assert_eq!(push.message.collapse_id, id.to_string());
    assert_eq!(push.message.badge, Some(1));
    assert_eq!(
        serde_json::to_value(&push.message.data).unwrap(),
        json!({
            "kind": "graph.followed",
            "notification_id": id.to_string(),
            "path": format!("/profiles/{}", bob.profile_id),
            "profile_id": ana.profile_id.to_string(),
        })
    );

    // Another follower gathers into the same notification: pushed again,
    // replacing the first on the device.
    let cy = app.member("cyd").await;
    follow(&app, &cy, &ana).await;
    let sent = pushes(&app);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(
        sent[1].message.body,
        "cyd and one other started following you"
    );
    assert_eq!(sent[1].message.collapse_id, id.to_string());

    // A job for an event already sent sends nothing.
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, unique_key) SELECT $1, 'notify.push', jsonb_build_object(
             'notification', n.id::text, 'last_event', n.last_event::text, 'device', d.id::text),
             'again'
         FROM notifications n, push_devices d WHERE n.recipient_id = $2",
    )
    .bind(app.state().new_id().unwrap().get())
    .bind(ana.profile_id.get())
    .execute(app.state().db().rw())
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(pushes(&app).len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_push_is_worded_in_the_devices_language(pool: PgPool) {
    let app = app(&pool).await;
    // The site switched on the German the server ships a catalog for.
    sqlx::query("INSERT INTO i18n_languages (locale, title) VALUES ('de', 'Deutsch')")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    register(
        &app,
        &ana,
        json!({ "provider": "fcm", "token": "fcm-token:abc_123", "locale": "de" }),
    )
    .await;
    follow(&app, &bob, &ana).await;
    let sent = pushes(&app);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].message.title, "Neuer Follower");
    assert_eq!(sent[0].message.body, "bob folgt dir jetzt");
}

/// The tag a device registered with is read as the site serves it: a
/// region as its language, and a language the site doesn't serve (one
/// the server only ships a catalog for, or one switched off) as the
/// site's default. Nobody is pushed a language the site hasn't taken up,
/// or took away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_push_is_worded_in_a_language_the_site_serves(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    register(
        &app,
        &ana,
        json!({ "provider": "fcm", "token": "fcm-token:abc_123", "locale": "de-AT" }),
    )
    .await;
    let last = |app: &TestApp| {
        let sent = pushes(app);
        sent.last().expect("a push went out").message.title.clone()
    };
    // German ships with the server and the site hasn't switched it on:
    // the site's default, though the German words are there.
    let ben = app.member("ben").await;
    follow(&app, &ben, &ana).await;
    assert_eq!(last(&app), "New follower");

    // Switched on, a region of German is German.
    sqlx::query("INSERT INTO i18n_languages (locale, title) VALUES ('de', 'Deutsch')")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let bob = app.member("bob").await;
    follow(&app, &bob, &ana).await;
    assert_eq!(last(&app), "Neuer Follower");

    // German switched off: the site's default, though the device and the
    // German words are still there.
    sqlx::query("UPDATE i18n_languages SET enabled = false WHERE locale = 'de'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let cyd = app.member("cyd").await;
    follow(&app, &cyd, &ana).await;
    assert_eq!(pushes(&app).len(), 3);
    assert_eq!(last(&app), "New follower");

    // Switched on again, with German the site's default: a device in a
    // language the site doesn't have gets German.
    sqlx::query("UPDATE i18n_languages SET enabled = true")
        .execute(&pool)
        .await
        .unwrap();
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_kernel::SiteSettings {
                name: "UNA".into(),
                default_locale: "de".into(),
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let dan = app.member("dan").await;
    register(
        &app,
        &dan,
        json!({ "provider": "fcm", "token": "fcm-token:dan_456", "locale": "fr-CA" }),
    )
    .await;
    follow(&app, &ana, &dan).await;
    assert_eq!(pushes(&app).len(), 4);
    assert_eq!(last(&app), "Neuer Follower");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nothing_is_pushed_once_the_profile_switched_push_off(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let device = register_apns(&app, &ana).await;
    follow(&app, &bob, &ana).await;
    assert_eq!(pushes(&app).len(), 1);

    let reply = app
        .put(
            SETTINGS,
            &ana.auth,
            json!({ "changes": [{ "kind": "graph.followed", "channel": "push", "enabled": false }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // One already queued finds it off when it runs.
    push_again(&app, ana.profile_id, device, 1).await;
    assert_eq!(pushes(&app).len(), 1);
    // And a new one isn't queued.
    let cy = app.member("cyd").await;
    follow(&app, &cy, &ana).await;
    assert_eq!(pushes(&app).len(), 1);
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'notify.push'")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(jobs, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_blocked_actor_is_not_pushed(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let device = register_apns(&app, &ana).await;
    follow(&app, &bob, &ana).await;
    assert_eq!(pushes(&app).len(), 1);
    // The same job, run again as a retry: it goes out while nothing changed.
    push_again(&app, ana.profile_id, device, 1).await;
    assert_eq!(pushes(&app).len(), 2);

    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    push_again(&app, ana.profile_id, device, 2).await;
    assert_eq!(pushes(&app).len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_read_in_the_app_is_not_pushed(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let device = register_apns(&app, &ana).await;
    follow(&app, &bob, &ana).await;
    assert_eq!(pushes(&app).len(), 1);
    let read = app
        .post("/api/v1/notifications/read", &ana.auth, json!({}))
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT, "{}", read.body);
    // A push still waiting (a retry, say) finds it read.
    push_again(&app, ana.profile_id, device, 1).await;
    assert_eq!(pushes(&app).len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_signed_out_or_revoked_session_takes_its_devices_with_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let phone = sign_in(&app, "ana").await;
    let phone = Member {
        auth: phone,
        ..ana.clone()
    };
    let device = register_apns(&app, &phone).await;
    // The device shows with its session.
    let sessions = app.get("/api/v1/me/sessions", &ana.auth).await.body;
    let listed: Vec<&Value> = sessions
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["push_devices"].as_array().unwrap())
        .collect();
    assert_eq!(listed.len(), 1, "{sessions}");
    assert_eq!(listed[0]["id"], device.to_string());
    assert_eq!(listed[0]["provider"], "apns");
    assert_eq!(listed[0]["app"], "com.example.app");
    assert!(listed[0].get("token").is_none());
    let current = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["current"] == true)
        .unwrap();
    assert_eq!(current["push_devices"], json!([]));

    follow(&app, &bob, &ana).await;
    assert_eq!(pushes(&app).len(), 1);

    // A job queued before the session ended finds it ended: its expiry
    // passed, here.
    sqlx::query("UPDATE sessions SET expires_at = now() - interval '1 second' WHERE id IN (SELECT session_id FROM push_devices)")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    push_again(&app, ana.profile_id, device, 1).await;
    assert_eq!(pushes(&app).len(), 1);
    let settings = app.get(SETTINGS, &ana.auth).await.body;
    assert_eq!(
        push_channel(&settings, "graph.followed")["reachable"],
        false
    );

    // Revoked from another session: its devices go.
    let phone = sign_in(&app, "ana").await;
    let phone = Member {
        auth: phone,
        ..ana.clone()
    };
    register_apns(&app, &phone).await;
    let sessions = app.get("/api/v1/me/sessions", &ana.auth).await.body;
    let session = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|s| !s["push_devices"].as_array().unwrap().is_empty())
        .unwrap();
    let reply = app
        .delete(
            &format!("/api/v1/me/sessions/{}", session["id"].as_str().unwrap()),
            &ana.auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(device_count(&app).await, 0);

    // Signed out: its devices go too.
    let phone = sign_in(&app, "ana").await;
    let phone = Member {
        auth: phone,
        ..ana.clone()
    };
    register_apns(&app, &phone).await;
    assert_eq!(device_count(&app).await, 1);
    let reply = app
        .post("/api/v1/auth/logout", &phone.auth, json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(device_count(&app).await, 0);
    let cy = app.member("cyd").await;
    follow(&app, &cy, &ana).await;
    assert_eq!(pushes(&app).len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_token_registered_again_moves_to_the_newest_session(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let first = register_apns(&app, &ana).await;
    // The same session again: the same device.
    assert_eq!(register_apns(&app, &ana).await, first);
    // Another account signs in on the same phone: the token is theirs now.
    let moved = register_apns(&app, &bob).await;
    assert_eq!(moved, first);
    let owner: i64 = sqlx::query_scalar("SELECT account_id FROM push_devices")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(owner, bob.account_id.get());
    assert_eq!(
        app.get("/api/v1/me/sessions", &ana.auth).await.body[0]["push_devices"],
        json!([])
    );
    // The app's token changed: the session's old one goes.
    let other = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    register(&app, &bob, json!({ "provider": "apns", "token": other })).await;
    let tokens: Vec<String> = sqlx::query_scalar("SELECT token FROM push_devices")
        .fetch_all(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(tokens, [other]);

    // A token is at most 2048 characters: longer ones are no service's, and
    // more than the unique index holds.
    let long = app
        .post(
            DEVICES,
            &bob.auth,
            json!({ "provider": "fcm", "token": "a".repeat(2049) }),
        )
        .await;
    assert_eq!(
        long.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        long.body
    );
    assert_eq!(long.body["errors"][0]["field"], "token");
    register(
        &app,
        &bob,
        json!({ "provider": "fcm", "token": "a".repeat(2048) }),
    )
    .await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_profile_of_the_account_pushes_to_its_devices(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    // Two devices, each of its own session: one push each, however often
    // the jobs run.
    register_apns(&app, &ana).await;
    let phone = Member {
        auth: sign_in(&app, "ana").await,
        ..ana.clone()
    };
    register(
        &app,
        &phone,
        json!({ "provider": "fcm", "token": "fcm-token:phone" }),
    )
    .await;
    // Unread for her person profile first.
    follow(&app, &bob, &ana).await;
    assert_eq!(pushes(&app).len(), 2);
    let org = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Bakery" }),
        )
        .await;
    assert_eq!(org.status, StatusCode::CREATED, "{}", org.body);
    let org: Id = serde_json::from_value(org.body["id"].clone()).unwrap();
    let reply = app
        .post(
            &format!("/api/v1/profiles/{org}/follow"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
    let sent = pushes(&app);
    assert_eq!(sent.len(), 4, "{sent:?}");
    let mut tokens: Vec<&str> = sent[2..].iter().map(|p| p.token.as_str()).collect();
    tokens.sort_unstable();
    assert_eq!(tokens, [APNS_TOKEN, "fcm-token:phone"]);
    for push in &sent[2..] {
        assert_eq!(push.message.data["profile_id"], org.to_string());
        // The badge counts both profiles' unread notifications.
        assert_eq!(push.message.badge, Some(2));
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_keeps_its_newest_devices(pool: PgPool) {
    let app = app_with(&pool, |config| {
        config.sections.insert(
            "push".into(),
            json!({ "transport": "capture", "providers": ["apns", "fcm"], "max_devices": 2 }),
        );
    })
    .await;
    let ana = app.member("ana").await;
    let mut tokens = Vec::new();
    for n in 0..3 {
        let session = Member {
            auth: sign_in(&app, "ana").await,
            ..ana.clone()
        };
        let token = format!("fcm-token:{n}");
        register(&app, &session, json!({ "provider": "fcm", "token": token })).await;
        tokens.push(token);
    }
    let kept: Vec<String> = sqlx::query_scalar("SELECT token FROM push_devices ORDER BY token")
        .fetch_all(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(kept, tokens[1..]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_device_is_sent_so_many_pushes_a_minute(pool: PgPool) {
    let app = app_with(&pool, |config| {
        config.sections.insert(
            "push".into(),
            json!({ "transport": "capture", "providers": ["apns"], "per_minute": 1 }),
        );
    })
    .await;
    let (ana, bob, cy) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let device = register_apns(&app, &ana).await;
    follow(&app, &bob, &ana).await;
    assert_eq!(pushes(&app).len(), 1);
    // The device had its push this minute, and has the next one too, so the
    // minute can't turn over during the test.
    sqlx::query(
        "INSERT INTO rate_limits (key, window_start, hits)
         SELECT $1, date_bin(interval '60 seconds', now(), 'epoch') + w * interval '60 seconds', 1
         FROM generate_series(0, 1) AS w
         ON CONFLICT (key, window_start) DO UPDATE SET hits = 1",
    )
    .bind(format!("notify.push:device:{device}"))
    .execute(app.state().db().rw())
    .await
    .unwrap();
    follow(&app, &cy, &ana).await;
    assert_eq!(pushes(&app).len(), 1);
    // Dropped, not tried again.
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'notify.push'")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(jobs, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn registering_is_for_signed_in_accounts_and_enabled_providers(pool: PgPool) {
    let app = app_with(&pool, |config| {
        config.sections.insert(
            "push".into(),
            json!({ "transport": "capture", "providers": ["apns"] }),
        );
    })
    .await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    // Discovery says what registration takes.
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await.body;
    assert_eq!(
        discovery["push"],
        json!({ "providers": ["apns"], "vapid_public_key": null })
    );

    let guest = app
        .post(
            DEVICES,
            &Auth::None,
            json!({ "provider": "apns", "token": APNS_TOKEN }),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    for (body, field) in [
        (json!({ "provider": "fcm", "token": "abc" }), "provider"),
        (json!({ "provider": "apns", "token": "not hex" }), "token"),
        (json!({ "provider": "apns", "token": "abc" }), "token"),
        (
            json!({ "provider": "apns", "token": APNS_TOKEN, "app": "com/example" }),
            "app",
        ),
        (
            json!({ "provider": "apns", "token": APNS_TOKEN, "locale": "not a locale!" }),
            "locale",
        ),
    ] {
        let reply = app.post(DEVICES, &ana.auth, body.clone()).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(reply.body["errors"][0]["field"], field, "{}", reply.body);
    }
    assert_eq!(device_count(&app).await, 0);

    let device = register_apns(&app, &ana).await;
    let uri = format!("{DEVICES}/{device}");
    assert_eq!(
        app.delete(&uri, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Another account's device is not found.
    let reply = app.delete(&uri, &bob.auth).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(device_count(&app).await, 1);
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(device_count(&app).await, 0);
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NOT_FOUND
    );
}

/// A browser's subscription to `endpoint`, with a key on the curve.
fn subscription(endpoint: &str) -> String {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey};
    let key = PrivateKey::generate(&ECDH_P256).unwrap();
    subscription_with(endpoint, key.compute_public_key().unwrap().as_ref())
}

fn subscription_with(endpoint: &str, p256dh: &[u8]) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    json!({ "endpoint": endpoint, "keys": { "p256dh": b64.encode(p256dh), "auth": b64.encode([9_u8; 16]) } })
        .to_string()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_follow_is_pushed_to_onesignal_and_web_push_devices(pool: PgPool) {
    let app = app_with(&pool, |config| {
        config.sections.insert(
            "push".into(),
            json!({
                "transport": "capture",
                "providers": ["onesignal", "webpush"],
                // A push service on this machine, for the test.
                "webpush_hosts": ["localhost"],
                "webpush_allow_private_networks": true,
            }),
        );
    })
    .await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let endpoint = "https://localhost/push/abc";
    register(
        &app,
        &ana,
        json!({ "provider": "webpush", "token": subscription(endpoint) }),
    )
    .await;
    register(
        &app,
        &ana,
        json!({ "provider": "onesignal", "token": "8f3e1d2c-4b5a-4c6d-8e7f-901a2b3c4d5e" }),
    )
    .await;
    follow(&app, &bob, &ana).await;
    let sent = pushes(&app);
    assert_eq!(sent.len(), 2, "{sent:?}");
    let mut providers: Vec<&str> = sent.iter().map(|p| p.provider.as_str()).collect();
    providers.sort_unstable();
    assert_eq!(providers, ["onesignal", "webpush"]);
    for push in &sent {
        assert_eq!(push.message.body, "bob started following you");
    }
    // The same subscription written another way is the same device.
    let again = subscription("https://LOCALHOST:443/push/abc");
    let token: Value = serde_json::from_str(&again).unwrap();
    let mut token = token;
    token["keys"] = serde_json::from_str::<Value>(
        &sent
            .iter()
            .find(|p| p.provider.as_str() == "webpush")
            .unwrap()
            .token,
    )
    .unwrap()["keys"]
        .clone();
    let first: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM push_devices WHERE provider = 'webpush'")
            .fetch_all(app.state().db().rw())
            .await
            .unwrap();
    let id = register(
        &app,
        &ana,
        json!({ "provider": "webpush", "token": token.to_string() }),
    )
    .await;
    assert_eq!(first, [id["id"].as_str().unwrap().parse::<i64>().unwrap()]);
    // The subscription is kept the one way, whatever order it came in.
    let webpush = sent
        .iter()
        .find(|p| p.provider.as_str() == "webpush")
        .unwrap();
    let kept: Value = serde_json::from_str(&webpush.token).unwrap();
    assert_eq!(kept["endpoint"], endpoint);
    assert!(kept.get("expirationTime").is_none());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_must_point_to_an_allowed_public_push_service(pool: PgPool) {
    let app = app_with(&pool, |config| {
        let mut hosts: Vec<Value> = [
            "fcm.googleapis.com",
            "updates.push.services.mozilla.com",
            "*.push.apple.com",
            "*.notify.windows.com",
        ]
        .into_iter()
        .map(Value::from)
        .collect();
        // Allowed by name, but on this machine: still refused, since
        // private networks are not allowed (the default).
        hosts.push("localhost".into());
        // Allowed, but no such name: maybe in a moment.
        hosts.push("no-such-push-service.invalid".into());
        config.sections.insert(
            "push".into(),
            json!({ "transport": "capture", "providers": ["webpush", "onesignal"], "webpush_hosts": hosts }),
        );
    })
    .await;
    let ana = app.member("ana").await;
    for (token, code) in [
        (subscription("https://push.example.net/abc"), "endpoint_not_allowed"),
        (subscription("https://localhost/abc"), "endpoint_not_allowed"),
        (subscription("http://fcm.googleapis.com/fcm/send/abc"), "endpoint_not_allowed"),
        (subscription("https://fcm.googleapis.com:8443/fcm/send/abc"), "endpoint_not_allowed"),
        (
            subscription(&format!("https://fcm.googleapis.com/{}", "a".repeat(2048))),
            "invalid_token",
        ),
        (
            json!({ "endpoint": "https://fcm.googleapis.com/x", "keys": { "p256dh": "AAAA", "auth": "AAAA" } }).to_string(),
            "invalid_token",
        ),
        ("not json".to_owned(), "invalid_token"),
        // 65 bytes that start as a point does, but aren't one on the curve.
        (
            subscription_with("https://fcm.googleapis.com/fcm/send/abc", &{
                let mut point = vec![4_u8];
                point.extend([7_u8; 64]);
                point
            }),
            "invalid_token",
        ),
        // A host written with its final dot: one way to write each host.
        (
            subscription("https://fcm.googleapis.com./fcm/send/abc"),
            "endpoint_not_allowed",
        ),
    ] {
        let reply = app
            .post(DEVICES, &ana.auth, json!({ "provider": "webpush", "token": token }))
            .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{token}");
        assert_eq!(reply.body["errors"][0]["field"], "token");
        assert_eq!(reply.body["errors"][0]["code"], code, "{token}");
    }
    // A name that doesn't resolve now isn't the token's fault: try again.
    let reply = app
        .post(
            DEVICES,
            &ana.auth,
            json!({ "provider": "webpush", "token": subscription("https://no-such-push-service.invalid/abc") }),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        reply.body
    );
    assert_eq!(reply.code(), Some("push_service_unreachable"));
    // A OneSignal subscription id is a UUID.
    let reply = app
        .post(
            DEVICES,
            &ana.auth,
            json!({ "provider": "onesignal", "token": "not-a-uuid" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(device_count(&app).await, 0);
}
