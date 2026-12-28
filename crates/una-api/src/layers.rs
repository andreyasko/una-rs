//! The middleware stack, outermost first: panic recovery, request ids,
//! header redaction, tracing, security headers, CORS, compression, the
//! redirect from the site's other names, the cap on requests in flight,
//! timeout, the default body limit, which upload routes raise for
//! themselves, and `ETag`s on GETs. Around each matched route: metrics.
//! Outside all of it: the headers of a deprecated route, so the answers
//! these layers make themselves carry them too. And around the stack: the
//! request's OpenTelemetry span, when the server exports traces.

use std::any::Any;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, HttpBody};
use axum::extract::{DefaultBodyLimit, MatchedPath, Request};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, COOKIE, ETAG, HOST, IF_NONE_MATCH, LINK, LOCATION,
    ORIGIN, REFERRER_POLICY, RETRY_AFTER, SET_COOKIE, STRICT_TRANSPORT_SECURITY, VARY,
    X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::uri::{Authority, PathAndQuery};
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
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;
use una_kernel::AppState;
use una_kernel::config::HttpConfig;
use una_kernel::digest::hex;
use una_kernel::http::{ApiError, ClientIp, Deprecation, one_client};
use una_kernel::trace::Span;

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
const CSRF_TOKEN: HeaderName = HeaderName::from_static("x-csrf-token");
const DEPRECATION: HeaderName = HeaderName::from_static("deprecation");
const SUNSET: HeaderName = HeaderName::from_static("sunset");
/// How long a redirect from another name of the site is kept: a day, as for
/// UNA's old addresses, since a name can move back.
const REDIRECT_KEPT: HeaderValue = HeaderValue::from_static("public, max-age=86400");
/// Largest answer given an `ETag`; bigger ones, and streams, go as they are.
const MAX_TAGGED_BYTES: u64 = 1024 * 1024;

/// `in_flight` is shared by every router a process serves, so its caps
/// hold for all of them together (`crate::app`).
pub(crate) fn apply(
    router: Router<AppState>,
    http: &HttpConfig,
    in_flight: &Arc<InFlight>,
) -> Router<AppState> {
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
        .layer(CompressionLayer::new());

    let origins = Arc::new(http.clone());
    let in_flight = in_flight.clone();
    let patience = Duration::from_millis(http.request_timeout_ms);
    let elsewhere = (!http.redirect_hosts.is_empty()).then(|| {
        let origins = origins.clone();
        middleware::from_fn(move |request: Request, next: Next| {
            let origins = origins.clone();
            async move { to_the_sites_name(&origins, request, next).await }
        })
    });
    router
        .layer(middleware::from_fn(conditional))
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let origins = origins.clone();
            async move { check_origin(&origins, request, next).await }
        }))
        .layer(DefaultBodyLimit::max(http.body_limit_bytes))
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            time_limit(patience, request, next)
        }))
        // Outside the timeout, so a refusal costs no timer, and inside the
        // stack, so it is logged and carries a request id and CORS headers
        // like any other answer.
        .layer(middleware::from_fn(move |request: Request, next: Next| {
            let in_flight = in_flight.clone();
            async move { admit(&in_flight, request, next).await }
        }))
        // Outside the cap: a redirect costs nothing worth a place.
        .layer(tower::util::option_layer(elsewhere))
        .layer(stack)
        // Around everything, so a panic, a timeout and a refusal are in
        // the trace as what they were answered with.
        .layer(middleware::from_fn(traced))
}

/// Answers a request in a span named by its route's template. The probes
/// have none: they come every few seconds and say nothing in a trace.
async fn traced(request: Request, next: Next) -> Response {
    if is_probe(&request) {
        return next.run(request).await;
    }
    let route = request.extensions().get::<MatchedPath>();
    let span = Span::request(request.method(), route.map(MatchedPath::as_str));
    let response = span.run(next.run(request)).await;
    span.answered(response.status());
    response
}

fn is_probe(request: &Request) -> bool {
    matches!(request.uri().path(), "/healthz" | "/readyz")
}

/// The requests being answered now, and the most there may be: in all,
/// and from one client.
pub(crate) struct InFlight {
    now: AtomicUsize,
    /// 0 for no limit.
    max: usize,
    /// Places held by each client that holds any.
    clients: Mutex<HashMap<IpAddr, usize>>,
    /// 0 for no limit.
    max_per_client: usize,
    /// `http.trusted_proxy_hops`, to tell clients apart behind a proxy.
    hops: usize,
}

/// Why a request got no place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    /// The process is answering as many as it takes.
    Process,
    /// The client holds as many places as one client may.
    Client,
}

impl Refused {
    /// Counted here, the one place every refusal passes.
    fn count(self) {
        let reason = match self {
            Self::Process => "process",
            Self::Client => "client",
        };
        metrics::counter!("una_http_shed_total", "reason" => reason).increment(1);
    }
}

impl InFlight {
    pub(crate) fn new(http: &HttpConfig) -> Self {
        // Exported from the start, so the first refusal is an increase
        // from zero and not a series that appears already at one.
        // `connection` is counted where connections are taken, before any of
        // this.
        for reason in ["process", "client", "connection"] {
            metrics::counter!("una_http_shed_total", "reason" => reason).increment(0);
        }
        metrics::gauge!("una_http_in_flight").increment(0.0);
        Self {
            now: AtomicUsize::new(0),
            max: http.max_in_flight,
            clients: Mutex::new(HashMap::new()),
            max_per_client: http.max_in_flight_per_client,
            hops: http.trusted_proxy_hops,
        }
    }

    fn clients(&self) -> MutexGuard<'_, HashMap<IpAddr, usize>> {
        // The map is counts only: whatever a panicking holder left is as
        // good as any other state.
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place among them. The client's share is looked at first, so one
    /// that is over it hears that it is the one to slow down, whether or
    /// not the process is full as well.
    fn enter(self: &Arc<Self>, client: Option<IpAddr>) -> Result<Admitted, Refused> {
        let client = client.filter(|_| self.max_per_client > 0).map(one_client);
        if let Some(client) = client {
            let mut clients = self.clients();
            let held = clients.entry(client).or_insert(0);
            if *held >= self.max_per_client {
                return Err(Refused::Client);
            }
            *held += 1;
        }
        let entered = self
            .now
            .try_update(Ordering::AcqRel, Ordering::Acquire, |now| {
                (self.max == 0 || now < self.max).then_some(now + 1)
            });
        if entered.is_err() {
            self.leave(client);
            return Err(Refused::Process);
        }
        metrics::gauge!("una_http_in_flight").increment(1.0);
        Ok(Admitted {
            among: self.clone(),
            client,
        })
    }

    /// Gives a client's place back; an address that holds none is
    /// forgotten, so the map is never larger than the requests in flight.
    fn leave(&self, client: Option<IpAddr>) {
        let Some(client) = client else { return };
        let mut clients = self.clients();
        if let Some(held) = clients.get_mut(&client) {
            *held -= 1;
            if *held == 0 {
                clients.remove(&client);
            }
        }
    }
}

/// A request's place among those in flight, given back when it is dropped:
/// answered, timed out or abandoned by its client.
struct Admitted {
    among: Arc<InFlight>,
    client: Option<IpAddr>,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        self.among.now.fetch_sub(1, Ordering::AcqRel);
        self.among.leave(self.client);
        metrics::gauge!("una_http_in_flight").decrement(1.0);
    }
}

/// Seconds a refused client is asked to wait: long enough for requests in
/// flight to finish, short enough that it is still there to try again.
const OVERLOADED_RETRY_SECS: u64 = 1;
/// After a timeout the same request would likely run as long again.
const TIMEOUT_RETRY_SECS: u64 = 5;

/// Refuses a request at once when as many as `http.max_in_flight` are
/// being answered: waiting its turn would make every answer late, and a
/// client told to come back does better than one left hanging.
///
/// One client address gets `http.max_in_flight_per_client` of them and no
/// more. A place is taken before the handler runs, so before any rate
/// limit of its own and while a slow body is still arriving: without a
/// share, one client that opens enough requests and never finishes them
/// would have everyone else refused.
///
/// The probes always pass, or an overloaded server would be taken for a
/// dead one and restarted. A place is held until the answer starts, not
/// until its body ends, so an open WebSocket or a long download doesn't
/// hold one.
async fn admit(in_flight: &Arc<InFlight>, request: Request, next: Next) -> Response {
    if is_probe(&request) {
        return next.run(request).await;
    }
    let client = ClientIp::of(request.headers(), request.extensions(), in_flight.hops).0;
    let _admitted = match in_flight.enter(client) {
        Ok(admitted) => admitted,
        Err(refused) => {
            refused.count();
            let error = match refused {
                Refused::Process => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "overloaded")
                    .with_detail(
                        "The server is answering as many requests as it can. Try again shortly.",
                    ),
                // Not a 503: the server is well, and a balancer that counts
                // those against a backend shouldn't count this.
                Refused::Client => ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
                    .with_detail("Too many requests from this address at once."),
            };
            let response = error.retry_after(OVERLOADED_RETRY_SECS).into_response();
            // `track` sits inside this layer and never sees the request.
            answered(&Seen::of(&request), response.status());
            return response;
        }
    };
    next.run(request).await
}

/// Gives up on a request that hasn't started its answer in time. The
/// handler is dropped where it stands and what it had committed stays, so
/// the answer doesn't say whether a write happened.
async fn time_limit(patience: Duration, request: Request, next: Next) -> Response {
    let seen = Seen::of(&request);
    match tokio::time::timeout(patience, next.run(request)).await {
        Ok(response) => response,
        Err(_) => {
            let response = ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "timeout")
                .with_detail("The server didn't answer in time.")
                .retry_after(TIMEOUT_RETRY_SECS)
                .into_response();
            // `track` was dropped with the handler before it could count.
            answered(&seen, response.status());
            response
        }
    }
}

/// Redirects a request that came to one of `http.redirect_hosts` to the same
/// path of the site's own address: `301` for a read, and `308` for the rest,
/// which keeps the method and the body. The probes are answered whatever
/// name they ask for. Any other name is served as it comes: a platform's
/// health check, or the service's name on a private network.
async fn to_the_sites_name(http: &HttpConfig, request: Request, next: Next) -> Response {
    let listed = asked_host(&request).is_some_and(|asked| {
        http.redirect_hosts
            .iter()
            .any(|host| host.eq_ignore_ascii_case(&asked))
    });
    if !listed || is_probe(&request) {
        return next.run(request).await;
    }
    // `OPTIONS *` is about the server, not a path of it.
    let path = request
        .uri()
        .path_and_query()
        .map(PathAndQuery::as_str)
        .filter(|path| path.starts_with('/'))
        .unwrap_or("/");
    let Ok(location) = HeaderValue::from_str(&format!("{}{path}", http.app_url())) else {
        return ApiError::not_found().into_response();
    };
    let status = if request.method().is_safe() {
        StatusCode::MOVED_PERMANENTLY
    } else {
        StatusCode::PERMANENT_REDIRECT
    };
    let headers = [(LOCATION, location), (CACHE_CONTROL, REDIRECT_KEPT)];
    (status, headers).into_response()
}

/// The host a request asks for, without its port: HTTP/2 carries it in the
/// address, HTTP/1 in `Host`. A final dot names the same host.
fn asked_host(request: &Request) -> Option<String> {
    let authority = request.uri().authority().cloned().or_else(|| {
        let host = request.headers().get(HOST)?;
        Authority::try_from(host.as_bytes()).ok()
    })?;
    let host = authority.host();
    Some(host.strip_suffix('.').unwrap_or(host).to_owned())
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
    // An answer that is already public (the web app's files) is the same
    // for everyone: varying it by who asks would only spoil shared caches.
    let public = response
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| {
            c.split(',')
                .any(|d| d.trim().eq_ignore_ascii_case("public"))
        });
    if response.status() != StatusCode::OK
        || !json
        || !small
        || public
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
    if wanted.is_some_and(|w| una_kernel::http::if_none_match(&w, &tag)) {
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
    HeaderValue::from_str(&format!("W/\"{}\"", hex(&digest[..12])))
        .unwrap_or_else(|_| HeaderValue::from_static("W/\"\""))
}

/// Request count and latency per matched route.
pub(crate) fn with_metrics(router: Router<AppState>) -> Router<AppState> {
    router.route_layer(middleware::from_fn(track))
}

async fn track(request: Request, next: Next) -> Response {
    let seen = Seen::of(&request);
    let response = next.run(request).await;
    answered(&seen, response.status());
    response
}

/// What the request metrics say of a request, kept from before it is
/// handed on.
struct Seen {
    started: Instant,
    method: String,
    route: String,
}

impl Seen {
    fn of(request: &Request) -> Self {
        Self {
            started: Instant::now(),
            method: request.method().to_string(),
            route: request
                .extensions()
                .get::<MatchedPath>()
                .map_or_else(|| "unmatched".to_owned(), |p| p.as_str().to_owned()),
        }
    }
}

/// Counts one answer. Each request is counted once: by `track` when its
/// handler answered, by the layer that answered in its place otherwise.
fn answered(seen: &Seen, status: StatusCode) {
    let status = status.as_u16().to_string();
    metrics::counter!("una_http_requests_total", "method" => seen.method.clone(), "route" => seen.route.clone(), "status" => status.clone())
        .increment(1);
    metrics::histogram!("una_http_request_duration_seconds", "method" => seen.method.clone(), "route" => seen.route.clone(), "status" => status)
        .record(seen.started.elapsed().as_secs_f64());
}

/// The deprecated operations: by route as `MatchedPath` names it, the
/// methods and what each one's answers carry.
#[derive(Clone)]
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
            .max_age(Duration::from_hours(1)),
    )
}

fn panic_response(_: Box<dyn Any + Send + 'static>) -> Response {
    tracing::error!("request handler panicked");
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use axum::routing::get;
    use tower::ServiceExt as _;

    use super::*;

    async fn tagged(cache: Option<&'static str>) -> Response {
        let router = Router::new()
            .route(
                "/x",
                get(move || async move {
                    let mut response = (
                        [(CONTENT_TYPE, "application/json")],
                        r#"{"a":1}"#.to_owned(),
                    )
                        .into_response();
                    if let Some(cache) = cache {
                        response
                            .headers_mut()
                            .insert(CACHE_CONTROL, HeaderValue::from_static(cache));
                    }
                    response
                }),
            )
            .layer(middleware::from_fn(conditional));
        router
            .oneshot(Request::get("/x").body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn json_is_tagged_per_viewer_unless_it_is_public() {
        let private = tagged(None).await;
        assert!(private.headers().contains_key(ETAG));
        assert_eq!(private.headers()[VARY], "authorization, cookie");

        // A file of the web app, the same for everyone.
        let public = tagged(Some("public, max-age=31536000, immutable")).await;
        assert!(!public.headers().contains_key(ETAG));
        assert!(!public.headers().contains_key(VARY));
    }
}
