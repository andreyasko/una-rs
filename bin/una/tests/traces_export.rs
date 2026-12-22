//! Traces reach a collector as `una serve` sets them up: the endpoint from
//! `[telemetry]`, OTLP over HTTP, the last spans sent while stopping.
//!
//! One test, alone in its binary: the exporter and the log are the
//! process's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::Uri;
use sqlx::PgPool;
use una_kernel::Config;
use una_testkit::{Auth, TestApp};

/// Whether `body` has `text` in it: protobuf keeps strings as they are.
fn says(body: &[u8], text: &str) -> bool {
    body.windows(text.len()).any(|at| at == text.as_bytes())
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn spans_are_sent_to_the_configured_collector(pool: PgPool) {
    let sent: Arc<Mutex<Vec<(String, Bytes)>>> = Arc::default();
    let seen = sent.clone();
    let collector = axum::Router::new().fallback(move |uri: Uri, body: Bytes| async move {
        seen.lock().unwrap().push((uri.path().to_owned(), body));
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, collector).await.unwrap() });

    let mut config = Config::for_tests();
    config.telemetry.otlp_endpoint = Some(format!("http://{address}/"));
    config.validate().unwrap();
    una_kernel::telemetry::init_tracing(&config.telemetry, config.environment).unwrap();

    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    app.get("/api/v1/posts/424242424242?q=xylophone", &Auth::None)
        .await;
    una_kernel::trace::shutdown().await;

    let sent = sent.lock().unwrap().clone();
    assert!(!sent.is_empty(), "nothing was sent");
    let said = |text: &str| sent.iter().any(|(_, body)| says(body, text));
    assert!(sent.iter().all(|(path, _)| path == "/v1/traces"));
    assert!(said("GET /api/v1/posts/{id}"));
    assert!(said("SELECT content"));
    assert!(said("service.name") && said("una"));
    for private in ["424242424242", "xylophone"] {
        assert!(!said(private), "{private} was sent");
    }
}
