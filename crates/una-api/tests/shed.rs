//! The cap on requests in flight: who is refused, who never is, what a
//! place is held for, one client's share of the places, and what the
//! metrics say meanwhile.
//!
//! One test, alone in its binary: the recorder is the process's, and the
//! gates the probe routes wait at are too.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use tower::ServiceExt;
use una_api::SystemModule;
use una_db::Db;
use una_kernel::{Config, Kernel, KernelOptions, Manifest, Module, Registrar, Registry};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// One permit for each `/probe/held` that has started.
static ENTERED: Semaphore = Semaphore::const_new(0);
/// One permit lets one `/probe/held` answer.
static RELEASE: Semaphore = Semaphore::const_new(0);

/// Answers only when the test lets it.
#[utoipa::path(get, path = "/probe/held", responses((status = 200)))]
async fn held() -> &'static str {
    ENTERED.add_permits(1);
    RELEASE.acquire().await.unwrap().forget();
    "done"
}

/// Starts its answer at once and never ends it, as a download in progress
/// or an upgraded connection would look from here.
#[utoipa::path(get, path = "/probe/endless", responses((status = 200)))]
async fn endless() -> Body {
    Body::from_stream(futures::stream::pending::<Result<Bytes, Infallible>>())
}

struct Probe;

impl Module for Probe {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "probe",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(held))
                .routes(routes!(endless)),
        );
    }
}

async fn app(pool: &PgPool, configure: impl FnOnce(&mut Config)) -> Router {
    let mut config = Config::for_tests();
    configure(&mut config);
    let modules: Vec<Arc<dyn Module>> = vec![Arc::new(SystemModule), Arc::new(Probe)];
    let mut kernel = Kernel::new(
        config,
        Registry::build(&modules).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
    .unwrap();
    una_api::app(&mut kernel)
}

/// A request as the listener hands it on: with the address it came from.
fn from(peer: &str, uri: &str) -> Request<Body> {
    let mut request = get(uri);
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// Starts a `/probe/held` from `peer` and waits until it holds its place.
async fn hold(app: &Router, peer: &str) -> tokio::task::JoinHandle<Response> {
    let app = app.clone();
    let request = from(peer, "/api/v1/probe/held");
    let held = tokio::spawn(async move { app.oneshot(request).await.unwrap() });
    entered().await;
    held
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

async fn send(app: &Router, uri: &str) -> Response {
    app.clone().oneshot(get(uri)).await.unwrap()
}

async fn json(response: Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

/// Waits until one more `/probe/held` has started.
async fn entered() {
    ENTERED.acquire().await.unwrap().forget();
}

/// The value of the one sample of a metric with exactly these labels, as
/// the exporter writes them; `""` for a metric that has none.
fn value(text: &str, name: &str, labels: &str) -> f64 {
    let series = format!("{name}{labels} ");
    let found: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix(&series))
        .collect();
    assert_eq!(found.len(), 1, "{series} in:\n{text}");
    found[0].parse().unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_request_too_many_is_refused_at_once(pool: PgPool) {
    let metrics = una_kernel::telemetry::install_metrics().unwrap();
    let in_flight = || value(&metrics.render(), "una_http_in_flight", "");
    let shed = || {
        value(
            &metrics.render(),
            "una_http_shed_total",
            r#"{reason="process"}"#,
        )
    };
    let by_client = || {
        value(
            &metrics.render(),
            "una_http_shed_total",
            r#"{reason="client"}"#,
        )
    };
    let requests = |route: &str, status: u16| {
        let labels = format!(r#"{{method="GET",route="{route}",status="{status}"}}"#);
        value(&metrics.render(), "una_http_requests_total", &labels)
    };
    let app = app(&pool, |c| c.http.max_in_flight = 1).await;
    // Both are there before anything was refused.
    assert_eq!(in_flight(), 0.0);
    assert_eq!(shed(), 0.0);
    assert_eq!(by_client(), 0.0);

    let first = tokio::spawn({
        let app = app.clone();
        async move { send(&app, "/api/v1/probe/held").await }
    });
    entered().await;
    assert_eq!(in_flight(), 1.0);

    // The second isn't queued behind the first: it is answered now, as a
    // problem a client can act on.
    let refused = send(&app, "/api/v1/probe/held").await;
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        refused.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert_eq!(refused.headers()[header::RETRY_AFTER], "1");
    assert_eq!(refused.headers()["x-request-id"].len(), 36);
    let problem = json(refused).await;
    assert_eq!(problem["code"], "overloaded");
    assert_eq!(problem["status"], 503);
    assert_eq!(shed(), 1.0);
    assert_eq!(in_flight(), 1.0);

    // Whatever the route, and a path that matches none.
    for path in ["/api/v1/system/info", "/api/v1/nothing-here"] {
        let refused = send(&app, path).await;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(json(refused).await["code"], "overloaded", "{path}");
    }
    assert_eq!(shed(), 3.0);
    // The refusals are requests answered like any other, under the route
    // they asked for: a dashboard of 503s shows them.
    assert_eq!(requests("/api/v1/probe/held", 503), 1.0);
    assert_eq!(requests("/api/v1/system/info", 503), 1.0);
    assert_eq!(requests("unmatched", 503), 1.0);

    // The probes are answered all the same, and take no place.
    for path in ["/healthz", "/readyz"] {
        let response = send(&app, path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    assert_eq!(shed(), 3.0);
    assert_eq!(in_flight(), 1.0);

    // Once the first has answered there is room again.
    RELEASE.add_permits(1);
    assert_eq!(first.await.unwrap().status(), StatusCode::OK);
    assert_eq!(in_flight(), 0.0);
    RELEASE.add_permits(1);
    let next = send(&app, "/api/v1/probe/held").await;
    assert_eq!(next.status(), StatusCode::OK);
    entered().await;

    // An answer that has started holds no place, however long its body
    // runs: an open socket or a download doesn't use up the cap.
    let streaming = send(&app, "/api/v1/probe/endless").await;
    assert_eq!(streaming.status(), StatusCode::OK);
    assert_eq!(in_flight(), 0.0);
    let beside = send(&app, "/api/v1/system/info").await;
    assert_eq!(beside.status(), StatusCode::OK);
    drop(streaming);

    // A request its client gave up on gives its place back.
    let abandoned = tokio::spawn({
        let app = app.clone();
        async move { send(&app, "/api/v1/probe/held").await }
    });
    entered().await;
    assert_eq!(in_flight(), 1.0);
    abandoned.abort();
    assert!(abandoned.await.unwrap_err().is_cancelled());
    assert_eq!(in_flight(), 0.0);
    assert_eq!(
        send(&app, "/api/v1/system/info").await.status(),
        StatusCode::OK
    );
    assert_eq!(shed(), 3.0);

    // With the cap off nothing is refused, and requests are still counted.
    let unlimited = self::app(&pool, |c| {
        c.http.max_in_flight = 0;
        c.http.max_in_flight_per_client = 0;
    })
    .await;
    let mut waiting = Vec::new();
    for _ in 0..3 {
        waiting.push(hold(&unlimited, "192.0.2.1:1000").await);
    }
    assert_eq!(in_flight(), 3.0);
    RELEASE.add_permits(3);
    for request in waiting {
        assert_eq!(request.await.unwrap().status(), StatusCode::OK);
    }
    assert_eq!(in_flight(), 0.0);
    assert_eq!(shed(), 3.0);
    assert_eq!(by_client(), 0.0);

    // One client's share: an address that holds as many places as one may
    // is refused a further one while the process has room, and told that
    // it is the one to slow down. The port doesn't make it another client.
    let shared = self::app(&pool, |c| {
        c.http.max_in_flight = 4;
        c.http.max_in_flight_per_client = 2;
    })
    .await;
    let mut greedy = vec![
        hold(&shared, "192.0.2.1:1000").await,
        hold(&shared, "192.0.2.1:1001").await,
    ];
    let refused = shared
        .clone()
        .oneshot(from("192.0.2.1:1002", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.headers()[header::RETRY_AFTER], "1");
    assert_eq!(json(refused).await["code"], "rate_limited");
    assert_eq!(by_client(), 1.0);
    assert_eq!(shed(), 3.0);
    assert_eq!(in_flight(), 2.0);
    assert_eq!(requests("/api/v1/system/info", 429), 1.0);

    // Everyone else is answered meanwhile, which is what the share is for.
    let other = shared
        .clone()
        .oneshot(from("192.0.2.2:1000", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(other.status(), StatusCode::OK);
    // Any address in an IPv6 /64 is the one subscriber it was given to.
    greedy.push(hold(&shared, "[2001:db8:0:1::1]:1000").await);
    greedy.push(hold(&shared, "[2001:db8:0:1:ffff::2]:1000").await);
    let refused = shared
        .clone()
        .oneshot(from("[2001:db8:0:1::3]:1000", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(by_client(), 2.0);
    // The process is full now, and says so to a client within its share.
    let refused = shared
        .clone()
        .oneshot(from("[2001:db8:0:2::1]:1000", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(shed(), 4.0);

    // A place given back is the client's to take again.
    RELEASE.add_permits(4);
    for request in greedy {
        assert_eq!(request.await.unwrap().status(), StatusCode::OK);
    }
    assert_eq!(in_flight(), 0.0);
    let again = shared
        .clone()
        .oneshot(from("192.0.2.1:1003", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::OK);

    // Behind a trusted proxy the client is who the proxy says, not the
    // proxy: its address is everyone's.
    let proxied = self::app(&pool, |c| {
        c.http.max_in_flight_per_client = 1;
        c.http.trusted_proxy_hops = 1;
    })
    .await;
    let via = |client: &str, uri: &str| {
        let mut request = from("198.51.100.1:1000", uri);
        request
            .headers_mut()
            .insert("x-forwarded-for", client.parse().unwrap());
        request
    };
    let one = tokio::spawn({
        let app = proxied.clone();
        let request = via("192.0.2.1", "/api/v1/probe/held");
        async move { app.oneshot(request).await.unwrap() }
    });
    entered().await;
    let same = proxied
        .clone()
        .oneshot(via("192.0.2.1", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(same.status(), StatusCode::TOO_MANY_REQUESTS);
    let another = proxied
        .clone()
        .oneshot(via("192.0.2.2", "/api/v1/system/info"))
        .await
        .unwrap();
    assert_eq!(another.status(), StatusCode::OK);
    RELEASE.add_permits(1);
    assert_eq!(one.await.unwrap().status(), StatusCode::OK);

    // A request given up on is counted as the 503 it answered: its
    // handler never got to count it.
    let impatient = self::app(&pool, |c| c.http.request_timeout_ms = 1).await;
    assert_eq!(requests("/api/v1/probe/held", 503), 1.0);
    let timed_out = send(&impatient, "/api/v1/probe/held").await;
    assert_eq!(timed_out.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json(timed_out).await["code"], "timeout");
    entered().await;
    assert_eq!(requests("/api/v1/probe/held", 503), 2.0);
    assert_eq!(in_flight(), 0.0);
}
