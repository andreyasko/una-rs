//! Clearing a conversation for oneself, mentions, and talks of groups and
//! events.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use una_core::{Clock, Id};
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

/// The texts `who` lists, newest first.
async fn history(app: &TestApp, who: &Member, conversation: &str) -> Vec<String> {
    let reply = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &who.auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    texts(&reply.body["items"])
}

fn texts(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap().to_owned())
        .collect()
}

async fn found(app: &TestApp, who: &Member, conversation: &str, q: &str) -> Vec<String> {
    let reply = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages/search?q={q}"),
            &who.auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    texts(&reply.body["items"])
}

async fn get_conversation(app: &TestApp, who: &Member, conversation: &str) -> Value {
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

/// Realtime messages as they're sent, read straight from Postgres.
struct Hints(PgListener);

impl Hints {
    async fn new(pool: &PgPool) -> Self {
        let mut listener = PgListener::connect_with(pool).await.unwrap();
        listener.listen("una_realtime").await.unwrap();
        Self(listener)
    }

    async fn take(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        while let Ok(Ok(n)) =
            tokio::time::timeout(std::time::Duration::from_millis(300), self.0.recv()).await
        {
            out.push(serde_json::from_str(n.payload()).unwrap());
        }
        out
    }
}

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

/// The kinds of `who`'s notifications, with their `data`.
async fn notes(pool: &PgPool, who: &Member) -> Vec<(String, Value)> {
    sqlx::query_as::<_, (String, Value)>(
        "SELECT kind, data FROM notifications WHERE recipient_id = $1 ORDER BY id",
    )
    .bind(who.profile_id.get())
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn clearing_is_the_members_own_and_everything_follows_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let talk = conversation(&app, &ana, &[&bob]).await;
    let first = say(&app, &ana, &talk, "lighthouse at dawn").await;
    let second = say(&app, &bob, &talk, "lighthouse it is").await;
    let saved = app
        .put(
            &format!("/api/v1/messages/{second}/save"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);

    // Guests and strangers can't clear it.
    let path = format!("/api/v1/conversations/{talk}/clear");
    assert_eq!(
        app.post(&path, &Auth::None, json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.post(&path, &cyd.auth, json!({})).await.status,
        StatusCode::NOT_FOUND
    );

    let mut hints = Hints::new(&pool).await;
    let cleared = app.post(&path, &ana.auth, json!({})).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.body);
    assert_eq!(cleared.body["viewer"]["cleared_message_id"], json!(second));
    assert_eq!(cleared.body["last_message"], Value::Null);
    assert_eq!(cleared.body["unread"], 0);
    let told = hints.take().await;
    assert_eq!(
        to(&told, &ana, "messages.cleared"),
        [json!({ "conversation_id": talk, "message_id": second })]
    );
    assert!(to(&told, &bob, "messages.cleared").is_empty());

    // Ana's view starts after it; Bob keeps his.
    assert!(history(&app, &ana, &talk).await.is_empty());
    assert_eq!(history(&app, &bob, &talk).await.len(), 2);
    assert!(found(&app, &ana, &talk, "lighthouse").await.is_empty());
    assert_eq!(found(&app, &bob, &talk, "lighthouse").await.len(), 2);
    let saves = app.get("/api/v1/me/saved-messages", &ana.auth).await;
    assert_eq!(saves.body["items"], json!([]));
    let in_saved = app
        .get("/api/v1/conversations?filter=saved", &ana.auth)
        .await;
    assert_eq!(in_saved.body["items"], json!([]));
    // What she saved of it is taken out, not only hidden.
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM message_saves WHERE profile_id = $1")
        .bind(ana.profile_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);
    for (method, url) in [
        ("get", format!("/api/v1/messages/{first}")),
        ("react", format!("/api/v1/messages/{first}/reactions/👍")),
        ("save", format!("/api/v1/messages/{first}/save")),
        ("edit", format!("/api/v1/messages/{first}")),
    ] {
        let reply = match method {
            "get" => app.get(&url, &ana.auth).await,
            "edit" => app.patch(&url, &ana.auth, json!({ "text": "again" })).await,
            _ => app.put(&url, &ana.auth, json!({})).await,
        };
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{method}: {}",
            reply.body
        );
    }
    assert_eq!(
        app.get(&format!("/api/v1/messages/{first}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );

    // Again, before anything new: nothing changes, nobody is told.
    let again = app.post(&path, &ana.auth, json!({})).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body["version"], cleared.body["version"]);
    assert!(to(&hints.take().await, &ana, "messages.cleared").is_empty());

    // What comes after is hers, and a reply to what she cleared shows no
    // words of it.
    let reply = app
        .post(
            &format!("/api/v1/conversations/{talk}/messages"),
            &bob.auth,
            json!({ "text": "see you", "reply_to_id": first }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let page = app
        .get(&format!("/api/v1/conversations/{talk}/messages"), &ana.auth)
        .await;
    assert_eq!(texts(&page.body["items"]), ["see you"]);
    assert_eq!(page.body["items"][0]["reply_to"]["text"], "");
    let bobs = app
        .get(&format!("/api/v1/conversations/{talk}/messages"), &bob.auth)
        .await;
    assert_eq!(
        bobs.body["items"][0]["reply_to"]["text"],
        "lighthouse at dawn"
    );
    assert_eq!(get_conversation(&app, &ana, &talk).await["unread"], 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn mentions_resolve_to_members_the_author_may_mention(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
        app.member("eve").await,
    );
    let talk = conversation(&app, &ana, &[&bob, &cyd, &eve]).await;
    // Eve blocks Ana: Ana can't mention her. Dan isn't in it.
    block(&app, &eve, &ana).await;
    // Bob muted it: a mention reaches him anyway.
    let muted = app
        .patch(
            &format!("/api/v1/conversations/{talk}"),
            &bob.auth,
            json!({ "muted": true }),
        )
        .await;
    assert_eq!(muted.status, StatusCode::OK);
    let message = say(&app, &ana, &talk, "@bob @Cyd @dan @eve @ana bring the maps").await;
    let page = app
        .get(&format!("/api/v1/conversations/{talk}/messages"), &bob.auth)
        .await;
    let mentions = &page.body["items"][0]["mentions"];
    let mentioned: Vec<(String, String)> = mentions
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["profile_id"].as_str().unwrap().to_owned(),
                m["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        mentioned,
        [
            (bob.profile_id.to_string(), "bob".to_owned()),
            (cyd.profile_id.to_string(), "cyd".to_owned()),
        ]
    );
    // The words are as written: search finds the mention.
    assert_eq!(found(&app, &bob, &talk, "maps").await.len(), 1);
    assert_eq!(found(&app, &bob, &talk, "cyd").await.len(), 1);
    assert_eq!(get_conversation(&app, &bob, &talk).await["mentions"], 1);

    app.kernel.run_pending().await.unwrap();
    // Delivered twice by `run_pending`, one notification each.
    let kinds = |n: Vec<(String, Value)>| n.into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    assert_eq!(kinds(notes(&pool, &bob).await), ["messages.mention"]);
    assert_eq!(kinds(notes(&pool, &cyd).await), ["messages.mention"]);
    assert_eq!(
        notes(&pool, &cyd).await[0].1,
        json!({ "conversation_id": talk, "message_id": message })
    );
    assert!(notes(&pool, &eve).await.is_empty());
    assert!(notes(&pool, &dan).await.is_empty());

    // Reading past it ends the mention.
    let read = app
        .post(
            &format!("/api/v1/conversations/{talk}/read"),
            &cyd.auth,
            json!({ "message_id": message }),
        )
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT);
    assert!(notes(&pool, &cyd).await.is_empty());
    assert_eq!(get_conversation(&app, &cyd, &talk).await["mentions"], 0);

    // An edit mentions anew whom it adds, and lets go of whom it drops.
    let edited = app
        .patch(
            &format!("/api/v1/messages/{message}"),
            &ana.auth,
            json!({ "text": "@cyd bring the maps" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["mentions"].as_array().unwrap().len(), 1);
    assert_eq!(get_conversation(&app, &bob, &talk).await["mentions"], 0);
    app.kernel.run_pending().await.unwrap();
    // Cyd read past it already: nothing new to tell her.
    assert!(notes(&pool, &cyd).await.is_empty());

    // Deleting a message takes its mentions with it.
    let later = say(&app, &bob, &talk, "and @ana, the compass").await;
    assert_eq!(get_conversation(&app, &ana, &talk).await["mentions"], 1);
    let deleted = app
        .delete(&format!("/api/v1/messages/{later}"), &bob.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(get_conversation(&app, &ana, &talk).await["mentions"], 0);
    app.kernel.run_pending().await.unwrap();
    assert!(
        notes(&pool, &ana)
            .await
            .iter()
            .all(|(k, _)| k != "messages.mention")
    );
}

/// The ids `who`'s inbox lists with `query`.
async fn inbox(app: &TestApp, who: &Member, query: &str) -> Vec<String> {
    let reply = app
        .get(&format!("/api/v1/conversations{query}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_mentions_filter_lists_where_the_viewer_is_mentioned_unread(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let crew = conversation(&app, &ana, &[&bob, &cyd]).await;
    let pair = conversation(&app, &ana, &[&bob]).await;
    let other = conversation(&app, &cyd, &[&bob]).await;
    say(&app, &ana, &pair, "no mention here").await;
    say(&app, &cyd, &other, "hello @bob").await;
    let ping = say(&app, &ana, &crew, "@bob bring the maps").await;
    // Bob: the two where he's mentioned, newest first; not the one without.
    assert_eq!(
        inbox(&app, &bob, "?filter=mentions").await,
        [crew.as_str(), other.as_str()]
    );
    // Paged by the same cursor as the inbox.
    let first = app
        .get("/api/v1/conversations?filter=mentions&limit=1", &bob.auth)
        .await;
    assert_eq!(first.body["items"][0]["id"], crew.as_str());
    let cursor = first.body["next_cursor"].as_str().unwrap();
    assert_eq!(
        inbox(
            &app,
            &bob,
            &format!("?filter=mentions&limit=1&cursor={cursor}")
        )
        .await,
        [other.as_str()]
    );
    // With a name searched too.
    assert_eq!(inbox(&app, &bob, "?filter=mentions&q=cyd").await.len(), 2);
    // Ana and Cyd aren't mentioned anywhere.
    assert!(inbox(&app, &ana, "?filter=mentions").await.is_empty());
    assert!(inbox(&app, &cyd, "?filter=mentions").await.is_empty());
    // Read past, it leaves the filter.
    let read = app
        .post(
            &format!("/api/v1/conversations/{crew}/read"),
            &bob.auth,
            json!({ "message_id": ping }),
        )
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT);
    assert_eq!(
        inbox(&app, &bob, "?filter=mentions").await,
        [other.as_str()]
    );
    // A member who blocks the author isn't counted mentioned by them in a group.
    let later = say(&app, &cyd, &crew, "@bob again").await;
    assert_eq!(
        inbox(&app, &bob, "?filter=mentions").await,
        [crew.as_str(), other.as_str()]
    );
    block(&app, &bob, &cyd).await;
    assert!(
        inbox(&app, &bob, "?filter=mentions")
            .await
            .iter()
            .all(|c| *c != crew),
        "{later}"
    );
    // A guest has no inbox.
    let guest = app
        .get("/api/v1/conversations?filter=mentions", &Auth::None)
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
}

async fn group(app: &TestApp, owner: &Member, name: &str, policy: &str) -> String {
    let reply = app
        .post(
            "/api/v1/groups",
            &owner.auth,
            json!({ "display_name": name, "post_policy": policy }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn join(app: &TestApp, who: &Member, group: &str) {
    let reply = app
        .post(
            &format!("/api/v1/groups/{group}/membership"),
            &who.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

async fn member_ids(app: &TestApp, who: &Member, conversation: &str) -> Vec<String> {
    let mut ids: Vec<String> = get_conversation(app, who, conversation).await["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn ids(members: &[&Member]) -> Vec<String> {
    let mut ids: Vec<String> = members.iter().map(|m| m.profile_id.to_string()).collect();
    ids.sort();
    ids
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_talk_follows_its_members(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let walkers = group(&app, &ana, "Walkers", "members").await;
    join(&app, &bob, &walkers).await;
    app.kernel.run_pending().await.unwrap();

    let path = format!("/api/v1/groups/{walkers}/conversation");
    assert_eq!(
        app.put(&path, &Auth::None, json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.put(&path, &cyd.auth, json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    let opened = app.put(&path, &bob.auth, json!({})).await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    assert_eq!(opened.body["title"], "Walkers");
    assert_eq!(
        opened.body["context"],
        json!({ "kind": "group", "id": walkers })
    );
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &bob]));
    let again = app.put(&path, &ana.auth, json!({})).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.body["id"], json!(talk));

    // Its members aren't changed here.
    for reply in [
        app.post(
            &format!("/api/v1/conversations/{talk}/members"),
            &ana.auth,
            json!({ "profile_ids": [dan.profile_id] }),
        )
        .await,
        app.delete(
            &format!("/api/v1/conversations/{talk}/members/{}", bob.profile_id),
            &ana.auth,
        )
        .await,
        app.patch(
            &format!("/api/v1/conversations/{talk}"),
            &ana.auth,
            json!({ "title": "Mine" }),
        )
        .await,
    ] {
        assert_eq!(reply.code(), Some("context_conversation"), "{}", reply.body);
    }

    // Cyd joins the group, and is in the talk; delivered twice, once.
    join(&app, &cyd, &walkers).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        member_ids(&app, &ana, &talk).await,
        ids(&[&ana, &bob, &cyd])
    );
    let hello = say(&app, &cyd, &talk, "hello @bob").await;
    let mentioned = app
        .get(&format!("/api/v1/messages/{hello}"), &bob.auth)
        .await;
    assert_eq!(mentioned.body["mentions"][0]["text"], "bob");

    // Bob leaves the group: the talk is gone for him at once, before its
    // rows follow, and his saves from it stay hidden.
    let saved = app
        .put(
            &format!("/api/v1/messages/{hello}/save"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);
    let unread = app.get("/api/v1/me/messages/unread-count", &bob.auth).await;
    assert_eq!(unread.body["unread"], 1);
    let left = app
        .delete(&format!("/api/v1/groups/{walkers}/membership"), &bob.auth)
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT, "{}", left.body);
    // Before any subscriber ran: his saves from it, its unread messages
    // and its place in his saved conversations are gone too.
    let saves = app.get("/api/v1/me/saved-messages", &bob.auth).await;
    assert_eq!(saves.body["items"], json!([]), "{}", saves.body);
    let saved_in = app
        .get("/api/v1/conversations?filter=saved", &bob.auth)
        .await;
    assert_eq!(saved_in.body["items"], json!([]), "{}", saved_in.body);
    let unread = app.get("/api/v1/me/messages/unread-count", &bob.auth).await;
    assert_eq!(unread.body["unread"], 0);
    for url in [
        format!("/api/v1/conversations/{talk}/messages"),
        format!("/api/v1/messages/{hello}"),
    ] {
        assert_eq!(
            app.get(&url, &bob.auth).await.status,
            StatusCode::NOT_FOUND,
            "{url}"
        );
    }
    let send = app
        .post(
            &format!("/api/v1/conversations/{talk}/messages"),
            &bob.auth,
            json!({ "text": "still here?" }),
        )
        .await;
    assert_eq!(send.status, StatusCode::NOT_FOUND);
    // Nor can he be mentioned.
    let ping = say(&app, &ana, &talk, "@bob?").await;
    let ping = app
        .get(&format!("/api/v1/messages/{ping}"), &ana.auth)
        .await;
    assert_eq!(ping.body["mentions"], json!([]));
    app.kernel.run_pending().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));
    let inbox = app.get("/api/v1/conversations", &bob.auth).await;
    assert_eq!(inbox.body["items"], json!([]));
    let saves = app.get("/api/v1/me/saved-messages", &bob.auth).await;
    assert_eq!(saves.body["items"], json!([]));

    // A member who leaves the talk stays in the group, and opens it again.
    let hidden = app
        .delete(&format!("/api/v1/conversations/{talk}"), &cyd.auth)
        .await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));
    let back = app.put(&path, &cyd.auth, json!({})).await;
    assert_eq!(back.status, StatusCode::OK);
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));

    // Removed by an admin: out.
    join(&app, &dan, &walkers).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        member_ids(&app, &ana, &talk).await,
        ids(&[&ana, &cyd, &dan])
    );
    let removed = app
        .delete(
            &format!("/api/v1/groups/{walkers}/members/{}", dan.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{talk}/messages"), &dan.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));

    // Banned: out.
    let banned = app
        .post(
            &format!("/api/v1/groups/{walkers}/members/{}/ban", cyd.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(banned.status, StatusCode::NO_CONTENT, "{}", banned.body);
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{talk}"), &cyd.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.put(&path, &cyd.auth, json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));

    // The membership events delivered again, late, change nothing.
    for (group, profile) in [(&walkers, &bob), (&walkers, &cyd), (&walkers, &ana)] {
        let group: Id = group.parse().unwrap();
        una_messages::talks::follow(
            app.state(),
            una_messages::talks::Context::Group(group),
            profile.profile_id,
        )
        .await
        .unwrap();
    }
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_roles_say_who_writes_and_moderates(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let news = group(&app, &ana, "News", "admins").await;
    join(&app, &bob, &news).await;
    join(&app, &cyd, &news).await;
    let opened = app
        .put(
            &format!("/api/v1/groups/{news}/conversation"),
            &bob.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    let refused = app
        .post(
            &format!("/api/v1/conversations/{talk}/messages"),
            &bob.auth,
            json!({ "text": "may I?" }),
        )
        .await;
    assert_eq!(refused.code(), Some("admins_only"), "{}", refused.body);
    let set_role = |who: &Member, role: &str| {
        let url = format!("/api/v1/groups/{news}/members/{}/role", who.profile_id);
        let body = json!({ "role": role });
        let auth = ana.auth.clone();
        let app = &app;
        async move { app.put(&url, &auth, body).await }
    };
    assert_eq!(set_role(&bob, "admin").await.status, StatusCode::NO_CONTENT);
    let posted = say(&app, &bob, &talk, "news at nine").await;
    // A member doesn't delete others' messages, nor a moderator an
    // admin's; the owner does.
    let by_cyd = app
        .delete(&format!("/api/v1/messages/{posted}"), &cyd.auth)
        .await;
    assert_eq!(by_cyd.code(), Some("not_author"));
    assert_eq!(
        set_role(&cyd, "moderator").await.status,
        StatusCode::NO_CONTENT
    );
    let page = app
        .get(&format!("/api/v1/conversations/{talk}/messages"), &cyd.auth)
        .await;
    assert_eq!(page.body["items"][0]["viewer"]["can_delete"], false);
    let by_cyd = app
        .delete(&format!("/api/v1/messages/{posted}"), &cyd.auth)
        .await;
    assert_eq!(by_cyd.code(), Some("not_author"));
    let by_ana = app
        .delete(&format!("/api/v1/messages/{posted}"), &ana.auth)
        .await;
    assert_eq!(by_ana.status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talk_goes_with_its_group(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let gone = group(&app, &ana, "Gone soon", "members").await;
    join(&app, &bob, &gone).await;
    let opened = app
        .put(
            &format!("/api/v1/groups/{gone}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    say(&app, &bob, &talk, "one").await;
    say(&app, &ana, &talk, "two").await;
    let deleted = app
        .delete(&format!("/api/v1/groups/{gone}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    // At once, for everyone.
    for who in [&ana, &bob] {
        assert_eq!(
            app.get(&format!("/api/v1/conversations/{talk}"), &who.auth)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
    app.kernel.run_pending().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM conversations WHERE id = $1)
              + (SELECT count(*) FROM messages WHERE conversation_id = $1)",
    )
    .bind(talk.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// A deleted group's talk, and the talk of an event posted in it, are
/// emptied a batch at a time before the group's removal takes the group
/// and its events: no message goes by cascade with its conversation, and
/// the event's talk is closed for its members with the group.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_talks_are_emptied_before_it_goes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let gone = group(&app, &ana, "Gone soon", "members").await;
    join(&app, &bob, &gone).await;
    let opened = app
        .put(
            &format!("/api/v1/groups/{gone}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    for text in ["one", "two", "three"] {
        say(&app, &bob, &talk, text).await;
    }
    let starts = app.clock.now() + Duration::days(2);
    let event = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": "Picnic", "starts_at": starts, "timezone": "Europe/Berlin", "context_id": gone }),
        )
        .await;
    assert_eq!(event.status, StatusCode::CREATED, "{}", event.body);
    let event = event.body["id"].as_str().unwrap().to_owned();
    let rsvp = app
        .put(
            &format!("/api/v1/events/{event}/rsvp"),
            &bob.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(rsvp.status, StatusCode::OK, "{}", rsvp.body);
    let opened = app
        .put(
            &format!("/api/v1/events/{event}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let picnic = opened.body["id"].as_str().unwrap().to_owned();
    say(&app, &bob, &picnic, "bread").await;
    say(&app, &ana, &picnic, "cheese").await;
    app.kernel.run_pending().await.unwrap();
    // Each message removed, and whether its conversation was still there:
    // one taken by the conversation's cascade isn't.
    sqlx::raw_sql(
        "CREATE TABLE removed_messages (id bigint, conversation_kept boolean);
         CREATE FUNCTION log_removed_message() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             INSERT INTO removed_messages
             VALUES (OLD.id, EXISTS (SELECT 1 FROM conversations WHERE id = OLD.conversation_id));
             RETURN OLD;
         END $$;
         CREATE TRIGGER log_removed_message BEFORE DELETE ON messages
             FOR EACH ROW EXECUTE FUNCTION log_removed_message();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut hints = Hints::new(&pool).await;
    let deleted = app
        .delete(&format!("/api/v1/groups/{gone}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    // The event's talk closed with the group, its members told.
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{picnic}"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let picnic_id = Id::from_raw(picnic.parse().unwrap());
    let told = hints.take().await;
    assert!(
        to(&told, &bob, "messages.conversation")
            .iter()
            .any(|d| d["conversation_id"] == json!(picnic_id)),
        "{told:?}"
    );
    // An answer now puts nobody back in it.
    let rsvp = app
        .put(
            &format!("/api/v1/events/{event}/rsvp"),
            &bob.auth,
            json!({ "status": "maybe" }),
        )
        .await;
    assert!(rsvp.status.is_success() || rsvp.status == StatusCode::NOT_FOUND);
    app.kernel.run_pending().await.unwrap();
    // The group's removal waits a while for the talks, once however often
    // it was delivered; it comes again.
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'groups.delete'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(waiting, 1);
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'groups.delete'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM profiles WHERE id = $1)
              + (SELECT count(*) FROM content WHERE id = $2)
              + (SELECT count(*) FROM conversations WHERE id = ANY($3))
              + (SELECT count(*) FROM jobs WHERE kind IN ('groups.delete', 'messages.delete_talk'))",
    )
    .bind(gone.parse::<i64>().unwrap())
    .bind(event.parse::<i64>().unwrap())
    .bind(vec![
        talk.parse::<i64>().unwrap(),
        picnic.parse::<i64>().unwrap(),
    ])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let removed =
        sqlx::query_as::<_, (i64, bool)>("SELECT id, conversation_kept FROM removed_messages")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(removed.len(), 5, "{removed:?}");
    assert!(removed.iter().all(|(_, kept)| *kept), "{removed:?}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_events_talk_follows_who_answered_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let starts = app.clock.now() + Duration::days(2);
    let event = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": "Night walk", "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await;
    assert_eq!(event.status, StatusCode::CREATED, "{}", event.body);
    let event = event.body["id"].as_str().unwrap().to_owned();
    let rsvp = |who: &Member, status: &str| {
        let url = format!("/api/v1/events/{event}/rsvp");
        let auth = who.auth.clone();
        let body = json!({ "status": status });
        let app = &app;
        async move { app.put(&url, &auth, body).await }
    };
    assert_eq!(rsvp(&bob, "going").await.status, StatusCode::OK);
    let path = format!("/api/v1/events/{event}/conversation");
    assert_eq!(
        app.put(&path, &Auth::None, json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.put(&path, &cyd.auth, json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    let opened = app.put(&path, &ana.auth, json!({})).await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    assert_eq!(opened.body["title"], "Night walk");
    assert_eq!(opened.body["context"]["kind"], "event");
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &bob]));

    assert_eq!(rsvp(&cyd, "maybe").await.status, StatusCode::OK);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        member_ids(&app, &ana, &talk).await,
        ids(&[&ana, &bob, &cyd])
    );
    let bobs = say(&app, &bob, &talk, "torch?").await;
    // The organizer moderates.
    let page = app
        .get(&format!("/api/v1/messages/{bobs}"), &ana.auth)
        .await;
    assert_eq!(page.body["viewer"]["can_delete"], true);

    let withdrawn = app
        .delete(&format!("/api/v1/events/{event}/rsvp"), &bob.auth)
        .await;
    assert_eq!(withdrawn.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{talk}"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));

    let deleted = app
        .delete(&format!("/api/v1/events/{event}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{talk}"), &cyd.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    app.kernel.run_pending().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM conversations WHERE id = $1")
        .bind(talk.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// The subscribers put back only whom they took out: a member who left the
/// talk themself stays out however often, late or out of order the event
/// that brought them is delivered, until they open it, or leave the group
/// and join it again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_who_left_a_talk_stays_out(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, cyd) = (app.member("ana").await, app.member("cyd").await);
    let walkers = group(&app, &ana, "Walkers", "members").await;
    let path = format!("/api/v1/groups/{walkers}/conversation");
    let talk = app.put(&path, &ana.auth, json!({})).await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    join(&app, &cyd, &walkers).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));
    let hidden = app
        .delete(&format!("/api/v1/conversations/{talk}"), &cyd.auth)
        .await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));

    // `groups.member_joined` again, as a worker that died before it acked
    // it would deliver it.
    let group_id: Id = walkers.parse().unwrap();
    for _ in 0..2 {
        una_messages::talks::follow(
            app.state(),
            una_messages::talks::Context::Group(group_id),
            cyd.profile_id,
        )
        .await
        .unwrap();
    }
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));
    let inbox = app.get("/api/v1/conversations", &cyd.auth).await;
    assert_eq!(inbox.body["items"], json!([]));

    // Out of the group and in again: in the talk again.
    let left = app
        .delete(&format!("/api/v1/groups/{walkers}/membership"), &cyd.auth)
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    join(&app, &cyd, &walkers).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));

    // Left again, and opened again.
    app.delete(&format!("/api/v1/conversations/{talk}"), &cyd.auth)
        .await;
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));
    assert_eq!(
        app.put(&path, &cyd.auth, json!({})).await.status,
        StatusCode::OK
    );
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &cyd]));
}

/// An event's talk: a member who left it stays out when they answer again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn answering_again_doesnt_bring_back_who_left_a_talk(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let starts = app.clock.now() + Duration::days(2);
    let event = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": "Night walk", "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await;
    let event = event.body["id"].as_str().unwrap().to_owned();
    let rsvp = |status: &str| {
        let url = format!("/api/v1/events/{event}/rsvp");
        let body = json!({ "status": status });
        let auth = bob.auth.clone();
        let app = &app;
        async move { app.put(&url, &auth, body).await }
    };
    assert_eq!(rsvp("going").await.status, StatusCode::OK);
    let opened = app
        .put(
            &format!("/api/v1/events/{event}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &bob]));
    app.delete(&format!("/api/v1/conversations/{talk}"), &bob.auth)
        .await;
    assert_eq!(rsvp("maybe").await.status, StatusCode::OK);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana]));
}

/// An event deleted by resolving a report about it, which says nothing to
/// the messages module: the talk is gone for its members at once, and the
/// sweep closes and deletes it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talk_goes_with_an_event_deleted_by_a_report(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let starts = app.clock.now() + Duration::days(2);
    let event = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": "Night walk", "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await;
    let event = event.body["id"].as_str().unwrap().to_owned();
    app.put(
        &format!("/api/v1/events/{event}/rsvp"),
        &bob.auth,
        json!({ "status": "going" }),
    )
    .await;
    let opened = app
        .put(
            &format!("/api/v1/events/{event}/conversation"),
            &bob.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    say(&app, &ana, &talk, "bring a torch").await;
    let reported = app
        .post(
            &format!("/api/v1/content/{event}/report"),
            &bob.auth,
            json!({ "reason": "spam" }),
        )
        .await;
    assert_eq!(reported.status, StatusCode::ACCEPTED, "{}", reported.body);
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let report = open.body["items"][0]["id"].as_str().unwrap().to_owned();
    let resolved = app
        .post(
            &format!("/api/v1/moderation/reports/{report}/resolve"),
            &mod_.auth,
            json!({ "action": "delete" }),
        )
        .await;
    assert_eq!(resolved.status, StatusCode::NO_CONTENT, "{}", resolved.body);
    for who in [&ana, &bob] {
        assert_eq!(
            app.get(&format!("/api/v1/conversations/{talk}"), &who.auth)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
    app.kernel.run_pending().await.unwrap();
    // Nothing said so: the organizer's row is as it was until the sweep.
    let current = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM conversation_members WHERE conversation_id = $1 AND left_at IS NULL",
        )
        .bind(talk.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert!(current().await > 0);
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        1
    );
    assert_eq!(current().await, 0);
    // Again: nothing more to close.
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        0
    );
    // Should its deletion die, the sweep queues it again, once.
    let dead = sqlx::query(
        "UPDATE jobs SET status = 'dead' WHERE kind = 'messages.delete_talk' AND status <> 'dead'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(dead.rows_affected(), 1);
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        1
    );
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        0
    );
    app.kernel.run_pending().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM conversations WHERE id = $1)
              + (SELECT count(*) FROM messages WHERE conversation_id = $1)",
    )
    .bind(talk.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// A talk whose deletion died is queued for deletion again by the group's
/// removal, which waits for it, so the group still goes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_removal_requeues_a_talks_dead_deletion(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let gone = group(&app, &ana, "Gone soon", "members").await;
    join(&app, &bob, &gone).await;
    let opened = app
        .put(
            &format!("/api/v1/groups/{gone}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    say(&app, &bob, &talk, "one").await;
    app.kernel.run_pending().await.unwrap();
    // Its messages can't be removed for now: the talk's deletion fails.
    sqlx::raw_sql(
        "CREATE FUNCTION refuse_message_delete() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'not now'; END $$;
         CREATE TRIGGER refuse_message_delete BEFORE DELETE ON messages
             FOR EACH ROW EXECUTE FUNCTION refuse_message_delete();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let deleted = app
        .delete(&format!("/api/v1/groups/{gone}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    // It runs out of attempts and is dead; then it could have worked.
    let dead = sqlx::query(
        "UPDATE jobs SET status = 'dead' WHERE kind = 'messages.delete_talk' AND status <> 'dead'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(dead.rows_affected(), 1);
    sqlx::raw_sql("DROP TRIGGER refuse_message_delete ON messages")
        .execute(&pool)
        .await
        .unwrap();
    let group_id = gone.parse::<i64>().unwrap();
    let talk_id = talk.parse::<i64>().unwrap();
    // Each wait of the group's removal asks for the talk's deletion again;
    // a few are enough for both to be done.
    for _ in 0..3 {
        sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'groups.delete'")
            .execute(&pool)
            .await
            .unwrap();
        app.kernel.run_pending().await.unwrap();
    }
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM profiles WHERE id = $1)
              + (SELECT count(*) FROM conversations WHERE id = $2)
              + (SELECT count(*) FROM messages WHERE conversation_id = $2)
              + (SELECT count(*) FROM jobs
                 WHERE kind IN ('groups.delete', 'messages.delete_talk') AND status <> 'dead')",
    )
    .bind(group_id)
    .bind(talk_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// A talk's deletion that ends a run with messages left queues its next
/// run, and while it goes on nothing queues another for the talk: not the
/// run delivered twice, not the sweep, and not the group's removal, which
/// asks for the talk's deletion before every wait.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talks_deletion_is_one_run_at_a_time_however_long_it_takes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let gone = group(&app, &ana, "Gone soon", "members").await;
    join(&app, &bob, &gone).await;
    let opened = app
        .put(
            &format!("/api/v1/groups/{gone}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    say(&app, &bob, &talk, "one").await;
    say(&app, &ana, &talk, "two").await;
    app.kernel.run_pending().await.unwrap();
    // A run ends with messages left, as one whose time ran out does: for
    // now a statement that deletes messages leaves them all.
    sqlx::raw_sql(
        "CREATE FUNCTION keep_messages() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RETURN NULL; END $$;
         CREATE TRIGGER keep_messages BEFORE DELETE ON messages
             FOR EACH ROW EXECUTE FUNCTION keep_messages();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let deleted = app
        .delete(&format!("/api/v1/groups/{gone}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    // The talk is closed and its deletion queued, as the group's deletion
    // does a moment later.
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        1
    );
    // Every run queued from here on waits an hour, so the test sees what
    // a run leaves queued before it runs.
    sqlx::raw_sql(
        "CREATE FUNCTION later() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN NEW.run_at := now() + interval '1 hour'; RETURN NEW; END $$;
         CREATE TRIGGER later BEFORE INSERT ON jobs FOR EACH ROW
             WHEN (NEW.kind = 'messages.delete_talk') EXECUTE FUNCTION later();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let group_id = gone.parse::<i64>().unwrap();
    let talk_id = talk.parse::<i64>().unwrap();
    let deletions = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM jobs
             WHERE kind = 'messages.delete_talk' AND status <> 'dead'
               AND payload->>'conversation_id' = $1",
        )
        .bind(&talk)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let messages = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM messages WHERE conversation_id = $1")
            .bind(talk_id)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    // Three runs, each delivered twice, each leaving the messages and
    // queuing the next; the group's removal runs beside the first and
    // waits, having asked for the talk's deletion.
    for run in 1..=3 {
        sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'messages.delete_talk'")
            .execute(&pool)
            .await
            .unwrap();
        app.kernel.run_pending().await.unwrap();
        assert_eq!(deletions().await, 1, "after run {run}");
        assert_eq!(messages().await, 2);
        // The sweep finds it under way and changes nothing.
        assert_eq!(
            una_messages::talks::close_gone(app.state()).await.unwrap(),
            0,
            "after run {run}"
        );
        assert_eq!(deletions().await, 1, "after run {run} and the sweep");
        // Nor does the group's removal, waiting again.
        let waiting = sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'groups.delete'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(waiting.rows_affected(), 1);
        app.kernel.run_pending().await.unwrap();
        assert_eq!(deletions().await, 1, "after run {run} and the wait");
    }
    // The messages can go: the run that is queued finishes it, and the
    // group's removal with it.
    sqlx::raw_sql("DROP TRIGGER keep_messages ON messages; DROP TRIGGER later ON jobs")
        .execute(&pool)
        .await
        .unwrap();
    for _ in 0..3 {
        sqlx::query(
            "UPDATE jobs SET run_at = now() WHERE kind IN ('groups.delete', 'messages.delete_talk')",
        )
        .execute(&pool)
        .await
        .unwrap();
        app.kernel.run_pending().await.unwrap();
    }
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM profiles WHERE id = $1)
              + (SELECT count(*) FROM conversations WHERE id = $2)
              + (SELECT count(*) FROM messages WHERE conversation_id = $2)
              + (SELECT count(*) FROM jobs
                 WHERE kind IN ('groups.delete', 'messages.delete_talk') AND status <> 'dead')",
    )
    .bind(group_id)
    .bind(talk_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// A run that can't queue the next, because the key it would take is
/// still held by a run that isn't queued (the run before it, done and not
/// yet off the queue), fails and is tried again: the deletion doesn't end
/// there with messages left.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talks_deletion_tries_again_while_the_next_runs_key_is_held(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let gone = group(&app, &ana, "Gone soon", "members").await;
    join(&app, &bob, &gone).await;
    let opened = app
        .put(
            &format!("/api/v1/groups/{gone}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    say(&app, &bob, &talk, "one").await;
    app.kernel.run_pending().await.unwrap();
    // A run ends with its message left.
    sqlx::raw_sql(
        "CREATE FUNCTION keep_messages() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RETURN NULL; END $$;
         CREATE TRIGGER keep_messages BEFORE DELETE ON messages
             FOR EACH ROW EXECUTE FUNCTION keep_messages();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let deleted = app
        .delete(&format!("/api/v1/groups/{gone}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        1
    );
    // The key of the run after the first, held by a job that is running.
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, status, unique_key, locked_by, locked_until)
         VALUES (1, 'messages.delete_talk', jsonb_build_object('conversation_id', $1, 'next', true),
                 'running', 'messages.delete_talk:' || $1 || ':next', 'another', now() + interval '1 hour')",
    )
    .bind(&talk)
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    // The first run failed and waits to be tried again; no other is queued.
    let waiting: Vec<(i32, Option<String>)> = sqlx::query_as(
        "SELECT attempts, last_error FROM jobs WHERE kind = 'messages.delete_talk' AND status = 'queued'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].0, 1);
    assert!(
        waiting[0].1.as_deref().is_some_and(|e| e.contains(":next")),
        "{waiting:?}"
    );
    assert_eq!(
        una_messages::talks::close_gone(app.state()).await.unwrap(),
        0
    );
    // That job is off the queue and the message can go: the retry ends it.
    sqlx::raw_sql("DELETE FROM jobs WHERE id = 1; DROP TRIGGER keep_messages ON messages")
        .execute(&pool)
        .await
        .unwrap();
    for _ in 0..3 {
        sqlx::query(
            "UPDATE jobs SET run_at = now() WHERE kind IN ('groups.delete', 'messages.delete_talk')",
        )
        .execute(&pool)
        .await
        .unwrap();
        app.kernel.run_pending().await.unwrap();
    }
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM profiles WHERE id = $1)
              + (SELECT count(*) FROM conversations WHERE id = $2)
              + (SELECT count(*) FROM messages WHERE conversation_id = $2)
              + (SELECT count(*) FROM jobs WHERE kind IN ('groups.delete', 'messages.delete_talk'))",
    )
    .bind(gone.parse::<i64>().unwrap())
    .bind(talk.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// A talk has at most `max_talk_members` members: a group with more has
/// none, and one who joins a full talk's group isn't added to it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talk_has_room_for_so_many(pool: PgPool) {
    let app = app(&pool).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_messages::MessagesSettings {
                max_talk_members: 2,
                ..una_messages::MessagesSettings::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let crowd = group(&app, &ana, "Crowd", "members").await;
    join(&app, &bob, &crowd).await;
    join(&app, &cyd, &crowd).await;
    let path = format!("/api/v1/groups/{crowd}/conversation");
    let refused = app.put(&path, &ana.auth, json!({})).await;
    assert_eq!(refused.code(), Some("talk_too_large"), "{}", refused.body);
    let left = app
        .delete(&format!("/api/v1/groups/{crowd}/membership"), &cyd.auth)
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    let opened = app.put(&path, &ana.auth, json!({})).await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let talk = opened.body["id"].as_str().unwrap().to_owned();
    join(&app, &cyd, &crowd).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(member_ids(&app, &ana, &talk).await, ids(&[&ana, &bob]));
    let full = app.put(&path, &cyd.auth, json!({})).await;
    assert_eq!(full.code(), Some("talk_too_large"), "{}", full.body);
}

/// A group's roles: who can no longer write doesn't edit what they wrote,
/// and a moderator deletes only the messages of those below them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talks_rights_follow_the_groups_ranks(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let club = group(&app, &ana, "Club", "members").await;
    for who in [&bob, &cyd, &dan] {
        join(&app, who, &club).await;
    }
    let talk = app
        .put(
            &format!("/api/v1/groups/{club}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let role = |who: &Member, role: &str| {
        let url = format!("/api/v1/groups/{club}/members/{}/role", who.profile_id);
        let body = json!({ "role": role });
        let auth = ana.auth.clone();
        let app = &app;
        async move { app.put(&url, &auth, body).await }
    };
    assert_eq!(role(&bob, "admin").await.status, StatusCode::NO_CONTENT);
    assert_eq!(role(&cyd, "moderator").await.status, StatusCode::NO_CONTENT);
    let by_ana = say(&app, &ana, &talk, "the owner speaks").await;
    let by_bob = say(&app, &bob, &talk, "an admin speaks").await;
    let by_dan = say(&app, &dan, &talk, "a member speaks").await;
    let page = app
        .get(&format!("/api/v1/conversations/{talk}/messages"), &cyd.auth)
        .await;
    let can_delete: Vec<(String, bool)> = page.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["text"].as_str().unwrap().to_owned(),
                m["viewer"]["can_delete"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        can_delete,
        [
            ("a member speaks".to_owned(), true),
            ("an admin speaks".to_owned(), false),
            ("the owner speaks".to_owned(), false),
        ]
    );
    for (message, who) in [(&by_ana, &cyd), (&by_bob, &cyd), (&by_ana, &bob)] {
        let refused = app
            .delete(&format!("/api/v1/messages/{message}"), &who.auth)
            .await;
        assert_eq!(refused.code(), Some("not_author"), "{}", refused.body);
    }
    let one = app
        .get(&format!("/api/v1/messages/{by_bob}"), &ana.auth)
        .await;
    assert_eq!(one.body["viewer"]["can_delete"], true);
    assert_eq!(
        app.delete(&format!("/api/v1/messages/{by_dan}"), &cyd.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    // The group's posts become its admins': Dan's words stay as they are.
    let mine = say(&app, &dan, &talk, "still a member").await;
    let policy = app
        .patch(
            &format!("/api/v1/groups/{club}"),
            &ana.auth,
            json!({ "post_policy": "admins" }),
        )
        .await;
    assert!(policy.status.is_success(), "{}", policy.body);
    let edited = app
        .patch(
            &format!("/api/v1/messages/{mine}"),
            &dan.auth,
            json!({ "text": "@ana @bob @cyd" }),
        )
        .await;
    assert_eq!(edited.code(), Some("admins_only"), "{}", edited.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn saving_tells_the_savers_devices_alone(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let talk = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &bob, &talk, "keep this").await;
    let mut hints = Hints::new(&pool).await;
    let url = format!("/api/v1/messages/{message}/save");
    assert_eq!(
        app.put(&url, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    let told = hints.take().await;
    assert_eq!(
        to(&told, &ana, "messages.saved"),
        [json!({ "conversation_id": talk, "message_id": message, "saved": true })]
    );
    assert!(to(&told, &bob, "messages.saved").is_empty());
    // Again: nothing changes, nothing is sent.
    assert_eq!(
        app.put(&url, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(to(&hints.take().await, &ana, "messages.saved").is_empty());
    assert_eq!(
        app.delete(&url, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        to(&hints.take().await, &ana, "messages.saved"),
        [json!({ "conversation_id": talk, "message_id": message, "saved": false })]
    );
}
