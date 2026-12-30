//! Studio's feature switches (the `feature_switches` settings), held to
//! across the modules: what is off is refused with `feature_off` wherever
//! it's written and isn't offered, while reading what exists, taking back
//! one's own and moderating go on.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use una_testkit::{Auth, Member, TestApp};

fn picture() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

async fn switch(app: &TestApp, value: Value) {
    app.state()
        .settings()
        .update_json(app.state().db(), "feature_switches", value)
        .await
        .unwrap();
}

async fn done(
    app: &TestApp,
    method: Method,
    uri: &str,
    who: &Member,
    body: Option<Value>,
) -> Value {
    let reply = app.call(method, uri, &who.auth, body).await;
    assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    reply.body
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

/// Bob's things for Ana to act on, and hers on them, made while
/// everything was on.
struct Made {
    /// Bob's post of each kind that takes comments, reactions and reports,
    /// the first with Ana's marks and comment on it.
    items: Vec<String>,
    /// Bob's feed post, with a poll.
    feed: String,
    poll: String,
    option: String,
    /// Ana's comment on the first item.
    comment: String,
    /// Bob's message to Ana, with her reaction on it.
    message: String,
}

async fn make(app: &TestApp, ana: &Member, bob: &Member) -> Made {
    let mut items = Vec::new();
    for (uri, body) in [
        (
            "/api/v1/posts",
            json!({ "title": "A post", "body_html": "<p>Words</p>" }),
        ),
        (
            "/api/v1/discussions",
            json!({ "title": "A discussion", "body_html": "<p>Words</p>" }),
        ),
    ] {
        items.push(id(&done(app, Method::POST, uri, bob, Some(body)).await));
    }
    let feed = done(
        app,
        Method::POST,
        "/api/v1/feed-posts",
        bob,
        Some(json!({ "text": "Where?", "poll": { "question": "Where?", "options": ["Here", "There"] } })),
    )
    .await;
    let feed = id(&feed["object"]);
    let poll: (i64, i64) = sqlx::query_as(
        "SELECT p.id, (SELECT min(o.id) FROM poll_options o WHERE o.poll_id = p.id) FROM polls p",
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    let on = format!("/api/v1/content/{}", items[0]);
    let said = json!({ "body": "Ana was here" });
    let comment = id(&done(
        app,
        Method::POST,
        &format!("{on}/comments"),
        ana,
        Some(said),
    )
    .await);
    let like = json!({ "kind": "like" });
    done(app, Method::PUT, &format!("{on}/reaction"), ana, Some(like)).await;
    let up = json!({ "value": 1 });
    done(app, Method::PUT, &format!("{on}/vote"), ana, Some(up)).await;
    let talk = done(
        app,
        Method::POST,
        "/api/v1/conversations",
        bob,
        Some(json!({ "member_ids": [ana.profile_id], "text": "Hello Ana" })),
    )
    .await;
    let messages = format!("/api/v1/conversations/{}/messages", id(&talk));
    let message = id(&done(app, Method::GET, &messages, ana, None).await["items"][0]);
    let heart = format!("/api/v1/messages/{message}/reactions/%E2%9D%A4%EF%B8%8F");
    done(app, Method::PUT, &heart, ana, None).await;
    Made {
        items,
        feed,
        poll: poll.0.to_string(),
        option: poll.1.to_string(),
        comment,
        message,
    }
}

/// Every write a switch stops, by the switch.
fn writes(made: &Made, bob: &Member) -> Vec<(&'static str, Method, String, Value)> {
    let mut all = Vec::new();
    for item in made.items.iter().chain([&made.feed]) {
        let on = format!("/api/v1/content/{item}");
        all.extend([
            (
                "comments_enabled",
                Method::POST,
                format!("{on}/comments"),
                json!({ "body": "More" }),
            ),
            (
                "reactions_enabled",
                Method::PUT,
                format!("{on}/reaction"),
                json!({ "kind": "love" }),
            ),
            (
                "reactions_enabled",
                Method::PUT,
                format!("{on}/vote"),
                json!({ "value": -1 }),
            ),
            (
                "reports_enabled",
                Method::POST,
                format!("{on}/report"),
                json!({ "reason": "spam" }),
            ),
        ]);
    }
    let reply = json!({ "body": "A reply", "parent_id": made.comment });
    let first = &made.items[0];
    let comment = &made.comment;
    let subject =
        |kind: &str, id: &str| json!({ "subject_type": kind, "subject_id": id, "reason": "spam" });
    all.extend([
        (
            "comments_enabled",
            Method::POST,
            format!("/api/v1/content/{first}/comments"),
            reply,
        ),
        (
            "comments_enabled",
            Method::PATCH,
            format!("/api/v1/comments/{comment}"),
            json!({ "body": "Other words" }),
        ),
        (
            "reactions_enabled",
            Method::PUT,
            format!("/api/v1/content/{comment}/reaction"),
            json!({ "kind": "love" }),
        ),
        (
            "reactions_enabled",
            Method::PUT,
            format!("/api/v1/polls/{}/vote", made.poll),
            json!({ "option_id": made.option }),
        ),
        (
            "reactions_enabled",
            Method::PUT,
            format!("/api/v1/messages/{}/reactions/%F0%9F%91%8D", made.message),
            Value::Null,
        ),
        (
            "reports_enabled",
            Method::POST,
            "/api/v1/reports".into(),
            subject("profile", &bob.profile_id.to_string()),
        ),
        (
            "reports_enabled",
            Method::POST,
            "/api/v1/reports".into(),
            subject("message", &made.message),
        ),
    ]);
    all
}

const SWITCHES: [&str; 4] = [
    "comments_enabled",
    "reactions_enabled",
    "uploads_enabled",
    "reports_enabled",
];

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_is_switched_off_is_refused_wherever_it_is_written(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    // No bypass for the staff: off is off.
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    let made = make(&app, &ana, &bob).await;

    for off in SWITCHES {
        switch(&app, json!({ off: false })).await;
        for (of, method, uri, body) in writes(&made, &bob) {
            // Only Ana has the comment to edit and the message to report;
            // the rest an admin may do too.
            let hers = method == Method::PATCH || body["subject_type"] == "message";
            let people: &[&Member] = if hers { &[&ana] } else { &[&ana, &boss] };
            for who in people.iter().filter(|_| of == off) {
                let body = Some(body.clone()).filter(|b| !b.is_null());
                let reply = app.call(method.clone(), &uri, &who.auth, body).await;
                assert_eq!(
                    reply.status,
                    StatusCode::FORBIDDEN,
                    "{off} {method} {uri}: {}",
                    reply.body
                );
                assert_eq!(reply.code(), Some("feature_off"), "{off} {method} {uri}");
            }
        }
        for who in [&ana, &boss] {
            let sent = app.upload(&who.auth, "a.png", &picture()).await;
            if off == "uploads_enabled" {
                assert_eq!(sent.status, StatusCode::FORBIDDEN, "{}", sent.body);
                assert_eq!(sent.code(), Some("feature_off"));
            } else {
                assert_eq!(sent.status, StatusCode::CREATED, "{off}: {}", sent.body);
            }
        }
    }

    // A refusal spends nothing of a quota.
    let spent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM permission_usage WHERE permission = 'social.report'",
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(spent, 0);

    // Each stopped only its own: with everything on again, every one goes through.
    switch(&app, json!({})).await;
    for (_, method, uri, body) in writes(&made, &bob) {
        done(
            &app,
            method,
            &uri,
            &ana,
            Some(body).filter(|b| !b.is_null()),
        )
        .await;
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_is_switched_off_is_not_offered_and_what_exists_stays(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let mod_ = app.member("moe").await;
    app.grant(&mod_, "moderator").await;
    let made = make(&app, &ana, &bob).await;
    let on = format!("/api/v1/content/{}", made.items[0]);
    let report = json!({ "reason": "spam" });
    done(
        &app,
        Method::POST,
        &format!("{on}/report"),
        &ana,
        Some(report),
    )
    .await;

    let permissions = [
        "media.upload",
        "messages.react",
        "social.comment",
        "social.react",
        "social.report",
    ];
    let held = |me: Value| -> Vec<bool> {
        let all: Vec<&str> = me["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        permissions.iter().map(|p| all.contains(p)).collect()
    };
    assert_eq!(
        held(done(&app, Method::GET, "/api/v1/me", &ana, None).await),
        [true; 5]
    );
    let post = format!("/api/v1/posts/{}", made.items[0]);
    let before = done(&app, Method::GET, &post, &ana, None).await;
    assert_eq!(before["viewer"]["can_react"], true);
    assert_eq!(before["viewer"]["can_comment"], true);

    let all_off: serde_json::Map<String, Value> = SWITCHES
        .iter()
        .map(|s| ((*s).into(), json!(false)))
        .collect();
    switch(&app, Value::Object(all_off)).await;

    // Said to every client.
    let said = app
        .get("/api/v1/configuration/client", &Auth::None)
        .await
        .body;
    for s in SWITCHES {
        assert_eq!(said["features"][s], false, "{s}");
    }
    // Not offered: not among what the account may do, nor on an item, nor on a comment.
    assert_eq!(
        held(done(&app, Method::GET, "/api/v1/me", &ana, None).await),
        [false; 5]
    );
    let after = done(&app, Method::GET, &post, &ana, None).await;
    assert_eq!(after["viewer"]["can_react"], false);
    assert_eq!(after["viewer"]["can_comment"], false);

    // What exists is read, by members and guests.
    let summary = app.get(&format!("{on}/social"), &Auth::None).await;
    assert_eq!(summary.body["stats"]["reaction_counts"]["like"], 1);
    assert_eq!(summary.body["stats"]["score_up"], 1);
    let comments = done(&app, Method::GET, &format!("{on}/comments"), &ana, None).await;
    let comment = &comments["items"][0];
    assert_eq!(comment["body"], "Ana was here");
    assert_eq!(comment["viewer"]["can_edit"], false);
    assert_eq!(comment["viewer"]["can_delete"], true);

    // Saving for oneself and a link's preview aren't reactions.
    done(&app, Method::PUT, &format!("{on}/favorite"), &ana, None).await;
    let link = app
        .post(
            "/api/v1/link-previews",
            &ana.auth,
            json!({ "url": "not a link" }),
        )
        .await;
    assert_eq!(
        link.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        link.body
    );

    // One's own goes when its author says.
    done(&app, Method::DELETE, &format!("{on}/reaction"), &ana, None).await;
    done(&app, Method::DELETE, &format!("{on}/vote"), &ana, None).await;
    let heart = format!(
        "/api/v1/messages/{}/reactions/%E2%9D%A4%EF%B8%8F",
        made.message
    );
    done(&app, Method::DELETE, &heart, &ana, None).await;
    done(
        &app,
        Method::DELETE,
        &format!("/api/v1/comments/{}", made.comment),
        &ana,
        None,
    )
    .await;

    // Moderators still read the queue and act on what was reported.
    let queue = done(&app, Method::GET, "/api/v1/moderation/reports", &mod_, None).await;
    let resolve = format!(
        "/api/v1/moderation/reports/{}/resolve",
        id(&queue["items"][0])
    );
    done(
        &app,
        Method::POST,
        &resolve,
        &mod_,
        Some(json!({ "action": "delete" })),
    )
    .await;
    let gone = app.get(&post, &bob.auth).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND, "{}", gone.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_published_invite_only_is_what_sign_up_asks_for(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let published = async || {
        let said = app
            .get("/api/v1/configuration/client", &Auth::None)
            .await
            .body;
        said["features"]["invite_only_signup"].clone()
    };
    let sign_up = async |name: &str| {
        let body = json!({ "email": format!("{name}@example.com"), "password": "a long passphrase", "display_name": name, "client": "native" });
        app.post("/api/v1/auth/register", &Auth::None, body).await
    };
    assert_eq!(published().await, false);
    let open = sign_up("ona").await;
    assert!(open.status.is_success(), "{}", open.body);

    app.state()
        .settings()
        .update_json(app.state().db(), "invites", json!({ "invite_only": true }))
        .await
        .unwrap();
    assert_eq!(published().await, true);
    let closed = sign_up("pia").await;
    assert_eq!(closed.code(), Some("invite_required"), "{}", closed.body);
}

/// A site that had turned the old switch on, as its database is when the
/// server starts after the upgrade: sign-up is open, clients are told so,
/// and what Studio reads of the group and sends back is taken.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_old_invite_only_switch_is_ignored_and_not_read_back(pool: PgPool) {
    sqlx::query(
        r#"INSERT INTO settings (key, value) VALUES ('feature_switches',
               '{"invite_only_signup": true, "member_agents_enabled": true, "comments_enabled": false}'),
           ('studio', '{"require_two_factor": false}')"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let said = app
        .get("/api/v1/configuration/client", &Auth::None)
        .await
        .body;
    assert_eq!(said["features"]["invite_only_signup"], false);
    assert_eq!(said["features"]["comments_enabled"], false);
    let sign_up = json!({ "email": "ona@example.com", "password": "a long passphrase", "display_name": "Ona", "client": "native" });
    let joined = app
        .post("/api/v1/auth/register", &Auth::None, sign_up)
        .await;
    assert!(joined.status.is_success(), "{}", joined.body);

    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let groups = done(&app, Method::GET, "/api/v1/admin/settings", &boss, None).await;
    let group = groups
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["key"] == "feature_switches")
        .unwrap();
    let now = json!({ "comments_enabled": false, "reactions_enabled": true, "uploads_enabled": true, "reports_enabled": true });
    assert_eq!(group["value"], now);
    let same = Some(group["value"].clone());
    let uri = "/api/v1/admin/settings/feature_switches";
    done(&app, Method::PUT, uri, &boss, same).await;
}

/// What open clients were told by a broadcast since the last call: the
/// data of each `config.changed`.
async fn told(listener: &mut PgListener, pool: &PgPool) -> Vec<Value> {
    sqlx::query("SELECT pg_notify('told', '')")
        .execute(pool)
        .await
        .unwrap();
    let mut told = Vec::new();
    loop {
        let heard = listener.recv().await.unwrap();
        if heard.channel() == "told" {
            return told;
        }
        let sent: Value = serde_json::from_str(heard.payload()).unwrap();
        if sent["type"] == "config.changed" {
            assert_eq!(sent["broadcast"], true, "{sent}");
            told.push(sent["data"].clone());
        }
    }
}

/// Saved on its own, outside a revision, a switch reaches the clients that
/// are open as one published in a revision does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_saved_outside_a_revision_is_told_to_open_clients(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let studio = una_admin::StudioSettings {
        require_two_factor: false,
        ..Default::default()
    };
    let state = app.state();
    state.settings().update(state.db(), studio).await.unwrap();
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let mut listener = PgListener::connect_with(&pool).await.unwrap();
    listener.listen_all(["una_realtime", "told"]).await.unwrap();

    let uri = "/api/v1/admin/settings/feature_switches";
    let off = json!({ "reactions_enabled": false });
    done(&app, Method::PUT, uri, &boss, Some(off)).await;
    // No revision: the phone apps skip one they already have.
    assert_eq!(told(&mut listener, &pool).await, [json!({})]);

    let module = "/api/v1/admin/modules/albums";
    let toggle = Some(json!({ "enabled": false }));
    done(&app, Method::PUT, module, &boss, toggle).await;
    assert_eq!(told(&mut listener, &pool).await, [json!({})]);

    // What a role may do is in `/me` too.
    let grant = "/api/v1/admin/roles/member/permissions/social.react";
    let without = Some(json!({ "allowed": false }));
    done(&app, Method::PUT, grant, &boss, without).await;
    assert_eq!(told(&mut listener, &pool).await, [json!({})]);
    done(&app, Method::DELETE, grant, &boss, None).await;
    assert_eq!(told(&mut listener, &pool).await, [json!({})]);

    // So is what a Studio role may do; its title isn't.
    let editor = json!({ "key": "editor", "title": "Editor", "permissions": [] });
    done(
        &app,
        Method::POST,
        "/api/v1/admin/studio/roles",
        &boss,
        Some(editor),
    )
    .await;
    let role = "/api/v1/admin/studio/roles/editor";
    done(
        &app,
        Method::PATCH,
        role,
        &boss,
        Some(json!({ "title": "Editors" })),
    )
    .await;
    assert_eq!(told(&mut listener, &pool).await, [] as [Value; 0]);
    let content = Some(json!({ "permissions": ["studio.content"] }));
    done(&app, Method::PATCH, role, &boss, content).await;
    assert_eq!(told(&mut listener, &pool).await, [json!({})]);

    // Nothing for what is refused.
    let wrong = json!({ "reactions_enabled": "no" });
    let refused = app.call(Method::PUT, uri, &boss.auth, Some(wrong)).await;
    assert!(refused.status.is_client_error(), "{}", refused.body);
    let member = app.member("ana").await;
    app.call(Method::PUT, uri, &member.auth, Some(json!({})))
        .await
        .assert_status(StatusCode::FORBIDDEN);
    assert_eq!(told(&mut listener, &pool).await, [] as [Value; 0]);
}
