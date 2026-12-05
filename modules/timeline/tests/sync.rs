//! The change stream: `POST /sync`, the WebSocket's `hello`, and
//! `Idempotency-Key` on creates.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderValue, Method, StatusCode};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use una_kernel::Roles;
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
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await
}

async fn say(app: &TestApp, who: &Member, body: &str) -> Value {
    let reply = app
        .post(
            "/api/v1/feed-posts",
            &who.auth,
            json!({ "body_html": format!("<p>{body}</p>") }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body
}

async fn follow(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

async fn react(app: &TestApp, who: &Member, activity: &Value) {
    let item = activity["object"]["id"].as_str().unwrap();
    let reply = app
        .put(
            &format!("/api/v1/content/{item}/reaction"),
            &who.auth,
            json!({ "kind": "like" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}

async fn sync(app: &TestApp, who: &Member, body: Value) -> Value {
    let reply = app.post("/api/v1/sync", &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

fn hold(activity: &Value) -> Value {
    json!({ "type": "activity", "id": activity["id"], "version": activity["version"] })
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn held_activities_come_back_when_they_change(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = say(&app, &ana, "Hello").await;
    let page = app.get("/api/v1/feeds/public", &bob.auth).await.body;
    let shown = page["items"][0].clone();
    assert_eq!(shown["id"], post["id"]);
    assert!(shown["version"].as_str().is_some_and(|v| !v.is_empty()));

    // Nothing changed: nothing comes back.
    let quiet = sync(&app, &bob, json!({ "holds": [hold(&shown)] })).await;
    assert_eq!(quiet["changes"], json!([]));

    // Someone else's reaction changes the counts Bob sees.
    react(&app, &cyd, &shown).await;
    let counted = sync(&app, &bob, json!({ "holds": [hold(&shown)] })).await;
    let change = &counted["changes"][0];
    assert_eq!(change["type"], "activity");
    assert_eq!(change["id"], shown["id"]);
    assert_eq!(change["data"]["object"]["stats"]["reactions"], 1);
    assert_ne!(change["version"], shown["version"]);
    assert_eq!(change["version"], change["data"]["version"]);

    // Bob's own reaction, made on another device, changes his copy.
    let current = change["data"].clone();
    react(&app, &bob, &current).await;
    let mine = sync(&app, &bob, json!({ "holds": [hold(&current)] })).await;
    assert_eq!(
        mine["changes"][0]["data"]["object"]["viewer"]["reaction"],
        "like"
    );

    // Blocking takes it away: a tombstone, without the activity.
    let current = mine["changes"][0]["data"].clone();
    app.post(
        &format!("/api/v1/profiles/{}/block", bob.profile_id),
        &ana.auth,
        json!({}),
    )
    .await;
    let blocked = sync(&app, &bob, json!({ "holds": [hold(&current)] })).await;
    assert_eq!(
        blocked["changes"],
        json!([{ "type": "activity", "id": shown["id"], "version": null, "data": null, "gone": true }])
    );

    // Deleted for everyone, and unknown ids are gone too.
    let item = post["object"]["id"].as_str().unwrap();
    let deleted = app
        .delete(&format!("/api/v1/feed-posts/{item}"), &ana.auth)
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);
    let gone = sync(
        &app,
        &cyd,
        json!({ "holds": [hold(&shown), { "type": "activity", "id": "1", "version": "x" }] }),
    )
    .await;
    assert_eq!(gone["changes"].as_array().unwrap().len(), 2);
    assert!(
        gone["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["gone"] == true)
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn new_home_entries_arrive_above_the_head(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    let first = say(&app, &ana, "First").await;
    app.kernel.run_pending().await.unwrap();

    let start = sync(&app, &bob, json!({ "heads": { "home": first["id"] } })).await;
    assert_eq!(start["lists"]["home"]["entries"], json!([]));
    assert_eq!(start["lists"]["home"]["gap"], false);

    let second = say(&app, &ana, "Second").await;
    app.kernel.run_pending().await.unwrap();
    let next = sync(
        &app,
        &bob,
        json!({ "cursor": start["cursor"], "heads": { "home": first["id"] } }),
    )
    .await;
    let entries = next["lists"]["home"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["id"], second["id"]);
    assert_eq!(entries[0]["data"]["object"]["card"]["text"], "Second");

    // Lists the client doesn't show aren't read.
    let none = sync(&app, &bob, json!({ "cursor": next["cursor"] })).await;
    assert!(none["lists"].as_object().unwrap().is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notifications_follow_the_cursor(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = say(&app, &ana, "Notice me").await;

    // The first sync only starts the cursor.
    let start = sync(&app, &ana, json!({})).await;
    assert_eq!(start["changes"], json!([]));
    assert_eq!(start["badges"]["notifications"], 0);

    react(&app, &bob, &post).await;
    app.kernel.run_pending().await.unwrap();
    let next = sync(&app, &ana, json!({ "cursor": start["cursor"] })).await;
    let changes = next["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{next}");
    assert_eq!(changes[0]["type"], "notification");
    assert_eq!(changes[0]["data"]["kind"], "social.reacted");
    assert_eq!(changes[0]["data"]["read"], false);
    // What it is about, as the list says it, to link the row to.
    let item = &changes[0]["data"]["item"];
    assert_eq!(item["kind"], "feed_post", "{next}");
    assert_eq!(item["id"], changes[0]["data"]["object_id"]);
    assert_eq!(
        item["path"],
        format!("/feed-posts/{}", item["id"].as_str().unwrap())
    );
    assert_eq!(item["title"], "Notice me");
    assert_eq!(next["badges"]["notifications"], 1);

    // Seen once, not again.
    let again = sync(&app, &ana, json!({ "cursor": next["cursor"] })).await;
    assert_eq!(again["changes"], json!([]));

    // Marking it read is a change too.
    app.post("/api/v1/notifications/read", &ana.auth, json!({}))
        .await;
    let read = sync(&app, &ana, json!({ "cursor": again["cursor"] })).await;
    assert_eq!(read["changes"][0]["id"], changes[0]["id"]);
    assert_eq!(read["changes"][0]["data"]["read"], true);
    assert_eq!(read["badges"]["notifications"], 0);

    // Another profile's cursor starts over and says so.
    let other = sync(&app, &bob, json!({ "cursor": read["cursor"] })).await;
    assert_eq!(other["reset"], true);
    assert_eq!(other["changes"], json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn polling_brings_badges_and_notifications(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = say(&app, &ana, "Poll me").await;
    let poll = |cursor: Option<&str>| {
        let path = match cursor {
            Some(c) => format!("/api/v1/sync?cursor={c}"),
            None => "/api/v1/sync".to_owned(),
        };
        let auth = ana.auth.clone();
        let app = &app;
        async move {
            let reply = app.get(&path, &auth).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
            reply.body
        }
    };
    let start = poll(None).await;
    assert_eq!(start["badges"]["notifications"], 0);
    react(&app, &bob, &post).await;
    app.kernel.run_pending().await.unwrap();
    let next = poll(start["cursor"].as_str()).await;
    assert_eq!(next["changes"][0]["type"], "notification", "{next}");
    assert_eq!(next["badges"]["notifications"], 1);
    assert_eq!(next["lists"], json!({}), "no lists without heads");
    // The same cursor works for either kind of sync.
    let posted = sync(&app, &ana, json!({ "cursor": next["cursor"] })).await;
    assert_eq!(posted["changes"], json!([]));
    assert_eq!(
        app.get("/api/v1/sync", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sync_is_for_members_and_bounded(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let guest = app.post("/api/v1/sync", &Auth::None, json!({})).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    let holds: Vec<Value> = (1..=2_001)
        .map(|n| json!({ "type": "activity", "id": n.to_string(), "version": "x" }))
        .collect();
    let many = app
        .post("/api/v1/sync", &ana.auth, json!({ "holds": holds }))
        .await;
    assert_eq!(many.status, StatusCode::UNPROCESSABLE_ENTITY);

    let bad = app
        .post("/api/v1/sync", &ana.auth, json!({ "cursor": "nope" }))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn checking_holds_costs_the_same_for_one_or_many(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for n in 0..3 {
        say(&app, &ana, &format!("Item {n}")).await;
    }
    let page = app.get("/api/v1/feeds/public", &bob.auth).await.body;
    let all: Vec<Value> = page["items"].as_array().unwrap().iter().map(hold).collect();
    assert_eq!(all.len(), 3);
    // Stale versions, so every item is rendered.
    let stale = |n: usize| -> Value {
        let holds: Vec<Value> = all[..n]
            .iter()
            .map(|h| json!({ "type": "activity", "id": h["id"], "version": "old" }))
            .collect();
        json!({ "holds": holds })
    };
    sync(&app, &bob, stale(3)).await;
    let (_, one) = app
        .count_queries(|| async { sync(&app, &bob, stale(1)).await })
        .await;
    let (_, three) = app
        .count_queries(|| async { sync(&app, &bob, stale(3)).await })
        .await;
    assert_eq!(one, three, "checking holds must not query per item");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_retried_create_is_answered_once(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let body = json!({ "body_html": "<p>Once</p>" });
    let post = |body: Value, key: &'static str| {
        let app = &app;
        let auth = ana.auth.clone();
        async move {
            app.call_with(
                Method::POST,
                "/api/v1/feed-posts",
                &auth,
                Some(body),
                &[("idempotency-key", key)],
            )
            .await
        }
    };
    let (first, first_headers) = post(body.clone(), "k-1").await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    assert!(first_headers.get("idempotent-replayed").is_none());
    let (again, headers) = post(body.clone(), "k-1").await;
    assert_eq!(again.status, StatusCode::CREATED);
    assert_eq!(again.body["id"], first.body["id"]);
    assert_eq!(headers.get("idempotent-replayed").unwrap(), "true");

    // One post, not two.
    let own = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", ana.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(own.body["items"].as_array().unwrap().len(), 1);

    // The same key for another request is a mistake.
    let (reused, _) = post(json!({ "body_html": "<p>Other</p>" }), "k-1").await;
    assert_eq!(reused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reused.body["code"], "idempotency_key_reused");

    // A refused request isn't kept from being fixed and retried: 4xx
    // answers are replayed, so a fresh key is how to retry.
    let (bad, _) = post(json!({ "body_html": "" }), "k-2").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let (bad_again, headers) = post(json!({ "body_html": "" }), "k-2").await;
    assert_eq!(bad_again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(headers.get("idempotent-replayed").unwrap(), "true");

    // Keys belong to the account: another member's same key runs.
    let bob = app.member("bob").await;
    let (theirs, _) = app
        .call_with(
            Method::POST,
            "/api/v1/feed-posts",
            &bob.auth,
            Some(body),
            &[("idempotency-key", "k-1")],
        )
        .await;
    assert_eq!(theirs.status, StatusCode::CREATED);
    assert_ne!(theirs.body["id"], first.body["id"]);

    // A made-up credential records nothing.
    let kept = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM idempotency_keys")
            .fetch_one(app.state().db().rw())
            .await
            .unwrap()
    };
    let before = kept().await;
    let (guess, _) = app
        .call_with(
            Method::POST,
            "/api/v1/feed-posts",
            &Auth::Bearer("not-a-session".into()),
            Some(json!({ "body_html": "<p>x</p>" })),
            &[("idempotency-key", "k-9")],
        )
        .await;
    assert_eq!(guess.status, StatusCode::UNAUTHORIZED);
    assert_eq!(kept().await, before);

    // Sign-in and session routes are never recorded: their answers carry
    // credentials.
    let before = kept().await;
    let (out, headers) = app
        .call_with(
            Method::POST,
            "/api/v1/auth/logout",
            &bob.auth,
            Some(json!({})),
            &[("idempotency-key", "k-out")],
        )
        .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert!(headers.get("idempotent-replayed").is_none());
    assert_eq!(kept().await, before);

    // A signed-out session gets no stored answer back.
    let (replay, headers) = app
        .call_with(
            Method::POST,
            "/api/v1/feed-posts",
            &bob.auth,
            Some(json!({ "body_html": "<p>Once</p>" })),
            &[("idempotency-key", "k-1")],
        )
        .await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED);
    assert!(headers.get("idempotent-replayed").is_none());

    let (invalid, _) = post(json!({ "body_html": "<p>x</p>" }), "has space").await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.body["code"], "invalid_idempotency_key");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_socket_catches_up_then_pushes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    follow(&app, &bob, &ana).await;
    let post = say(&app, &ana, "Live").await;
    app.kernel.run_pending().await.unwrap();
    let page = app.get("/api/v1/feeds/home", &bob.auth).await.body;
    let shown = page["items"][0].clone();
    let start = sync(&app, &bob, json!({})).await;

    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: true }, shutdown.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let Auth::Bearer(token) = &bob.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();

    // Something changed while Bob was away.
    react(&app, &cyd, &shown).await;
    socket
        .send(Message::text(
            json!({
                "type": "hello",
                "cursor": start["cursor"],
                "holds": [hold(&shown)],
                "heads": { "home": post["id"] },
            })
            .to_string(),
        ))
        .await
        .unwrap();
    let mut next_sync = async || loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a frame")
            .unwrap()
            .unwrap();
        let Ok(text) = message.to_text() else {
            continue;
        };
        let frame: Value = serde_json::from_str(text).unwrap();
        if frame["type"] == "sync" {
            return frame;
        }
    };
    // The frame that answers hello says the frames' version.
    let answer = next_sync().await;
    assert_eq!(answer["protocol"], 1, "{answer}");
    let caught_up = &answer["data"];
    assert_eq!(caught_up["changes"][0]["id"], shown["id"]);
    assert_eq!(
        caught_up["changes"][0]["data"]["object"]["stats"]["reactions"],
        1
    );

    // While connected, a change to what Bob holds is pushed.
    let item = shown["object"]["id"].as_str().unwrap();
    let comment = app
        .post(
            &format!("/api/v1/content/{item}/comments"),
            &cyd.auth,
            json!({ "body": "Nice" }),
        )
        .await;
    assert!(comment.status.is_success(), "{}", comment.body);
    let later = next_sync().await;
    assert!(later.get("protocol").is_none(), "only the answer: {later}");
    let pushed = &later["data"];
    assert_eq!(pushed["changes"][0]["id"], shown["id"]);
    assert_eq!(
        pushed["changes"][0]["data"]["object"]["stats"]["comments"],
        1
    );

    // And so are new entries in his home feed.
    let newer = say(&app, &ana, "Newer").await;
    let entries = loop {
        let frame = next_sync().await;
        let entries = frame["data"]["lists"]["home"]["entries"].clone();
        if entries.as_array().is_some_and(|e| !e.is_empty()) {
            break entries;
        }
    };
    assert_eq!(entries[0]["id"], newer["id"]);

    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn moderators_hear_of_new_reports(pool: PgPool) {
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_admin::AdminModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mia").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = say(&app, &ana, "Report me").await;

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
    async fn frame(
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        kind: &str,
    ) -> Value {
        loop {
            let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
                .await
                .expect("a frame")
                .unwrap()
                .unwrap();
            let Ok(text) = message.to_text() else {
                continue;
            };
            let frame: Value = serde_json::from_str(text).unwrap();
            if frame["type"] == kind {
                return frame["data"].clone();
            }
        }
    }
    let subscribe =
        json!({ "type": "subscribe", "topics": ["queue.moderation", "admin.dashboard", "nope"] })
            .to_string();

    let (mut moderator, _) = connect(&mod_).await.unwrap();
    moderator
        .send(Message::text(subscribe.clone()))
        .await
        .unwrap();
    let answer = frame(&mut moderator, "subscribed").await;
    assert_eq!(answer["topics"], json!(["queue.moderation"]));
    assert_eq!(answer["refused"], json!(["admin.dashboard", "nope"]));

    let (mut member, _) = connect(&bob).await.unwrap();
    member.send(Message::text(subscribe)).await.unwrap();
    let refused = frame(&mut member, "subscribed").await;
    assert_eq!(refused["topics"], json!([]));

    let item = post["object"]["id"].as_str().unwrap();
    let reported = app
        .post(
            &format!("/api/v1/content/{item}/report"),
            &bob.auth,
            json!({ "reason": "spam" }),
        )
        .await;
    assert_eq!(reported.status, StatusCode::ACCEPTED, "{}", reported.body);
    let hint = frame(&mut moderator, "queue.moderation").await;
    assert_eq!(hint, json!({ "queue": "moderation" }));
    assert!(
        tokio::time::timeout(Duration::from_millis(500), async {
            frame(&mut member, "queue.moderation").await
        })
        .await
        .is_err(),
        "members don't hear of reports"
    );

    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
}

/// Two servers on one database, relaying over Valkey: a change made through
/// one reaches a socket on the other without `NOTIFY`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn valkey_carries_pushes_between_servers(pool: PgPool) {
    // Connections as a server configured with Valkey opens them.
    let options = (*pool.connect_options())
        .clone()
        .options([("una.realtime", "outbox")]);
    let outbox_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await
        .unwrap();
    let modules = || -> Vec<Arc<dyn una_kernel::Module>> {
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ]
    };
    let valkey = |config: &mut una_kernel::Config| {
        config.sections.insert(
            "realtime".into(),
            json!({ "valkey_url": "redis://127.0.0.1:56379" }),
        );
    };
    let writer = TestApp::with_config(&outbox_pool, modules(), valkey).await;
    let reader = TestApp::with_config(&outbox_pool, modules(), valkey).await;
    // Wait until the reader's Valkey subscriber is live before seeding so
    // every setup message published over Valkey is accounted for on `reader`.
    let sub_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !reader
        .state()
        .ext::<una_realtime::ValkeyStats>()
        .subscribed
        .load(std::sync::atomic::Ordering::Acquire)
    {
        assert!(
            tokio::time::Instant::now() < sub_deadline,
            "reader did not subscribe to Valkey in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let w_stats = writer.state().ext::<una_realtime::ValkeyStats>();
    let r_stats = reader.state().ext::<una_realtime::ValkeyStats>();
    let pub0 = w_stats.published.load(std::sync::atomic::Ordering::Acquire)
        + r_stats.published.load(std::sync::atomic::Ordering::Acquire);
    let recv0 = r_stats.received.load(std::sync::atomic::Ordering::Acquire);

    let (ana, bob) = (writer.member("ana").await, writer.member("bob").await);
    let post = say(&writer, &ana, "Over Valkey").await;
    writer.kernel.run_pending().await.unwrap();
    // Wait until setup's outbox rows have drained and reached `reader` so an
    // earlier Valkey message cannot arm the socket's 250 ms debounce timer and
    // race ahead of the reaction's Valkey push.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM realtime_outbox")
            .fetch_one(&pool)
            .await
            .unwrap();
        let published = w_stats.published.load(std::sync::atomic::Ordering::Acquire)
            + r_stats.published.load(std::sync::atomic::Ordering::Acquire)
            - pub0;
        let received = r_stats.received.load(std::sync::atomic::Ordering::Acquire) - recv0;
        if waiting == 0 && received >= published {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "Valkey did not settle before connecting (waiting={waiting}, published={published}, received={received})"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let shown = writer
        .get(
            &format!("/api/v1/activities/{}", post["id"].as_str().unwrap()),
            &bob.auth,
        )
        .await
        .body;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = reader.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let Auth::Bearer(token) = &bob.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
        .send(Message::text(
            json!({ "type": "hello", "holds": [hold(&shown)] }).to_string(),
        ))
        .await
        .unwrap();
    let mut next_sync = async || loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a frame")
            .unwrap()
            .unwrap();
        let Ok(text) = message.to_text() else {
            continue;
        };
        let frame: Value = serde_json::from_str(text).unwrap();
        if frame["type"] == "sync" {
            return frame["data"].clone();
        }
    };
    let first = next_sync().await;
    assert!(first["changes"].as_array().unwrap().is_empty(), "{first}");

    // Ana reacts through the other server: the item's new count reaches
    // Bob's socket over Valkey.
    let before = reader
        .state()
        .ext::<una_realtime::ValkeyStats>()
        .received
        .load(std::sync::atomic::Ordering::Relaxed);
    react(&writer, &ana, &shown).await;
    let pushed = next_sync().await;
    assert_eq!(pushed["changes"][0]["id"], shown["id"]);
    assert_eq!(
        pushed["changes"][0]["data"]["object"]["stats"]["reactions"],
        1
    );
    // A message from the setup can start Bob's round after the reaction
    // commits, so the push may reach him before the reaction's own message
    // is counted: wait for it rather than read the count once.
    let stats = reader.state().ext::<una_realtime::ValkeyStats>();
    let counted = tokio::time::timeout(Duration::from_secs(10), async {
        while stats.received.load(std::sync::atomic::Ordering::Relaxed) <= before {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(counted.is_ok(), "the push came over Valkey");
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM realtime_outbox")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(waiting, 0, "the outbox is drained");

    // Connections without the setting (psql, scripts) still NOTIFY, and
    // are still heard.
    sqlx::query("UPDATE content_stats SET comments = comments + 1 WHERE content_id = $1")
        .bind(
            shown["object"]["id"]
                .as_str()
                .unwrap()
                .parse::<i64>()
                .unwrap(),
        )
        .execute(&pool)
        .await
        .unwrap();
    let counted = next_sync().await;
    assert_eq!(
        counted["changes"][0]["data"]["object"]["stats"]["comments"],
        1
    );
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Serves `app` on a local port for sockets.
async fn serve(app: &TestApp) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

/// A socket for `who` that has said hello holding `holds`, and the answer.
async fn hello(address: std::net::SocketAddr, who: &Member, holds: Value) -> (Socket, Value) {
    let Auth::Bearer(token) = &who.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
        .send(Message::text(
            json!({ "type": "hello", "holds": holds }).to_string(),
        ))
        .await
        .unwrap();
    let first = next_sync_frame(&mut socket).await;
    (socket, first)
}

async fn next_sync_frame(socket: &mut Socket) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a frame")
            .unwrap()
            .unwrap();
        let Ok(text) = message.to_text() else {
            continue;
        };
        let frame: Value = serde_json::from_str(text).unwrap();
        if frame["type"] == "sync" {
            return frame["data"].clone();
        }
    }
}

/// A socket for `who` that has said nothing yet.
async fn connect(address: std::net::SocketAddr, who: &Member) -> Socket {
    let Auth::Bearer(token) = &who.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
}

async fn send_frame(socket: &mut Socket, frame: Value) {
    socket.send(Message::text(frame.to_string())).await.unwrap();
}

/// The next frame of `kind`, whole. Pings are passed over.
async fn next_frame(socket: &mut Socket, kind: &str) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a frame")
            .unwrap()
            .unwrap();
        let Message::Text(text) = message else {
            continue;
        };
        let frame: Value = serde_json::from_str(text.as_str()).unwrap();
        if frame["type"] == kind {
            return frame;
        }
    }
}

/// The code and reason the server closes `socket` with.
async fn closed_with(socket: &mut Socket) -> (u16, String) {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("the server closes")
            .expect("a close frame before the end")
            .unwrap();
        if let Message::Close(frame) = message {
            let frame = frame.expect("a close code");
            return (u16::from(frame.code), frame.reason.as_str().to_owned());
        }
    }
}

/// An app with nothing but the socket, and `[realtime]` as given.
async fn sockets_only(pool: &PgPool, realtime: Value) -> TestApp {
    TestApp::with_config(
        pool,
        vec![Arc::new(una_realtime::RealtimeModule)],
        move |config| {
            config.sections.insert("realtime".into(), realtime);
        },
    )
    .await
}

/// A server holding as many sockets as it may refuses the next handshake
/// as a request, so the client is told when to come back, and takes one
/// again when a place comes free.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_full_server_refuses_the_handshake(pool: PgPool) {
    let app = sockets_only(&pool, json!({ "max_connections": 1 })).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let address = serve(&app).await;
    let mut anas = connect(address, &ana).await;

    let Auth::Bearer(token) = &bob.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let refused = tokio_tungstenite::connect_async(request)
        .await
        .expect_err("the server is full");
    let tokio_tungstenite::tungstenite::Error::Http(response) = refused else {
        panic!("refused some other way: {refused:?}")
    };
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["retry-after"], "5");
    let problem: Value = serde_json::from_slice(response.body().as_deref().unwrap()).unwrap();
    assert_eq!(problem["code"], "overloaded");

    // The socket that was open is none the worse for it.
    send_frame(&mut anas, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut anas, "sync").await["protocol"], 1);

    // Its place is given back when it closes, and Bob gets it.
    anas.close(None).await.unwrap();
    let hub = app.state().ext::<una_realtime::Hub>();
    assert!(
        app.listen()
            .await
            .until(|| async { hub.connections() == 0 })
            .await
    );
    let mut bobs = connect(address, &bob).await;
    send_frame(&mut bobs, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut bobs, "sync").await["protocol"], 1);
}

/// One profile may have only so many sockets: the next is closed with
/// 1013, the ones it has stay, and other profiles connect as before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_with_too_many_sockets_is_closed_with_1013(pool: PgPool) {
    let app = sockets_only(&pool, json!({ "max_connections_per_profile": 1 })).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(
        discovery.body["realtime"]["limits"]["max_connections_per_profile"],
        1
    );
    let address = serve(&app).await;
    let mut first = connect(address, &ana).await;

    let mut second = connect(address, &ana).await;
    assert_eq!(
        closed_with(&mut second).await,
        (1013, "too_many_connections".to_owned())
    );
    // The refused socket never took a place.
    let hub = app.state().ext::<una_realtime::Hub>();
    assert_eq!(hub.connections(), 1);

    let mut bobs = connect(address, &bob).await;
    send_frame(&mut bobs, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut bobs, "sync").await["protocol"], 1);
    send_frame(&mut first, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut first, "sync").await["protocol"], 1);

    // Closing the first makes room for another of Ana's.
    first.close(None).await.unwrap();
    assert!(
        app.listen()
            .await
            .until(|| async { hub.connections() == 1 })
            .await
    );
    let mut third = connect(address, &ana).await;
    send_frame(&mut third, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut third, "sync").await["protocol"], 1);
}

/// A server that is stopping tells its sockets so, every one of them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn stopping_closes_sockets_with_1012(pool: PgPool) {
    let app = sockets_only(&pool, json!({})).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let address = serve(&app).await;
    // One that has said hello and one that has said nothing.
    let (mut anas, _) = hello(address, &ana, json!([])).await;
    let mut bobs = connect(address, &bob).await;

    app.shut_down();
    assert_eq!(
        closed_with(&mut anas).await,
        (1012, "restarting".to_owned())
    );
    assert_eq!(
        closed_with(&mut bobs).await,
        (1012, "restarting".to_owned())
    );
    // Their places are given back. The change listener has stopped with
    // everything else, so this waits by itself.
    let hub = app.state().ext::<una_realtime::Hub>();
    tokio::time::timeout(Duration::from_secs(10), async {
        while hub.connections() != 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("every socket left the hub");
}

/// `hello` may say the frames' version; the first sync frame after it,
/// always sent, says the one in use.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hello_agrees_on_the_protocol(pool: PgPool) {
    // Nothing but the socket: no source has anything to say, and hello is
    // answered all the same.
    let app = TestApp::new(&pool, vec![Arc::new(una_realtime::RealtimeModule)]).await;
    let bob = app.member("bob").await;
    let address = serve(&app).await;
    let mut socket = connect(address, &bob).await;

    // A client that says no version speaks 1.
    send_frame(&mut socket, json!({ "type": "hello" })).await;
    let answer = next_frame(&mut socket, "sync").await;
    assert_eq!(answer["protocol"], 1, "{answer}");
    assert_eq!(answer["data"]["changes"], json!([]));
    assert!(answer["data"]["cursor"].is_string(), "{answer}");

    // A newer client is answered in the newest version the server has, and
    // a second hello is answered like the first.
    send_frame(&mut socket, json!({ "type": "hello", "protocol": 7 })).await;
    assert_eq!(next_frame(&mut socket, "sync").await["protocol"], 1);
    send_frame(&mut socket, json!({ "type": "hello", "protocol": null })).await;
    assert_eq!(next_frame(&mut socket, "sync").await["protocol"], 1);

    // Only hello is answered when nothing changed.
    send_frame(&mut socket, json!({ "type": "sync" })).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(500), next_frame(&mut socket, "sync"))
            .await
            .is_err(),
        "a round with nothing to say sends nothing"
    );

    // A version that isn't a number, and a frame of no known type, are
    // refused; the socket stays open.
    for refused in [
        json!({ "type": "hello", "protocol": "1" }),
        json!({ "type": "hello", "protocol": -1 }),
        json!({ "type": "nope" }),
    ] {
        send_frame(&mut socket, refused).await;
        let error = next_frame(&mut socket, "error").await;
        assert_eq!(error["data"]["code"], "invalid_message", "{error}");
    }
    send_frame(&mut socket, json!({ "type": "hello", "protocol": 1 })).await;
    assert_eq!(next_frame(&mut socket, "sync").await["protocol"], 1);

    // A version the server doesn't speak any more: an error, then closed
    // with a code that says not to come back.
    send_frame(&mut socket, json!({ "type": "hello", "protocol": 0 })).await;
    let error = next_frame(&mut socket, "error").await;
    assert_eq!(error["data"]["code"], "unsupported_protocol", "{error}");
    assert_eq!(
        closed_with(&mut socket).await,
        (4400, "unsupported_protocol".to_owned())
    );
    for code in ["invalid_message", "unsupported_protocol"] {
        assert!(una_realtime::ERROR_CODES.contains(&code));
    }
}

/// A socket whose session ended or switched profile is closed with a code
/// that says which; other sockets stay open, a suspended account's too,
/// since the handshake would admit it again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_socket_closes_with_a_code_to_act_on(pool: PgPool) {
    // Sessions are read again every second rather than every half minute.
    let app = TestApp::with_config(
        &pool,
        vec![Arc::new(una_realtime::RealtimeModule)],
        |config| {
            config
                .sections
                .insert("realtime".into(), json!({ "check_seconds": 1 }));
        },
    )
    .await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let address = serve(&app).await;
    let mut anas = connect(address, &ana).await;
    let mut bobs = connect(address, &bob).await;
    let mut cyds = connect(address, &cyd).await;

    // Ana switches to another profile of hers.
    let studio = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Studio", "handle": "ana_studio" }),
        )
        .await;
    assert_eq!(studio.status, StatusCode::CREATED, "{}", studio.body);
    let switched = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": studio.body["id"] }),
        )
        .await;
    assert_eq!(switched.status, StatusCode::NO_CONTENT, "{}", switched.body);
    assert_eq!(
        closed_with(&mut anas).await,
        (4403, "profile_changed".to_owned())
    );

    // Bob signs out.
    let out = app.post("/api/v1/auth/logout", &bob.auth, json!({})).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT, "{}", out.body);
    assert_eq!(
        closed_with(&mut bobs).await,
        (4401, "session_ended".to_owned())
    );

    // Cyd's session went through the same checks and is still served.
    send_frame(&mut cyds, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut cyds, "sync").await["protocol"], 1);

    // Cyd's account is suspended. Her session still answers requests, with
    // the roles she has left, so the socket isn't closed with 4401: a client
    // told the session ended would find it hadn't. Two checks go by.
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(cyd.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    send_frame(&mut cyds, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut cyds, "sync").await["protocol"], 1);
    // And the handshake agrees: the same session connects again.
    let mut again = connect(address, &cyd).await;
    send_frame(&mut again, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut again, "sync").await["protocol"], 1);

    // Ana's session comes back as the profile it acts as now.
    let mut anas = connect(address, &ana).await;
    send_frame(&mut anas, json!({ "type": "hello" })).await;
    assert_eq!(next_frame(&mut anas, "sync").await["protocol"], 1);
}

/// Holds at the versions a socket has after `frame`, for the activities in `ids`.
fn holds_after(frame: &Value, ids: &[&Value]) -> Value {
    let changes = frame["changes"].as_array().unwrap();
    Value::Array(
        ids.iter()
            .filter_map(|id| {
                let change = changes.iter().find(|c| &&c["id"] == id)?;
                (change["gone"] != true).then(|| {
                    json!({ "type": "activity", "id": change["id"], "version": change["version"] })
                })
            })
            .collect(),
    )
}

fn sorted(changes: &Value) -> Vec<Value> {
    let mut changes = changes.as_array().cloned().unwrap_or_default();
    changes.sort_by_key(|c| c["id"].as_str().unwrap_or_default().to_owned());
    changes
}

/// Rounds started by items changing are answered for a server's sockets
/// in batches; each socket gets what its own `POST /sync` would answer:
/// its own reaction, only what it may see, tombstones for what it lost.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn batched_rounds_answer_each_viewer_as_sync_does(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
        app.member("eve").await,
    );
    app.grant(&eve, "moderator").await;
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Club", "visibility": "closed" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    app.post(
        &format!("/api/v1/groups/{group}/membership"),
        &bob.auth,
        json!({}),
    )
    .await;
    let public = say(&app, &ana, "Everyone").await;
    let club = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Members</p>", "context_id": group }),
        )
        .await
        .body;
    assert_eq!(club["object"]["audience"], "context");
    react(&app, &bob, &public).await;

    let address = serve(&app).await;
    let ids = [&public["id"], &club["id"]];
    let stale = json!([
        { "type": "activity", "id": public["id"], "version": "x" },
        { "type": "activity", "id": club["id"], "version": "x" },
    ]);
    let mut sockets = Vec::new();
    for who in [&ana, &bob, &cyd, &dan, &eve] {
        let (socket, first) = hello(address, who, stale.clone()).await;
        sockets.push((who, socket, holds_after(&first, &ids)));
    }
    // Cyd blocks Ana while connected: what Cyd holds of hers goes.
    app.post(
        &format!("/api/v1/profiles/{}/block", ana.profile_id),
        &cyd.auth,
        json!({}),
    )
    .await;

    // Bob comments on both: every socket holding either has a round.
    for item in [&public, &club] {
        let id = item["object"]["id"].as_str().unwrap();
        let reply = app
            .post(
                &format!("/api/v1/content/{id}/comments"),
                &bob.auth,
                json!({ "body": "Hi" }),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    for (who, socket, holds) in &mut sockets {
        let expected = sync(&app, who, json!({ "holds": holds.clone() })).await;
        // Changes may arrive over one round or two.
        let mut got: Vec<Value> = Vec::new();
        while got.len() < expected["changes"].as_array().unwrap().len() {
            let frame = next_sync_frame(socket).await;
            for change in frame["changes"].as_array().unwrap() {
                got.retain(|c| c["id"] != change["id"]);
                got.push(change.clone());
            }
        }
        assert_eq!(
            sorted(&Value::Array(got)),
            sorted(&expected["changes"]),
            "profile {}",
            who.profile_id
        );
    }
    // What each saw: Ana both, Bob both with his reaction, Dan and Eve the
    // public one (Eve moderates, which shows her no group she isn't in: A5),
    // Cyd neither (blocked).
    let seen = |n: usize| sockets[n].2.as_array().unwrap().len();
    assert_eq!(
        (seen(0), seen(1), seen(2), seen(3), seen(4)),
        (2, 2, 1, 1, 1)
    );
}

/// A change to an item many sockets hold costs the same queries for all
/// of them: one batch, not one round per socket.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_many_sockets_hold_is_answered_in_one_batch(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let post = say(&app, &ana, "Popular").await;
    let address = serve(&app).await;
    let holds = json!([{ "type": "activity", "id": post["id"], "version": "x" }]);
    let mut sockets = Vec::new();
    for n in 0..6 {
        let who = app.member(&format!("fan{n}")).await;
        let (socket, _) = hello(address, &who, holds.clone()).await;
        sockets.push(socket);
    }
    let fan = app.member("fan").await;
    let (_, statements) = app
        .statements(|| async {
            react(&app, &fan, &post).await;
            for socket in &mut sockets {
                let frame = next_sync_frame(socket).await;
                assert_eq!(
                    frame["changes"][0]["data"]["object"]["stats"]["reactions"],
                    1
                );
            }
        })
        .await;
    let calls = |needle: &str| -> i64 {
        statements
            .iter()
            .filter(|(q, _)| q.contains(needle))
            .map(|(_, n)| n)
            .sum()
    };
    let batches = calls("jsonb_to_recordset");
    assert!(
        (1..=2).contains(&batches),
        "{batches} batches for 6 sockets"
    );
    assert_eq!(calls("FROM reactions r WHERE r.profile_id = ANY"), batches);
}

/// A block takes what the sockets of both hold of the other at once,
/// without either client asking: a held activity comes back gone. Clients
/// of anyone else are told nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_block_takes_held_activities_from_open_sockets(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    say(&app, &ana, "Hello").await;
    let shown = app.get("/api/v1/feeds/public", &bob.auth).await.body["items"][0].clone();
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: true }, shutdown.clone());
    let address = serve(&app).await;
    let (mut bobs, first) = hello(address, &bob, json!([hold(&shown)])).await;
    assert_eq!(first["changes"], json!([]), "{first}");
    let (mut cyds, _) = hello(address, &cyd, json!([hold(&shown)])).await;

    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    let gone = loop {
        let frame = next_sync_frame(&mut bobs).await;
        if frame["changes"].as_array().is_some_and(|c| !c.is_empty()) {
            break frame["changes"].clone();
        }
    };
    assert_eq!(
        gone,
        json!([{ "type": "activity", "id": shown["id"], "version": null, "data": null, "gone": true }])
    );
    // Cyd's copy is as it was: no frame comes for it.
    let quiet = tokio::time::timeout(Duration::from_millis(800), next_sync_frame(&mut cyds)).await;
    assert!(
        quiet.is_err() || quiet.unwrap()["changes"] == json!([]),
        "cyd is told nothing"
    );

    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
}
