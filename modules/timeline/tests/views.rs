//! Views in the change stream (docs/sync-design.md, section 2, "Views"):
//! an item's and a profile's layout page held as `page`, a profile's
//! connections as `connections`, each answered again only when it is
//! different, and a tombstone once the viewer may no longer see it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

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
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_admin::AdminModule),
            Arc::new(una_layout::LayoutModule),
        ],
    )
    .await
}

async fn sync(app: &TestApp, who: &Member, holds: Value) -> Value {
    let reply = app
        .post("/api/v1/sync", &who.auth, json!({ "holds": holds }))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

async fn resolve(app: &TestApp, who: &Member, path: &str) -> Value {
    let reply = app
        .get(
            &format!("/api/v1/layout/resolve?platform=web&path={path}"),
            &who.auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

fn changes<'a>(answer: &'a Value, kind: &str) -> Vec<&'a Value> {
    answer["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == kind)
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_held_page_comes_back_only_when_it_changes_and_goes_with_its_item(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let reader = app.member("reader").await;
    let post = app
        .post(
            "/api/v1/feed-posts",
            &author.auth,
            json!({ "body_html": "<p>Kept</p>", "audience": "public" }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    let item = post.body["object"]["id"].as_str().unwrap().to_owned();
    let page = resolve(&app, &reader, &format!("/feed-posts/{item}")).await;
    let version = page["version"].as_str().unwrap().to_owned();
    assert_eq!(version.len(), 16, "a page carries its version: {page}");
    let again = resolve(&app, &reader, &format!("/feed-posts/{item}")).await;
    assert_eq!(
        again["version"], page["version"],
        "the same page twice is the same version"
    );

    // Held at the version it came with: nothing to send.
    let held = json!([{ "type": "page", "id": item, "version": version }]);
    let answer = sync(&app, &reader, held.clone()).await;
    assert!(changes(&answer, "page").is_empty(), "{answer}");
    // Held at none (a copy whose version isn't known): the page whole, at the version resolve gives.
    let answer = sync(
        &app,
        &reader,
        json!([{ "type": "page", "id": item, "version": "" }]),
    )
    .await;
    let sent = changes(&answer, "page");
    assert_eq!(sent.len(), 1, "{answer}");
    assert_eq!(sent[0]["version"], page["version"]);
    assert_eq!(sent[0]["data"]["version"], page["version"]);
    assert_eq!(sent[0]["data"]["uri"], "/feed-posts/{id}");

    // A comment changes the page: sent again, at the version resolve now gives.
    let comment = app
        .post(
            &format!("/api/v1/content/{item}/comments"),
            &author.auth,
            json!({ "body": "A comment" }),
        )
        .await;
    assert_eq!(comment.status, StatusCode::CREATED, "{}", comment.body);
    let answer = sync(&app, &reader, held.clone()).await;
    let sent = changes(&answer, "page");
    assert_eq!(sent.len(), 1, "{answer}");
    let now = resolve(&app, &reader, &format!("/feed-posts/{item}")).await;
    assert_eq!(sent[0]["version"], now["version"]);
    assert_ne!(now["version"], page["version"]);

    // Deleted: a tombstone, and so for an id that names nothing.
    let deleted = app
        .delete(&format!("/api/v1/feed-posts/{item}"), &author.auth)
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);
    let answer = sync(
        &app,
        &reader,
        json!([
            { "type": "page", "id": item, "version": now["version"] },
            { "type": "page", "id": "42", "version": "" },
        ]),
    )
    .await;
    let gone: Vec<&str> = changes(&answer, "page")
        .iter()
        .filter(|c| c["gone"] == true)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(gone, vec![item.as_str(), "42"], "{answer}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_page_and_connections_are_held_and_go_across_a_block(pool: PgPool) {
    let app = app(&pool).await;
    let them = app.member("theirs").await;
    let me = app.member("viewer").await;
    let page = resolve(&app, &me, &format!("/people/{}", them.profile_id)).await;
    let connections = app
        .get(
            &format!("/api/v1/profiles/{}/connections", them.profile_id),
            &me.auth,
        )
        .await;
    assert_eq!(connections.status, StatusCode::OK);
    let holds = |connections: &str| {
        json!([
            { "type": "page", "id": them.profile_id.to_string(), "version": page["version"] },
            { "type": "connections", "id": them.profile_id.to_string(), "version": connections },
        ])
    };
    // The connections, held at none, come whole; then at their version, not again.
    let answer = sync(&app, &me, holds("")).await;
    assert!(changes(&answer, "page").is_empty(), "{answer}");
    let sent = changes(&answer, "connections");
    assert_eq!(sent.len(), 1, "{answer}");
    assert_eq!(sent[0]["data"]["followers"], 0);
    let version = sent[0]["version"].as_str().unwrap().to_owned();
    assert!(changes(&sync(&app, &me, holds(&version)).await, "connections").is_empty());

    // Following them: the connections answer anew.
    let followed = app
        .post(
            &format!("/api/v1/profiles/{}/follow", them.profile_id),
            &me.auth,
            json!({}),
        )
        .await;
    assert!(followed.status.is_success(), "{}", followed.body);
    let answer = sync(&app, &me, holds(&version)).await;
    let sent = changes(&answer, "connections");
    assert_eq!(sent.len(), 1, "{answer}");
    assert_eq!(sent[0]["data"]["viewer"]["following"], true);

    // Blocked by them: the page comes again as anyone it shuts out is answered it (the restricted copy, no timeline),
    // so nothing kept of it before is left.
    let blocked = app
        .post(
            &format!("/api/v1/profiles/{}/block", me.profile_id),
            &them.auth,
            json!({}),
        )
        .await;
    assert!(blocked.status.is_success(), "{}", blocked.body);
    let answer = sync(&app, &me, holds(&version)).await;
    let sent = changes(&answer, "page");
    assert_eq!(sent.len(), 1, "{answer}");
    let blocks: Vec<&Value> = sent[0]["data"]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["blocks"].as_array().unwrap())
        .collect();
    assert!(
        blocks
            .iter()
            .all(|b| !b["kind"].as_str().unwrap().starts_with("timeline.")),
        "{answer}"
    );
    let header = blocks
        .iter()
        .find(|b| b["kind"] == "identity.profile")
        .unwrap();
    assert_eq!(header["data"]["restricted"], true, "{answer}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn views_are_bounded(pool: PgPool) {
    let app = app(&pool).await;
    let me = app.member("viewer").await;
    let holds: Vec<Value> = (1..=(una_realtime::MAX_VIEWS + 1))
        .map(|n| json!({ "type": "page", "id": n.to_string(), "version": "" }))
        .collect();
    let reply = app
        .post("/api/v1/sync", &me.auth, json!({ "holds": holds }))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn socket_for(app: &TestApp, who: &Member) -> Socket {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let una_testkit::Auth::Bearer(token) = &who.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        axum::http::HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

async fn sync_frame(socket: &mut Socket) -> Value {
    use futures::StreamExt;
    loop {
        let message = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next())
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

/// On the socket, as the web app's worker holds it: a page held at the version kept is checked as it is held, and
/// what changed since comes in the next frame.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_page_held_on_the_socket_is_checked_as_it_is_held(pool: PgPool) {
    use futures::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let app = app(&pool).await;
    let author = app.member("author").await;
    let reader = app.member("reader").await;
    let post = app
        .post(
            "/api/v1/feed-posts",
            &author.auth,
            json!({ "body_html": "<p>Held</p>", "audience": "public" }),
        )
        .await;
    let item = post.body["object"]["id"].as_str().unwrap().to_owned();
    let page = resolve(&app, &reader, &format!("/feed-posts/{item}")).await;
    let mut socket = socket_for(&app, &reader).await;
    socket
        .send(Message::text(
            json!({ "type": "hello", "holds": [] }).to_string(),
        ))
        .await
        .unwrap();
    sync_frame(&mut socket).await;
    let comment = app
        .post(
            &format!("/api/v1/content/{item}/comments"),
            &author.auth,
            json!({ "body": "Meanwhile" }),
        )
        .await;
    assert_eq!(comment.status, StatusCode::CREATED);
    let hold = json!({ "type": "hold", "holds": [{ "type": "page", "id": item, "version": page["version"] }] });
    socket.send(Message::text(hold.to_string())).await.unwrap();
    let frame = sync_frame(&mut socket).await;
    let sent = changes(&frame, "page");
    assert_eq!(sent.len(), 1, "{frame}");
    assert_ne!(sent[0]["version"], page["version"]);
}

/// Rounds over held items are batched for many connections: one that holds
/// more views than a request may still has the first `MAX_VIEWS` checked,
/// and another connection's round in the same batch is answered as ever.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn too_many_views_on_one_socket_fail_nobody_elses_round(pool: PgPool) {
    use futures::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let app = app(&pool).await;
    let author = app.member("author").await;
    let reader = app.member("reader").await;
    let greedy = app.member("greedy").await;
    let post = app
        .post(
            "/api/v1/feed-posts",
            &author.auth,
            json!({ "body_html": "<p>Batched</p>", "audience": "public" }),
        )
        .await;
    let item = post.body["object"]["id"].as_str().unwrap().to_owned();
    let page = resolve(&app, &reader, &format!("/feed-posts/{item}")).await;
    let mut mine = socket_for(&app, &reader).await;
    let mut theirs = socket_for(&app, &greedy).await;
    for socket in [&mut mine, &mut theirs] {
        socket
            .send(Message::text(
                json!({ "type": "hello", "holds": [] }).to_string(),
            ))
            .await
            .unwrap();
        sync_frame(socket).await;
    }
    let comment = app
        .post(
            &format!("/api/v1/content/{item}/comments"),
            &author.auth,
            json!({ "body": "Meanwhile" }),
        )
        .await;
    assert_eq!(comment.status, StatusCode::CREATED);
    let many: Vec<Value> = (1..=(una_realtime::MAX_VIEWS + 1))
        .map(|n| json!({ "type": "page", "id": n.to_string(), "version": "" }))
        .collect();
    let greedy_hold = json!({ "type": "hold", "holds": many });
    let my_hold = json!({ "type": "hold", "holds": [{ "type": "page", "id": item, "version": page["version"] }] });
    theirs
        .send(Message::text(greedy_hold.to_string()))
        .await
        .unwrap();
    mine.send(Message::text(my_hold.to_string())).await.unwrap();
    let frame = sync_frame(&mut mine).await;
    let sent = changes(&frame, "page");
    assert_eq!(sent.len(), 1, "{frame}");
    assert_ne!(sent[0]["version"], page["version"]);
    // The greedy one's first views are answered (as tombstones: those ids name nothing).
    let frame = sync_frame(&mut theirs).await;
    assert_eq!(
        changes(&frame, "page").len(),
        una_realtime::MAX_VIEWS,
        "{frame}"
    );
}
