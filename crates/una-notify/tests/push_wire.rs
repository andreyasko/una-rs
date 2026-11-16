//! APNs and FCM as they see us: a local server stands in for each, and
//! checks the requests (HTTP/2 for APNs, the signed tokens, the headers and
//! the payload) and answers what the services answer, so a device they no
//! longer know is removed, refusals count, and a busy service is tried
//! again later.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair,
    RSA_PKCS1_2048_8192_SHA256, RsaKeyPair, UnparsedPublicKey,
};
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response, Version};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_kernel::{Environment, PushService};
use una_notify::push::{PushConfig, PushTransport, Pusher};
use una_testkit::{Member, TestApp};

const APNS_TOKEN: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
const FCM_TOKEN: &str = "fcm-device:token_1";
const RSA_KEY: &str = include_str!("fixtures/test-service-account-key.pem");

/// A request the stand-in received.
#[derive(Debug, Clone)]
struct Seen {
    version: Version,
    path: String,
    headers: HashMap<String, String>,
    body: Bytes,
}

impl Seen {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// A status, a JSON body and headers.
type Answer = (u16, Value, Vec<(&'static str, &'static str)>);

/// What the stand-in answers: queued answers in turn, then 200. A string
/// body is sent as it is, anything else as JSON. Its token
/// endpoint (`/token`) hands out `access-1`, `access-2` ...
#[derive(Default)]
struct Service {
    seen: Mutex<Vec<Seen>>,
    answers: Mutex<VecDeque<Answer>>,
}

impl Service {
    fn answer_next(&self, status: u16, body: Value, headers: Vec<(&'static str, &'static str)>) {
        self.answers
            .lock()
            .unwrap()
            .push_back((status, body, headers));
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    async fn handle(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let version = request.version();
        let path = request.uri().path().to_owned();
        let headers = request
            .headers()
            .iter()
            .map(|(n, v)| (n.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
            .collect();
        let body = request.into_body().collect().await.unwrap().to_bytes();
        let tokens_given = {
            let mut seen = self.seen.lock().unwrap();
            seen.push(Seen {
                version,
                path: path.clone(),
                headers,
                body,
            });
            seen.iter().filter(|s| s.path == "/token").count()
        };
        let (status, body, extra) = if path == "/token" {
            (
                200,
                json!({ "access_token": format!("access-{tokens_given}"), "expires_in": 3600, "token_type": "Bearer" }),
                Vec::new(),
            )
        } else {
            self.answers.lock().unwrap().pop_front().unwrap_or((
                200,
                json!({ "name": "projects/una-test/messages/1" }),
                Vec::new(),
            ))
        };
        let mut response = Response::builder()
            .status(status)
            .header("content-type", "application/json");
        for (name, value) in extra {
            response = response.header(name, value);
        }
        // A string is sent as it is: a page some proxy answers with.
        let body = match body {
            Value::String(text) => text,
            other => other.to_string(),
        };
        response.body(Full::new(Bytes::from(body))).unwrap()
    }
}

/// Serves `service` on this machine, over HTTP/1.1 and cleartext HTTP/2;
/// answers its base URL.
async fn serve(service: Arc<Service>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let service = service.clone();
            tokio::spawn(async move {
                let handler = hyper::service::service_fn(move |request| {
                    let service = service.clone();
                    async move { Ok::<_, Infallible>(service.handle(request).await) }
                });
                let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                    .serve_connection(TokioIo::new(stream), handler)
                    .await;
            });
        }
    });
    format!("http://{address}")
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = STANDARD.encode(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        lines.join("\n")
    )
}

/// A fresh `.p8`-style key and its public key.
fn apns_key() -> (String, Vec<u8>) {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref()).unwrap();
    (
        pem("PRIVATE KEY", pkcs8.as_ref()),
        pair.public_key().as_ref().to_vec(),
    )
}

/// The header and claims of a JWT, once its signature checks out.
fn verified(token: &str, check: impl FnOnce(&[u8], &[u8])) -> (Value, Value) {
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3, "{token}");
    let signed = format!("{}.{}", parts[0], parts[1]);
    check(
        signed.as_bytes(),
        &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
    );
    let decode = |part: &str| -> Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
    };
    (decode(parts[0]), decode(parts[1]))
}

fn modules() -> Vec<Arc<dyn una_kernel::Module>> {
    vec![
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

async fn app(pool: &PgPool, push: Value) -> TestApp {
    TestApp::with_config(pool, modules(), |config| {
        config.sections.insert("push".into(), push);
    })
    .await
}

async fn apns_app(pool: &PgPool, service: &Arc<Service>) -> (TestApp, Vec<u8>) {
    let base = serve(service.clone()).await;
    let (key, public) = apns_key();
    let app = app(
        pool,
        json!({
            "transport": "send",
            // More than these tests send a device in a minute.
            "per_minute": 1000,
            "providers": ["apns"],
            "apns_url": base,
            "apns_key": key,
            "apns_key_id": "KEYID12345",
            "apns_team_id": "TEAMID1234",
            "apns_topic": "com.example.app",
        }),
    )
    .await;
    (app, public)
}

async fn fcm_app(pool: &PgPool, service: &Arc<Service>) -> (TestApp, String) {
    let base = serve(service.clone()).await;
    let token_url = format!("{base}/token");
    let account = json!({
        "type": "service_account",
        "project_id": "una-test",
        "private_key_id": "kid-1",
        "private_key": RSA_KEY,
        "client_email": "push@una-test.iam.gserviceaccount.com",
        "token_uri": "https://oauth2.googleapis.com/token",
    });
    let app = app(
        pool,
        json!({
            "transport": "send",
            // More than these tests send a device in a minute.
            "per_minute": 1000,
            "providers": ["fcm"],
            "fcm_url": base,
            "fcm_token_url": token_url,
            "fcm_service_account": account.to_string(),
        }),
    )
    .await;
    (app, token_url)
}

async fn register(app: &TestApp, member: &Member, provider: &str, token: &str) -> Id {
    let reply = app
        .post(
            "/api/v1/me/push-devices",
            &member.auth,
            json!({ "provider": provider, "token": token }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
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

async fn failures(app: &TestApp, device: Id) -> Option<i32> {
    sqlx::query_scalar("SELECT failures FROM push_devices WHERE id = $1")
        .bind(device.get())
        .fetch_optional(app.state().db().rw())
        .await
        .unwrap()
}

async fn notification_id(app: &TestApp, recipient: Id) -> String {
    let id: i64 = sqlx::query_scalar("SELECT id FROM notifications WHERE recipient_id = $1")
        .bind(recipient.get())
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    id.to_string()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn apns_is_sent_over_http2_with_a_cached_provider_token(pool: PgPool) {
    let service = Arc::new(Service::default());
    let (app, public) = apns_app(&pool, &service).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let device = register(&app, &ana, "apns", APNS_TOKEN).await;
    follow(&app, &bob, &ana).await;

    let seen = service.seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let request = &seen[0];
    assert_eq!(request.version, Version::HTTP_2);
    assert_eq!(request.path, format!("/3/device/{APNS_TOKEN}"));
    let id = notification_id(&app, ana.profile_id).await;
    assert_eq!(request.header("apns-topic"), "com.example.app");
    assert_eq!(request.header("apns-push-type"), "alert");
    assert_eq!(request.header("apns-priority"), "10");
    assert_eq!(request.header("apns-collapse-id"), id);
    assert_eq!(
        request.json(),
        json!({
            "aps": {
                "alert": { "title": "New follower", "body": "bob started following you" },
                "badge": 1,
                "sound": "default",
            },
            "kind": "graph.followed",
            "notification_id": id,
            "path": format!("/profiles/{}", bob.profile_id),
            "profile_id": ana.profile_id.to_string(),
        })
    );
    let bearer = request
        .header("authorization")
        .strip_prefix("bearer ")
        .or_else(|| request.header("authorization").strip_prefix("Bearer "))
        .unwrap()
        .to_owned();
    let (header, claims) = verified(&bearer, |signed, signature| {
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &public)
            .verify(signed, signature)
            .expect("signed with the configured key");
    });
    assert_eq!(header["alg"], "ES256");
    assert_eq!(header["kid"], "KEYID12345");
    assert_eq!(claims["iss"], "TEAMID1234");
    assert!(claims["iat"].as_i64().unwrap() > 1_700_000_000);
    assert_eq!(failures(&app, device).await, Some(0));

    // The next push carries the same token.
    follow(&app, &cyd, &ana).await;
    let seen = service.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(
        seen[1].header("authorization"),
        seen[0].header("authorization")
    );
    assert_eq!(
        seen[1].json()["aps"]["alert"]["body"],
        "cyd and one other started following you"
    );

    // Apple no longer knows the device: it's removed.
    service.answer_next(
        410,
        json!({ "reason": "Unregistered", "timestamp": 1 }),
        Vec::new(),
    );
    let dan = app.member("dan").await;
    follow(&app, &dan, &ana).await;
    assert_eq!(service.seen().len(), 3);
    assert_eq!(failures(&app, device).await, None);
    let eve = app.member("eve").await;
    follow(&app, &eve, &ana).await;
    assert_eq!(service.seen().len(), 3);
}

/// The push jobs waiting to be tried again, and the error each failed with.
async fn errored(app: &TestApp) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT last_error FROM jobs WHERE kind = 'notify.push' AND last_error IS NOT NULL",
    )
    .fetch_all(app.state().db().rw())
    .await
    .unwrap()
}

/// Forgets the push jobs waiting to be tried again, so a later step doesn't
/// run them.
async fn forget_retries(app: &TestApp) {
    sqlx::query("DELETE FROM jobs WHERE kind = 'notify.push'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn apns_is_tried_later_and_only_the_token_blames_the_device(pool: PgPool) {
    let service = Arc::new(Service::default());
    let (app, _) = apns_app(&pool, &service).await;
    let ana = app.member("ana").await;
    let device = register(&app, &ana, "apns", APNS_TOKEN).await;

    // Busy: tried again after what it asked, by another job.
    service.answer_next(
        429,
        json!({ "reason": "TooManyRequests" }),
        vec![("retry-after", "120")],
    );
    let bob = app.member("bob").await;
    follow(&app, &bob, &ana).await;
    assert_eq!(service.seen().len(), 1);
    let (attempt, wait): (i64, f64) = sqlx::query_as(
        "SELECT (payload->>'attempt')::bigint, extract(epoch FROM run_at - now())::float8
         FROM jobs WHERE kind = 'notify.push'",
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(attempt, 1);
    assert!(wait > 100.0, "{wait}");
    assert_eq!(failures(&app, device).await, Some(0));
    // Its time comes, and it goes out.
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.push'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(service.seen().len(), 2);

    // Our configuration, our key, a path, Apple failing, a proxy's page:
    // the job fails and is tried again, and the device stays as it was.
    // (Sign-ups are rate limited, so one of each kind of answer.)
    let ours: [(u16, Value); 6] = [
        (400, json!({ "reason": "BadTopic" })),
        (400, json!({ "reason": "TopicDisallowed" })),
        (403, json!({ "reason": "InvalidProviderToken" })),
        (404, json!({ "reason": "BadPath" })),
        (500, json!({ "reason": "InternalServerError" })),
        (502, json!("<html><body>Bad gateway</body></html>")),
    ];
    for (n, (status, body)) in ours.into_iter().enumerate() {
        service.answer_next(status, body, Vec::new());
        let fan = app.member(&format!("fan{n}")).await;
        follow(&app, &fan, &ana).await;
        assert_eq!(failures(&app, device).await, Some(0), "after {status}");
        let errors = errored(&app).await;
        assert_eq!(errors.len(), 1, "after {status}: {errors:?}");
        assert!(errors[0].contains("APNs refused"), "{}", errors[0]);
        assert!(!errors[0].contains(APNS_TOKEN), "{}", errors[0]);
        forget_retries(&app).await;
    }
    assert_eq!(service.seen().len(), 8);

    // A token Apple doesn't take for this app: removed at once.
    service.answer_next(
        400,
        json!({ "reason": "DeviceTokenNotForTopic" }),
        Vec::new(),
    );
    let cyd = app.member("cyd").await;
    follow(&app, &cyd, &ana).await;
    assert_eq!(failures(&app, device).await, None);
    assert!(errored(&app).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_provider_out_of_reach_never_has_the_token_in_the_error(pool: PgPool) {
    // A port nothing listens on.
    let closed = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap()
    };
    let (key, _) = apns_key();
    let app = app(
        &pool,
        json!({
            "transport": "send",
            // More than these tests send a device in a minute.
            "per_minute": 1000,
            "providers": ["apns"],
            "apns_url": format!("http://{closed}"),
            "apns_key": key,
            "apns_key_id": "KEYID12345",
            "apns_team_id": "TEAMID1234",
            "apns_topic": "com.example.app",
        }),
    )
    .await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let device = register(&app, &ana, "apns", APNS_TOKEN).await;
    follow(&app, &bob, &ana).await;
    let errors = errored(&app).await;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("APNs couldn't be reached"),
        "{}",
        errors[0]
    );
    assert!(!errors[0].contains(APNS_TOKEN), "{}", errors[0]);
    assert!(!errors[0].contains("/3/device"), "{}", errors[0]);
    assert_eq!(failures(&app, device).await, Some(0));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fcm_is_sent_with_an_access_token_kept_until_it_expires(pool: PgPool) {
    let service = Arc::new(Service::default());
    let (app, token_url) = fcm_app(&pool, &service).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let device = register(&app, &ana, "fcm", FCM_TOKEN).await;
    follow(&app, &bob, &ana).await;

    let seen = service.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
    // The service account's assertion, exchanged for an access token.
    let exchange = &seen[0];
    assert_eq!(exchange.path, "/token");
    let form: HashMap<String, String> = form_urlencoded(&exchange.body);
    assert_eq!(
        form["grant_type"],
        "urn:ietf:params:oauth:grant-type:jwt-bearer"
    );
    let pair = RsaKeyPair::from_pkcs8(
        &STANDARD
            .decode(
                RSA_KEY
                    .lines()
                    .filter(|l| !l.starts_with("-----"))
                    .collect::<String>(),
            )
            .unwrap(),
    )
    .unwrap();
    let (header, claims) = verified(&form["assertion"], |signed, signature| {
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref())
            .verify(signed, signature)
            .expect("signed with the service account's key");
    });
    assert_eq!(header["alg"], "RS256");
    assert_eq!(header["kid"], "kid-1");
    assert_eq!(claims["iss"], "push@una-test.iam.gserviceaccount.com");
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/firebase.messaging"
    );
    assert_eq!(claims["aud"], token_url);
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        3600
    );

    let send = &seen[1];
    assert_eq!(send.path, "/v1/projects/una-test/messages:send");
    assert_eq!(send.header("authorization"), "Bearer access-1");
    let id = notification_id(&app, ana.profile_id).await;
    assert_eq!(
        send.json(),
        json!({
            "message": {
                "token": FCM_TOKEN,
                "notification": { "title": "New follower", "body": "bob started following you" },
                "data": {
                    "kind": "graph.followed",
                    "notification_id": id,
                    "path": format!("/profiles/{}", bob.profile_id),
                    "profile_id": ana.profile_id.to_string(),
                },
                "android": { "notification": { "tag": id, "notification_count": 1 } },
                "apns": {
                    "headers": { "apns-collapse-id": id },
                    "payload": { "aps": { "badge": 1 } },
                },
            }
        })
    );

    // The access token is kept: the next push asks for none.
    follow(&app, &cyd, &ana).await;
    let seen = service.seen();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!(seen[2].header("authorization"), "Bearer access-1");

    // FCM no longer knows the token: the device is removed.
    service.answer_next(
        404,
        json!({ "error": { "code": 404, "message": "Requested entity was not found.", "status": "NOT_FOUND",
                "details": [{ "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError", "errorCode": "UNREGISTERED" }] } }),
        Vec::new(),
    );
    let dan = app.member("dan").await;
    follow(&app, &dan, &ana).await;
    assert_eq!(service.seen().len(), 4);
    assert_eq!(failures(&app, device).await, None);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fcm_counts_refusals_of_the_token_only(pool: PgPool) {
    let service = Arc::new(Service::default());
    let (app, _) = fcm_app(&pool, &service).await;
    let ana = app.member("ana").await;
    let device = register(&app, &ana, "fcm", FCM_TOKEN).await;

    // A 404 that isn't FCM's (a page), and a token of another project: ours.
    let ours: [(u16, Value); 3] = [
        (404, json!("<html><body>Not Found</body></html>")),
        (
            403,
            json!({ "error": { "code": 403, "status": "PERMISSION_DENIED",
                    "details": [{ "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError", "errorCode": "SENDER_ID_MISMATCH" }] } }),
        ),
        (
            503,
            json!({ "error": { "code": 503, "status": "UNAVAILABLE" } }),
        ),
    ];
    for (n, (status, body)) in ours.into_iter().enumerate() {
        service.answer_next(status, body, Vec::new());
        let fan = app.member(&format!("fan{n}")).await;
        follow(&app, &fan, &ana).await;
        assert_eq!(failures(&app, device).await, Some(0), "after {status}");
        let errors = errored(&app).await;
        assert_eq!(errors.len(), 1, "after {status}: {errors:?}");
        assert!(errors[0].contains("FCM refused"), "{}", errors[0]);
        assert!(!errors[0].contains(FCM_TOKEN), "{}", errors[0]);
        forget_retries(&app).await;
    }

    // A token FCM can't read, three times in a row: removed.
    for (n, name) in ["cyd", "dan", "eve"].into_iter().enumerate() {
        service.answer_next(
            400,
            json!({ "error": { "code": 400, "status": "INVALID_ARGUMENT",
                    "details": [{ "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError", "errorCode": "INVALID_ARGUMENT" }] } }),
            Vec::new(),
        );
        let fan = app.member(name).await;
        follow(&app, &fan, &ana).await;
        let expected = (n < 2).then_some(n as i32 + 1);
        assert_eq!(failures(&app, device).await, expected, "after {name}");
        assert!(errored(&app).await.is_empty());
    }
}

const ONESIGNAL_APP: &str = "1dd608f2-c6a1-11e3-851d-000c2940e62c";
const SUBSCRIPTION: &str = "8F3E1D2C-4B5A-4C6D-8E7F-901A2B3C4D5E";

async fn onesignal_app(pool: &PgPool, service: &Arc<Service>) -> TestApp {
    let base = serve(service.clone()).await;
    app(
        pool,
        json!({
            "transport": "send",
            "per_minute": 1000,
            "providers": ["onesignal"],
            "onesignal_url": base,
            "onesignal_app_id": ONESIGNAL_APP,
            "onesignal_api_key": "os_v2_app_testkey",
        }),
    )
    .await
}

async fn register_with(app: &TestApp, member: &Member, body: Value) -> Id {
    let reply = app
        .post("/api/v1/me/push-devices", &member.auth, body)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn onesignal_is_sent_to_the_subscription_and_learns_when_it_is_gone(pool: PgPool) {
    let service = Arc::new(Service::default());
    let app = onesignal_app(&pool, &service).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let device = register_with(
        &app,
        &ana,
        json!({ "provider": "onesignal", "token": SUBSCRIPTION, "locale": "pt-BR" }),
    )
    .await;
    follow(&app, &bob, &ana).await;

    let seen = service.seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let request = &seen[0];
    assert_eq!(request.path, "/notifications");
    assert_eq!(request.header("authorization"), "Key os_v2_app_testkey");
    let id = notification_id(&app, ana.profile_id).await;
    let subscription = SUBSCRIPTION.to_ascii_lowercase();
    assert_eq!(
        request.json(),
        json!({
            "app_id": ONESIGNAL_APP,
            "target_channel": "push",
            "include_subscription_ids": [subscription],
            "headings": { "en": "New follower", "pt": "New follower" },
            "contents": { "en": "bob started following you", "pt": "bob started following you" },
            "data": {
                "kind": "graph.followed",
                "notification_id": id,
                "path": format!("/profiles/{}", bob.profile_id),
                "profile_id": ana.profile_id.to_string(),
            },
            "collapse_id": id,
            "ios_badgeType": "SetTo",
            "ios_badgeCount": 1,
        })
    );

    // Our app id or key, OneSignal failing: tried again, the device kept.
    let ours: [(u16, Value); 2] = [
        (
            400,
            json!({ "errors": ["app_id not found. You may be missing a Content-Type: application/json header."] }),
        ),
        (500, json!("<html>Internal Server Error</html>")),
    ];
    for (n, (status, body)) in ours.into_iter().enumerate() {
        service.answer_next(status, body, Vec::new());
        let fan = app.member(&format!("fan{n}")).await;
        follow(&app, &fan, &ana).await;
        assert_eq!(failures(&app, device).await, Some(0), "after {status}");
        let errors = errored(&app).await;
        assert_eq!(errors.len(), 1, "after {status}: {errors:?}");
        assert!(errors[0].contains("OneSignal refused"), "{}", errors[0]);
        assert!(!errors[0].contains("os_v2_app_testkey"), "{}", errors[0]);
        forget_retries(&app).await;
    }
    // Busy: tried later.
    service.answer_next(
        429,
        json!({ "errors": ["Rate limit exceeded"] }),
        vec![("retry-after", "90")],
    );
    let cyd = app.member("cyd").await;
    follow(&app, &cyd, &ana).await;
    let attempt: i64 = sqlx::query_scalar(
        "SELECT (payload->>'attempt')::bigint FROM jobs WHERE kind = 'notify.push'",
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(attempt, 1);
    forget_retries(&app).await;

    // The subscription is gone: removed.
    service.answer_next(
        200,
        json!({ "id": "", "errors": { "invalid_player_ids": [subscription] } }),
        Vec::new(),
    );
    let dan = app.member("dan").await;
    follow(&app, &dan, &ana).await;
    assert_eq!(failures(&app, device).await, None);

    // One OneSignal says isn't subscribed (notifications off for now, or
    // the wrong app id) counts against the device, which stays.
    let device = register_with(
        &app,
        &ana,
        json!({ "provider": "onesignal", "token": SUBSCRIPTION }),
    )
    .await;
    service.answer_next(
        200,
        json!({ "id": "", "errors": ["All included players are not subscribed"] }),
        Vec::new(),
    );
    let eve = app.member("eve").await;
    follow(&app, &eve, &ana).await;
    assert_eq!(failures(&app, device).await, Some(1));
    assert_eq!(service.seen().len(), 6);
}

/// A browser's subscription keys: its ECDH key and its auth secret.
struct Browser {
    key: aws_lc_rs::agreement::PrivateKey,
    public: Vec<u8>,
    auth: [u8; 16],
}

impl Browser {
    fn new() -> Self {
        let key =
            aws_lc_rs::agreement::PrivateKey::generate(&aws_lc_rs::agreement::ECDH_P256).unwrap();
        let public = key.compute_public_key().unwrap().as_ref().to_vec();
        let mut auth = [0_u8; 16];
        aws_lc_rs::rand::fill(&mut auth).unwrap();
        Self { key, public, auth }
    }

    fn subscription(&self, endpoint: &str) -> String {
        json!({
            "endpoint": endpoint,
            "expirationTime": null,
            "keys": {
                "p256dh": URL_SAFE_NO_PAD.encode(&self.public),
                "auth": URL_SAFE_NO_PAD.encode(self.auth),
            },
        })
        .to_string()
    }

    /// What the service worker reads: the body decrypted as RFC 8291 says
    /// a browser does.
    fn decrypt(&self, body: &[u8]) -> Value {
        use aws_lc_rs::{aead, agreement, hkdf};
        struct Len(usize);
        impl hkdf::KeyType for Len {
            fn len(&self) -> usize {
                self.0
            }
        }
        let expand = |prk: &hkdf::Prk, info: &[&[u8]], len: usize| -> Vec<u8> {
            let mut out = vec![0; len];
            prk.expand(info, Len(len)).unwrap().fill(&mut out).unwrap();
            out
        };
        let salt = &body[..16];
        assert_eq!(u32::from_be_bytes(body[16..20].try_into().unwrap()), 4096);
        let id_len = body[20] as usize;
        let as_public = &body[21..21 + id_len];
        let mut record = body[21 + id_len..].to_vec();
        let secret = agreement::agree(
            &self.key,
            agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public),
            (),
            |s| Ok(s.to_vec()),
        )
        .unwrap();
        let prk_key = hkdf::Salt::new(hkdf::HKDF_SHA256, &self.auth).extract(&secret);
        let ikm = expand(&prk_key, &[b"WebPush: info\0", &self.public, as_public], 32);
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(&ikm);
        let cek = expand(&prk, &[b"Content-Encoding: aes128gcm\0"], 16);
        let nonce = expand(&prk, &[b"Content-Encoding: nonce\0"], 12);
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let plain = key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        // The last record ends with 2, after any padding of zeros.
        let end = plain.iter().rposition(|b| *b != 0).unwrap();
        assert_eq!(plain[end], 2);
        serde_json::from_slice(&plain[..end]).unwrap()
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn web_push_is_encrypted_for_the_browser_and_signed_with_vapid(pool: PgPool) {
    let service = Arc::new(Service::default());
    let base = serve(service.clone()).await;
    // A VAPID key as web push tools print it: the private scalar.
    let mut scalar = [0_u8; 32];
    aws_lc_rs::rand::fill(&mut scalar).unwrap();
    let app = app(
        &pool,
        json!({
            "transport": "send",
            "per_minute": 1000,
            "providers": ["webpush"],
            "vapid_private_key": URL_SAFE_NO_PAD.encode(scalar),
            "vapid_subject": "mailto:push@example.com",
            // The stand-in, on this machine, over plain HTTP.
            "webpush_hosts": ["127.0.0.1"],
            "webpush_allow_private_networks": true,
        }),
    )
    .await;
    let discovery = app
        .get("/api/v1/system/discovery", &una_testkit::Auth::None)
        .await
        .body;
    assert_eq!(discovery["push"]["providers"], json!(["webpush"]));
    let vapid = discovery["push"]["vapid_public_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(URL_SAFE_NO_PAD.decode(&vapid).unwrap().len(), 65);

    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let browser = Browser::new();
    let device = register_with(
        &app,
        &ana,
        json!({ "provider": "webpush", "token": browser.subscription(&format!("{base}/push/sub-1")) }),
    )
    .await;
    follow(&app, &bob, &ana).await;

    let seen = service.seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let request = &seen[0];
    assert_eq!(request.path, "/push/sub-1");
    let id = notification_id(&app, ana.profile_id).await;
    assert_eq!(request.header("ttl"), "86400");
    assert_eq!(request.header("urgency"), "normal");
    assert_eq!(request.header("content-encoding"), "aes128gcm");
    assert_eq!(
        request.header("topic"),
        URL_SAFE_NO_PAD.encode(id.parse::<i64>().unwrap().to_be_bytes())
    );
    // `vapid t=<JWT>, k=<public key>`, the key the one discovery states.
    let authorization = request.header("authorization");
    let (t, k) = authorization
        .strip_prefix("vapid t=")
        .and_then(|rest| rest.split_once(", k="))
        .unwrap();
    assert_eq!(k, vapid);
    let public = URL_SAFE_NO_PAD.decode(k).unwrap();
    let (header, claims) = verified(t, |signed, signature| {
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &public)
            .verify(signed, signature)
            .expect("signed with the VAPID key");
    });
    assert_eq!(header["alg"], "ES256");
    assert_eq!(claims["aud"], base);
    assert_eq!(claims["sub"], "mailto:push@example.com");
    let left = claims["exp"].as_i64().unwrap() - chrono::Utc::now().timestamp();
    assert!(left > 0 && left <= 24 * 3600, "{left}");

    assert_eq!(
        browser.decrypt(&request.body),
        json!({
            "title": "New follower",
            "body": "bob started following you",
            "badge": 1,
            "tag": id,
            "data": {
                "kind": "graph.followed",
                "notification_id": id,
                "path": format!("/profiles/{}", bob.profile_id),
                "profile_id": ana.profile_id.to_string(),
            },
        })
    );

    // Refused three times in a row (another VAPID key, say): removed.
    for n in 0..3 {
        service.answer_next(403, json!(""), Vec::new());
        let fan = app.member(&format!("fan{n}")).await;
        follow(&app, &fan, &ana).await;
        let expected = (n < 2).then_some(n + 1);
        assert_eq!(failures(&app, device).await, expected, "after {n}");
        assert!(errored(&app).await.is_empty());
    }
    assert_eq!(service.seen().len(), 4);

    // The subscription expired: removed.
    let device = register_with(
        &app,
        &ana,
        json!({ "provider": "webpush", "token": browser.subscription(&format!("{base}/push/sub-1")) }),
    )
    .await;
    service.answer_next(410, json!(""), Vec::new());
    let dan = app.member("dan").await;
    follow(&app, &dan, &ana).await;
    assert_eq!(failures(&app, device).await, None);
    assert_eq!(service.seen().len(), 5);

    // An endpoint the site doesn't allow (any more) removes its device
    // when it's sent to, and nothing is asked of it.
    let other = Browser::new();
    let off_list = other.subscription(&base.replace("127.0.0.1", "localhost"));
    sqlx::query(
        "INSERT INTO push_devices (id, account_id, session_id, provider, token)
         SELECT 1, account_id, id, 'webpush', $1 FROM sessions WHERE account_id = $2 LIMIT 1",
    )
    .bind(&off_list)
    .bind(ana.account_id.get())
    .execute(app.state().db().rw())
    .await
    .unwrap();
    let eve = app.member("eve").await;
    follow(&app, &eve, &ana).await;
    assert_eq!(service.seen().len(), 5);
    assert!(errored(&app).await.is_empty());
    assert_eq!(failures(&app, Id::from_raw(1)).await, None);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn web_push_never_connects_to_a_private_address(pool: PgPool) {
    let mut scalar = [0_u8; 32];
    aws_lc_rs::rand::fill(&mut scalar).unwrap();
    // `localhost` is allowed by name, and private networks are not (the
    // default): the client's resolver refuses what it resolves to.
    let app = app(
        &pool,
        json!({
            "transport": "send",
            "per_minute": 1000,
            "providers": ["webpush"],
            "vapid_private_key": URL_SAFE_NO_PAD.encode(scalar),
            "vapid_subject": "mailto:push@example.com",
            "webpush_hosts": ["localhost"],
        }),
    )
    .await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    // As if its name had pointed elsewhere when it was registered.
    let browser = Browser::new();
    sqlx::query(
        "INSERT INTO push_devices (id, account_id, session_id, provider, token)
         SELECT 1, account_id, id, 'webpush', $1 FROM sessions WHERE account_id = $2 LIMIT 1",
    )
    .bind(browser.subscription("https://localhost/push/sub-1"))
    .bind(ana.account_id.get())
    .execute(app.state().db().rw())
    .await
    .unwrap();
    follow(&app, &bob, &ana).await;
    let errors = errored(&app).await;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("address was refused: NotPublic"),
        "{}",
        errors[0]
    );
    assert!(!errors[0].contains("/push/sub-1"), "{}", errors[0]);
    // Not the device's fault: it stays.
    assert_eq!(failures(&app, Id::from_raw(1)).await, Some(0));
}

fn form_urlencoded(body: &[u8]) -> HashMap<String, String> {
    let body = std::str::from_utf8(body).unwrap();
    body.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.replace('+', " ");
    let mut out = Vec::new();
    let mut chars = bytes.bytes();
    while let Some(b) = chars.next() {
        if b == b'%' {
            let hex: String = [chars.next().unwrap(), chars.next().unwrap()]
                .iter()
                .map(|c| *c as char)
                .collect();
            out.push(u8::from_str_radix(&hex, 16).unwrap());
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn a_server_without_its_credentials_refuses_to_start() {
    let config = |push: Value| -> PushConfig { serde_json::from_value(push).unwrap() };
    // Logged or kept, pushes need no credentials.
    for transport in [PushTransport::Log, PushTransport::Capture] {
        let pusher = Pusher::new(
            &PushConfig {
                transport,
                providers: vec![PushService::Apns, PushService::Fcm],
                ..PushConfig::default()
            },
            Environment::Test,
        )
        .unwrap();
        assert_eq!(pusher.services(), [PushService::Apns, PushService::Fcm]);
    }
    let missing = Pusher::new(
        &config(json!({ "transport": "send", "providers": ["apns"] })),
        Environment::Test,
    )
    .err()
    .unwrap();
    assert!(
        format!("{missing:#}").contains("push.apns_key"),
        "{missing:#}"
    );

    // A key that isn't one is refused without being quoted.
    let bad = Pusher::new(
        &config(json!({
            "transport": "send", "providers": ["apns"], "apns_key": "-----BEGIN PRIVATE KEY-----\nc2VjcmV0LXNlY3JldA==\n-----END PRIVATE KEY-----",
            "apns_key_id": "K", "apns_team_id": "T", "apns_topic": "com.example.app",
        })),
        Environment::Test,
    )
    .err()
    .unwrap();
    let text = format!("{bad:#} {bad:?}");
    assert!(text.contains("push.apns_key"), "{text}");
    assert!(!text.contains("c2VjcmV0"), "{text}");
    let bad = Pusher::new(
        &config(json!({ "transport": "send", "providers": ["fcm"], "fcm_service_account": "{\"private_key\": \"secret-secret\"" })),
        Environment::Test,
    )
    .err()
    .unwrap();
    let text = format!("{bad:#} {bad:?}");
    assert!(!text.contains("secret-secret"), "{text}");

    // OneSignal: an app id and a key; Web Push: a VAPID key and subject.
    for (push, needs) in [
        (
            json!({ "transport": "send", "providers": ["onesignal"], "onesignal_app_id": ONESIGNAL_APP }),
            "push.onesignal_api_key",
        ),
        (
            json!({ "transport": "send", "providers": ["onesignal"], "onesignal_app_id": "app", "onesignal_api_key": "k" }),
            "push.onesignal_app_id",
        ),
        (
            json!({ "transport": "send", "providers": ["webpush"], "vapid_subject": "mailto:a@example.com" }),
            "push.vapid_private_key",
        ),
        (
            json!({ "transport": "send", "providers": ["webpush"], "vapid_private_key": URL_SAFE_NO_PAD.encode([5_u8; 32]), "vapid_subject": "a@example.com" }),
            "push.vapid_subject",
        ),
    ] {
        let refused = Pusher::new(&config(push), Environment::Test).err().unwrap();
        assert!(format!("{refused:#}").contains(needs), "{refused:#}");
    }
    // A VAPID key that isn't one stops even a server that only logs, since
    // discovery would state it; and it isn't quoted.
    let bad = Pusher::new(
        &config(json!({ "providers": ["webpush"], "vapid_private_key": "c2VjcmV0LXZhcGlk" })),
        Environment::Test,
    )
    .err()
    .unwrap();
    let text = format!("{bad:#} {bad:?}");
    assert!(text.contains("push.vapid_private_key"), "{text}");
    assert!(!text.contains("c2VjcmV0LXZhcGlk"), "{text}");

    // Without web push, a VAPID key is neither read nor stated.
    let off = config(json!({ "providers": ["apns"], "vapid_private_key": "c2VjcmV0LXZhcGlk" }));
    assert!(Pusher::new(&off, Environment::Test).is_ok());
    assert_eq!(
        una_notify::push::webpush::vapid_public_key(&off).unwrap(),
        None
    );

    // Keys may be files: the VAPID key, as OpenSSL writes an EC key (its
    // parameters first), and OneSignal's.
    let dir = std::env::temp_dir().join(format!("una-push-keys-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ec = aws_lc_rs::agreement::PrivateKey::generate(&aws_lc_rs::agreement::ECDH_P256).unwrap();
    let sec1: aws_lc_rs::encoding::EcPrivateKeyRfc5915Der<'static> =
        aws_lc_rs::encoding::AsDer::as_der(&ec).unwrap();
    let vapid = dir.join("vapid.pem");
    std::fs::write(
        &vapid,
        format!(
            "-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----\n{}",
            pem("EC PRIVATE KEY", sec1.as_ref())
        ),
    )
    .unwrap();
    let onesignal = dir.join("onesignal.key");
    std::fs::write(&onesignal, "os_v2_app_fromfile\n").unwrap();
    let from_files = config(json!({
        "transport": "send",
        "providers": ["webpush", "onesignal"],
        "vapid_private_key_path": vapid,
        "vapid_subject": "https://example.com/contact",
        "onesignal_app_id": ONESIGNAL_APP,
        "onesignal_api_key_path": onesignal,
    }));
    let pusher = Pusher::new(&from_files, Environment::Test).unwrap();
    assert_eq!(
        pusher.vapid_public_key().unwrap(),
        URL_SAFE_NO_PAD.encode(ec.compute_public_key().unwrap().as_ref())
    );
    std::fs::remove_dir_all(&dir).unwrap();

    // And the configuration never prints its keys.
    let shown = format!(
        "{:?}",
        config(
            json!({ "apns_key": "the-key", "fcm_service_account": "the-account",
                       "onesignal_api_key": "the-onesignal-key", "vapid_private_key": "the-vapid-key" })
        )
    );
    for secret in [
        "the-key",
        "the-account",
        "the-onesignal-key",
        "the-vapid-key",
    ] {
        assert!(!shown.contains(secret), "{shown}");
    }
}
