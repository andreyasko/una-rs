//! The spike's web server: what una-rs would do itself to serve the Solid app
//! on its own origin. It stands in front of a running `una serve` only so the
//! spike leaves una-rs's crates untouched; in una-rs these routes would sit
//! next to `/api/v1` in one router and `/api` wouldn't be forwarded.

use std::{path::PathBuf, sync::Arc};

use axum::{
    Router,
    body::Body,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use sha2::{Digest, Sha256};
use tower_http::{compression::CompressionLayer, services::ServeDir, set_header::SetResponseHeaderLayer};

struct App {
    api: String,
    http: reqwest::Client,
    shell: String,
    shell_tag: String,
    templates: minijinja::Environment<'static>,
}

const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob:; \
    connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

#[tokio::main]
async fn main() {
    let dist = PathBuf::from(std::env::var("DIST").unwrap_or_else(|_| "../web/dist".into()));
    let shell = std::fs::read_to_string(dist.join("index.html")).expect("build the web app first");
    let shell_tag = hex(&Sha256::digest(shell.as_bytes())[..8]);
    let mut templates = minijinja::Environment::new();
    templates.add_template("post", include_str!("../templates/post.html")).unwrap();
    let app = Arc::new(App {
        api: std::env::var("UNA_API").unwrap_or_else(|_| "http://127.0.0.1:8130".into()),
        http: reqwest::Client::new(),
        shell,
        shell_tag,
        templates,
    });

    let assets = Router::new().nest_service("/assets", ServeDir::new(dist.join("assets"))).layer(
        SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        ),
    );
    let router = Router::new()
        .route("/api/{*rest}", any(forward))
        .route("/posts/{id}", get(post))
        .route("/app-shell", get(shell_page))
        .route_service("/sw.js", tower_http::services::ServeFile::new(dist.join("sw.js")))
        .merge(assets)
        .fallback(get(shell_page))
        .layer(SetResponseHeaderLayer::if_not_present(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP)))
        .layer(CompressionLayer::new())
        .with_state(app);
    let bind = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8140".into());
    let listener = tokio::net::TcpListener::bind(&bind).await.unwrap();
    println!("web spike on http://{bind}");
    axum::serve(listener, router).await.unwrap();
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The app shell: the same bytes for every path and viewer.
async fn shell_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let etag = format!("\"{}\"", app.shell_tag);
    if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == etag.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
    }
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()), (header::CACHE_CONTROL, "no-cache".into()), (header::ETAG, etag)],
        app.shell.clone(),
    )
        .into_response()
}

/// A public post, rendered here with its data embedded. The answer doesn't
/// depend on who asks (the API is called as a guest), so a CDN may keep it.
async fn post(State(app): State<Arc<App>>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let path = format!("/feed-posts/{id}");
    let res = match app.http.get(format!("{}/api/v1{path}", app.api)).send().await {
        Ok(r) if r.status().is_success() => r,
        // Not public (or gone): the shell, which asks again with the viewer's cookie.
        _ => return shell_page(State(app), headers).await,
    };
    let activity: serde_json::Value = match res.bytes().await.ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(v) => v,
        None => return shell_page(State(app), headers).await,
    };
    let version = activity["version"].as_str().unwrap_or("").to_owned();
    let etag = format!("\"{version}-{}\"", app.shell_tag);
    if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == etag.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
    }
    let item = &activity["object"];
    let markup = app.templates.get_template("post").unwrap().render(minijinja::value::Serde(serde_json::json!({ "item": item }))).unwrap();
    // `<` escaped so the data can't close its script element.
    let data = serde_json::json!({ "path": path, "value": activity }).to_string().replace('<', "\\u003c");
    let html = app.shell.replacen(
        "<div id=\"app\"><!--shell--></div>",
        &format!("<div id=\"app\">{markup}</div><script type=\"application/json\" id=\"una-data\">{data}</script>"),
        1,
    );
    let author = item["author"]["id"].as_str().unwrap_or("");
    Response::builder()
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "public, max-age=0, s-maxage=60, stale-while-revalidate=600")
        // Purge keys: a CDN drops every page showing this item or author when they change.
        .header("cache-tag", format!("content:{id},profile:{author}"))
        .header(header::ETAG, etag)
        .body(Body::from(html))
        .unwrap()
}

/// Stand-in for serving `/api/v1` from the same process.
async fn forward(State(app): State<Arc<App>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let url = format!("{}{}", app.api, parts.uri.path_and_query().map(|p| p.as_str()).unwrap_or("/"));
    let body = axum::body::to_bytes(body, 16 << 20).await.unwrap_or_default();
    let mut out = app.http.request(parts.method, url).body(body);
    for (k, v) in &parts.headers {
        if k != header::HOST && k != header::ACCEPT_ENCODING {
            out = out.header(k, v);
        }
    }
    match out.send().await {
        Ok(r) => {
            let mut res = Response::builder().status(r.status());
            for (k, v) in r.headers() {
                if k != header::CONTENT_LENGTH && k != header::TRANSFER_ENCODING {
                    res = res.header(k, v);
                }
            }
            res.body(Body::from(r.bytes().await.unwrap_or_default())).unwrap()
        }
        Err(_) => StatusCode::BAD_GATEWAY.into_response(),
    }
}
