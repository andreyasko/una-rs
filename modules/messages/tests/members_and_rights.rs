//! What the web app's messenger reads besides messages: the direct
//! conversation with someone found without making it, a conversation's
//! members a page at a time, whether the viewer may write and why not, and
//! how far the other side of a direct conversation has read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use una_testkit::{Auth, Member, TestApp};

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
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_events::EventsModule),
            Arc::new(una_messages::MessagesModule),
        ],
    )
    .await
}

async fn conversation(app: &TestApp, who: &Member, with: &[&Member]) -> String {
    let body = json!({ "member_ids": with.iter().map(|m| m.profile_id).collect::<Vec<_>>() });
    let reply = app.post("/api/v1/conversations", &who.auth, body).await;
    assert!(reply.status.is_success(), "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn say(app: &TestApp, who: &Member, conversation: &str, text: &str) -> String {
    let reply = app
        .post(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &who.auth,
            json!({ "text": text }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn get(app: &TestApp, who: &Member, conversation: &str) -> Value {
    let reply = app
        .get(&format!("/api/v1/conversations/{conversation}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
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
    app.kernel.run_pending().await.unwrap();
}

async fn unblock(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .delete(
            &format!("/api/v1/profiles/{}/block", whom.profile_id),
            &who.auth,
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
}

/// Item ids connections holding them are told to look at again.
struct Items(PgListener);

impl Items {
    async fn new(pool: &PgPool) -> Self {
        let mut listener = PgListener::connect_with(pool).await.unwrap();
        listener.listen("una_items").await.unwrap();
        Self(listener)
    }

    async fn take(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(300), self.0.recv()).await
        {
            out.extend(n.payload().split(',').map(str::to_owned));
        }
        out
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_direct_conversation_is_found_without_making_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let find = |who: &Member, whom: &Member| {
        let url = format!("/api/v1/conversations/direct/{}", whom.profile_id);
        let auth = who.auth.clone();
        let app = &app;
        async move { app.get(&url, &auth).await }
    };
    // None yet, and asking makes none.
    let none = find(&ana, &bob).await;
    assert_eq!(none.status, StatusCode::NOT_FOUND, "{}", none.body);
    assert_eq!(none.code(), Some("not_found"));
    let listed = app.get("/api/v1/conversations", &ana.auth).await;
    assert_eq!(listed.body["items"], json!([]));

    let id = conversation(&app, &ana, &[&bob]).await;
    for (who, whom) in [(&ana, &bob), (&bob, &ana)] {
        let found = find(who, whom).await;
        assert_eq!(found.status, StatusCode::OK, "{}", found.body);
        assert_eq!(found.body["id"], id.as_str());
        assert_eq!(found.body["kind"], "direct");
    }
    // Hidden, it's still theirs, and a message shows it again.
    let hidden = app
        .delete(&format!("/api/v1/conversations/{id}"), &ana.auth)
        .await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    assert_eq!(find(&ana, &bob).await.body["id"], id.as_str());
    say(&app, &ana, &id, "back").await;
    let listed = app.get("/api/v1/conversations", &ana.auth).await;
    assert_eq!(listed.body["items"][0]["id"], id.as_str());

    // A group of the same two isn't one, and nobody finds another's.
    conversation(&app, &ana, &[&bob, &cyd]).await;
    assert_eq!(find(&cyd, &bob).await.status, StatusCode::NOT_FOUND);
    assert_eq!(find(&ana, &ana).await.status, StatusCode::NOT_FOUND);
    let guest = app
        .get(
            &format!("/api/v1/conversations/direct/{}", bob.profile_id),
            &Auth::None,
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_list_a_conversations_members_a_page_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let id = conversation(&app, &ana, &[&bob, &cyd]).await;
    let page = |who: &Member, query: String| {
        let url = format!("/api/v1/conversations/{id}/members{query}");
        let auth = who.auth.clone();
        let app = &app;
        async move { app.get(&url, &auth).await }
    };
    let first = page(&bob, "?limit=2".into()).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    let items = first.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    // The first to join first: the owner, who made it.
    assert_eq!(items[0]["profile"]["id"], ana.profile_id.to_string());
    assert_eq!(items[0]["role"], "owner");
    assert_eq!(items[0]["moderator"], true);
    assert_eq!(items[1]["role"], "member");
    assert_eq!(items[1]["moderator"], false);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let rest = page(&bob, format!("?limit=2&cursor={cursor}")).await;
    let rest_items = rest.body["items"].as_array().unwrap();
    assert_eq!(rest_items.len(), 1, "{}", rest.body);
    assert_eq!(rest.body["next_cursor"], Value::Null);
    let mut everyone: Vec<String> = items
        .iter()
        .chain(rest_items)
        .map(|m| m["profile"]["id"].as_str().unwrap().to_owned())
        .collect();
    everyone.sort();
    let mut expected: Vec<String> = [&ana, &bob, &cyd]
        .iter()
        .map(|m| m.profile_id.to_string())
        .collect();
    expected.sort();
    assert_eq!(everyone, expected);

    // Only members: someone else, a guest, and one who left are told nothing.
    assert_eq!(
        page(&dan, String::new()).await.status,
        StatusCode::NOT_FOUND
    );
    let guest = app
        .get(&format!("/api/v1/conversations/{id}/members"), &Auth::None)
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let left = app
        .delete(&format!("/api/v1/conversations/{id}"), &cyd.auth)
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    assert_eq!(
        page(&cyd, String::new()).await.status,
        StatusCode::NOT_FOUND
    );
    let now = page(&ana, String::new()).await;
    assert_eq!(now.body["items"].as_array().unwrap().len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_conversation_says_whether_the_viewer_may_write(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let direct = conversation(&app, &ana, &[&bob]).await;
    let group = conversation(&app, &ana, &[&bob, &cyd]).await;
    for who in [&ana, &bob] {
        let viewer = &get(&app, who, &direct).await["viewer"];
        assert_eq!(viewer["can_send"], true);
        assert_eq!(viewer["send_refusal"], Value::Null);
    }

    // A block, either way, in a direct conversation: each is told what
    // sending would answer them. A group takes messages across it.
    let mut items = Items::new(&pool).await;
    block(&app, &ana, &bob).await;
    assert!(
        items.take().await.contains(&direct),
        "held copies look again"
    );
    let theirs = get(&app, &ana, &direct).await;
    assert_eq!(theirs["viewer"]["can_send"], false);
    assert_eq!(theirs["viewer"]["send_refusal"], "blocked");
    let blocked = get(&app, &bob, &direct).await;
    assert_eq!(blocked["viewer"]["send_refusal"], "contact_restricted");
    let refused = app
        .post(
            &format!("/api/v1/conversations/{direct}/messages"),
            &bob.auth,
            json!({ "text": "hello?" }),
        )
        .await;
    assert_eq!(refused.code(), Some("contact_restricted"));
    for who in [&ana, &bob] {
        assert_eq!(get(&app, who, &group).await["viewer"]["can_send"], true);
    }
    unblock(&app, &ana, &bob).await;
    assert!(items.take().await.contains(&direct));
    assert_eq!(get(&app, &bob, &direct).await["viewer"]["can_send"], true);

    // A talk whose group's posts are its admins': only they may write, and
    // a change of policy or role reaches those holding it.
    let reply = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "News", "post_policy": "members" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let news = reply.body["id"].as_str().unwrap().to_owned();
    let joined = app
        .post(
            &format!("/api/v1/groups/{news}/membership"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let talk = app
        .put(
            &format!("/api/v1/groups/{news}/conversation"),
            &bob.auth,
            json!({}),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(get(&app, &bob, &talk).await["viewer"]["can_send"], true);
    items.take().await;
    let policy = app
        .patch(
            &format!("/api/v1/groups/{news}"),
            &ana.auth,
            json!({ "post_policy": "admins" }),
        )
        .await;
    assert!(policy.status.is_success(), "{}", policy.body);
    assert!(items.take().await.contains(&talk));
    let viewer = &get(&app, &bob, &talk).await["viewer"];
    assert_eq!(viewer["can_send"], false);
    assert_eq!(viewer["send_refusal"], "admins_only");
    assert_eq!(get(&app, &ana, &talk).await["viewer"]["can_send"], true);
    let promoted = app
        .put(
            &format!("/api/v1/groups/{news}/members/{}/role", bob.profile_id),
            &ana.auth,
            json!({ "role": "admin" }),
        )
        .await;
    assert_eq!(promoted.status, StatusCode::NO_CONTENT, "{}", promoted.body);
    assert!(items.take().await.contains(&talk));
    assert_eq!(get(&app, &bob, &talk).await["viewer"]["can_send"], true);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_direct_conversation_says_how_far_the_other_read(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let direct = conversation(&app, &ana, &[&bob]).await;
    let first = say(&app, &ana, &direct, "one").await;
    let second = say(&app, &ana, &direct, "two").await;
    assert_eq!(
        get(&app, &ana, &direct).await["other_read_message_id"],
        Value::Null
    );
    let held = get(&app, &ana, &direct).await["version"]
        .as_str()
        .unwrap()
        .to_owned();
    let cursor = app.post("/api/v1/sync", &ana.auth, json!({})).await.body["cursor"]
        .as_str()
        .unwrap()
        .to_owned();

    let mut items = Items::new(&pool).await;
    let read = app
        .post(
            &format!("/api/v1/conversations/{direct}/read"),
            &bob.auth,
            json!({ "message_id": first }),
        )
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT, "{}", read.body);
    assert!(items.take().await.contains(&direct));
    let seen = get(&app, &ana, &direct).await;
    assert_eq!(seen["other_read_message_id"], first.as_str());
    // Bob's own view says nothing of Ana's marker... but hers, which is
    // her newest message, as sending reads it.
    assert_eq!(
        get(&app, &bob, &direct).await["other_read_message_id"],
        second.as_str()
    );
    // Ana's devices learn of it by the stream, held or through the cursor.
    let changes = |answer: &Value| {
        answer["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "conversation")
            .cloned()
            .collect::<Vec<_>>()
    };
    let holding = app
        .post(
            "/api/v1/sync",
            &ana.auth,
            json!({ "holds": [{ "type": "conversation", "id": direct, "version": held }] }),
        )
        .await
        .body;
    assert_eq!(
        changes(&holding)[0]["data"]["other_read_message_id"],
        first.as_str()
    );
    let listed = app
        .post("/api/v1/sync", &ana.auth, json!({ "cursor": cursor }))
        .await
        .body;
    assert_eq!(changes(&listed)[0]["id"], direct.as_str(), "{listed}");

    // Groups say nothing of anyone's marker.
    let group = conversation(&app, &ana, &[&bob, &cyd]).await;
    let said = say(&app, &ana, &group, "all").await;
    app.post(
        &format!("/api/v1/conversations/{group}/read"),
        &bob.auth,
        json!({ "message_id": said }),
    )
    .await;
    assert_eq!(
        get(&app, &ana, &group).await["other_read_message_id"],
        Value::Null
    );
}
