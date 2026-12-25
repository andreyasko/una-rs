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

/// `body` without the list of pages the app answers for members
/// (`una-web`), which every HTML answer carries after the app's element.
fn without_gate(body: &str) -> String {
    let open = "<script type=\"application/json\" id=\"una-web\">";
    match body.find(open) {
        Some(start) => {
            let end = body[start..].find("</script>").unwrap() + start + "</script>".len();
            format!("{}{}", &body[..start], &body[end..])
        }
        None => body.to_owned(),
    }
}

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
        self.text().contains("id=\"una-web\"") && without_gate(&self.text()) == SHELL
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
        "/sign-in",
        "/posts/123",
        "/u/ana/photos/2026?tab=all",
        "/a/very/deep/path/that/no/route/has/",
        "/index.html",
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

/// The search page is the shell with `noindex` for every query: a search
/// engine keeps none of a site's search results. No other page says so.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_results_are_not_indexed(pool: PgPool) {
    let app = app(&pool).await;
    for path in [
        "/search",
        "/search/",
        "/search?q=rust",
        "/search?q=rust&kind=posts",
    ] {
        let page = get(&app, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.is_shell(), "{path}");
        assert_eq!(
            page.header(header::HeaderName::from_static("x-robots-tag")),
            "noindex",
            "{path}"
        );
    }
    for path in ["/", "/searches", "/search/people", "/posts/12?q=search"] {
        let page = get(&app, path).await;
        assert!(!page.headers.contains_key("x-robots-tag"), "{path}");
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
    assert!(
        again
            .header(header::CONTENT_SECURITY_POLICY)
            .contains(&format!("script-src 'self' {HASH};"))
    );
    assert_eq!(again.header(header::VARY), "accept-encoding");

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
            header::ETAG,
            header::VARY,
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

    // Public, so the API's per-viewer revalidation leaves it alone: a
    // shared cache keeps one copy for everyone.
    let data = send(
        &app,
        Method::GET,
        "/assets/data-Ef56.json",
        &[("cookie", "una_session=x")],
    )
    .await;
    assert_eq!(data.status, StatusCode::OK);
    assert_eq!(data.header(header::CONTENT_TYPE), "application/json");
    assert_eq!(
        data.header(header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );
    let vary: Vec<_> = data.headers.get_all(header::VARY).iter().collect();
    assert_eq!(vary, ["accept-encoding"]);

    // Names as browsers send them: percent-encoded.
    for (path, body) in [
        ("/assets/my%20photo-Ab12.js", "export const spaced = 1;\n"),
        (
            "/assets/%D1%88%D1%80%D0%B8%D1%84%D1%82-Cd34.woff2",
            "wOF2 not really a font\n",
        ),
    ] {
        let answer = get(&app, path).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert_eq!(answer.text(), body, "{path}");
    }
    // One URL for each file.
    assert!(
        get(&app, "/assets//index-Ab12Cd34.js")
            .await
            .is_problem_404()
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
async fn every_file_of_the_build_is_served_at_its_path(pool: PgPool) {
    let app = app(&pool).await;
    // What Vite copies from public/, nested or not.
    for (path, content_type, body) in [
        ("/icons/192.png", "image/png", "not really a png\n"),
        ("/.well-known/assetlinks.json", "application/json", "[]\n"),
    ] {
        let answer = get(&app, path).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert_eq!(answer.text(), body, "{path}");
        assert_eq!(answer.header(header::CONTENT_TYPE), content_type, "{path}");
        assert_eq!(answer.header(header::CACHE_CONTROL), "no-cache", "{path}");
        assert!(answer.header(header::ETAG).starts_with("W/\""), "{path}");
    }
    // Images aren't compressed, so they don't vary with the encoding.
    assert!(
        !get(&app, "/icons/192.png")
            .await
            .headers
            .contains_key(header::VARY)
    );
    // A file the build doesn't have is not the page: a browser asking for
    // an icon gets no HTML.
    for path in [
        "/favicon.ico",
        // `/robots.txt` is the `web` settings' (tests/public.rs).
        "/humans.txt",
        // The build's record of itself is the server's, not a file to serve.
        "/una-web.json",
        "/.well-known/security.txt",
        "/.well-known/",
    ] {
        let answer = get(&app, path).await;
        assert!(
            answer.is_problem_404(),
            "{path}: {} {}",
            answer.status,
            answer.text()
        );
        assert_eq!(answer.header(header::CACHE_CONTROL), "no-store", "{path}");
    }
    // Deeper, a name with a dot may be a page's.
    assert!(get(&app, "/tags/node.js").await.is_shell());
    assert!(get(&app, "/icons/512.png").await.is_shell());
    // The build's own records are never served.
    assert!(get(&app, "/.vite/manifest.json").await.is_shell());
}

/// The fixture has a `.env` and a `.hg/hgrc`: a build's dotfiles answer as
/// paths it has no file for do, with the shell, and their content is never
/// sent, however the path is spelled.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_dotfile_of_the_build_is_never_served(pool: PgPool) {
    let app = app(&pool).await;
    let secret = "a-dotfile-the-server-must-never-send";
    let unknown = get(&app, "/.missing").await;
    assert!(unknown.is_shell());
    for path in [
        "/.env",
        "/%2eenv",
        "/%2Eenv",
        "/.hg/hgrc",
        "/%2ehg/hgrc",
        "/.hg%2fhgrc",
    ] {
        for method in [Method::GET, Method::HEAD] {
            let answer = send(&app, method.clone(), path, &[]).await;
            assert!(
                answer.is_shell() || method == Method::HEAD,
                "{method} {path}"
            );
            assert_eq!(answer.status, unknown.status, "{method} {path}");
            assert_eq!(
                answer.header(header::ETAG),
                unknown.header(header::ETAG),
                "{method} {path}"
            );
            assert!(!answer.text().contains(secret), "{method} {path}");
        }
    }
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
        // A cache must not keep it: the file may be on its way.
        assert_eq!(answer.header(header::CACHE_CONTROL), "no-store", "{path}");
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

// A binary with the app embedded always has one.
#[cfg(not(feature = "embed"))]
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_process_that_serves_no_pages_never_reads_the_build(pool: PgPool) {
    // A worker or a command, configured as the server is, with the build
    // mounted only where the server runs.
    let mut config = una_kernel::Config::for_tests();
    config
        .sections
        .insert("web".into(), json!({ "dir": "/nonexistent/una-web" }));
    let modules: Vec<Arc<dyn una_kernel::Module>> = vec![Arc::new(WebModule)];
    let kernel = una_kernel::Kernel::new(
        config,
        una_kernel::Registry::build(&modules).unwrap(),
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions::default(),
    )
    .await
    .expect("a worker starts without the build");
    let web = kernel.state().ext::<una_web::Web>();
    assert!(web.build().is_none());
    // The server would refuse to start.
    let error = una_web::serve(kernel.state()).unwrap_err();
    assert!(
        format!("{error:#}").contains("/nonexistent/una-web"),
        "{error:#}"
    );
}

/// The app's own words come with the catalog, in every language the server
/// ships, so the app shows no key and no English in Russian.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_apps_words_are_in_the_catalog(pool: PgPool) {
    let app = app(&pool).await;
    let answer = get(&app, "/api/v1/i18n/en").await;
    assert_eq!(answer.status, StatusCode::OK);
    let catalog: serde_json::Value = serde_json::from_slice(&answer.body).unwrap();
    let english: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../i18n/en.json")).unwrap();
    for (key, message) in &english {
        // The app's words, and those of the `web` settings group's form.
        assert!(
            key.starts_with("web.")
                || key.starts_with("settings.web")
                || key.starts_with("form.web."),
            "{key}"
        );
        assert_eq!(&catalog["messages"][key], message, "{key}");
    }
    assert_eq!(
        catalog["messages"]["web.account.unread"],
        "{count, plural, one {# unread notification} other {# unread notifications}}"
    );
    // Russian has every key; bin/una's russian test checks each is worded.
    let russian: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../i18n/ru.json")).unwrap();
    let mut missing: Vec<&String> = english
        .keys()
        .filter(|k| !russian.contains_key(*k))
        .collect();
    missing.sort();
    assert!(missing.is_empty(), "no Russian for {missing:?}");
}
