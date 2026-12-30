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
use axum::extract::Request;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use tower::ServiceExt;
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

/// The page at `/docs`. The viewer runs on the server's own origin, with the
/// session of whoever is signed in, so the page names one release of it by
/// its hash rather than whatever the package publishes next, and its policy
/// lets it load no other script (the viewer adds some itself) and call no
/// other server. It isn't served from here because it is 5 MB, for a page
/// production doesn't have.
///
/// For another release, take the file from npm, which checks the package's
/// own hash: `npm pack @scalar/api-reference@<version>`, unpack it, and
/// `openssl dgst -sha384 -binary package/dist/browser/standalone.js |
/// base64`. Put that and the version into the script's tag and the version
/// into the policy, then open the page on a host name it wasn't opened on
/// before (the viewer shows its popup once per host) and look for what the
/// release added that `data-configuration` should turn off.
const REFERENCE_PAGE: &str = include_str!("reference.html");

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
///
/// A request that writes reads from the primary, before its write as well
/// as after: what it checks (who may write, the row an edit starts from)
/// and what it answers with must be what the write sees, not what a
/// replica that is behind still shows. So the routes are served twice,
/// once with the state as it is, whose reads through `Db::ro` may go to
/// the replica, and once with [`AppState::reading_primary`], and a
/// request's method picks one before anything else runs ([`by_method`]).
/// Handlers can't take the wrong one: the state is bound into each copy.
pub fn app(kernel: &mut Kernel) -> Router {
    let state = kernel.state().clone();
    let config = state.config().clone();
    let (api, doc) = document(kernel.take_routes()).split_for_parts();
    let deprecations = layers::Deprecations::of(&doc);
    let notifications = listed_notifications(state.notifications());
    let doc = spec::finish(
        doc,
        &spec::Declared {
            blocks: state.blocks(),
            notifications: &notifications,
            sync_types: state.sync_types(),
            problem_codes: state.problem_codes(),
        },
    );
    let internal = ApiRouter(by_method(
        api.clone().with_state(state.clone()),
        api.clone().with_state(state.reading_primary()),
    ));
    state.set_internal_api(internal.clone());
    let doc_json: Arc<[u8]> = serde_json::to_vec(&doc).unwrap_or_default().into();
    let docs = config.http.docs_enabled(config.environment).then(|| {
        Router::from(
            Scalar::with_url("/docs", doc)
                .title("UNA API")
                .custom_html(REFERENCE_PAGE),
        )
    });
    // One for both copies: the caps are on what the process answers.
    let in_flight = Arc::new(layers::InFlight::new(&config.http));
    // The web app, when this process has a build of it: every request no
    // route of the API's takes goes to it, inside the same stack. Without
    // one, those answer a problem `404` as they always have.
    let web = state
        .try_ext::<una_web::Web>()
        .and_then(|web| match web.router(state.clone()) {
            Ok(router) => router,
            Err(e) => {
                tracing::error!(
                    error = format!("{e:#}"),
                    "the web app's templates didn't load"
                );
                None
            }
        });

    let serve = |state: AppState| -> Router {
        let doc_json = doc_json.clone();
        let mut router = Router::new()
            .merge(api.clone())
            .route(
                "/api/v1/openapi.json",
                get(move || {
                    let body = doc_json.clone();
                    async move { ([(header::CONTENT_TYPE, "application/json")], body.to_vec()) }
                }),
            )
            .route("/healthz", get(health::live))
            .route("/readyz", get(health::ready));
        if let Some(docs) = &docs {
            router = router.merge(docs.clone());
        }
        let router = layers::with_metrics(router);
        let router = match &web {
            Some(web) => router.fallback_service(web.clone()),
            None => router.fallback(fallback),
        };
        // Outermost, so answers made by the stack itself are announced too.
        layers::with_deprecations(
            layers::apply(router, &config.http, &in_flight),
            deprecations.clone(),
        )
        .layer(axum::Extension(internal.clone()))
        .with_state(state)
    };
    by_method(serve(state.clone()), serve(state.reading_primary()))
}

/// Sends GET, HEAD, OPTIONS and TRACE to `reads` and every other method,
/// the ones that write, to `writes`. It routes on the method alone, before
/// either router matches a path: the middleware runs per matched route
/// (the deprecation headers read the matched path), and handing a request
/// that one router has matched to the other would match it twice and give
/// its handler every path parameter twice. A POST that only reads
/// (`/sync`, a page preview) reads the primary too; that costs the primary
/// a read, never a reader a stale answer.
fn by_method(reads: Router, writes: Router) -> Router {
    Router::new().fallback_service(tower::service_fn(move |request: Request| {
        // An in-process GET made for something that reads the primary reads it too.
        let primary = request
            .extensions()
            .get::<una_kernel::http::ReadsPrimary>()
            .is_some();
        let router = if request.method().is_safe() && !primary {
            reads.clone()
        } else {
            writes.clone()
        };
        router.oneshot(request)
    }))
}

/// Internal listener: Prometheus metrics and a liveness probe.
pub fn admin_app(state: AppState) -> Router {
    Router::new()
        .route("/metrics", get(health::metrics))
        .route("/healthz", get(health::live))
        .with_state(state)
}

/// The kinds the document's `Notification` is the union of: those the app's
/// list can hold. A kind that never goes out in the app (new private
/// messages, which go by email and push) is no member of it; clients meet
/// it only by name, in notification settings and in a push's `kind`.
pub fn listed_notifications(
    declared: &[una_kernel::NotificationSpec],
) -> Vec<una_kernel::PayloadSpec> {
    declared
        .iter()
        .filter(|n| n.default_for(una_kernel::Channel::InApp).is_some())
        .map(|n| n.payload.clone())
        .collect()
}

/// The API document for a set of modules, without a database. Paths are
/// relative to its `servers`. Besides the routes, `x-una-blocks` lists every
/// block type with its endpoint (a path of the document), so clients can
/// type each block's `data` as that endpoint's response.
pub fn openapi(registry: Registry) -> serde_json::Value {
    let blocks = registry.blocks().to_vec();
    let notifications = listed_notifications(registry.notifications());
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
