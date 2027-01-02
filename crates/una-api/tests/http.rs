#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use axum::response::Response;
use axum::routing::MethodFilter;
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{ConnectOptions, PgPool};
use tower::ServiceExt;
use una_api::{ClientSettings, SystemModule};
use una_db::Db;
use una_kernel::http::{ApiResult, Json, gone};
use una_kernel::{
    AppState, Config, Environment, Kernel, KernelOptions, Manifest, Module, Registrar, Registry,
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

/// What a query answers when every connection stayed busy for as long as
/// the pool waits.
#[utoipa::path(get, path = "/probe/no-connection", responses((status = 200)))]
async fn no_connection() -> ApiResult<Json<()>> {
    Err(sqlx::Error::PoolTimedOut.into())
}

#[derive(Serialize, Deserialize)]
struct Announced {}

impl una_kernel::DomainEvent for Announced {
    const TYPE: &'static str = "probe.announced";
}

/// Makes no id of its own: the only one it needs is the event's.
#[utoipa::path(post, path = "/probe/announce", responses((status = 200, body = EchoOut)))]
async fn announce(State(state): State<AppState>) -> ApiResult<Json<EchoOut>> {
    let mut tx = state.db().rw().begin().await?;
    una_kernel::publish(&mut tx, state.ids(), &Announced {}).await?;
    tx.commit().await?;
    Ok(Json(EchoOut {
        echoed: "announced".into(),
    }))
}

/// Use `/probe/echo` instead.
#[utoipa::path(
    get,
    path = "/probe/old",
    extensions(("x-una-deprecation" = json!({
        "deprecated": "2026-01-01",
        "sunset": "2026-09-01",
        "link": "https://example.com/docs/api-changelog#probe"
    }))),
    responses((status = 200, body = EchoOut)),
)]
async fn old() -> Json<EchoOut> {
    Json(EchoOut {
        echoed: "old".into(),
    })
}

/// Deprecated like `/probe/old`, and able to fail on request: `panic`
/// panics and `wait` never answers.
#[utoipa::path(
    post,
    path = "/probe/fading",
    request_body = EchoIn,
    extensions(("x-una-deprecation" = json!({
        "deprecated": "2026-01-01",
        "sunset": "2026-09-01",
        "link": "https://example.com/docs/api-changelog#probe"
    }))),
    responses((status = 200, body = EchoOut)),
)]
async fn fading(Json(body): Json<EchoIn>) -> Json<EchoOut> {
    match body.text.as_str() {
        "panic" => panic!("deprecated handler exploded"),
        "wait" => std::future::pending::<()>().await,
        _ => {}
    }
    Json(EchoOut { echoed: body.text })
}

/// Its sunset is before its deprecation.
#[utoipa::path(
    get,
    path = "/misdated/old",
    extensions(("x-una-deprecation" = json!({
        "deprecated": "2026-09-01",
        "sunset": "2026-01-01",
        "link": "https://example.com/docs/api-changelog#misdated"
    }))),
    responses((status = 200, body = EchoOut)),
)]
async fn misdated() -> Json<EchoOut> {
    Json(EchoOut {
        echoed: "misdated".into(),
    })
}

struct Misdated;

impl Module for Misdated {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "misdated",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.routes(OpenApiRouter::new().routes(routes!(misdated)));
    }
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
                .routes(routes!(internal))
                .routes(routes!(no_connection))
                .routes(routes!(announce))
                .routes(routes!(old))
                .routes(routes!(fading))
                .route("/probe/removed", gone(MethodFilter::POST)),
        );
    }
}

async fn kernel(pool: &PgPool, configure: impl FnOnce(&mut Config)) -> Kernel {
    kernel_with(pool, configure, KernelOptions::default()).await
}

async fn kernel_with(
    pool: &PgPool,
    configure: impl FnOnce(&mut Config),
    options: KernelOptions,
) -> Kernel {
    let mut config = Config::for_tests();
    configure(&mut config);
    let modules: Vec<Arc<dyn Module>> = vec![Arc::new(SystemModule), Arc::new(Probe)];
    Kernel::new(
        config,
        Registry::build(&modules).unwrap(),
        Db::from_pool(pool.clone()),
        options,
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

/// A process that holds no node id can't make ids: it is taken out of
/// rotation rather than answering writes with errors.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_process_without_a_node_id_is_not_ready(pool: PgPool) {
    let mut kernel = kernel(&pool, |_| {}).await;
    let app = una_api::app(&mut kernel);
    kernel.state().ids().revoke();
    let response = send(&app, get("/readyz")).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json(response).await["code"], "not_ready");
    assert_eq!(send(&app, get("/healthz")).await.status(), StatusCode::OK);
}

/// So is one whose reservation ran out: it still holds its node id, and
/// every write would answer `ids_unavailable`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_process_out_of_reserved_ids_is_not_ready(pool: PgPool) {
    // A node id nothing renews, so that only the test moves its ceiling.
    let options = KernelOptions {
        ids: una_kernel::IdSource::Fixed(5),
        ..KernelOptions::default()
    };
    let mut kernel = kernel_with(&pool, |_| {}, options).await;
    let app = una_api::app(&mut kernel);
    let ids = kernel.state().ids();
    let node = ids.node().expect("a node id");
    assert_eq!(send(&app, get("/readyz")).await.status(), StatusCode::OK);

    // A reservation that ended a minute ago, as with the database away,
    // and its last millisecond used up.
    let past = kernel.state().clock().now_ms() - 60_000;
    ids.grant(node, past - 1, past);
    while ids.next_id().is_ok() {}
    assert_eq!(ids.node(), Some(node));
    let response = send(&app, get("/readyz")).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json(response).await;
    assert_eq!(body["code"], "not_ready");
    assert!(
        body["detail"].as_str().unwrap().contains("run out"),
        "{body}"
    );

    ids.raise(node, i64::MAX);
    assert_eq!(send(&app, get("/readyz")).await.status(), StatusCode::OK);
}

/// Out of ids at the event a write records, not at an id of its own: the
/// answer is still "try again", not a fault of the server's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_write_whose_event_gets_no_id_answers_unavailable(pool: PgPool) {
    let mut kernel = kernel(&pool, |_| {}).await;
    let app = una_api::app(&mut kernel);
    let announce = || {
        Request::post("/api/v1/probe/announce")
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(send(&app, announce()).await.status(), StatusCode::OK);

    kernel.state().ids().set_patience(std::time::Duration::ZERO);
    kernel.state().ids().revoke();
    let response = send(&app, announce()).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::RETRY_AFTER], "1");
    assert_eq!(json(response).await["code"], "ids_unavailable");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn system_info_lists_modules(pool: PgPool) {
    let response = send(&app(&pool).await, get("/api/v1/system/info")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    assert_eq!(body["version"], una_api::VERSION);
    // Always sent: `null` in a build that wasn't given a commit.
    assert!(body.as_object().unwrap().contains_key("commit"));
    assert_eq!(body["commit"], json!(una_api::commit()));
    if option_env!("UNA_BUILD_COMMIT").is_none() {
        assert!(body["commit"].is_null());
    }
    let names: Vec<&str> = body["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["kernel", "system", "probe"]);
}

/// A guest reads it, and a server without the realtime module still answers.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_names_the_prefix_and_version(pool: PgPool) {
    let response = send(&app(&pool).await, get("/api/v1/system/discovery")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    assert_eq!(
        body["api"],
        json!([{ "prefix": "/api/v1", "status": "stable", "sunset": null }])
    );
    assert_eq!(body["server"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["server"], una_api::VERSION);
    assert!(body["realtime"].is_null());
    // Nothing sends push without the notify module.
    assert_eq!(
        body["push"],
        json!({ "providers": [], "vapid_public_key": null })
    );
    assert_eq!(body["min_client"], json!({}));
    assert_eq!(
        body["modules"],
        json!([
            { "name": "kernel", "version": body["modules"][0]["version"] },
            { "name": "system", "version": env!("CARGO_PKG_VERSION") },
            { "name": "probe", "version": "1" },
        ])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_lists_only_enabled_modules(pool: PgPool) {
    let mut kernel = kernel(&pool, |_| {}).await;
    let state = kernel.state().clone();
    let app = una_api::app(&mut kernel);
    state
        .modules()
        .set_enabled(state.db(), "probe", false)
        .await
        .unwrap();
    let body = json(send(&app, get("/api/v1/system/discovery")).await).await;
    let names: Vec<&str> = body["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["kernel", "system"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_states_the_oldest_clients_a_site_set(pool: PgPool) {
    let mut kernel = kernel(&pool, |_| {}).await;
    let state = kernel.state().clone();
    let app = una_api::app(&mut kernel);
    let min = |pairs: &[(&str, &str)]| ClientSettings {
        min: pairs
            .iter()
            .map(|(family, version)| ((*family).to_owned(), (*version).to_owned()))
            .collect(),
    };

    state
        .settings()
        .update(state.db(), min(&[("neo-ios", "1.2.0")]))
        .await
        .unwrap();
    let body = json(send(&app, get("/api/v1/system/discovery")).await).await;
    assert_eq!(body["min_client"], json!({ "neo-ios": "1.2.0" }));

    // What can't be a family or a version is refused, and nothing changes.
    let long = "1".repeat(41);
    for refused in [
        min(&[("Neo iOS", "1.2.0")]),
        min(&[("", "1.2.0")]),
        min(&[("neo-ios", "")]),
        min(&[("neo-ios", "1.2 beta")]),
        min(&[("neo-ios", long.as_str())]),
    ] {
        assert!(
            state
                .settings()
                .update(state.db(), refused.clone())
                .await
                .is_err(),
            "{refused:?}"
        );
    }
    let too_many = ClientSettings {
        min: (0..33)
            .map(|n| (format!("client-{n}"), "1.0.0".to_owned()))
            .collect(),
    };
    assert!(state.settings().update(state.db(), too_many).await.is_err());
    let body = json(send(&app, get("/api/v1/system/discovery")).await).await;
    assert_eq!(body["min_client"], json!({ "neo-ios": "1.2.0" }));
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
    // Answered as the language the site serves it in.
    assert_eq!(body["locale"], "en");
    assert_eq!(body["direction"], "ltr");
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
    // A malformed tag is no language's region.
    for malformed in ["en-", "en--gb", "en-zzzzzzzzzzzzzzzzzzzz", "en-a-b-c-d-e-f"] {
        assert_eq!(
            send(&app, get(&format!("/api/v1/i18n/{malformed}")))
                .await
                .status(),
            StatusCode::NOT_FOUND,
            "{malformed}"
        );
    }
}

/// Guests learn the site's languages, and how each is written.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_sites_languages_are_listed_for_everyone(pool: PgPool) {
    let app = app(&pool).await;
    let response = send(&app, get("/api/v1/i18n")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json(response).await,
        serde_json::json!({
            "default": "en",
            "languages": [{ "locale": "en", "title": "English", "direction": "ltr" }],
        })
    );
    let catalog = json(send(&app, get("/api/v1/i18n/en")).await).await;
    assert_eq!(catalog["direction"], "ltr");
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
async fn deprecated_routes_say_so_in_headers_and_document(pool: PgPool) {
    let app = app(&pool).await;
    let announced = |response: &Response| {
        assert_eq!(response.headers()["deprecation"], "@1767225600");
        assert_eq!(
            response.headers()["sunset"],
            "Tue, 01 Sep 2026 00:00:00 GMT"
        );
        assert_eq!(
            response.headers()[header::LINK],
            "<https://example.com/docs/api-changelog#probe>; rel=\"deprecation\""
        );
    };

    let first = send(&app, get("/api/v1/probe/old")).await;
    assert_eq!(first.status(), StatusCode::OK);
    announced(&first);
    let tag = first.headers()[header::ETAG].clone();
    assert_eq!(json(first).await, json!({ "echoed": "old" }));

    // An answer without a body says it as well.
    let unchanged = send(
        &app,
        Request::get("/api/v1/probe/old")
            .header(header::IF_NONE_MATCH, tag)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);
    announced(&unchanged);
    let head = send(
        &app,
        Request::head("/api/v1/probe/old")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(head.status(), StatusCode::OK);
    announced(&head);

    // Other routes, and another method on the same path, say nothing.
    let others = [
        post_json("/api/v1/probe/echo", r#"{"text":"hi"}"#),
        get("/api/v1/system/info"),
        get("/api/v1/nothing/here"),
        post_json("/api/v1/probe/old", "{}"),
    ];
    for request in others {
        let uri = request.uri().clone();
        let response = send(&app, request).await;
        for name in ["deprecation", "sunset", "link"] {
            assert!(!response.headers().contains_key(name), "{name} on {uri}");
        }
    }

    let doc = json(send(&app, get("/api/v1/openapi.json")).await).await;
    let old = &doc["paths"]["/probe/old"]["get"];
    assert_eq!(old["deprecated"], true);
    assert_eq!(old["x-una-deprecation"]["deprecated"], "2026-01-01");
    assert_eq!(old["x-una-deprecation"]["sunset"], "2026-09-01");
    assert!(
        old["description"]
            .as_str()
            .unwrap()
            .ends_with("Deprecated since 2026-01-01; stops working on 2026-09-01. See https://example.com/docs/api-changelog#probe."),
        "{}",
        old["description"]
    );
    for status in ["200", "304", "401", "default"] {
        let response = &old["responses"][status];
        // Its problem answers stay its own: the shared ones have no such headers.
        assert!(response.get("$ref").is_none(), "{status}: {response}");
        for name in ["Deprecation", "Sunset", "Link"] {
            assert_eq!(
                response["headers"][name]["$ref"],
                format!("#/components/headers/{name}"),
                "{status}"
            );
        }
    }
    for name in ["Deprecation", "Sunset", "Link"] {
        assert!(doc["components"]["headers"][name].is_object(), "{name}");
        for shared in ["Problem", "Unauthenticated"] {
            assert!(
                doc["components"]["responses"][shared]["headers"]
                    .get(name)
                    .is_none(),
                "{name} on {shared}"
            );
        }
    }
    let echo = &doc["paths"]["/probe/echo"]["post"];
    assert!(echo.get("deprecated").is_none());
    assert_eq!(
        echo["responses"]["default"]["$ref"],
        "#/components/responses/Problem"
    );
    assert!(echo["responses"]["200"]["headers"].get("Sunset").is_none());
}

/// The answers the middleware makes without the handler finishing, or
/// without calling it, are a deprecated route's answers too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn answers_made_by_the_layers_announce_a_deprecation_too(pool: PgPool) {
    let app = una_api::app(&mut kernel(&pool, |c| c.http.request_timeout_ms = 50).await);
    let announced = |response: &Response| {
        let status = response.status();
        assert_eq!(response.headers()["deprecation"], "@1767225600", "{status}");
        assert_eq!(
            response.headers()["sunset"],
            "Tue, 01 Sep 2026 00:00:00 GMT",
            "{status}"
        );
        assert_eq!(
            response.headers()[header::LINK],
            "<https://example.com/docs/api-changelog#probe>; rel=\"deprecation\"",
            "{status}"
        );
    };

    let answered = send(&app, post_json("/api/v1/probe/fading", r#"{"text":"hi"}"#)).await;
    assert_eq!(answered.status(), StatusCode::OK);
    announced(&answered);

    let panicked = send(
        &app,
        post_json("/api/v1/probe/fading", r#"{"text":"panic"}"#),
    )
    .await;
    assert_eq!(panicked.status(), StatusCode::INTERNAL_SERVER_ERROR);
    announced(&panicked);

    let timed_out = send(
        &app,
        post_json("/api/v1/probe/fading", r#"{"text":"wait"}"#),
    )
    .await;
    assert_eq!(timed_out.status(), StatusCode::SERVICE_UNAVAILABLE);
    announced(&timed_out);
    assert_eq!(json(timed_out).await["code"], "timeout");

    let mut foreign = post_json("/api/v1/probe/fading", r#"{"text":"hi"}"#);
    foreign.headers_mut().insert(
        header::ORIGIN,
        HeaderValue::from_static("https://evil.example"),
    );
    let refused = send(&app, foreign).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    announced(&refused);
    assert_eq!(json(refused).await["code"], "origin_not_allowed");

    // The same failures on a route that isn't deprecated say nothing.
    let plain = send(&app, get("/api/v1/probe/panic")).await;
    assert_eq!(plain.status(), StatusCode::INTERNAL_SERVER_ERROR);
    for name in ["deprecation", "sunset", "link"] {
        assert!(!plain.headers().contains_key(name), "{name}");
    }
}

/// Requests holding every connection of their pool don't make the process
/// unready: it is busy, not broken, and a balancer that dropped it would
/// drop every process under the same load.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn readiness_doesnt_wait_behind_requests(pool: PgPool) {
    let config = una_db::DbConfig {
        url: pool.connect_options().to_url_lossy().to_string(),
        max_connections: 1,
        min_connections: 0,
        ..una_db::DbConfig::default()
    };
    let db = Db::connect(&config, "una-test").await.unwrap();
    let modules: Vec<Arc<dyn Module>> = vec![Arc::new(SystemModule), Arc::new(Probe)];
    let mut kernel = Kernel::new(
        Config::for_tests(),
        Registry::build(&modules).unwrap(),
        db.clone(),
        KernelOptions::default(),
    )
    .await
    .unwrap();
    let app = una_api::app(&mut kernel);
    let _busy = db.rw().acquire().await.unwrap();
    assert_eq!(send(&app, get("/readyz")).await.status(), StatusCode::OK);
}

/// A request the handler never answers is given up on with a problem
/// document that says so, not with an empty `503`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_request_that_takes_too_long_answers_a_timeout_problem(pool: PgPool) {
    let app = una_api::app(&mut kernel(&pool, |c| c.http.request_timeout_ms = 50).await);
    let response = send(
        &app,
        post_json("/api/v1/probe/fading", r#"{"text":"wait"}"#),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(content_type(&response), "application/problem+json");
    assert_eq!(response.headers()[header::RETRY_AFTER], "5");
    assert!(response.headers().contains_key("x-request-id"));
    let problem = json(response).await;
    assert_eq!(problem["code"], "timeout");
    assert_eq!(problem["status"], 503);
    assert_eq!(problem["type"], "urn:una:problem:timeout");

    // One that answers in time is untouched.
    let answered = send(&app, post_json("/api/v1/probe/fading", r#"{"text":"hi"}"#)).await;
    assert_eq!(answered.status(), StatusCode::OK);
}

/// A handler that finds no database connection free answers that the
/// server is busy, which a client retries, not that it is broken.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_pool_with_no_connection_free_answers_overloaded(pool: PgPool) {
    let app = app(&pool).await;
    let response = send(&app, get("/api/v1/probe/no-connection")).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::RETRY_AFTER], "1");
    assert_eq!(json(response).await["code"], "overloaded");
}

/// Every operation documents the `503` any of them can answer, once, with
/// its `Retry-After`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_document_describes_the_unavailable_answer(pool: PgPool) {
    let app = app(&pool).await;
    let doc = json(send(&app, get("/api/v1/openapi.json")).await).await;
    for (path, method) in [("/probe/echo", "post"), ("/system/info", "get")] {
        assert_eq!(
            doc["paths"][path][method]["responses"]["503"]["$ref"],
            "#/components/responses/Unavailable",
            "{method} {path}"
        );
    }
    let shared = &doc["components"]["responses"]["Unavailable"];
    assert_eq!(
        shared["headers"]["Retry-After"]["$ref"],
        "#/components/headers/RetryAfter"
    );
    assert_eq!(
        shared["content"]["application/problem+json"]["schema"]["$ref"],
        "#/components/schemas/Problem"
    );
    let codes = doc["components"]["schemas"]["ProblemCode"]["enum"]
        .as_array()
        .unwrap();
    for code in ["overloaded", "timeout"] {
        assert!(codes.contains(&json!(code)), "{code}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn cors_exposes_the_deprecation_headers(pool: PgPool) {
    let app = una_api::app(
        &mut kernel(&pool, |c| {
            c.http.cors_origins = vec!["https://app.example".into()]
        })
        .await,
    );
    let response = send(
        &app,
        Request::get("/api/v1/probe/old")
            .header(header::ORIGIN, "https://app.example")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let exposed = response.headers()[header::ACCESS_CONTROL_EXPOSE_HEADERS]
        .to_str()
        .unwrap()
        .to_ascii_lowercase();
    for name in ["deprecation", "sunset", "link"] {
        assert!(exposed.split(',').any(|h| h.trim() == name), "{exposed}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn removed_routes_answer_gone(pool: PgPool) {
    let app = app(&pool).await;
    let response = send(&app, post_json("/api/v1/probe/removed", "{}")).await;
    assert_eq!(response.status(), StatusCode::GONE);
    assert_eq!(content_type(&response), "application/problem+json");
    assert_eq!(
        json(response).await,
        json!({ "type": "urn:una:problem:gone", "title": "Gone", "status": 410, "detail": null, "code": "gone" })
    );

    // Only the method that was removed, and it's out of the document.
    assert_eq!(
        send(&app, get("/api/v1/probe/removed")).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    let doc = json(send(&app, get("/api/v1/openapi.json")).await).await;
    assert!(doc["paths"]["/probe/removed"].is_null());
}

#[test]
fn a_malformed_deprecation_stops_the_server_starting() {
    let modules: Vec<Arc<dyn Module>> = vec![Arc::new(SystemModule), Arc::new(Misdated)];
    let Err(e) = Registry::build(&modules) else {
        panic!("a sunset before its deprecation was accepted");
    };
    let message = e.to_string();
    assert!(
        message.contains("`x-una-deprecation` on /misdated/old is not a deprecation"),
        "{message}"
    );
    assert!(
        message.contains("sunset must be after deprecated"),
        "{message}"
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

/// The value of an attribute of a tag as `/docs` writes it.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(&format!(" {name}="))?;
    let quote = rest.chars().next()?;
    rest[1..].split(quote).next()
}

/// The viewer runs with the session of whoever opens `/docs`, so every
/// script the page loads is one release, checked by its hash, and the page's
/// policy refuses any other, those the viewer would add itself included.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn docs_ui_runs_only_a_pinned_viewer(pool: PgPool) {
    let app = app(&pool).await;
    let page = send(&app, get("/docs")).await.into_body();
    let page = page.collect().await.unwrap().to_bytes();
    let page = std::str::from_utf8(&page).unwrap();

    let mut sources = Vec::new();
    for tag in page.split("<script").skip(1) {
        let (tag, _) = tag.split_once('>').unwrap();
        let Some(source) = attribute(tag, "src") else {
            // Data, which the browser doesn't run.
            assert_eq!(attribute(tag, "type"), Some("application/json"), "{tag}");
            continue;
        };
        let version = source
            .strip_prefix("https://cdn.jsdelivr.net/npm/@scalar/api-reference@")
            .and_then(|rest| rest.strip_suffix("/dist/browser/standalone.js"))
            .unwrap_or_else(|| panic!("no version in {source}"));
        let numbers: Vec<_> = version.split('.').map(str::parse::<u32>).collect();
        assert!(
            numbers.len() == 3 && numbers.iter().all(Result::is_ok),
            "{version} is not one release"
        );
        let hash = attribute(tag, "integrity").and_then(|v| v.strip_prefix("sha384-"));
        assert_eq!(hash.map(str::len), Some(64), "{tag}");
        // Without it the browser can't check the hash and refuses the script.
        assert_eq!(attribute(tag, "crossorigin"), Some("anonymous"), "{tag}");
        sources.push(source);
    }
    assert_eq!(sources.len(), 1, "{sources:?}");

    let (_, policy) = page
        .split_once("<meta http-equiv=\"Content-Security-Policy\"")
        .expect("the page has a policy");
    let policy = attribute(policy, "content").unwrap();
    let directives: Vec<_> = policy.split("; ").collect();
    for directive in [
        "default-src 'none'",
        &format!("script-src {}", sources[0]),
        "connect-src 'self'",
    ] {
        assert!(directives.contains(&directive), "{directive}: {policy}");
    }

    let (_, viewer) = page.split_once("id=\"api-reference\"").unwrap();
    let options: Value =
        serde_json::from_str(attribute(viewer, "data-configuration").unwrap()).unwrap();
    // Its toolbar opens the page under an advertisement.
    assert_eq!(options["showDeveloperTools"], "never");
    assert_eq!(options["agent"]["disabled"], true);
}

fn at(host: &str, mut request: Request<Body>) -> Request<Body> {
    let host = HeaderValue::from_str(host).unwrap();
    request.headers_mut().insert(header::HOST, host);
    request
}

fn location(response: &Response) -> &str {
    response.headers()[header::LOCATION].to_str().unwrap()
}

/// A request to another name of the site goes to the same path of its own
/// address, whatever way the name is written.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn other_names_of_the_site_are_redirected_to_its_address(pool: PgPool) {
    let app = una_api::app(
        &mut kernel(&pool, |config| {
            config.http.public_url = "https://api.example.com".into();
            config.http.app_url = Some("https://example.com/".into());
            config.http.redirect_hosts = vec!["www.example.com".into()];
        })
        .await,
    );
    for host in [
        "www.example.com",
        "WWW.Example.com:8080",
        "www.example.com.",
    ] {
        let response = send(&app, at(host, get("/posts/1?a=b%20c&d"))).await;
        assert_eq!(response.status(), StatusCode::MOVED_PERMANENTLY, "{host}");
        assert_eq!(location(&response), "https://example.com/posts/1?a=b%20c&d");
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=86400"
        );
        assert!(response.headers().contains_key("x-request-id"));
    }
    // HTTP/2 says the host in the address. Two slashes stay a path.
    let response = send(&app, get("https://www.example.com//evil.example")).await;
    assert_eq!(location(&response), "https://example.com//evil.example");

    // A write keeps its method and body, and isn't done here.
    let response = send(
        &app,
        at(
            "www.example.com",
            post_json("/api/v1/probe/echo", r#"{"text":"hi"}"#),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(location(&response), "https://example.com/api/v1/probe/echo");

    let mut server_wide = at("www.example.com", get("*"));
    *server_wide.method_mut() = Method::OPTIONS;
    let response = send(&app, server_wide).await;
    assert_eq!(location(&response), "https://example.com/");
}

/// Only listed names are redirected: probes and private networks ask for
/// names of their own, and some clients name none.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_isnt_another_name_of_the_site_is_served(pool: PgPool) {
    let app = una_api::app(
        &mut kernel(&pool, |config| {
            config.http.redirect_hosts = vec!["www.example.com".into()];
        })
        .await,
    );
    let system = "/api/v1/system/info";
    assert_eq!(send(&app, get(system)).await.status(), StatusCode::OK);
    for host in [
        "example.com",
        "una.internal:8080",
        "www.example.com.evil.example",
        "not a host",
    ] {
        let response = send(&app, at(host, get(system))).await;
        assert_eq!(response.status(), StatusCode::OK, "{host}");
    }
    for probe in ["/healthz", "/readyz"] {
        let response = send(&app, at("www.example.com", get(probe))).await;
        assert_eq!(response.status(), StatusCode::OK, "{probe}");
    }
}
