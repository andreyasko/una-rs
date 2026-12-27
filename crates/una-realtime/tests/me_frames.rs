//! The socket tells an account when what it may do changed: a `me` frame,
//! `getMe`'s answer, as soon as the change commits, and to nobody else.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use futures::future::BoxFuture;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use una_realtime::{Part, SyncCtx, SyncSource, SyncSources};
use una_testkit::{Auth, Member, TestApp};

async fn sign_up(app: &TestApp, name: &str) -> Member {
    let reply = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": format!("{name}@example.com"),
                "password": "a long passphrase",
                "display_name": name,
                "client": "native",
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    Member {
        auth: Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned()),
        account_id: serde_json::from_value(reply.body["account_id"].clone()).unwrap(),
        profile_id: serde_json::from_value(reply.body["profile"]["id"].clone()).unwrap(),
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(url: &str, member: &Member) -> Socket {
    let Auth::Bearer(token) = &member.auth else {
        unreachable!()
    };
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// The next frame of `kind`, skipping others, within `wait`.
async fn next_of(socket: &mut Socket, kind: &str, wait: Duration) -> Option<Value> {
    tokio::time::timeout(wait, async {
        while let Some(Ok(message)) = socket.next().await {
            let Ok(text) = message.to_text() else {
                continue;
            };
            let frame: Value = serde_json::from_str(text).unwrap_or_default();
            if frame["type"] == kind {
                return Some(frame);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_confirmed_email_reaches_the_accounts_socket_at_once(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(una_realtime::RealtimeModule)]).await;
    let ana = sign_up(&app, "ana").await;
    let bob = sign_up(&app, "bob").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let url = format!("ws://{address}/api/v1/realtime");

    let mut ana_socket = connect(&url, &ana).await;
    let mut bob_socket = connect(&url, &bob).await;
    // The seats are taken before the upgrade answers; the change comes after.
    una_identity::mark_email_verified(app.state().db(), ana.account_id)
        .await
        .unwrap();

    let frame = next_of(&mut ana_socket, "me", Duration::from_secs(10))
        .await
        .expect("a `me` frame once the email is confirmed");
    assert_eq!(frame["data"]["standing"]["state"], Value::Null);
    assert_eq!(frame["data"]["roles"], json!(["member"]));
    assert_eq!(frame["data"]["account"]["email_verified"], true);
    assert_eq!(frame["data"]["csrf_token"], Value::Null);
    let me = app.get("/api/v1/me", &ana.auth).await.body;
    assert_eq!(
        frame["data"]["permissions"], me["permissions"],
        "the frame is getMe's answer"
    );

    // Bob's account didn't change: nothing for him, though he is unconfirmed.
    assert!(
        next_of(&mut bob_socket, "me", Duration::from_millis(700))
            .await
            .is_none(),
        "another account's change sends nothing"
    );

    // A change that leaves the standing as it was says nothing either.
    sqlx::query("UPDATE accounts SET locale = 'ru' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    assert!(
        next_of(&mut ana_socket, "me", Duration::from_millis(700))
            .await
            .is_none(),
        "no `me` frame when roles and standing are as they were"
    );

    // A suspension reaches it the same way.
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    let frame = next_of(&mut ana_socket, "me", Duration::from_secs(10))
        .await
        .expect("a `me` frame once the account is suspended");
    assert_eq!(frame["data"]["standing"]["state"], "suspended");
    assert_eq!(frame["data"]["roles"], json!(["suspended"]));
}

/// The answer to `hello` says what the account may do then, as `getMe` does,
/// so a page that asked before a change it couldn't hear of can tell.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_first_frame_says_what_the_account_may_do(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(una_realtime::RealtimeModule)]).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let url = format!("ws://{address}/api/v1/realtime");
    let hello = async || {
        let mut socket = connect(&url, &ana).await;
        let hello = json!({ "type": "hello", "protocol": 1 }).to_string();
        socket.send(Message::Text(hello.into())).await.unwrap();
        let frame = next_of(&mut socket, "sync", Duration::from_secs(10)).await;
        frame.expect("an answer to `hello`")["rights"].clone()
    };
    let me = async |who: &Member| app.get("/api/v1/me", &who.auth).await.body["rights"].clone();

    let before = me(&ana).await;
    assert!(before.as_str().is_some_and(|r| r.len() == 16), "{before}");
    assert_eq!(hello().await, before);
    assert_eq!(me(&bob).await, before, "the same roles are the same rights");

    let mut open = connect(&url, &ana).await;
    let greeting = json!({ "type": "hello", "protocol": 1 }).to_string();
    open.send(Message::Text(greeting.into())).await.unwrap();
    let first = next_of(&mut open, "sync", Duration::from_secs(10)).await;
    assert_eq!(first.unwrap()["rights"], before);
    // A page has `before`; what a member may do changes; its socket opens.
    sqlx::query("INSERT INTO role_permissions (role, permission, allowed) VALUES ('member', 'identity.profiles.create', false)")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
    let after = hello().await;
    // A socket already open says it at its next round, and only once.
    open.send(Message::Text(r#"{"type":"sync"}"#.into()))
        .await
        .unwrap();
    let said = next_of(&mut open, "sync", Duration::from_secs(10)).await;
    assert_eq!(said.expect("a frame for the new rights")["rights"], after);
    open.send(Message::Text(r#"{"type":"sync"}"#.into()))
        .await
        .unwrap();
    let again = next_of(&mut open, "sync", Duration::from_millis(700)).await;
    assert!(again.is_none(), "{again:?}");
    assert_ne!(after, before);
    assert_eq!(after, me(&ana).await);

    // So is a role of the account's own.
    app.grant(&ana, "moderator").await;
    assert_ne!(hello().await, after);
    assert_eq!(me(&bob).await, after, "another account's role is not Bob's");
}

/// Fails the first round that asks it, as a database that timed out does.
#[derive(Default)]
struct FailsOnce(AtomicBool);

impl SyncSource for FailsOnce {
    fn name(&self) -> &'static str {
        "fails_once"
    }

    fn types(&self) -> &'static [&'static str] {
        &[]
    }

    fn sync<'a>(&'a self, _: SyncCtx<'a>) -> BoxFuture<'a, una_core::Result<Part>> {
        Box::pin(async move {
            if self.0.swap(true, Ordering::SeqCst) {
                Ok(Part::default())
            } else {
                Err(anyhow::anyhow!("the first round").into())
            }
        })
    }
}

/// The frame that answers `hello` says the rights when a later round sends
/// it: the page has nothing else to compare its own with.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_hello_answered_late_says_the_rights_too(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(una_realtime::RealtimeModule)]).await;
    app.state()
        .ext::<SyncSources>()
        .install(Arc::new(FailsOnce::default()));
    let ana = app.member("ana").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut socket = connect(&format!("ws://{address}/api/v1/realtime"), &ana).await;
    let hello = json!({ "type": "hello", "protocol": 1 }).to_string();
    socket.send(Message::Text(hello.into())).await.unwrap();
    let failed = next_of(&mut socket, "error", Duration::from_secs(10)).await;
    assert!(failed.is_some(), "the first round failed");

    // Any hint starts the next round.
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    una_realtime::publish(&mut conn, ana.profile_id, "test.hint", json!({}))
        .await
        .unwrap();
    drop(conn);
    let frame = next_of(&mut socket, "sync", Duration::from_secs(10)).await;
    let frame = frame.expect("the answer to `hello`");
    let me = app.get("/api/v1/me", &ana.auth).await.body;
    assert_eq!(frame["protocol"], 1);
    assert_eq!(frame["rights"], me["rights"]);
}
