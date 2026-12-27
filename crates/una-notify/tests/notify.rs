#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use futures::StreamExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_util::sync::CancellationToken;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_kernel::Roles;
use una_testkit::{Auth, Member, TestApp, racing};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
        ],
    )
    .await
}

async fn item(app: &TestApp, author: &Member, audience: Audience) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut conn, id, &new).await.unwrap();
    id
}

async fn notifications(app: &TestApp, member: &Member) -> Vec<Value> {
    app.kernel.run_pending().await.unwrap();
    app.get("/api/v1/notifications", &member.auth).await.body["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn kinds(list: &[Value]) -> Vec<(&str, i64)> {
    list.iter()
        .map(|n| (n["kind"].as_str().unwrap(), n["actors"].as_i64().unwrap()))
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn follows_coalesce_until_read(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    for fan in [&bob, &cyd] {
        app.post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &fan.auth,
            json!({}),
        )
        .await;
    }
    let list = notifications(&app, &ana).await;
    assert_eq!(kinds(&list), [("graph.followed", 2)]);
    assert_eq!(list[0]["actor"]["handle"], "cyd");
    assert_eq!(
        app.get("/api/v1/notifications/unread-count", &ana.auth)
            .await
            .body["unread"],
        1
    );

    assert_eq!(
        app.post("/api/v1/notifications/read", &ana.auth, json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get("/api/v1/notifications/unread-count", &ana.auth)
            .await
            .body["unread"],
        0
    );
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &dee.auth,
        json!({}),
    )
    .await;
    let list = notifications(&app, &ana).await;
    assert_eq!(kinds(&list), [("graph.followed", 1), ("graph.followed", 2)]);
    assert_eq!(
        (list[0]["read"].as_bool(), list[1]["read"].as_bool()),
        (Some(false), Some(true))
    );

    // A redelivered event doesn't count twice.
    sqlx::query("UPDATE outbox SET dispatched_at = NULL")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        kinds(&notifications(&app, &ana).await),
        [("graph.followed", 1), ("graph.followed", 2)]
    );
    assert!(
        notifications(&app, &bob).await.is_empty(),
        "followers aren't notified of their own follow"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn comments_replies_reactions_and_mentions(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = item(&app, &ana, Audience::Public).await;
    let comments = format!("/api/v1/content/{post}/comments");

    let comment = app
        .post(&comments, &bob.auth, json!({ "body": "First! cc @cyd" }))
        .await
        .body;
    app.post(
        &comments,
        &ana.auth,
        json!({ "body": "Welcome", "parent_id": comment["id"] }),
    )
    .await;
    app.post(
        &comments,
        &cyd.auth,
        json!({ "body": "Me too", "parent_id": comment["id"] }),
    )
    .await;
    for fan in [&bob, &cyd] {
        app.put(
            &format!("/api/v1/content/{post}/reaction"),
            &fan.auth,
            json!({ "kind": "like" }),
        )
        .await;
    }
    app.put(
        &format!("/api/v1/content/{post}/reaction"),
        &ana.auth,
        json!({ "kind": "love" }),
    )
    .await;

    let ana_list = notifications(&app, &ana).await;
    assert_eq!(
        kinds(&ana_list),
        [("social.reacted", 2), ("social.comment", 2)]
    );
    assert_eq!(ana_list[1]["object_id"], post.to_string());
    let bob_list = notifications(&app, &bob).await;
    assert_eq!(
        kinds(&bob_list),
        [("social.reply", 2)],
        "replies to bob's comment; the post author's reply counts too"
    );
    assert_eq!(
        kinds(&notifications(&app, &cyd).await),
        [("social.mentioned", 1)]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nobody_hears_about_content_they_cannot_see(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let private = item(&app, &ana, Audience::Private).await;
    let mut tx = app.state().db().rw().begin().await.unwrap();
    una_social::index_text(
        &mut tx,
        app.state(),
        private,
        ana.profile_id,
        "Note to self about @bob",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(notifications(&app, &bob).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn websocket_pushes_only_the_profiles_own_events(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: true }, shutdown.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let url = format!("ws://{address}/api/v1/realtime");
    let connect = |token: Option<&str>, origin: Option<&str>| {
        let mut request = url.as_str().into_client_request().unwrap();
        if let Some(token) = token {
            request.headers_mut().insert(
                "authorization",
                HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
            );
        }
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", HeaderValue::from_str(origin).unwrap());
        }
        tokio_tungstenite::connect_async(request)
    };
    let token = |m: &Member| match &m.auth {
        Auth::Bearer(t) => t.clone(),
        Auth::None => unreachable!(),
    };
    assert!(connect(None, None).await.is_err(), "guests can't connect");
    assert!(
        connect(Some(&token(&ana)), Some("https://evil.example"))
            .await
            .is_err(),
        "foreign origins can't connect"
    );

    let (mut ana_socket, _) = connect(Some(&token(&ana)), Some("https://app.example"))
        .await
        .unwrap();
    let (mut bob_socket, _) = connect(Some(&token(&bob)), None).await.unwrap();
    // Let the realtime listener subscribe before anything is published.
    tokio::time::sleep(Duration::from_millis(300)).await;
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;

    let message = tokio::time::timeout(Duration::from_secs(10), ana_socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
    assert_eq!(
        (message["type"].as_str(), message["data"]["unread"].as_i64()),
        (Some("notification"), Some(1))
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(500), bob_socket.next())
            .await
            .is_err(),
        "bob gets nothing"
    );

    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
}

async fn told(pool: &PgPool, member: &Member) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notifications WHERE recipient_id = $1")
        .bind(member.profile_id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Deletes the member's account, and erases what notifications kept of it.
async fn erase(app: &TestApp, member: &Member) {
    app.confirm(member).await;
    let deleted = app.post("/api/v1/me/delete", &member.auth, json!({})).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
}

/// The channels of a fan-out are read before its first row is written, and
/// a recipient may be gone by its turn.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_recipient_deleted_during_a_fan_out_is_told_nothing(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    app.kernel.run_pending().await.unwrap();
    // Holds the write back once the channels are read.
    let event = app.state().new_id().unwrap();
    let mut held = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO notification_deliveries (event_id, recipient_id) VALUES ($1, $2)")
        .bind(event.get())
        .bind(ana.profile_id.get())
        .execute(&mut *held)
        .await
        .unwrap();
    let mut note = una_notify::Note::from_site(ana.profile_id, "graph.followed", "late".into());
    note.data = json!({});
    let mut writing = std::pin::pin!(una_notify::deliver(app.state(), event, note));
    let wait = Duration::from_secs(1);
    assert!(tokio::time::timeout(wait, &mut writing).await.is_err());

    erase(&app, &ana).await;
    held.rollback().await.unwrap();
    writing.await.unwrap();
    assert_eq!(told(&pool, &ana).await, 0);
}

/// One whose writing began before the profile went: what erases its
/// notifications waits for it, and takes it too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_notification_under_way_as_its_profile_goes_is_erased(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.kernel.run_pending().await.unwrap();
    // Jobs run at once on a server; here one that waits for the same row
    // would hold back the one this is about.
    sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ($1)")
        .bind("event:identity.profile_deleted:identity.forget_profile")
        .execute(&pool)
        .await
        .unwrap();
    let mut writing = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO notifications (id, recipient_id, kind, group_key, last_event)
         VALUES ($1, $1, 'graph.followed', 'late', 1)",
    )
    .bind(ana.profile_id.get())
    .execute(&mut *writing)
    .await
    .unwrap();

    let mut erasing = std::pin::pin!(erase(&app, &ana));
    let wait = Duration::from_secs(3);
    let waits = tokio::time::timeout(wait, &mut erasing).await.is_err();
    writing.commit().await.unwrap();
    if waits {
        erasing.await;
    }
    assert_eq!(told(&pool, &ana).await, 0);
}
