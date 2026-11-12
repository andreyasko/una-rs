//! The middleware stack, outermost first: panic recovery, request ids,
//! header redaction, tracing, security headers, CORS, compression, timeout,
//! the default body limit, which upload routes raise for themselves, and
//! `ETag`s on GETs. Around each matched route: metrics. Outside all of it:
//! the headers of a deprecated route, so the answers these layers make
//! themselves carry them too.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, HttpBody};
use axum::extract::{DefaultBodyLimit, MatchedPath, Request};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, COOKIE, ETAG, IF_NONE_MATCH, LINK, ORIGIN,
    REFERRER_POLICY, RETRY_AFTER, SET_COOKIE, STRICT_TRANSPORT_SECURITY, VARY,
    X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use tower::ServiceBuilder;
use tower_http::LatencyUnit;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::{
    SetSensitiveRequestHeadersLayer, SetSensitiveResponseHeadersLayer,
};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;
use una_kernel::AppState;
use una_kernel::config::HttpConfig;
use una_kernel::http::{ApiError, Deprecation};

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
const CSRF_TOKEN: HeaderName = HeaderName::from_static("x-csrf-token");
const DEPRECATION: HeaderName = HeaderName::from_static("deprecation");
const SUNSET: HeaderName = HeaderName::from_static("sunset");
/// Largest answer given an `ETag`; bigger ones, and streams, go as they are.
const MAX_TAGGED_BYTES: u64 = 1024 * 1024;

pub(crate) fn apply(router: Router<AppState>, http: &HttpConfig) -> Router<AppState> {
    let stack = ServiceBuilder::new()
        .layer(CatchPanicLayer::custom(panic_response))
        .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
        .layer(SetSensitiveRequestHeadersLayer::new([
            AUTHORIZATION,
            COOKIE,
        ]))
        .layer(SetSensitiveResponseHeadersLayer::new([SET_COOKIE]))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(make_span)
                .on_response(
                    DefaultOnResponse::new()
                        .level(Level::INFO)
                        .latency_unit(LatencyUnit::Millis),
                ),
        )
        .layer(PropagateRequestIdLayer::new(REQUEST_ID))
        .layer(SetResponseHeaderLayer::if_not_present(
            X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        // Over https, browsers are told to never come back over http.
        .option_layer(http.secure_cookies().then(|| {
            SetResponseHeaderLayer::if_not_present(
                STRICT_TRANSPORT_SECURITY,
                HeaderValue::from_static("max-age=31536000"),
            )
        }))
        .option_layer(cors(http))
        .layer(CompressionLayer::new())
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            Duration::from_millis(http.request_timeout_ms),
        ));

    let origins = Arc::new(http.clone());
    router
        .layer(middleware::from_fn(conditional))
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let origins = origins.clone();
            async move { check_origin(&origins, request, next).await }
        }))
        .layer(DefaultBodyLimit::max(http.body_limit_bytes))
        .layer(stack)
}

/// Browsers send `Origin` on cross-site unsafe requests; refusing foreign
/// ones stops login CSRF and similar attacks on unauthenticated endpoints.
/// Requests without `Origin` (non-browser clients) pass.
async fn check_origin(http: &HttpConfig, request: Request, next: Next) -> Response {
    if !request.method().is_safe()
        && let Some(origin) = request.headers().get(ORIGIN)
        && !origin.to_str().is_ok_and(|o| http.is_trusted_origin(o))
    {
        return ApiError::new(StatusCode::FORBIDDEN, "origin_not_allowed").into_response();
    }
    next.run(request).await
}

/// JSON answers to GETs carry a weak `ETag`, a digest of the body, and a
/// client that already has that body (`If-None-Match`) gets `304 Not
/// Modified` without it. They're `private, no-cache`, and vary with who's
/// asking: a client keeps its own copy and asks again each time. This
/// saves sending the body, not building it.
async fn conditional(request: Request, next: Next) -> Response {
    if request.method() != Method::GET {
        return next.run(request).await;
    }
    let wanted = request.headers().get(IF_NONE_MATCH).cloned();
    let response = next.run(request).await;
    let json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/json"));
    let small = response
        .body()
        .size_hint()
        .upper()
        .is_some_and(|n| n <= MAX_TAGGED_BYTES);
    if response.status() != StatusCode::OK
        || !json
        || !small
        || response.headers().contains_key(ETAG)
    {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response();
    };
    let tag = etag(&bytes);
    let headers = &mut parts.headers;
    headers.insert(ETAG, tag.clone());
    if !headers.contains_key(CACHE_CONTROL) {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    }
    headers.append(VARY, HeaderValue::from_static("authorization, cookie"));
    if wanted.is_some_and(|w| matches_tag(&w, &tag)) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(CONTENT_TYPE);
        parts.headers.remove(axum::http::header::CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// `W/"…"`: weak, because compression changes the bytes sent.
fn etag(body: &[u8]) -> HeaderValue {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(body);
    let hex: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
    HeaderValue::from_str(&format!("W/\"{hex}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("W/\"\""))
}

/// Whether `If-None-Match` names `tag`, compared weakly, or is `*`.
fn matches_tag(wanted: &HeaderValue, tag: &HeaderValue) -> bool {
    let bare = |t: &str| t.trim().trim_start_matches("W/").to_owned();
    let (Ok(wanted), Ok(tag)) = (wanted.to_str(), tag.to_str()) else {
        return false;
    };
    let tag = bare(tag);
    wanted.split(',').any(|w| w.trim() == "*" || bare(w) == tag)
}

/// Request count and latency per matched route.
pub(crate) fn with_metrics(router: Router<AppState>) -> Router<AppState> {
    router.route_layer(middleware::from_fn(track))
}

async fn track(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().to_string();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |p| p.as_str().to_owned());
    let response = next.run(request).await;
    let status = response.status().as_u16().to_string();
    metrics::counter!("una_http_requests_total", "method" => method.clone(), "route" => route.clone(), "status" => status.clone())
        .increment(1);
    metrics::histogram!("una_http_request_duration_seconds", "method" => method, "route" => route, "status" => status)
        .record(started.elapsed().as_secs_f64());
    response
}

/// The deprecated operations: by route as `MatchedPath` names it, the
/// methods and what each one's answers carry.
pub(crate) struct Deprecations(HashMap<String, Vec<(Method, DeprecationHeaders)>>);

type DeprecationHeaders = [(HeaderName, HeaderValue); 3];

impl Deprecations {
    /// From the document before its paths lose the version prefix: its keys
    /// are then the routes' full templates, and the headers come from the
    /// same marker as `deprecated: true`.
    pub(crate) fn of(doc: &utoipa::openapi::OpenApi) -> Self {
        let mut routes: HashMap<String, Vec<(Method, DeprecationHeaders)>> = HashMap::new();
        for (path, item) in &doc.paths.paths {
            for (method, operation) in [
                (Method::GET, &item.get),
                (Method::PUT, &item.put),
                (Method::POST, &item.post),
                (Method::DELETE, &item.delete),
                (Method::PATCH, &item.patch),
            ] {
                // A malformed marker never gets here: `Registrar::routes`
                // refuses it at startup.
                if let Some(Ok(deprecation)) = operation.as_ref().and_then(Deprecation::of) {
                    routes
                        .entry(path.clone())
                        .or_default()
                        .push((method, deprecation.headers()));
                }
            }
        }
        Self(routes)
    }

    fn headers(&self, route: &str, method: &Method) -> Option<&DeprecationHeaders> {
        // A HEAD is answered by the GET handler.
        let get = Method::GET;
        let method = if method == Method::HEAD { &get } else { method };
        self.0
            .get(route)?
            .iter()
            .find_map(|(m, headers)| (m == method).then_some(headers))
    }
}

/// `Deprecation`, `Sunset` and `Link` on every answer of a deprecated
/// route: errors, replayed answers and `304`s too, and the `404` its module
/// answers while disabled, since a client calling it should hear it's going
/// away whatever the answer. It goes around what [`apply`] returns, not
/// around the routes, so a timeout's `503`, a panic's `500` and a refused
/// origin's `403` pass through it as well; `MatchedPath` is set by then,
/// and a request that matched no route has none. With nothing deprecated
/// no request pays for this.
pub(crate) fn with_deprecations(
    router: Router<AppState>,
    deprecations: Deprecations,
) -> Router<AppState> {
    if deprecations.0.is_empty() {
        return router;
    }
    let deprecations = Arc::new(deprecations);
    router.layer(middleware::from_fn(move |request: Request, next: Next| {
        let deprecations = deprecations.clone();
        async move {
            let method = request.method().clone();
            let route = request.extensions().get::<MatchedPath>().cloned();
            let mut response = next.run(request).await;
            if let Some(headers) = route
                .as_ref()
                .and_then(|route| deprecations.headers(route.as_str(), &method))
            {
                for (name, value) in headers {
                    response.headers_mut().insert(name.clone(), value.clone());
                }
            }
            response
        }
    }))
}

/// Logs the path but never the query string, which can carry tokens.
fn make_span(request: &Request<Body>) -> tracing::Span {
    let request_id = request
        .headers()
        .get(&REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    tracing::info_span!(
        "http",
        method = %request.method(),
        path = request.uri().path(),
        request_id,
    )
}

fn cors(http: &HttpConfig) -> Option<CorsLayer> {
    if http.cors_origins.is_empty() {
        return None;
    }
    let origins: Vec<HeaderValue> = http
        .cors_origins
        .iter()
        .filter_map(|origin| match HeaderValue::from_str(origin) {
            Ok(value) => Some(value),
            Err(_) => {
                tracing::warn!(origin, "ignoring an invalid CORS origin");
                None
            }
        })
        .collect();
    Some(
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_credentials(true)
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
            ])
            .allow_headers([
                CONTENT_TYPE,
                AUTHORIZATION,
                IDEMPOTENCY_KEY,
                CSRF_TOKEN,
                REQUEST_ID,
            ])
            // Without these a browser client on another origin can't read
            // that the route it called is going away.
            .expose_headers([REQUEST_ID, RETRY_AFTER, ETAG, DEPRECATION, SUNSET, LINK])
            .max_age(Duration::from_secs(3_600)),
    )
}

fn panic_response(_: Box<dyn Any + Send + 'static>) -> Response {
    tracing::error!("request handler panicked");
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response()
}
