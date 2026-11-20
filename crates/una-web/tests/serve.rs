//! The web app as the server answers it: through the API's router and
//! middleware stack, from the small build in `tests/fixture/dist`, which
//! needs no Node to make.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;
use una_testkit::TestApp;
use una_web::WebModule;

const SHELL: &str = include_str!("fixture/dist/index.html");
const SCRIPT: &str = include_str!("fixture/dist/assets/index-Ab12Cd34.js");
const HASH: &str = "'sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU='";

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/dist")
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_config(pool, vec![Arc::new(WebModule)], |config| {
        config
            .sections
            .insert("web".into(), json!({ "dir": fixture() }));
    })
    .await
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: header::HeaderName) -> &str {
        self.headers
            .get(&name)
            .map(|v| v.to_str().unwrap())
            .unwrap_or_else(|| panic!("no {name} in {:?}", self.headers))
    }

    fn text(&self) -> String {
        String::from_utf8(self.body.clone()).unwrap()
    }

    fn is_shell(&self) -> bool {
        self.text() == SHELL
    }

    fn is_problem_404(&self) -> bool {
        self.status == StatusCode::NOT_FOUND
            && self.header(header::CONTENT_TYPE) == "application/problem+json"
            && serde_json::from_slice::<serde_json::Value>(&self.body).unwrap()["code"]
                == "not_found"
    }
}

async fn send(app: &TestApp, method: Method, uri: &str, headers: &[(&str, &str)]) -> Answer {
    let mut request = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    Answer {
        status,
        headers,
        body,
    }
}

async fn get(app: &TestApp, uri: &str) -> Answer {
    send(app, Method::GET, uri, &[]).await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_page_is_the_shell(pool: PgPool) {
    let app = app(&pool).await;
    for path in [
        "/",
        "/login",
        "/posts/123",
        "/u/ana/photos/2026?tab=all",
        "/a/very/deep/path/that/no/route/has/",
        "/index.html",
        "/una-web.json",
        "/apis",
        "/assetsfoo",
    ] {
        let page = get(&app, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.is_shell(), "{path}: {}", page.text());
        assert_eq!(
            page.header(header::CONTENT_TYPE),
            "text/html; charset=utf-8"
        );
        assert_eq!(page.header(header::CACHE_CONTROL), "no-cache");
        assert!(page.header(header::ETAG).starts_with("W/\""));
        // The stack's own headers are there too.
        assert_eq!(page.header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
        assert!(page.headers.contains_key("x-request-id"));
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_shell_has_one_tag_for_the_build_and_answers_304_for_it(pool: PgPool) {
    let app = app(&pool).await;
    let first = get(&app, "/").await;
    let tag = first.header(header::ETAG).to_owned();
    assert_eq!(get(&app, "/somewhere/else").await.header(header::ETAG), tag);

    let again = send(&app, Method::GET, "/feed", &[("if-none-match", &tag)]).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.body.is_empty());
    assert_eq!(again.header(header::ETAG), tag);
    assert_eq!(again.header(header::CACHE_CONTROL), "no-cache");

    // Strong or weak, or in a list, it's the same tag.
    let strong = tag.trim_start_matches("W/");
    let listed = format!("\"other\", {strong}");
    let again = send(&app, Method::GET, "/", &[("if-none-match", &listed)]).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);

    let stale = send(&app, Method::GET, "/", &[("if-none-match", "W/\"stale\"")]).await;
    assert_eq!(stale.status, StatusCode::OK);
    assert!(stale.is_shell());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn head_answers_the_headers_of_get(pool: PgPool) {
    let app = app(&pool).await;
    for path in ["/", "/assets/index-Ab12Cd34.js", "/sw.js"] {
        let full = get(&app, path).await;
        let head = send(&app, Method::HEAD, path, &[]).await;
        assert_eq!(head.status, StatusCode::OK, "{path}");
        assert!(head.body.is_empty(), "{path}");
        for name in [
            header::CONTENT_TYPE,
            header::CACHE_CONTROL,
            header::CONTENT_SECURITY_POLICY,
        ] {
            assert_eq!(head.header(name.clone()), full.header(name), "{path}");
        }
        assert_eq!(
            head.header(header::CONTENT_LENGTH),
            full.body.len().to_string(),
            "{path}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hashed_assets_are_cached_for_good(pool: PgPool) {
    let app = app(&pool).await;
    let script = get(&app, "/assets/index-Ab12Cd34.js").await;
    assert_eq!(script.status, StatusCode::OK);
    assert_eq!(script.text(), SCRIPT);
    assert_eq!(
        script.header(header::CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        script.header(header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );
    let style = get(&app, "/assets/index-Fx1x2x3x.css").await;
    assert_eq!(
        style.header(header::CONTENT_TYPE),
        "text/css; charset=utf-8"
    );

    // A file at the top of the build is looked at again every time.
    let worker = get(&app, "/sw.js").await;
    assert_eq!(worker.status, StatusCode::OK);
    assert_eq!(
        worker.header(header::CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(worker.header(header::CACHE_CONTROL), "no-cache");
    let tag = worker.header(header::ETAG).to_owned();
    let again = send(&app, Method::GET, "/sw.js", &[("if-none-match", &tag)]).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_missing_asset_is_a_404_never_the_shell(pool: PgPool) {
    let app = app(&pool).await;
    for path in [
        "/assets/index-Old00000.js",
        "/assets/",
        "/assets",
        "/assets/nested/missing.css",
    ] {
        let answer = get(&app, path).await;
        assert!(
            answer.is_problem_404(),
            "{path}: {} {}",
            answer.status,
            answer.text()
        );
        assert!(!answer.is_shell(), "{path}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn no_path_reaches_outside_the_build(pool: PgPool) {
    let app = app(&pool).await;
    for path in [
        "/assets/../index.html",
        "/assets/../../../../Cargo.toml",
        "/assets/..%2findex.html",
        "/assets/..%2F..%2F..%2FCargo.toml",
        "/assets/%2e%2e/%2e%2e/Cargo.toml",
        "/assets/%2e%2e%2f%2e%2e%2fCargo.toml",
        "/assets/%252e%252e%252findex.html",
        "/assets/%252e%252e/%252e%252e/Cargo.toml",
        "/assets/..\\..\\Cargo.toml",
        "/assets/.%2e/index.html",
        "/assets//etc/passwd",
        "/assets/%2fetc%2fpasswd",
    ] {
        let answer = get(&app, path).await;
        assert!(
            answer.is_problem_404(),
            "{path}: {} {}",
            answer.status,
            answer.text()
        );
        assert!(!answer.text().contains("[workspace]"), "{path}");
    }
    // Outside /assets the worst a client gets is the shell.
    for path in ["/../Cargo.toml", "/%2e%2e/Cargo.toml", "/..%2fCargo.toml"] {
        let answer = get(&app, path).await;
        assert!(answer.is_shell(), "{path}: {}", answer.text());
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_page_carries_the_policy(pool: PgPool) {
    let app = app(&pool).await;
    for path in ["/", "/deep/page", "/sw.js", "/assets/index-Ab12Cd34.js"] {
        let answer = get(&app, path).await;
        let policy = answer.header(header::CONTENT_SECURITY_POLICY);
        assert!(
            policy.contains(&format!("script-src 'self' {HASH};")),
            "{path}: {policy}"
        );
        for directive in [
            "default-src 'self'",
            "object-src 'none'",
            "base-uri 'self'",
            "frame-ancestors 'none'",
            "style-src 'self'",
            "img-src 'self' data: blob: https:",
            // Tests reach the server at its default public_url.
            "connect-src 'self' ws://localhost:8080",
        ] {
            assert!(
                policy.contains(directive),
                "{path}: {directive} in {policy}"
            );
        }
        assert!(!policy.contains("nonce"), "{policy}");
        assert!(!policy.contains("unsafe-inline"), "{policy}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_servers_paths_are_never_the_shell(pool: PgPool) {
    let app = app(&pool).await;
    for path in [
        "/api",
        "/api/",
        "/api/v1",
        "/api/v1/nothing-here",
        "/api/v1/posts/../nothing",
        "/api/v2/system/info",
        "/healthz/more",
    ] {
        let answer = get(&app, path).await;
        assert!(
            answer.is_problem_404(),
            "{path}: {} {}",
            answer.status,
            answer.text()
        );
    }
    // What the API serves, it still serves.
    let info = get(&app, "/api/v1/system/info").await;
    assert_eq!(info.status, StatusCode::OK);
    assert!(
        info.header(header::CONTENT_TYPE)
            .starts_with("application/json")
    );
    assert_eq!(get(&app, "/healthz").await.status, StatusCode::OK);
    // Only reads are the app's: other methods answer as before.
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
        let answer = send(&app, method.clone(), "/some/page", &[]).await;
        assert!(!answer.is_shell(), "{method}");
        assert_ne!(answer.status, StatusCode::OK, "{method}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_a_build_nothing_is_mounted(pool: PgPool) {
    // The module is there, but this binary has nothing embedded and no
    // directory is configured: the API answers as it did before.
    let app = TestApp::new(&pool, vec![Arc::new(WebModule)]).await;
    for path in ["/", "/posts/1", "/assets/index-Ab12Cd34.js", "/sw.js"] {
        let answer = get(&app, path).await;
        assert!(
            answer.is_problem_404(),
            "{path}: {} {}",
            answer.status,
            answer.text()
        );
    }
    let info = get(&app, "/api/v1/system/info").await;
    assert_eq!(info.status, StatusCode::OK);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn switched_off_a_build_isnt_served(pool: PgPool) {
    let app = TestApp::with_config(&pool, vec![Arc::new(WebModule)], |config| {
        config
            .sections
            .insert("web".into(), json!({ "enabled": false, "dir": fixture() }));
    })
    .await;
    assert!(get(&app, "/").await.is_problem_404());
}
