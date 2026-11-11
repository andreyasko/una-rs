//! The HTTP application: module routes under `/api/v1`, the OpenAPI document,
//! health probes, the admin listener and the middleware stack.

mod doc;
mod health;
mod layers;
mod problem_codes;
mod spec;
mod system;

use std::sync::Arc;

use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use una_kernel::http::{ApiError, ApiRouter};
use una_kernel::{AppState, Kernel, Registry};
use utoipa::OpenApi;
use utoipa::openapi::OpenApi as OpenApiDoc;
use utoipa_axum::router::OpenApiRouter;
use utoipa_scalar::{Scalar, Servable};

pub use doc::ApiDoc;
pub use problem_codes::PROBLEM_CODES;
pub use system::SystemModule;

pub const API_PREFIX: &str = "/api/v1";

/// The public application.
pub fn app(kernel: &mut Kernel) -> Router {
    let state = kernel.state().clone();
    let config = state.config().clone();
    let (api, doc) = document(kernel.take_routes()).split_for_parts();
    let doc = spec::complete(doc);
    let internal = ApiRouter(api.clone().with_state(state.clone()));
    state.set_internal_api(internal.clone());
    let doc_json: Arc<[u8]> = serde_json::to_vec(&doc).unwrap_or_default().into();

    let mut router = Router::new()
        .merge(api)
        .route(
            "/api/v1/openapi.json",
            get(move || {
                let body = doc_json.clone();
                async move { ([(header::CONTENT_TYPE, "application/json")], body.to_vec()) }
            }),
        )
        .route("/healthz", get(health::live))
        .route("/readyz", get(health::ready));
    if config.http.docs_enabled(config.environment) {
        router = router.merge(Router::from(Scalar::with_url("/docs", doc)));
    }

    let router = layers::with_metrics(router).fallback(fallback);
    layers::apply(router, &config.http)
        .layer(axum::Extension(internal))
        .with_state(state)
}

/// Internal listener: Prometheus metrics and a liveness probe.
pub fn admin_app(state: AppState) -> Router {
    Router::new()
        .route("/metrics", get(health::metrics))
        .route("/healthz", get(health::live))
        .with_state(state)
}

/// The OpenAPI document for a set of modules, without a database.
/// The API document. Besides the routes, `x-una-blocks` lists every block
/// type with its endpoint, so clients can type each block's `data` as that
/// endpoint's response.
pub fn openapi(registry: Registry) -> OpenApiDoc {
    let blocks: serde_json::Map<String, serde_json::Value> = registry
        .blocks()
        .iter()
        .map(|b| {
            let endpoint = format!("{API_PREFIX}{}", b.endpoint);
            (
                b.kind.to_owned(),
                serde_json::json!({ "endpoint": endpoint, "paged": b.paged }),
            )
        })
        .collect();
    let mut doc = spec::complete(document(registry.into_routes()).into_openapi());
    doc.extensions
        .get_or_insert_with(Default::default)
        .insert("x-una-blocks".to_owned(), serde_json::Value::Object(blocks));
    doc
}

fn document(routes: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi()).nest(API_PREFIX, routes)
}

async fn fallback() -> impl IntoResponse {
    ApiError::not_found()
}
