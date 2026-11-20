//! Serves the Leptos app from axum: every route rendered here, `/pkg` the
//! WebAssembly build. `/api` is forwarded to `una serve` only because this
//! spike leaves una-rs's crates untouched; in una-rs it'd be the same router.

use std::sync::LazyLock;

use axum::{
    Router,
    body::Body,
    extract::Request,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{any, get},
};
use leptos::prelude::*;
use leptos_axum::{LeptosRoutes, generate_route_list};
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
};
use una_leptos_spike::app::{App, app_shell, shell};

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(reqwest::Client::new);

#[tokio::main]
async fn main() {
    let options = LeptosOptions::builder().output_name("app").site_root("site").site_pkg_dir("pkg").build();
    let routes = generate_route_list(App);
    let offline_shell = Owner::new().with(|| app_shell(options.clone()).to_html());
    let router = Router::new()
        .route("/api/{*rest}", any(forward))
        .route("/app-shell", get(move || async move { Html(offline_shell.clone()) }))
        .route_service("/sw.js", ServeFile::new("site/sw.js"))
        .nest_service("/pkg", ServeDir::new("site/pkg"))
        .leptos_routes(&options, routes, {
            let options = options.clone();
            move || shell(options.clone())
        })
        .fallback(leptos_axum::render_app_to_stream({
            let options = options.clone();
            move || shell(options.clone())
        }))
        .layer(CompressionLayer::new())
        .with_state(options);
    let bind = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8150".into());
    let listener = tokio::net::TcpListener::bind(&bind).await.unwrap();
    println!("leptos spike on http://{bind}");
    axum::serve(listener, router).await.unwrap();
}

async fn forward(req: Request) -> Response {
    let base = std::env::var("UNA_API").unwrap_or_else(|_| "http://127.0.0.1:8130".into());
    let (parts, body) = req.into_parts();
    let url = format!("{base}{}", parts.uri.path_and_query().map(|p| p.as_str()).unwrap_or("/"));
    let body = axum::body::to_bytes(body, 16 << 20).await.unwrap_or_default();
    let mut out = HTTP.request(parts.method, url).body(body);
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
