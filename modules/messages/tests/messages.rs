#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use futures::StreamExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_util::sync::CancellationToken;
use una_core::Id;
use una_kernel::Roles;
use una_messages::MessagesSettings;
use una_testkit::{Auth, Member, Reply, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_messages::MessagesModule),
        ],
    )
    .await
}

async fn start(app: &TestApp, who: &Member, with: &[&Member], extra: Value) -> Reply {
    let mut body = json!({ "member_ids": with.iter().map(|m| m.profile_id).collect::<Vec<_>>() });
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        body.extend(extra.clone());
    }
    app.post("/api/v1/conversations", &who.auth, body).await
}

/// A new conversation's id.
async fn conversation(app: &TestApp, who: &Member, with: &[&Member]) -> String {
    let reply = start(app, who, with, json!({})).await;
    assert!(reply.status.is_success(), "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn send(app: &TestApp, who: &Member, conversation: &str, body: Value) -> Reply {
    app.post(
        &format!("/api/v1/conversations/{conversation}/messages"),
        &who.auth,
        body,
    )
    .await
}

/// Sends `text` and returns the message's id.
async fn say(app: &TestApp, who: &Member, conversation: &str, text: &str) -> String {
    let reply = send(app, who, conversation, json!({ "text": text })).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn list(app: &TestApp, who: &Member, query: &str) -> Vec<Value> {
    let reply = app
        .get(&format!("/api/v1/conversations{query}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"].as_array().unwrap().clone()
}

fn ids(items: &[Value]) -> Vec<&str> {
    items.iter().map(|c| c["id"].as_str().unwrap()).collect()
}

async fn messages(app: &TestApp, who: &Member, conversation: &str) -> Reply {
    app.get(
        &format!("/api/v1/conversations/{conversation}/messages"),
        &who.auth,
    )
    .await
}

async fn get(app: &TestApp, who: &Member, conversation: &str) -> Reply {
    app.get(&format!("/api/v1/conversations/{conversation}"), &who.auth)
        .await
}

async fn unread_count(app: &TestApp, who: &Member) -> i64 {
    let reply = app.get("/api/v1/me/messages/unread-count", &who.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["unread"].as_i64().unwrap()
}

async fn block(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

fn jpeg(shade: u8) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(8, 6, image::Rgb([shade, 90, 40]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

async fn upload(app: &TestApp, who: &Member, shade: u8) -> String {
    let reply = app.upload(&who.auth, "photo.jpg", &jpeg(shade)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Realtime messages as they're sent, read straight from Postgres.
struct Hints(PgListener);

impl Hints {
    async fn new(pool: &PgPool) -> Self {
        let mut listener = PgListener::connect_with(pool).await.unwrap();
        listener.listen("una_realtime").await.unwrap();
        Self(listener)
    }

    /// Everything sent since the last call.
    async fn take(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        while let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(300), self.0.recv()).await
        {
            out.push(serde_json::from_str(n.payload()).unwrap());
        }
        out
    }
}

/// The data of each hint of `kind` addressed to `who`.
fn to(hints: &[Value], who: &Member, kind: &str) -> Vec<Value> {
    let id = who.profile_id.to_string();
    hints
        .iter()
        .filter(|h| h["type"] == kind)
        .filter(|h| {
            h["profile"].as_str() == Some(&id)
                || h["profiles"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|p| p.as_str() == Some(&id)))
        })
        .map(|h| h["data"].clone())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn direct_conversations_are_one_per_pair(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);

    let first = start(&app, &ana, &[&bob], json!({ "title": "ignored" })).await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    let id = first.body["id"].as_str().unwrap().to_owned();
    assert_eq!(first.body["kind"], "direct");
    assert_eq!(first.body["title"], Value::Null);
    assert_eq!(first.body["member_count"], 2);
    // The viewer comes last.
    let members: Vec<&str> = first.body["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        members,
        [bob.profile_id.to_string(), ana.profile_id.to_string()]
    );
    assert_eq!(first.body["viewer"]["role"], "member");
    assert_eq!(first.body["last_message"], Value::Null);
    assert!(
        first.body["version"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
    );

    // Either of the two gets the same one back.
    let again = start(&app, &bob, &[&ana], json!({ "text": "Hi again" })).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["id"], id.as_str());
    assert_eq!(again.body["last_message"]["text"], "Hi again");

    // Hidden, then started again: it's back, with its messages.
    let hidden = app
        .delete(&format!("/api/v1/conversations/{id}"), &ana.auth)
        .await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.delete(&format!("/api/v1/conversations/{id}"), &ana.auth)
            .await
            .status,
        StatusCode::NO_CONTENT,
        "hiding again changes nothing"
    );
    assert!(list(&app, &ana, "").await.is_empty());
    assert_eq!(ids(&list(&app, &bob, "").await), [id.as_str()]);
    let back = start(&app, &ana, &[&bob], json!({})).await;
    assert_eq!(back.status, StatusCode::OK);
    assert_eq!(back.body["id"], id.as_str());
    assert_eq!(ids(&list(&app, &ana, "").await), [id.as_str()]);
    assert_eq!(
        messages(&app, &ana, &id).await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn starting_checks_who_is_in_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let empty = app
        .post(
            "/api/v1/conversations",
            &ana.auth,
            json!({ "member_ids": [] }),
        )
        .await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let me = start(&app, &ana, &[&ana], json!({})).await;
    assert_eq!(me.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(me.body["errors"][0]["code"], "self");
    let nobody = app
        .post(
            "/api/v1/conversations",
            &ana.auth,
            json!({ "member_ids": [Id::from_raw(42)] }),
        )
        .await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(dan.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        start(&app, &ana, &[&dan], json!({})).await.status,
        StatusCode::NOT_FOUND
    );

    // Groups: the viewer owns it, and the member limit applies.
    app.state()
        .settings()
        .update(
            app.state().db(),
            MessagesSettings {
                max_members: 3,
                ..MessagesSettings::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let eve = app.member("eve").await;
    let too_many = start(&app, &ana, &[&bob, &cyd, &eve], json!({})).await;
    assert_eq!(too_many.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(too_many.body["errors"][0]["code"], "too_many");

    let group = start(&app, &ana, &[&bob, &cyd], json!({ "title": "  Trip  " })).await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    assert_eq!(group.body["kind"], "group");
    assert_eq!(group.body["title"], "Trip");
    assert_eq!(group.body["viewer"]["role"], "owner");
    assert_eq!(group.body["member_count"], 3);
    assert_eq!(
        group.body["members"][2]["id"],
        ana.profile_id.to_string().as_str()
    );
    let id = group.body["id"].as_str().unwrap();
    let path = format!("/api/v1/conversations/{id}/members");

    let full = app
        .post(&path, &ana.auth, json!({ "profile_ids": [eve.profile_id] }))
        .await;
    assert_eq!(full.status, StatusCode::UNPROCESSABLE_ENTITY);
    let not_owner = app
        .post(&path, &bob.auth, json!({ "profile_ids": [eve.profile_id] }))
        .await;
    assert_eq!(not_owner.status, StatusCode::FORBIDDEN);
    assert_eq!(not_owner.code(), Some("not_conversation_owner"));
    let rename = app
        .patch(
            &format!("/api/v1/conversations/{id}"),
            &bob.auth,
            json!({ "title": "Mine" }),
        )
        .await;
    assert_eq!(rename.status, StatusCode::FORBIDDEN);
    // Muting and starring are anyone's own.
    let starred = app
        .patch(
            &format!("/api/v1/conversations/{id}"),
            &bob.auth,
            json!({ "starred": true, "muted": true }),
        )
        .await;
    assert_eq!(starred.status, StatusCode::OK, "{}", starred.body);
    assert_eq!(starred.body["viewer"]["starred"], true);
    assert_eq!(starred.body["viewer"]["muted"], true);
    assert_eq!(ids(&list(&app, &bob, "?filter=starred").await), [id]);
    assert!(list(&app, &ana, "?filter=starred").await.is_empty());

    // Room once someone leaves.
    let removed = app
        .delete(&format!("{path}/{}", cyd.profile_id), &ana.auth)
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let added = app
        .post(&path, &ana.auth, json!({ "profile_ids": [eve.profile_id] }))
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    assert_eq!(added.body["member_count"], 3);
    let renamed = app
        .patch(
            &format!("/api/v1/conversations/{id}"),
            &ana.auth,
            json!({ "title": null }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK);
    assert_eq!(renamed.body["title"], Value::Null);
    // Direct conversations have no title or members to change.
    let direct = conversation(&app, &ana, &[&bob]).await;
    let titled = app
        .patch(
            &format!("/api/v1/conversations/{direct}"),
            &ana.auth,
            json!({ "title": "x" }),
        )
        .await;
    assert_eq!(titled.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_stop_starting_and_sending(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = conversation(&app, &ana, &[&bob]).await;
    say(&app, &ana, &id, "Hello").await;

    block(&app, &bob, &ana).await;
    // Bob, who blocks, is told so; ana is answered as by a profile that
    // doesn't take her messages.
    for (who, whom, code) in [(&ana, &bob, "contact_restricted"), (&bob, &ana, "blocked")] {
        let sent = send(&app, who, &id, json!({ "text": "Still there?" })).await;
        assert_eq!(sent.status, StatusCode::FORBIDDEN);
        assert_eq!(sent.code(), Some(code));
        let started = start(&app, who, &[whom], json!({})).await;
        assert_eq!(started.status, StatusCode::FORBIDDEN);
        assert_eq!(started.code(), Some(code));
        // Nor into a group.
        let group = start(&app, who, &[whom, &cyd], json!({})).await;
        assert_eq!(group.status, StatusCode::FORBIDDEN);
    }
    // A group without them is fine, but they can't be added to it.
    let group = conversation(&app, &ana, &[&cyd, &app.member("dan").await]).await;
    let add = app
        .post(
            &format!("/api/v1/conversations/{group}/members"),
            &ana.auth,
            json!({ "profile_ids": [bob.profile_id] }),
        )
        .await;
    assert_eq!(add.status, StatusCode::FORBIDDEN);
    // What was said is still there.
    assert_eq!(messages(&app, &ana, &id).await.status, StatusCode::OK);

    let unblocked = app
        .delete(
            &format!("/api/v1/profiles/{}/block", ana.profile_id),
            &bob.auth,
        )
        .await;
    assert!(unblocked.status.is_success());
    say(&app, &ana, &id, "Back").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_members_read_and_write_except_moderators_read(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Just us").await;

    assert_eq!(get(&app, &cyd, &id).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        messages(&app, &cyd, &id).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, &cyd, &id, json!({ "text": "Me too" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    for (path, body) in [
        (
            format!("/api/v1/conversations/{id}/read"),
            json!({ "message_id": message }),
        ),
        (format!("/api/v1/conversations/{id}/typing"), json!({})),
    ] {
        assert_eq!(
            app.post(&path, &cyd.auth, body).await.status,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        app.patch(
            &format!("/api/v1/messages/{message}"),
            &cyd.auth,
            json!({ "text": "x" })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.delete(&format!("/api/v1/messages/{message}"), &cyd.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get("/api/v1/conversations", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );

    // A moderator holds nothing here by default: `messages.moderate` is
    // sensitive, a site's grant, and opened with a reason (A5).
    app.grant(&cyd, "moderator").await;
    assert_eq!(
        messages(&app, &cyd, &id).await.status,
        StatusCode::NOT_FOUND
    );
    allow_reading(&app).await;
    assert_eq!(
        messages(&app, &cyd, &id).await.status,
        StatusCode::NOT_FOUND,
        "holding it opens nothing"
    );
    elevate(&app, &cyd).await;
    let read = messages(&app, &cyd, &id).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.body["items"][0]["text"], "Just us");
    assert_eq!(read.body["items"][0]["viewer"]["can_delete"], false);
    // Reading isn't joining.
    assert_eq!(get(&app, &cyd, &id).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        send(&app, &cyd, &id, json!({ "text": "Staff here" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        messages(&app, &cyd, &Id::from_raw(7).to_string())
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

/// A site's grant of the sensitive `messages.moderate` to moderators.
async fn allow_reading(app: &TestApp) {
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "moderator",
            "messages.moderate",
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
}

const REASON: &str = "Abuse report 77 quotes this conversation";

/// Opens `messages.moderate` on the member's session with [`REASON`].
async fn elevate(app: &TestApp, who: &Member) -> String {
    app.confirm(who).await;
    let reply = app
        .post(
            "/api/v1/me/elevations",
            &who.auth,
            json!({ "permission": "messages.moderate", "reason": REASON }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// The reads audited: (reader's account, subject profile, conversation,
/// messages, reason), by subject.
async fn staff_reads(pool: &PgPool) -> Vec<(i64, i64, i64, Value, String)> {
    sqlx::query_as(
        "SELECT account_id, subject_profile_id, subject_item_id, details->'messages', details->>'reason'
         FROM admin_audit WHERE action = 'elevation.read' ORDER BY id, subject_profile_id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_read_a_conversation_only_under_an_elevation_each_read_audited(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Just us").await;
    let one = format!("/api/v1/messages/{message}");
    app.grant(&cyd, "moderator").await;
    allow_reading(&app).await;
    assert_eq!(app.get(&one, &cyd.auth).await.status, StatusCode::NOT_FOUND);
    assert!(staff_reads(&pool).await.is_empty());

    let elevation = elevate(&app, &cyd).await;
    let read = app.get(&one, &cyd.auth).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.body["text"], "Just us");
    assert_eq!(messages(&app, &cyd, &id).await.status, StatusCode::OK);
    // One row for each member, so each finds it about themselves.
    let conversation: i64 = id.parse().unwrap();
    let message_id: i64 = message.parse().unwrap();
    let reads = staff_reads(&pool).await;
    let (a, b) = (ana.profile_id.get(), bob.profile_id.get());
    let me = cyd.account_id.get();
    let mut expected = vec![
        (me, a, conversation, json!([message]), REASON.to_owned()),
        (me, b, conversation, json!([message]), REASON.to_owned()),
    ];
    expected.extend(expected.clone());
    assert_eq!(reads, expected, "{message_id}");
    let about_bob: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE subject_account_id = $1 AND action = 'elevation.read'",
    )
    .bind(bob.account_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(about_bob, 2);

    // Reading isn't taking part: no reacting, saving or searching.
    for reply in [
        react(&app, &cyd, &message, "👍").await,
        app.put(
            &format!("/api/v1/messages/{message}/save"),
            &cyd.auth,
            json!({}),
        )
        .await,
        app.get(
            &format!("/api/v1/conversations/{id}/messages/search?q=just"),
            &cyd.auth,
        )
        .await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    }

    // Past its window it opens nothing.
    sqlx::query("UPDATE elevations SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(elevation.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(app.get(&one, &cyd.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        messages(&app, &cyd, &id).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(staff_reads(&pool).await.len(), 4);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_read_stays_recorded_when_serving_it_fails_after(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Just us").await;
    app.grant(&cyd, "moderator").await;
    allow_reading(&app).await;
    elevate(&app, &cyd).await;
    // The record is written before the message is read for serving; break
    // what comes after it.
    sqlx::query("ALTER TABLE message_media RENAME TO message_media_away")
        .execute(&pool)
        .await
        .unwrap();
    let failed = app
        .get(&format!("/api/v1/messages/{message}"), &cyd.auth)
        .await;
    assert_eq!(
        failed.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        failed.body
    );
    assert_eq!(
        staff_reads(&pool).await.len(),
        2,
        "the access was granted and is recorded"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn authors_edit_and_authors_or_owners_delete(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let direct = conversation(&app, &ana, &[&bob]).await;
    let mine = say(&app, &ana, &direct, "Helo").await;
    let path = format!("/api/v1/messages/{mine}");

    let theirs = app.patch(&path, &bob.auth, json!({ "text": "x" })).await;
    assert_eq!(theirs.status, StatusCode::FORBIDDEN);
    let empty = app.patch(&path, &ana.auth, json!({ "text": "  " })).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let edited = app
        .patch(&path, &ana.auth, json!({ "text": "Hello <b>you</b>" }))
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["body_html"], "Hello <b>you</b>");
    assert_eq!(edited.body["text"], "Hello you");
    assert!(edited.body["edited_at"].is_string());
    assert_eq!(edited.body["viewer"]["can_edit"], true);
    assert_eq!(
        get(&app, &bob, &direct).await.body["last_message"]["text"],
        "Hello you"
    );
    // In a direct conversation, only the author deletes.
    assert_eq!(
        app.delete(&path, &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );

    // A group's owner deletes anyone's.
    let group = conversation(&app, &ana, &[&bob, &cyd]).await;
    let bobs = say(&app, &bob, &group, "Spam").await;
    let anas = say(&app, &ana, &group, "Mine").await;
    assert_eq!(
        app.delete(&format!("/api/v1/messages/{anas}"), &bob.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let listed = messages(&app, &ana, &group).await;
    assert_eq!(listed.body["items"][1]["viewer"]["can_delete"], true);
    assert_eq!(listed.body["items"][1]["viewer"]["can_edit"], false);
    for _ in 0..2 {
        assert_eq!(
            app.delete(&format!("/api/v1/messages/{bobs}"), &ana.auth)
                .await
                .status,
            StatusCode::NO_CONTENT
        );
    }
    let listed = messages(&app, &bob, &group).await;
    let tombstone = &listed.body["items"][1];
    assert_eq!(tombstone["id"], bobs.as_str());
    assert_eq!(tombstone["deleted"], true);
    assert_eq!(tombstone["body_html"], "");
    assert_eq!(tombstone["text"], "");
    assert_eq!(tombstone["viewer"]["can_edit"], false);
    assert_eq!(tombstone["viewer"]["can_delete"], false);
    assert_eq!(
        app.patch(
            &format!("/api/v1/messages/{bobs}"),
            &bob.auth,
            json!({ "text": "Undo" })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Deleting the last message shows it as deleted.
    assert_eq!(
        app.delete(&format!("/api/v1/messages/{anas}"), &ana.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let shown = get(&app, &cyd, &group).await;
    assert_eq!(shown.body["last_message"]["deleted"], true);
    assert_eq!(shown.body["last_message"]["text"], "");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn replies_stay_in_their_conversation(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let one = conversation(&app, &ana, &[&bob]).await;
    let other = conversation(&app, &ana, &[&cyd]).await;
    let elsewhere = say(&app, &ana, &other, "Elsewhere").await;
    let here = say(&app, &bob, &one, "Question?").await;

    let wrong = send(
        &app,
        &ana,
        &one,
        json!({ "text": "Answer", "reply_to_id": elsewhere }),
    )
    .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(wrong.body["errors"][0]["field"], "reply_to_id");
    let reply = send(
        &app,
        &ana,
        &one,
        json!({ "text": "Answer", "reply_to_id": here }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(
        reply.body["reply_to"],
        json!({ "id": here, "author_id": bob.profile_id, "text": "Question?" })
    );
    let nothing = send(&app, &ana, &one, json!({ "text": " " })).await;
    assert_eq!(nothing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(nothing.body["errors"][0]["code"], "empty");
    let long = send(&app, &ana, &one, json!({ "text": "a".repeat(4_001) })).await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(long.body["errors"][0]["code"], "too_long");
    // Plain text keeps its lines; markup is sanitized.
    let lines = send(&app, &ana, &one, json!({ "text": "one\ntwo & three" })).await;
    assert_eq!(lines.body["body_html"], "<p>one<br>two &amp; three</p>");
    assert_eq!(lines.body["text"], "one\ntwo & three");
    let script = send(
        &app,
        &ana,
        &one,
        json!({ "text": "<p>hi</p><script>alert(1)</script>" }),
    )
    .await;
    assert_eq!(script.body["body_html"], "<p>hi</p>");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn read_markers_move_forward_and_count_unread(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let m1 = say(&app, &bob, &id, "one").await;
    let m2 = say(&app, &bob, &id, "two").await;
    let m3 = say(&app, &bob, &id, "three").await;
    // The author has read their own.
    assert_eq!(get(&app, &bob, &id).await.body["unread"], 0);
    assert_eq!(
        get(&app, &bob, &id).await.body["viewer"]["last_read_message_id"],
        m3.as_str()
    );
    assert_eq!(get(&app, &ana, &id).await.body["unread"], 3);
    assert_eq!(unread_count(&app, &ana).await, 1);
    assert_eq!(unread_count(&app, &bob).await, 0);
    assert_eq!(
        ids(&list(&app, &ana, "?filter=unread").await),
        [id.as_str()]
    );
    assert!(list(&app, &bob, "?filter=unread").await.is_empty());

    let read = |message: String| {
        let path = format!("/api/v1/conversations/{id}/read");
        let auth = ana.auth.clone();
        let app = &app;
        async move {
            app.post(&path, &auth, json!({ "message_id": message }))
                .await
                .status
        }
    };
    assert_eq!(read(m2.clone()).await, StatusCode::NO_CONTENT);
    assert_eq!(get(&app, &ana, &id).await.body["unread"], 1);
    assert_eq!(read(m1).await, StatusCode::NO_CONTENT);
    let after = get(&app, &ana, &id).await;
    assert_eq!(after.body["unread"], 1, "markers don't move back");
    assert_eq!(after.body["viewer"]["last_read_message_id"], m2.as_str());
    assert_eq!(read(m3).await, StatusCode::NO_CONTENT);
    assert_eq!(get(&app, &ana, &id).await.body["unread"], 0);
    assert_eq!(unread_count(&app, &ana).await, 0);
    assert!(list(&app, &ana, "?filter=unread").await.is_empty());
    // A message elsewhere isn't a marker here.
    let other = conversation(&app, &bob, &[&app.member("cyd").await]).await;
    let elsewhere = say(&app, &bob, &other, "elsewhere").await;
    assert_eq!(read(elsewhere).await, StatusCode::UNPROCESSABLE_ENTITY);

    // Unread counts stop at 99, and deleted messages don't count.
    for n in 0..101 {
        say(&app, &bob, &id, &format!("n{n}")).await;
    }
    assert_eq!(get(&app, &ana, &id).await.body["unread"], 99);
    let last = say(&app, &ana, &id, "Enough").await;
    assert_eq!(get(&app, &ana, &id).await.body["unread"], 0);
    let gone = say(&app, &bob, &id, "oops").await;
    assert_eq!(unread_count(&app, &ana).await, 1);
    app.delete(&format!("/api/v1/messages/{gone}"), &bob.auth)
        .await;
    assert_eq!(unread_count(&app, &ana).await, 0);
    let _ = last;

    // Newest first, a page at a time.
    let page = app
        .get(
            &format!("/api/v1/conversations/{id}/messages?limit=2"),
            &ana.auth,
        )
        .await;
    assert_eq!(page.body["items"][0]["id"], gone.as_str());
    let next = page.body["next_cursor"].as_str().unwrap();
    let page2 = app
        .get(
            &format!("/api/v1/conversations/{id}/messages?limit=2&cursor={next}"),
            &ana.auth,
        )
        .await;
    assert_eq!(page2.body["items"][0]["text"], "n100");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hidden_conversations_come_back_with_a_new_message(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let old = conversation(&app, &ana, &[&cyd]).await;
    say(&app, &cyd, &old, "Old news").await;
    let id = conversation(&app, &ana, &[&bob]).await;
    say(&app, &bob, &id, "Hi").await;
    assert_eq!(
        ids(&list(&app, &ana, "").await),
        [id.as_str(), old.as_str()]
    );

    app.delete(&format!("/api/v1/conversations/{id}"), &ana.auth)
        .await;
    assert_eq!(ids(&list(&app, &ana, "").await), [old.as_str()]);
    assert_eq!(unread_count(&app, &ana).await, 1);
    // Still readable directly.
    assert_eq!(get(&app, &ana, &id).await.status, StatusCode::OK);

    say(&app, &bob, &id, "Are you there?").await;
    assert_eq!(
        ids(&list(&app, &ana, "").await),
        [id.as_str(), old.as_str()]
    );
    // Newest last message first; the cursor pages through.
    let page = app.get("/api/v1/conversations?limit=1", &ana.auth).await;
    assert_eq!(ids(page.body["items"].as_array().unwrap()), [id.as_str()]);
    let cursor = page.body["next_cursor"].as_str().unwrap();
    let rest = app
        .get(
            &format!("/api/v1/conversations?limit=1&cursor={cursor}"),
            &ana.auth,
        )
        .await;
    assert_eq!(ids(rest.body["items"].as_array().unwrap()), [old.as_str()]);
    assert_eq!(rest.body["next_cursor"], Value::Null);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn leaving_a_group_ends_access_and_hints(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let id = conversation(&app, &ana, &[&bob, &cyd, &dan]).await;
    let mut hints = Hints::new(&pool).await;

    for _ in 0..2 {
        assert_eq!(
            app.delete(&format!("/api/v1/conversations/{id}"), &bob.auth)
                .await
                .status,
            StatusCode::NO_CONTENT
        );
    }
    let left = hints.take().await;
    for who in [&ana, &bob, &cyd, &dan] {
        assert_eq!(
            to(&left, who, "messages.conversation"),
            [json!({ "conversation_id": id })]
        );
    }
    assert_eq!(get(&app, &bob, &id).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        messages(&app, &bob, &id).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, &bob, &id, json!({ "text": "wait" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(list(&app, &bob, "").await.is_empty());

    say(&app, &cyd, &id, "Bob's gone").await;
    let sent = hints.take().await;
    assert!(to(&sent, &bob, "messages.created").is_empty());
    assert_eq!(to(&sent, &ana, "messages.created").len(), 1);
    assert_eq!(get(&app, &ana, &id).await.body["member_count"], 3);

    // The owner leaves; the longest-standing member takes over.
    app.delete(&format!("/api/v1/conversations/{id}"), &ana.auth)
        .await;
    assert_eq!(get(&app, &cyd, &id).await.body["viewer"]["role"], "owner");
    assert_eq!(get(&app, &dan, &id).await.body["viewer"]["role"], "member");
    // Only the owner removes others; anyone removes themself.
    let path = |p: Id| format!("/api/v1/conversations/{id}/members/{p}");
    assert_eq!(
        app.delete(&path(cyd.profile_id), &dan.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&path(dan.profile_id), &cyd.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, &dan, &id).await.status, StatusCode::NOT_FOUND);
    // Added back, they come in with the history read.
    let back = app
        .post(
            &format!("/api/v1/conversations/{id}/members"),
            &cyd.auth,
            json!({ "profile_ids": [bob.profile_id] }),
        )
        .await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.body);
    let bobs = get(&app, &bob, &id).await;
    assert_eq!(bobs.status, StatusCode::OK);
    assert_eq!(bobs.body["unread"], 0);
    assert_eq!(
        app.delete(&path(cyd.profile_id), &cyd.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(get(&app, &bob, &id).await.body["viewer"]["role"], "owner");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn typing_is_announced_at_most_every_two_seconds(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let mut hints = Hints::new(&pool).await;
    let typing = format!("/api/v1/conversations/{id}/typing");

    for _ in 0..3 {
        assert_eq!(
            app.post(&typing, &ana.auth, json!({})).await.status,
            StatusCode::NO_CONTENT
        );
    }
    let first = hints.take().await;
    assert_eq!(
        to(&first, &bob, "messages.typing"),
        [json!({ "conversation_id": id, "profile_id": ana.profile_id })]
    );
    assert!(to(&first, &ana, "messages.typing").is_empty());

    app.clock.advance(chrono::Duration::seconds(3));
    app.post(&typing, &ana.auth, json!({})).await;
    assert_eq!(to(&hints.take().await, &bob, "messages.typing").len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn attachments_are_the_viewers_own_unused_uploads(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let (a1, a2) = (upload(&app, &ana, 10).await, upload(&app, &ana, 20).await);
    let b1 = upload(&app, &bob, 30).await;

    let foreign = send(&app, &ana, &id, json!({ "media_ids": [a1, b1] })).await;
    assert_eq!(foreign.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(foreign.body["errors"][0]["code"], "unknown_media");
    let eleven: Vec<Id> = (1..=11).map(Id::from_raw).collect();
    let many = send(&app, &ana, &id, json!({ "media_ids": eleven })).await;
    assert_eq!(many.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(many.body["errors"][0]["code"], "too_many");

    let sent = send(&app, &ana, &id, json!({ "media_ids": [a2, a1] })).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    let media = sent.body["media"].as_array().unwrap();
    assert_eq!(media.len(), 2);
    assert_eq!(media[0]["id"], a2.as_str());
    assert!(
        media[0]["url"]
            .as_str()
            .is_some_and(|u| u.contains("signature="))
    );
    // Bob sees them too, signed for him.
    let seen = messages(&app, &bob, &id).await;
    assert_eq!(seen.body["items"][0]["media"][1]["id"], a1.as_str());
    let (status, _, _) = app
        .raw(seen.body["items"][0]["media"][1]["url"].as_str().unwrap())
        .await;
    assert_eq!(status, StatusCode::OK);

    // Used once, and not elsewhere.
    let again = send(&app, &ana, &id, json!({ "media_ids": [a1] })).await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    let post = app
        .post(
            "/api/v1/conversations",
            &ana.auth,
            json!({ "member_ids": [bob.profile_id], "media_ids": [a2] }),
        )
        .await;
    assert_eq!(post.status, StatusCode::UNPROCESSABLE_ENTITY);
    let expiring: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media WHERE id = ANY($1) AND expires_at IS NOT NULL",
    )
    .bind(vec![a1.parse::<i64>().unwrap(), a2.parse::<i64>().unwrap()])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(expiring, 0);

    // Deleting the message lets them go.
    let message = sent.body["id"].as_str().unwrap();
    app.delete(&format!("/api/v1/messages/{message}"), &ana.auth)
        .await;
    let expiring: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media WHERE id = ANY($1) AND expires_at IS NOT NULL",
    )
    .bind(vec![a1.parse::<i64>().unwrap(), a2.parse::<i64>().unwrap()])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(expiring, 2);
    assert_eq!(
        messages(&app, &bob, &id).await.body["items"][0]["media"],
        json!([])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_change_is_told_to_the_members(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("eve").await,
    );
    let id = conversation(&app, &ana, &[&bob, &cyd]).await;
    let mut hints = Hints::new(&pool).await;

    let m = say(&app, &bob, &id, "Hi all").await;
    let created = hints.take().await;
    for who in [&ana, &bob, &cyd] {
        assert_eq!(
            to(&created, who, "messages.created"),
            [json!({ "conversation_id": id, "message_id": m, "author_id": bob.profile_id })]
        );
    }
    assert!(
        created
            .iter()
            .all(|h| !h.to_string().contains(&eve.profile_id.to_string()))
    );

    app.patch(
        &format!("/api/v1/messages/{m}"),
        &bob.auth,
        json!({ "text": "Hi everyone" }),
    )
    .await;
    let updated = hints.take().await;
    assert_eq!(
        to(&updated, &cyd, "messages.updated"),
        [json!({ "conversation_id": id, "message_id": m })]
    );

    app.post(
        &format!("/api/v1/conversations/{id}/read"),
        &ana.auth,
        json!({ "message_id": m }),
    )
    .await;
    let read = hints.take().await;
    assert_eq!(
        to(&read, &bob, "messages.read"),
        [json!({ "conversation_id": id, "profile_id": ana.profile_id, "message_id": m })]
    );

    app.patch(
        &format!("/api/v1/conversations/{id}"),
        &ana.auth,
        json!({ "title": "Crew" }),
    )
    .await;
    app.post(
        &format!("/api/v1/conversations/{id}/members"),
        &ana.auth,
        json!({ "profile_ids": [eve.profile_id] }),
    )
    .await;
    let changed = hints.take().await;
    assert_eq!(to(&changed, &bob, "messages.conversation").len(), 2);
    assert_eq!(to(&changed, &eve, "messages.conversation").len(), 1);

    app.delete(&format!("/api/v1/messages/{m}"), &bob.auth)
        .await;
    let deleted = hints.take().await;
    for who in [&ana, &cyd, &eve] {
        assert_eq!(
            to(&deleted, who, "messages.deleted"),
            [json!({ "conversation_id": id, "message_id": m })]
        );
    }
    app.kernel.run_pending().await.unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn websocket_delivers_to_members_only(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = conversation(&app, &ana, &[&bob]).await;
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: true }, shutdown.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let connect = |m: &Member| {
        let Auth::Bearer(token) = &m.auth else {
            unreachable!()
        };
        let mut request = format!("ws://{address}/api/v1/realtime")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
        tokio_tungstenite::connect_async(request)
    };
    let (mut bob_socket, _) = connect(&bob).await.unwrap();
    let (mut cyd_socket, _) = connect(&cyd).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    let m = say(&app, &ana, &id, "Psst").await;
    let message = tokio::time::timeout(Duration::from_secs(10), bob_socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
    assert_eq!(
        message,
        json!({
            "type": "messages.created",
            "data": { "conversation_id": id, "message_id": m, "author_id": ana.profile_id },
        })
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(500), cyd_socket.next())
            .await
            .is_err(),
        "cyd isn't in it"
    );
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
}

async fn sync(app: &TestApp, who: &Member, body: Value) -> Value {
    let reply = app.post("/api/v1/sync", &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

fn conversation_changes(answer: &Value) -> Vec<Value> {
    answer["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "conversation")
        .cloned()
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sync_sends_the_badge_changes_and_tombstones(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let start = sync(&app, &ana, json!({})).await;
    assert_eq!(start["badges"]["messages"], 0);
    assert!(conversation_changes(&start).is_empty());
    let cursor = start["cursor"].as_str().unwrap().to_owned();

    let id = conversation(&app, &bob, &[&ana]).await;
    say(&app, &bob, &id, "News").await;
    let answer = sync(&app, &ana, json!({ "cursor": cursor })).await;
    assert_eq!(answer["badges"]["messages"], 1);
    let changes = conversation_changes(&answer);
    assert_eq!(changes.len(), 1, "{answer}");
    assert_eq!(changes[0]["id"], id.as_str());
    assert_eq!(changes[0]["data"]["unread"], 1);
    let version = changes[0]["version"].as_str().unwrap().to_owned();
    assert_eq!(get(&app, &ana, &id).await.body["version"], version.as_str());
    let cursor = answer["cursor"].as_str().unwrap().to_owned();

    // Nothing new: the held copy is current.
    let hold = |version: &str| json!([{ "type": "conversation", "id": id, "version": version }]);
    let quiet = sync(
        &app,
        &ana,
        json!({ "cursor": cursor, "holds": hold(&version) }),
    )
    .await;
    assert!(conversation_changes(&quiet).is_empty(), "{quiet}");
    let cursor = quiet["cursor"].as_str().unwrap().to_owned();

    say(&app, &bob, &id, "More news").await;
    let newer = sync(
        &app,
        &ana,
        json!({ "cursor": cursor, "holds": hold(&version) }),
    )
    .await;
    let changes = conversation_changes(&newer);
    assert_eq!(changes.len(), 1, "{newer}");
    assert_ne!(changes[0]["version"], version.as_str());
    assert_eq!(changes[0]["data"]["last_message"]["text"], "More news");
    let version = changes[0]["version"].as_str().unwrap().to_owned();

    // Hidden: a tombstone for what's held.
    app.delete(&format!("/api/v1/conversations/{id}"), &ana.auth)
        .await;
    let gone = sync(&app, &ana, json!({ "holds": hold(&version) })).await;
    assert_eq!(
        conversation_changes(&gone),
        [json!({ "type": "conversation", "id": id, "version": null, "data": null, "gone": true })]
    );

    // Leaving a group: a tombstone, also through the cursor.
    let group = conversation(&app, &bob, &[&ana, &cyd]).await;
    let held = get(&app, &ana, &group).await.body["version"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = sync(&app, &ana, json!({})).await["cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    app.delete(&format!("/api/v1/conversations/{group}"), &ana.auth)
        .await;
    let left = sync(&app, &ana, json!({ "cursor": before })).await;
    assert_eq!(
        conversation_changes(&left),
        [
            json!({ "type": "conversation", "id": group, "version": null, "data": null, "gone": true })
        ]
    );
    let held = json!([{ "type": "conversation", "id": group, "version": held }]);
    let left = sync(&app, &ana, json!({ "holds": held })).await;
    assert_eq!(conversation_changes(&left)[0]["gone"], true);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn held_conversations_cost_the_same_however_many(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut holds = Vec::new();
    for n in 0..3 {
        let other = app.member(&format!("friend{n}")).await;
        let id = conversation(&app, &ana, &[&other]).await;
        say(&app, &other, &id, "Hi").await;
        holds.push(json!({ "type": "conversation", "id": id, "version": "old" }));
    }
    let (_, one) = app
        .count_queries(|| sync(&app, &ana, json!({ "holds": &holds[..1] })))
        .await;
    let (answer, three) = app
        .count_queries(|| sync(&app, &ana, json!({ "holds": holds })))
        .await;
    assert_eq!(conversation_changes(&answer).len(), 3);
    assert_eq!(one, three);
}

// The messages bodies and `POST /sync` are strict (docs/api-versioning.md,
// "Strict request bodies"): a client that sends a field from a newer
// release is told so, instead of having it dropped without a word.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn bodies_refuse_fields_they_do_not_know(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);

    let reply = start(&app, &ana, &[&bob], json!({ "later": true })).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(reply.code(), Some("invalid_body"));
    // Nothing was started.
    assert!(list(&app, &ana, "").await.is_empty());

    let id = conversation(&app, &ana, &[&bob]).await;
    let reply = send(&app, &ana, &id, json!({ "text": "Hi", "later": true })).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(reply.code(), Some("invalid_body"));
    let sent = messages(&app, &bob, &id).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    assert!(sent.body["items"].as_array().is_none_or(Vec::is_empty));

    let later = json!({ "later": true });
    let reply = app.post("/api/v1/sync", &ana.auth, later).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(reply.code(), Some("invalid_body"));
    // Without the field, the same request is taken.
    sync(&app, &ana, json!({})).await;
}

async fn contactable_by(app: &TestApp, who: &Member, audience: &str) {
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", who.profile_id),
            &who.auth,
            json!({ "contactable_by": audience }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

async fn connect(app: &TestApp, who: &Member, whom: &Member, how: &str) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/{how}", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

/// A profile chooses who may start a conversation with it: anyone signed
/// in, its followers, its friends or no one. Staff who may edit any
/// profile always may, and seeing the profile isn't needed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_chooses_who_may_contact_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let member = app.member("member").await;
    let follower = app.member("follower").await;
    connect(&app, &follower, &ana, "follow").await;
    let friend = app.member("friend").await;
    connect(&app, &friend, &ana, "friend").await;
    connect(&app, &ana, &friend, "friend").await;
    let staff = app.member("staff").await;
    app.grant(&staff, "moderator").await;
    let (one, two) = (app.member("one").await, app.member("two").await);
    // Whether ana can be seen doesn't matter.
    let hidden = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "visible_to": "private" }),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.body);

    for (audience, takes) in [
        ("public", &["member", "follower", "friend", "staff"][..]),
        ("members", &["member", "follower", "friend", "staff"]),
        ("followers", &["follower", "friend", "staff"]),
        ("friends", &["friend", "staff"]),
        ("private", &["staff"]),
    ] {
        contactable_by(&app, &ana, audience).await;
        for (who, starter) in [
            ("member", &member),
            ("follower", &follower),
            ("friend", &friend),
            ("staff", &staff),
        ] {
            // A group each time: a direct conversation that exists would
            // be answered whatever ana is set to.
            let reply = start(&app, starter, &[&ana, &one, &two], json!({})).await;
            let at = format!("contactable by {audience}, {who}");
            if takes.contains(&who) {
                assert_eq!(reply.status, StatusCode::CREATED, "{at}: {}", reply.body);
            } else {
                assert_eq!(reply.status, StatusCode::FORBIDDEN, "{at}: {}", reply.body);
                assert_eq!(reply.code(), Some("contact_restricted"), "{at}");
            }
        }
    }

    // One closed profile among several refuses the lot, and nothing is made.
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM conversations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let reply = start(&app, &member, &[&follower, &ana], json!({ "text": "hi" })).await;
    assert_eq!(reply.code(), Some("contact_restricted"), "{}", reply.body);
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM conversations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after);
    // A direct one is refused the same way.
    let reply = start(&app, &member, &[&ana], json!({})).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("contact_restricted")),
        "{}",
        reply.body
    );
    // Ana herself starts conversations with whom she likes.
    let reply = start(&app, &ana, &[&member], json!({})).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    // Clients word the refusal from the catalog.
    let catalog = app.get("/api/v1/i18n/en", &Auth::None).await.body;
    assert!(catalog["messages"]["problem.contact_restricted"].is_string());
}

/// Closing a profile to contact leaves the conversations it is in alone:
/// the direct one is found and written to as before. A block is still its
/// own refusal.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn conversations_that_exist_go_on(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cy) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let direct = conversation(&app, &bob, &[&ana]).await;
    contactable_by(&app, &ana, "private").await;

    let again = start(&app, &bob, &[&ana], json!({ "text": "still here" })).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["id"], direct.as_str());
    let more = send(&app, &bob, &direct, json!({ "text": "and again" })).await;
    assert_eq!(more.status, StatusCode::CREATED, "{}", more.body);
    // Someone new is refused.
    let reply = start(&app, &cy, &[&ana], json!({})).await;
    assert_eq!(reply.code(), Some("contact_restricted"), "{}", reply.body);

    // Across a block the one blocked hears what anyone refused hears; the
    // one who blocks is told of its block.
    block(&app, &ana, &cy).await;
    let reply = start(&app, &cy, &[&ana], json!({})).await;
    assert_eq!(reply.code(), Some("contact_restricted"), "{}", reply.body);
    let reply = start(&app, &ana, &[&cy], json!({})).await;
    assert_eq!(reply.code(), Some("blocked"), "{}", reply.body);
}

/// Being added to a group is being contacted: each profile added must take
/// messages from the owner, staff aside, and one batch asks for the ties
/// of only those that aren't open to everyone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_are_added_only_if_they_take_messages_from_the_owner(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cy, dee, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
        app.member("eve").await,
    );
    let staff = app.member("staff").await;
    app.grant(&staff, "moderator").await;
    connect(&app, &ana, &cy, "friend").await;
    connect(&app, &cy, &ana, "friend").await;
    contactable_by(&app, &cy, "friends").await;
    contactable_by(&app, &dee, "friends").await;
    contactable_by(&app, &eve, "followers").await;
    let group = conversation(&app, &ana, &[&bob, &staff]).await;
    let add = |who: &Member, ids: Vec<Id>| {
        let (uri, auth) = (
            format!("/api/v1/conversations/{group}/members"),
            who.auth.clone(),
        );
        let app = &app;
        async move { app.post(&uri, &auth, json!({ "profile_ids": ids })).await }
    };

    // A friend takes it.
    let reply = add(&ana, vec![cy.profile_id]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // Someone who takes messages from friends only doesn't, and comes with
    // no one else.
    let reply = add(&ana, vec![eve.profile_id, dee.profile_id]).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("contact_restricted")),
        "{}",
        reply.body
    );
    let members: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversation_members WHERE conversation_id = $1::bigint AND left_at IS NULL",
    )
    .bind(&group)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(members, 4, "ana, bob, staff and cy");
    // Following eve opens her; dee stays closed.
    connect(&app, &ana, &eve, "follow").await;
    let reply = add(&ana, vec![eve.profile_id]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = add(&ana, vec![dee.profile_id]).await;
    assert_eq!(reply.code(), Some("contact_restricted"), "{}", reply.body);

    // Staff who may edit any profile add whom they like to their own group.
    let theirs = conversation(&app, &staff, &[&ana, &bob]).await;
    let reply = app
        .post(
            &format!("/api/v1/conversations/{theirs}/members"),
            &staff.auth,
            json!({ "profile_ids": [dee.profile_id, eve.profile_id] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    // The ties of everyone asked about are one query, and none at all when
    // everyone named is open to the public.
    let ties = |statements: &[(String, i64)]| -> i64 {
        statements
            .iter()
            .filter(|(sql, _)| sql.contains("FROM friendships"))
            .map(|(_, calls)| calls)
            .sum()
    };
    let (closed_to_some, open_to_all) = ([&bob, &cy, &eve], [&bob, &staff]);
    let (reply, closed) = app
        .statements(|| start(&app, &ana, &closed_to_some, json!({})))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(ties(&closed), 1, "{closed:#?}");
    let (reply, open) = app
        .statements(|| start(&app, &ana, &open_to_all, json!({})))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(ties(&open), 0, "{open:#?}");
}

/// Everyone asked about must take the viewer's messages: one who does
/// doesn't carry one who doesn't, whichever is named first, in a new
/// group and in an addition to one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_who_refuses_among_those_who_take_it_refuses_all(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, hal, fay, gus) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("hal").await,
        app.member("fay").await,
        app.member("gus").await,
    );
    // Both take messages from friends only; ana is fay's friend, not gus's.
    connect(&app, &ana, &fay, "friend").await;
    connect(&app, &fay, &ana, "friend").await;
    contactable_by(&app, &fay, "friends").await;
    contactable_by(&app, &gus, "friends").await;

    for others in [[&fay, &gus], [&gus, &fay]] {
        let reply = start(&app, &ana, &others, json!({})).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("contact_restricted")),
            "{}",
            reply.body
        );
    }
    let group = conversation(&app, &ana, &[&bob, &hal]).await;
    let members = format!("/api/v1/conversations/{group}/members");
    for ids in [
        [fay.profile_id, gus.profile_id],
        [gus.profile_id, fay.profile_id],
    ] {
        let reply = app
            .post(&members, &ana.auth, json!({ "profile_ids": ids }))
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("contact_restricted")),
            "{}",
            reply.body
        );
    }
    // The one who takes it is added alone, and is in a new group.
    let reply = app
        .post(
            &members,
            &ana.auth,
            json!({ "profile_ids": [fay.profile_id] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = start(&app, &ana, &[&fay, &bob], json!({})).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
}

/// An account's other profile is its own: it may be written to by the
/// account whatever it is set to, and by no one else while it takes no
/// messages.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_accounts_own_profile_takes_its_messages(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({
                "kind": "organization", "display_name": "Ana's Boats",
                "visible_to": "private", "contactable_by": "private",
            }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let boats = Member {
        auth: ana.auth.clone(),
        account_id: ana.account_id,
        profile_id: serde_json::from_value(made.body["id"].clone()).unwrap(),
    };

    let reply = start(&app, &ana, &[&boats], json!({ "text": "note to self" })).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let reply = start(&app, &ana, &[&boats, &bob], json!({})).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    let reply = start(&app, &bob, &[&boats], json!({})).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("contact_restricted")),
        "{}",
        reply.body
    );
}

/// In a group conversation with both, the one who blocks doesn't see what
/// the one it blocks writes: not in the list, the last message, the unread
/// count, nor the words of a reply quoting it. The one blocked sees
/// everything, and both may still write. Neither is told of the other's
/// typing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn in_a_group_the_blocker_stops_seeing_the_blocked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let group = conversation(&app, &cyd, &[&ana, &bob]).await;
    let bobs = say(&app, &bob, &group, "From bob").await;
    let reply = send(
        &app,
        &cyd,
        &group,
        json!({ "text": "Answering bob", "reply_to_id": bobs }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    say(&app, &ana, &group, "From ana").await;

    block(&app, &ana, &bob).await;
    app.kernel.run_pending().await.unwrap();

    // Both may write.
    let later = say(&app, &bob, &group, "Bob again").await;
    say(&app, &ana, &group, "Ana again").await;

    let texts = |reply: &Reply| -> Vec<String> {
        reply.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let anas = messages(&app, &ana, &group).await;
    assert_eq!(
        texts(&anas),
        ["Ana again", "From ana", "Answering bob"],
        "{}",
        anas.body
    );
    let quoted = &anas.body["items"][2]["reply_to"];
    assert_eq!(quoted["id"], bobs.as_str());
    assert_eq!(
        quoted["text"], "",
        "the words of bob's message aren't shown"
    );
    let bobs_view = messages(&app, &bob, &group).await;
    assert_eq!(
        texts(&bobs_view),
        [
            "Ana again",
            "Bob again",
            "From ana",
            "Answering bob",
            "From bob"
        ]
    );
    assert_eq!(bobs_view.body["items"][3]["reply_to"]["text"], "From bob");

    // Bob's latest is neither ana's last message nor unread for her.
    app.post(
        &format!("/api/v1/conversations/{group}/read"),
        &ana.auth,
        json!({}),
    )
    .await;
    say(&app, &bob, &group, "Still bob").await;
    let seen = get(&app, &ana, &group).await.body;
    assert_eq!(seen["last_message"]["text"], "Ana again", "{seen}");
    assert_eq!(seen["unread"], 0, "{seen}");
    assert_eq!(unread_count(&app, &ana).await, 0);
    assert_eq!(
        get(&app, &cyd, &group).await.body["last_message"]["text"],
        "Still bob"
    );
    assert_ne!(later, "");

    // Typing reaches neither across the block, and still reaches cyd.
    let mut hints = Hints::new(&pool).await;
    let typing = format!("/api/v1/conversations/{group}/typing");
    app.post(&typing, &bob.auth, json!({})).await;
    app.post(&typing, &ana.auth, json!({})).await;
    let told = hints.take().await;
    assert!(to(&told, &ana, "messages.typing").is_empty());
    assert!(to(&told, &bob, "messages.typing").is_empty());
    assert_eq!(to(&told, &cyd, "messages.typing").len(), 2);
}

/// A block hides the direct conversation from the one who blocks, in its
/// list and in what its clients hold, and keeps its history; the one
/// blocked sees no change. Started again after an unblock, it comes back
/// whole.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_block_hides_the_direct_conversation_from_the_blocker(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let direct = conversation(&app, &bob, &[&ana]).await;
    say(&app, &bob, &direct, "Hi ana").await;
    let held = get(&app, &ana, &direct).await.body;
    let start = sync(&app, &ana, json!({})).await;
    let cursor = start["cursor"].as_str().unwrap().to_owned();

    let mut hints = Hints::new(&pool).await;
    block(&app, &ana, &bob).await;
    app.kernel.run_pending().await.unwrap();
    // Both are told to check what they hold; ana that it changed.
    let told = hints.take().await;
    assert!(
        told.iter().any(
            |h| h["type"] == "realtime.recheck" && h["profiles"].as_array().unwrap().len() == 2
        ),
        "{told:?}"
    );
    assert_eq!(to(&told, &ana, "messages.conversation").len(), 1);
    assert!(to(&told, &bob, "messages.conversation").is_empty());

    assert!(ids(&list(&app, &ana, "").await).is_empty());
    assert_eq!(ids(&list(&app, &bob, "").await), [direct.as_str()]);
    let answer = sync(
        &app,
        &ana,
        json!({
            "cursor": cursor,
            "holds": [{ "type": "conversation", "id": direct, "version": held["version"] }],
        }),
    )
    .await;
    assert_eq!(
        conversation_changes(&answer),
        [
            json!({ "type": "conversation", "id": direct, "version": null, "data": null, "gone": true })
        ]
    );
    assert_eq!(answer["badges"]["messages"], 0);

    // Running the job again changes nothing more.
    app.kernel.run_pending().await.unwrap();
    assert!(ids(&list(&app, &ana, "").await).is_empty());

    app.delete(
        &format!("/api/v1/profiles/{}/block", bob.profile_id),
        &ana.auth,
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    assert!(ids(&list(&app, &ana, "").await).is_empty(), "still hidden");
    let again = start_again(&app, &ana, &bob).await;
    assert_eq!(again, direct);
    let history = messages(&app, &ana, &direct).await;
    assert_eq!(history.body["items"][0]["text"], "Hi ana");
}

async fn start_again(app: &TestApp, who: &Member, with: &Member) -> String {
    let reply = start(app, who, &[with], json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// What the one blocked writes in a group conversation reaches the one
/// blocking it in no way: no hint that it was sent, edited or deleted, and
/// its row of the conversation isn't touched, so the conversation doesn't
/// move up its list (nor would come back, were it hidden). Everyone else
/// is told as ever.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_blocked_ones_group_messages_dont_reach_the_blocker(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let group = conversation(&app, &cyd, &[&ana, &bob]).await;
    say(&app, &cyd, &group, "Welcome").await;
    let dan = app.member("dan").await;
    let direct = conversation(&app, &dan, &[&ana]).await;
    say(&app, &dan, &direct, "Newer").await;
    block(&app, &ana, &bob).await;
    app.kernel.run_pending().await.unwrap();

    let mut hints = Hints::new(&pool).await;
    let id = say(&app, &bob, &group, "From bob").await;
    let edited = app
        .patch(
            &format!("/api/v1/messages/{id}"),
            &bob.auth,
            json!({ "text": "From bob, edited" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    let deleted = app
        .delete(&format!("/api/v1/messages/{id}"), &bob.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let told = hints.take().await;
    for kind in ["messages.created", "messages.updated", "messages.deleted"] {
        assert!(to(&told, &ana, kind).is_empty(), "{kind}: {told:?}");
        assert_eq!(to(&told, &cyd, kind).len(), 1, "{kind}");
    }
    let rows: Vec<(i64, Option<chrono::DateTime<chrono::Utc>>)> = sqlx::query_as(
        "SELECT last_other_message_id, hidden_at FROM conversation_members
         WHERE conversation_id = $1 AND profile_id = $2",
    )
    .bind(group.parse::<i64>().unwrap())
    .bind(ana.profile_id.get())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_ne!(
        rows[0].0.to_string(),
        id,
        "ana's row never saw bob's message"
    );
    assert_eq!(
        ids(&list(&app, &ana, "").await),
        [direct.as_str(), group.as_str()],
        "bob's message doesn't move the group up for ana"
    );
    // Cyd writing does, as ever.
    say(&app, &cyd, &group, "Hello all").await;
    assert_eq!(
        ids(&list(&app, &ana, "").await),
        [group.as_str(), direct.as_str()]
    );
}

/// `emoji` percent-encoded, as a path segment.
fn encoded(emoji: &str) -> String {
    emoji.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn reaction_path(message: &str, emoji: &str) -> String {
    format!("/api/v1/messages/{message}/reactions/{}", encoded(emoji))
}

async fn react(app: &TestApp, who: &Member, message: &str, emoji: &str) -> Reply {
    app.put(&reaction_path(message, emoji), &who.auth, json!({}))
        .await
}

async fn unreact(app: &TestApp, who: &Member, message: &str, emoji: &str) -> Reply {
    app.delete(&reaction_path(message, emoji), &who.auth).await
}

/// The reactions `who` sees on `message`, in the first page of its
/// conversation.
async fn reactions_on(app: &TestApp, who: &Member, conversation: &str, message: &str) -> Value {
    let page = messages(app, who, conversation).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    page.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == message)
        .map(|m| m["reactions"].clone())
        .unwrap_or_else(|| panic!("{message} isn't on the page: {}", page.body))
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_react_once_per_emoji_and_take_it_back(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Lunch?").await;

    let offered = app.get("/api/v1/messages/reactions", &bob.auth).await;
    assert_eq!(offered.status, StatusCode::OK, "{}", offered.body);
    assert_eq!(offered.body.as_array().unwrap().len(), 20);
    assert_eq!(offered.body[0], "👍");
    assert_eq!(
        app.get("/api/v1/messages/reactions", &Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(reactions_on(&app, &bob, &id, &message).await, json!([]));

    let mut hints = Hints::new(&pool).await;
    let first = react(&app, &bob, &message, "👍").await;
    assert_eq!(first.status, StatusCode::NO_CONTENT, "{}", first.body);
    let told = hints.take().await;
    for who in [&ana, &bob] {
        assert_eq!(
            to(&told, who, "messages.reacted"),
            [json!({ "conversation_id": id, "message_id": message })]
        );
    }
    // Again: nothing changes, nobody is told.
    assert_eq!(
        react(&app, &bob, &message, "👍").await.status,
        StatusCode::NO_CONTENT
    );
    assert!(to(&hints.take().await, &ana, "messages.reacted").is_empty());
    // A heart typed without its variation selector is the site's heart.
    assert_eq!(
        react(&app, &ana, &message, "\u{2764}").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        react(&app, &ana, &message, "👍").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        reactions_on(&app, &bob, &id, &message).await,
        json!([
            { "emoji": "👍", "count": 2, "mine": true },
            { "emoji": "❤️", "count": 1, "mine": false },
        ])
    );
    assert_eq!(
        reactions_on(&app, &ana, &id, &message).await,
        json!([
            { "emoji": "👍", "count": 2, "mine": true },
            { "emoji": "❤️", "count": 1, "mine": true },
        ])
    );
    // The answer of an edit carries them too.
    let edited = app
        .patch(
            &format!("/api/v1/messages/{message}"),
            &ana.auth,
            json!({ "text": "Lunch at one?" }),
        )
        .await;
    assert_eq!(edited.body["reactions"][0]["count"], 2, "{}", edited.body);

    hints.take().await;
    let taken = unreact(&app, &bob, &message, "👍").await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    assert_eq!(
        to(&hints.take().await, &ana, "messages.reacted"),
        [json!({ "conversation_id": id, "message_id": message })]
    );
    assert_eq!(
        unreact(&app, &bob, &message, "👍").await.status,
        StatusCode::NO_CONTENT
    );
    assert!(to(&hints.take().await, &ana, "messages.reacted").is_empty());
    assert_eq!(
        reactions_on(&app, &bob, &id, &message).await,
        json!([
            // Ana's thumb came after her heart.
            { "emoji": "❤️", "count": 1, "mine": false },
            { "emoji": "👍", "count": 1, "mine": false },
        ])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_the_sites_reactions_are_taken(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Hello").await;

    for emoji in ["🦄", "like", "👍👍", ""] {
        let path = if emoji.is_empty() {
            format!("/api/v1/messages/{message}/reactions/%20")
        } else {
            reaction_path(&message, emoji)
        };
        let refused = app.put(&path, &bob.auth, json!({})).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{emoji}: {}",
            refused.body
        );
        assert_eq!(refused.body["errors"][0]["code"], "not_allowed");
    }

    // A site's own list; what it no longer offers stays, and can be taken
    // back.
    react(&app, &bob, &message, "😂").await;
    let settings = MessagesSettings {
        reactions: vec!["🦄".into(), "👍".into()],
        ..MessagesSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings.clone())
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        react(&app, &bob, &message, "🦄").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        react(&app, &bob, &message, "😂").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        reactions_on(&app, &ana, &id, &message).await,
        json!([
            { "emoji": "😂", "count": 1, "mine": false },
            { "emoji": "🦄", "count": 1, "mine": false },
        ])
    );
    assert_eq!(
        unreact(&app, &bob, &message, "😂").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        reactions_on(&app, &ana, &id, &message).await,
        json!([{ "emoji": "🦄", "count": 1, "mine": false }])
    );

    // The list is checked.
    for bad in [
        vec![],
        vec!["👍".to_owned(), "👍".to_owned()],
        // The same heart, with and without its variation selector.
        vec!["\u{2764}".to_owned(), "\u{2764}\u{fe0f}".to_owned()],
        // Nothing that shows.
        vec!["\u{fe0f}".to_owned()],
        vec!["\u{200d}\u{200b}".to_owned()],
        vec!["a b".to_owned()],
        vec!["x".repeat(33)],
        (0..21).map(|n| n.to_string()).collect(),
    ] {
        let mut wrong = settings.clone();
        wrong.reactions = bad.clone();
        assert!(
            una_kernel::SettingsGroup::validate(&wrong).is_err(),
            "{bad:?}"
        );
    }
    assert!(una_kernel::SettingsGroup::validate(&MessagesSettings::default()).is_ok());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_current_members_react(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let direct = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &direct, "Just us").await;
    react(&app, &bob, &message, "👍").await;

    // A guest.
    for reply in [
        app.put(&reaction_path(&message, "👍"), &Auth::None, json!({}))
            .await,
        app.delete(&reaction_path(&message, "👍"), &Auth::None)
            .await,
    ] {
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    // Someone who isn't a member, staff too, and a message nobody has.
    app.grant(&dan, "moderator").await;
    for who in [&cyd, &dan] {
        for reply in [
            react(&app, who, &message, "👍").await,
            unreact(&app, who, &message, "👍").await,
        ] {
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
        }
    }
    assert_eq!(
        react(&app, &ana, &Id::from_raw(7).to_string(), "👍")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // A member who left a group.
    let group = conversation(&app, &ana, &[&bob, &cyd]).await;
    let welcome = say(&app, &ana, &group, "Welcome").await;
    react(&app, &cyd, &welcome, "🎉").await;
    let left = app
        .delete(&format!("/api/v1/conversations/{group}"), &cyd.auth)
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    let mut hints = Hints::new(&pool).await;
    for reply in [
        react(&app, &cyd, &welcome, "👍").await,
        unreact(&app, &cyd, &welcome, "🎉").await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    }
    // Who left isn't told of reactions any more.
    react(&app, &bob, &welcome, "👍").await;
    let told = hints.take().await;
    assert!(to(&told, &cyd, "messages.reacted").is_empty());
    assert_eq!(to(&told, &ana, "messages.reacted").len(), 1);
    // What they reacted with stays, as what they wrote does.
    assert_eq!(
        reactions_on(&app, &ana, &group, &welcome).await,
        json!([
            { "emoji": "🎉", "count": 1, "mine": false },
            { "emoji": "👍", "count": 1, "mine": false },
        ])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_direct_conversation_takes_no_reaction_across_a_block(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let anas = say(&app, &ana, &id, "Hello").await;
    react(&app, &bob, &anas, "👍").await;
    react(&app, &ana, &anas, "🔥").await;

    block(&app, &bob, &ana).await;
    app.kernel.run_pending().await.unwrap();
    for (who, code) in [(&ana, "contact_restricted"), (&bob, "blocked")] {
        let reply = react(&app, who, &anas, "😂").await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
        assert_eq!(reply.code(), Some(code));
    }
    // The history keeps its reactions, as it keeps its messages.
    assert_eq!(
        reactions_on(&app, &ana, &id, &anas).await,
        json!([
            { "emoji": "👍", "count": 1, "mine": false },
            { "emoji": "🔥", "count": 1, "mine": true },
        ])
    );
    // Each may take theirs back across the block: it shows nothing and
    // only removes.
    for (who, emoji) in [(&bob, "👍"), (&ana, "🔥")] {
        let taken = unreact(&app, who, &anas, emoji).await;
        assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    }
    assert_eq!(reactions_on(&app, &ana, &id, &anas).await, json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn in_a_group_the_blocker_sees_no_reaction_of_the_blocked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let group = conversation(&app, &cyd, &[&ana, &bob]).await;
    let cyds = say(&app, &cyd, &group, "From cyd").await;
    let anas = say(&app, &ana, &group, "From ana").await;
    react(&app, &bob, &anas, "😂").await;
    // Bob blocks ana.
    block(&app, &bob, &ana).await;
    app.kernel.run_pending().await.unwrap();

    let mut hints = Hints::new(&pool).await;
    assert_eq!(
        react(&app, &ana, &cyds, "👍").await.status,
        StatusCode::NO_CONTENT
    );
    let told = hints.take().await;
    assert!(to(&told, &bob, "messages.reacted").is_empty());
    for who in [&ana, &cyd] {
        assert_eq!(to(&told, who, "messages.reacted").len(), 1);
    }
    assert_eq!(reactions_on(&app, &bob, &group, &cyds).await, json!([]));
    assert_eq!(
        reactions_on(&app, &cyd, &group, &cyds).await,
        json!([{ "emoji": "👍", "count": 1, "mine": false }])
    );
    react(&app, &bob, &cyds, "👍").await;
    assert_eq!(
        reactions_on(&app, &bob, &group, &cyds).await,
        json!([{ "emoji": "👍", "count": 1, "mine": true }])
    );
    // The one blocked still sees the blocker's.
    assert_eq!(
        reactions_on(&app, &ana, &group, &cyds).await,
        json!([{ "emoji": "👍", "count": 2, "mine": true }])
    );

    // Bob doesn't see ana's message, so he can't react to it.
    let refused = react(&app, &bob, &anas, "👍").await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
    // He may take back what he gave it before, and the others stop
    // counting it.
    assert_eq!(
        reactions_on(&app, &cyd, &group, &anas).await,
        json!([{ "emoji": "😂", "count": 1, "mine": false }])
    );
    let taken = unreact(&app, &bob, &anas, "😂").await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    assert_eq!(reactions_on(&app, &cyd, &group, &anas).await, json!([]));
    // Nor is he told of reactions to it.
    hints.take().await;
    react(&app, &cyd, &anas, "🎉").await;
    let told = hints.take().await;
    assert!(to(&told, &bob, "messages.reacted").is_empty());
    assert_eq!(to(&told, &ana, "messages.reacted").len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_message_loses_its_reactions(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Oops").await;
    react(&app, &bob, &message, "😂").await;
    react(&app, &ana, &message, "😂").await;

    let deleted = app
        .delete(&format!("/api/v1/messages/{message}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message_reactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(reactions_on(&app, &bob, &id, &message).await, json!([]));
    for reply in [
        react(&app, &bob, &message, "👍").await,
        unreact(&app, &bob, &message, "😂").await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    }

    // A profile deleted takes its direct conversations, their messages and
    // their reactions with it.
    let cyd = app.member("cyd").await;
    let theirs = conversation(&app, &ana, &[&cyd]).await;
    let hello = say(&app, &ana, &theirs, "Hi cyd").await;
    react(&app, &cyd, &hello, "👍").await;
    react(&app, &ana, &hello, "🔥").await;
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(cyd.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let gone: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM messages WHERE conversation_id = $1),
                (SELECT count(*) FROM message_reactions WHERE message_id = $2)",
    )
    .bind(theirs.parse::<i64>().unwrap())
    .bind(hello.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(gone, (0, 0));
    assert_eq!(
        react(&app, &ana, &hello, "👍").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reactions_have_a_quota(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "React away").await;
    assert_eq!(
        react(&app, &bob, &message, "👍").await.status,
        StatusCode::NO_CONTENT
    );
    // 599 more this hour, and the next is refused.
    sqlx::query(
        "UPDATE permission_usage SET used = 600 WHERE account_id = $1 AND permission = 'messages.react'",
    )
    .bind(bob.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    let refused = react(&app, &bob, &message, "🔥").await;
    assert_eq!(
        refused.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        refused.body
    );
    // Again with the one he has: it changes nothing, and nothing is spent.
    let again = react(&app, &bob, &message, "👍").await;
    assert_eq!(again.status, StatusCode::NO_CONTENT, "{}", again.body);
    assert_eq!(
        reactions_on(&app, &ana, &id, &message).await,
        json!([{ "emoji": "👍", "count": 1, "mine": false }])
    );
    // Taking one back isn't counted.
    assert_eq!(
        unreact(&app, &bob, &message, "👍").await.status,
        StatusCode::NO_CONTENT
    );
    // A reaction refused for another reason spends nothing.
    let cyd = app.member("cyd").await;
    assert_eq!(
        react(&app, &cyd, &message, "🔥").await.status,
        StatusCode::NOT_FOUND
    );
    let used: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(used), 0)::bigint FROM permission_usage
         WHERE account_id = $1 AND permission = 'messages.react'",
    )
    .bind(cyd.account_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(used, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_respelled_reaction_is_the_same_emoji(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Hearts").await;
    // Bob's heart has the variation selector the site's list spells it with.
    react(&app, &bob, &message, "\u{2764}\u{fe0f}").await;
    // The site then spells it without.
    let settings = MessagesSettings {
        reactions: vec!["\u{2764}".into(), "👍".into()],
        ..MessagesSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        reactions_on(&app, &bob, &id, &message).await,
        json!([{ "emoji": "\u{2764}", "count": 1, "mine": true }])
    );
    // Neither spelling adds a second heart of his; ana's is counted with his.
    for spelling in ["\u{2764}", "\u{2764}\u{fe0f}"] {
        let again = react(&app, &bob, &message, spelling).await;
        assert_eq!(again.status, StatusCode::NO_CONTENT, "{}", again.body);
    }
    react(&app, &ana, &message, "\u{2764}").await;
    assert_eq!(
        reactions_on(&app, &bob, &id, &message).await,
        json!([{ "emoji": "\u{2764}", "count": 2, "mine": true }])
    );
    // Either spelling takes his back.
    let taken = unreact(&app, &bob, &message, "\u{2764}").await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    assert_eq!(
        reactions_on(&app, &bob, &id, &message).await,
        json!([{ "emoji": "\u{2764}", "count": 1, "mine": false }])
    );
    let taken = unreact(&app, &ana, &message, "\u{2764}\u{fe0f}").await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message_reactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Waits until a connection to this test's database waits for a lock.
async fn someone_waits_for_a_lock(pool: &PgPool) {
    for _ in 0..200 {
        let waiting: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                            WHERE datname = current_database() AND wait_event_type = 'Lock')",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("nobody waited for the lock");
}

/// A write that waited for the conversation's lock while the message was
/// deleted sees it deleted, and doesn't write into the tombstone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_write_waiting_on_a_delete_sees_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &id, "Soon gone").await;

    // Holds the lock deleteMessage takes, as a delete under way does.
    let mut deleting = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM conversations WHERE id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *deleting)
        .await
        .unwrap();
    let path = format!("/api/v1/messages/{message}");
    let edit = app.patch(&path, &ana.auth, json!({ "text": "Changed" }));
    let delete = async {
        someone_waits_for_a_lock(&pool).await;
        sqlx::query(
            "UPDATE messages SET body_html = '', body_text = '', deleted_at = now() WHERE id = $1",
        )
        .bind(message.parse::<i64>().unwrap())
        .execute(&mut *deleting)
        .await
        .unwrap();
        deleting.commit().await.unwrap();
    };
    let (edited, ()) = tokio::join!(edit, delete);
    assert_eq!(edited.status, StatusCode::NOT_FOUND, "{}", edited.body);
    let text: String = sqlx::query_scalar("SELECT body_text FROM messages WHERE id = $1")
        .bind(message.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(text, "");
}

/// A conversation's newest messages held as a view (`messages`): sent whole
/// when held at none, not again at their version, again once a message
/// comes, and a tombstone for someone who isn't in the conversation.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn newest_messages_are_held_as_a_view(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana_views").await;
    let bob = app.member("bob_views").await;
    let cyd = app.member("cyd_views").await;
    let id = conversation(&app, &ana, &[&bob]).await;
    say(&app, &bob, &id, "Hello").await;
    let held =
        |version: &str| json!({ "holds": [{ "type": "messages", "id": id, "version": version }] });
    let views = |answer: &Value| -> Vec<Value> {
        answer["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "messages")
            .cloned()
            .collect()
    };
    let answer = sync(&app, &ana, held("")).await;
    let sent = views(&answer);
    assert_eq!(sent.len(), 1, "{answer}");
    let page = app
        .get(
            &format!("/api/v1/conversations/{id}/messages?limit=30"),
            &ana.auth,
        )
        .await;
    assert_eq!(
        sent[0]["data"]["items"], page.body["items"],
        "the view is listMessages' first page"
    );
    let version = sent[0]["version"].as_str().unwrap().to_owned();
    assert!(views(&sync(&app, &ana, held(&version)).await).is_empty());
    say(&app, &bob, &id, "Again").await;
    let answer = sync(&app, &ana, held(&version)).await;
    let sent = views(&answer);
    assert_eq!(sent.len(), 1, "{answer}");
    assert_eq!(sent[0]["data"]["items"][0]["text"], "Again");
    // Not in it: a tombstone, whatever version is said.
    let answer = sync(&app, &cyd, held(&version)).await;
    let sent = views(&answer);
    assert_eq!(sent.len(), 1, "{answer}");
    assert_eq!(sent[0]["gone"], true);
}

/// A read marker written while the other member sends: the read takes its
/// own row and then the other's, the message all of them; taken in one
/// order (`lock_members`), neither deadlocks. The browser check's messenger
/// met a `500` (`deadlock detected`) for a message sent just after its read
/// marker; this doesn't make the race happen without the fix (the timing is
/// the browser's), and stands guard that the two still go through together.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reading_while_the_other_sends_never_deadlocks(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana_race").await;
    let bob = app.member("bob_race").await;
    let id = conversation(&app, &ana, &[&bob]).await;
    let mut last = say(&app, &bob, &id, "First").await;
    let path = format!("/api/v1/conversations/{id}/read");
    for n in 0..30 {
        let read = app.post(&path, &ana.auth, json!({ "message_id": last }));
        let text = format!("Round {n}");
        let sent = send(&app, &bob, &id, json!({ "text": text }));
        let (read, sent) = tokio::join!(read, sent);
        assert!(read.status.is_success(), "{n}: {}", read.body);
        assert_eq!(sent.status, StatusCode::CREATED, "{n}: {}", sent.body);
        last = sent.body["id"].as_str().unwrap().to_owned();
    }
}
