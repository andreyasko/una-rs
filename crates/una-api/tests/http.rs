#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use una_api::SystemModule;
use una_db::Db;
use una_kernel::http::{ApiResult, Json};
use una_kernel::{
    Config, Environment, Kernel, KernelOptions, Manifest, Module, Registrar, Registry,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

#[derive(Deserialize, ToSchema)]
struct EchoIn {
    text: String,
}

#[derive(Serialize, ToSchema)]
struct EchoOut {
    echoed: String,
}

#[utoipa::path(post, path = "/probe/echo", request_body = EchoIn, responses((status = 200, body = EchoOut)))]
async fn echo(Json(body): Json<EchoIn>) -> Json<EchoOut> {
    Json(EchoOut { echoed: body.text })
}

#[utoipa::path(get, path = "/probe/panic", responses((status = 500)))]
async fn explode() -> &'static str {
    panic!("handler exploded with secret detail")
}

#[utoipa::path(get, path = "/probe/internal", responses((status = 500)))]
async fn internal() -> ApiResult<Json<()>> {
    Err(anyhow::anyhow!("connection string postgres://secret").into())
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
                .routes(routes!(echo))
                .routes(routes!(explode))
                .routes(routes!(internal)),
        );
    }
}

async fn kernel(pool: &PgPool, configure: impl FnOnce(&mut Config)) -> Kernel {
    let mut config = Config::for_tests();
    configure(&mut config);
    let modules: Vec<Arc<dyn Module>> = vec![Arc::new(SystemModule), Arc::new(Probe)];
    Kernel::new(
        config,
        Registry::build(&modules).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
    .unwrap()
}

async fn app(pool: &PgPool) -> Router {
    una_api::app(&mut kernel(pool, |_| {}).await)
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

fn post_json(uri: &str, body: &str) -> Request<Body> {
    Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

async fn send(app: &Router, request: Request<Body>) -> Response {
    app.clone().oneshot(request).await.unwrap()
}

async fn json(response: Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
}

fn content_type(response: &Response) -> &str {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn health_and_readiness(pool: PgPool) {
    let app = app(&pool).await;
    for path in ["/healthz", "/readyz"] {
        let response = send(&app, get(path)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(json(response).await, json!({ "status": "ok" }));
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn system_info_lists_modules(pool: PgPool) {
    let response = send(&app(&pool).await, get("/api/v1/system/info")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    let names: Vec<&str> = body["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["kernel", "system", "probe"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn gets_answer_not_modified_to_a_known_etag(pool: PgPool) {
    let app = app(&pool).await;
    let first = send(&app, get("/api/v1/system/info")).await;
    assert_eq!(first.status(), StatusCode::OK);
    let tag = first.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert!(tag.starts_with("W/\""), "{tag}");
    assert_eq!(first.headers()[header::CACHE_CONTROL], "private, no-cache");
    let body = json(first).await;

    let ask = |tag: &str| {
        Request::get("/api/v1/system/info")
            .header(header::IF_NONE_MATCH, tag)
            .body(Body::empty())
            .unwrap()
    };
    let same = send(&app, ask(&tag)).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(same.headers()[header::ETAG], tag.as_str());
    assert!(
        same.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .is_empty()
    );
    let listed = send(
        &app,
        ask(&format!("\"other\", {}", tag.trim_start_matches("W/"))),
    )
    .await;
    assert_eq!(
        listed.status(),
        StatusCode::NOT_MODIFIED,
        "compared weakly, in a list"
    );

    let other = send(&app, ask("W/\"stale\"")).await;
    assert_eq!(other.status(), StatusCode::OK);
    assert_eq!(json(other).await, body);

    // Errors and writes carry none.
    let missing = send(&app, get("/api/v1/nope")).await;
    assert!(!missing.headers().contains_key(header::ETAG));
    let echoed = send(&app, post_json("/api/v1/probe/echo", r#"{"text":"hi"}"#)).await;
    assert!(!echoed.headers().contains_key(header::ETAG));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn message_catalogs_fall_back_to_english(pool: PgPool) {
    let app = app(&pool).await;
    let response = send(&app, get("/api/v1/i18n/en-GB")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    assert_eq!(body["locale"], "en-gb");
    assert_eq!(
        body["messages"]["problem.unauthenticated"],
        "Sign in to continue."
    );

    assert_eq!(
        send(&app, get("/api/v1/i18n/zz")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, get("/api/v1/i18n/..%2F..")).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unknown_routes_are_problem_documents(pool: PgPool) {
    let response = send(&app(&pool).await, get("/api/v1/nothing/here")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(content_type(&response), "application/problem+json");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    assert_eq!(
        json(response).await,
        json!({ "type": "urn:una:problem:not_found", "title": "Not Found", "status": 404, "detail": null, "code": "not_found" })
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn body_errors_are_problem_documents(pool: PgPool) {
    let app = app(&pool).await;

    let ok = send(&app, post_json("/api/v1/probe/echo", r#"{"text": "hi"}"#)).await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(json(ok).await, json!({ "echoed": "hi" }));

    let cases = [
        (
            post_json("/api/v1/probe/echo", "{not json"),
            StatusCode::BAD_REQUEST,
            "malformed_json",
        ),
        (
            post_json("/api/v1/probe/echo", r#"{"text": 5}"#),
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
        ),
        (
            Request::post("/api/v1/probe/echo")
                .body(Body::from(r#"{"text": "hi"}"#))
                .unwrap(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
        ),
    ];
    for (request, status, code) in cases {
        let response = send(&app, request).await;
        assert_eq!(response.status(), status);
        assert_eq!(content_type(&response), "application/problem+json");
        assert_eq!(json(response).await["code"], code);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn failures_do_not_leak_details(pool: PgPool) {
    let app = app(&pool).await;
    for path in ["/api/v1/probe/panic", "/api/v1/probe/internal"] {
        let response = send(&app, get(path)).await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = json(response).await;
        assert_eq!(body["code"], "internal");
        assert!(!body.to_string().contains("secret"), "leaked: {body}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn disabled_modules_hide_their_routes(pool: PgPool) {
    let mut kernel = kernel(&pool, |_| {}).await;
    let state = kernel.state().clone();
    let app = una_api::app(&mut kernel);
    let echo = || post_json("/api/v1/probe/echo", r#"{"text": "hi"}"#);

    state
        .modules()
        .set_enabled(state.db(), "probe", false)
        .await
        .unwrap();
    assert_eq!(send(&app, echo()).await.status(), StatusCode::NOT_FOUND);
    state
        .modules()
        .set_enabled(state.db(), "probe", true)
        .await
        .unwrap();
    assert_eq!(send(&app, echo()).await.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn request_ids_are_generated_or_kept(pool: PgPool) {
    let app = app(&pool).await;
    let generated = send(&app, get("/healthz")).await;
    assert_eq!(generated.headers()["x-request-id"].len(), 36);

    let mut request = get("/healthz");
    request
        .headers_mut()
        .insert("x-request-id", HeaderValue::from_static("trace-me"));
    assert_eq!(
        send(&app, request).await.headers()["x-request-id"],
        "trace-me"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn cors_allows_only_configured_origins(pool: PgPool) {
    let app = una_api::app(
        &mut kernel(&pool, |c| {
            c.http.cors_origins = vec!["https://app.example".into()]
        })
        .await,
    );
    let preflight = |origin: &'static str| {
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/v1/probe/echo")
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .body(Body::empty())
            .unwrap()
    };

    let allowed = send(&app, preflight("https://app.example")).await;
    assert_eq!(
        allowed.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://app.example"
    );
    assert_eq!(
        allowed.headers()[header::ACCESS_CONTROL_ALLOW_CREDENTIALS],
        "true"
    );

    let denied = send(&app, preflight("https://evil.example")).await;
    assert!(
        denied
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn api_document_and_docs_ui(pool: PgPool) {
    let app = app(&pool).await;
    let doc = json(send(&app, get("/api/v1/openapi.json")).await).await;
    assert_eq!(doc["openapi"], "3.1.0");
    // Paths are relative to the document's server.
    assert_eq!(doc["servers"][0]["url"], "/api/v1");
    assert!(doc["paths"]["/probe/echo"]["post"].is_object());
    assert_eq!(send(&app, get("/docs")).await.status(), StatusCode::OK);

    let production = una_api::app(
        &mut kernel(&pool, |c| {
            c.environment = Environment::Production;
            c.secret_key = "a production secret of at least thirty-two chars".into();
        })
        .await,
    );
    assert_eq!(
        send(&production, get("/docs")).await.status(),
        StatusCode::NOT_FOUND
    );
}
