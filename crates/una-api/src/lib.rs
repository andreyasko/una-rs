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
use utoipa_axum::router::OpenApiRouter;
use utoipa_scalar::{Scalar, Servable};

pub use doc::ApiDoc;
pub use problem_codes::PROBLEM_CODES;
pub use system::{ClientSettings, SystemModule};

pub const API_PREFIX: &str = "/api/v1";
/// The server's version: the workspace's, which `openapi.json` carries as
/// `info.version`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The commit this binary was built from, when the build was told:
/// `UNA_BUILD_COMMIT` at compile time, which the Dockerfiles take as a build
/// argument because `.git` isn't in the image's context.
pub fn commit() -> Option<&'static str> {
    given(option_env!("UNA_BUILD_COMMIT"))
}

/// A build argument nobody passed arrives as an empty string, not as nothing.
fn given(value: Option<&'static str>) -> Option<&'static str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// The public application.
pub fn app(kernel: &mut Kernel) -> Router {
    let state = kernel.state().clone();
    let config = state.config().clone();
    let (api, doc) = document(kernel.take_routes()).split_for_parts();
    let deprecations = layers::Deprecations::of(&doc);
    let doc = spec::finish(
        doc,
        &spec::Declared {
            blocks: state.blocks(),
            notifications: state.notifications(),
            sync_types: state.sync_types(),
            problem_codes: state.problem_codes(),
        },
    );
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
    // Outermost, so answers made by the stack itself are announced too.
    layers::with_deprecations(layers::apply(router, &config.http), deprecations)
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

/// The API document for a set of modules, without a database. Paths are
/// relative to its `servers`. Besides the routes, `x-una-blocks` lists every
/// block type with its endpoint (a path of the document), so clients can
/// type each block's `data` as that endpoint's response.
pub fn openapi(registry: Registry) -> serde_json::Value {
    let blocks = registry.blocks().to_vec();
    let notifications = registry.notifications().to_vec();
    let sync_types = registry.sync_types().to_vec();
    let problem_codes = registry.problem_codes().to_vec();
    spec::finish(
        document(registry.into_routes()).into_openapi(),
        &spec::Declared {
            blocks: &blocks,
            notifications: &notifications,
            sync_types: &sync_types,
            problem_codes: &problem_codes,
        },
    )
}

fn document(routes: OpenApiRouter<AppState>) -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi()).nest(API_PREFIX, routes)
}

async fn fallback() -> impl IntoResponse {
    ApiError::not_found()
}

#[cfg(test)]
mod tests {
    use super::given;

    #[test]
    fn an_empty_build_commit_is_none() {
        assert_eq!(given(None), None);
        assert_eq!(given(Some("")), None);
        assert_eq!(given(Some(" \n")), None);
        assert_eq!(given(Some("abc123")), Some("abc123"));
        assert_eq!(given(Some(" abc123\n")), Some("abc123"));
    }
}
