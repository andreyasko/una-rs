//! HTTP errors as RFC 9457 problem documents, and extractors whose
//! rejections use the same format.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{ConnectInfo, FromRequest, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use una_core::{Error, FieldError, Validate};
use utoipa::ToSchema;

use crate::state::AppState;

pub const PROBLEM_JSON: &str = "application/problem+json";
/// The web session's cookie. Native clients send `Authorization: Bearer`.
pub const SESSION_COOKIE: &str = "una_session";

/// An error response body (RFC 9457).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Problem {
    /// URI of the problem type, `urn:una:problem:<code>`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Short summary of the status, in English.
    pub title: String,
    pub status: u16,
    /// Explanation of this occurrence, in English. Not for end users.
    pub detail: Option<String>,
    /// Stable machine-readable code; clients localize from it.
    pub code: String,
    /// Field-level validation errors.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
}

/// An error a handler can return. Internal errors are logged here and
/// reach the client only as a generic `internal` problem.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: Cow<'static, str>,
    detail: Option<String>,
    errors: Vec<FieldError>,
    retry_after_secs: Option<u64>,
    fault: Option<Fault>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: impl Into<Cow<'static, str>>) -> Self {
        Self {
            status,
            code: code.into(),
            detail: None,
            errors: Vec::new(),
            retry_after_secs: None,
            fault: None,
        }
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found")
    }

    /// A route that was removed after its sunset date (docs/api-versioning.md).
    pub fn gone() -> Self {
        Self::new(StatusCode::GONE, "gone")
    }

    /// Asks the client to wait this long before retrying (`Retry-After`).
    pub fn retry_after(mut self, secs: u64) -> Self {
        self.retry_after_secs = Some(secs);
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Names the fields the problem is about, as validation problems do:
    /// a conflict over one field's value says which.
    pub fn with_errors(mut self, errors: Vec<FieldError>) -> Self {
        self.errors = errors;
        self
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn problem(&self) -> Problem {
        Problem {
            kind: format!("urn:una:problem:{}", self.code),
            title: self.status.canonical_reason().unwrap_or("Error").to_owned(),
            status: self.status.as_u16(),
            detail: self.detail.clone(),
            code: self.code.clone().into_owned(),
            errors: self.errors.clone(),
        }
    }
}

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        match e {
            e if e.refused_a_nul() => Error::invalid(
                "text",
                "invalid_characters",
                "Text can't have a NUL character.",
            )
            .into(),
            Error::NotFound { entity } => {
                Self::not_found().with_detail(format!("The {entity} does not exist."))
            }
            Error::Unauthenticated { reason } => Self::new(StatusCode::UNAUTHORIZED, reason),
            Error::Forbidden { reason } => Self::new(StatusCode::FORBIDDEN, reason),
            Error::Conflict { reason } => Self::new(StatusCode::CONFLICT, reason),
            Error::Invalid(errors) => Self {
                errors,
                ..Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input")
            },
            Error::RateLimited { retry_after_secs } => Self {
                retry_after_secs: Some(retry_after_secs),
                ..Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
            },
            Error::Unavailable { reason } => {
                Self::new(StatusCode::SERVICE_UNAVAILABLE, reason).retry_after(1)
            }
            Error::Internal(e) => {
                let fault = format!("{e:#}");
                tracing::error!(error = fault, "internal error");
                Self {
                    fault: Some(Fault(fault.into())),
                    ..Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal")
                }
            }
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        Error::from(e).into()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        Error::from(e).into()
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        let (status, code) = match &rejection {
            JsonRejection::JsonDataError(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_body"),
            JsonRejection::JsonSyntaxError(_) => (StatusCode::BAD_REQUEST, "malformed_json"),
            JsonRejection::MissingJsonContentType(_) => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type")
            }
            _ => (StatusCode::BAD_REQUEST, "invalid_body"),
        };
        Self::new(status, code).with_detail(rejection.body_text())
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_query").with_detail(rejection.body_text())
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_path").with_detail(rejection.body_text())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::to_vec(&self.problem()).unwrap_or_default();
        let mut response = (
            self.status,
            [(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON))],
            body,
        )
            .into_response();
        if let Some(secs) = self.retry_after_secs {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        response.extensions_mut().insert(ProblemCode(self.code));
        if let Some(fault) = self.fault {
            response.extensions_mut().insert(fault);
        }
        response
    }
}

/// The `code` of a problem answer, as a response extension, for the
/// middleware that decides by it (an `Idempotency-Key` doesn't keep a
/// refusal that asks the client to confirm first) without reading the body.
#[derive(Debug, Clone)]
pub struct ProblemCode(pub Cow<'static, str>);

/// What an `internal` problem was, as a response extension: it never leaves
/// the server, and a test that meets one says why (`TestApp`).
#[derive(Debug, Clone)]
pub struct Fault(pub Arc<str>);

/// The marker of a route whose request body or answer carries a secret (a
/// password, a one-time code, a new two-factor secret, an API key):
/// `extensions(("x-una-secret" = json!(true)))` in its `#[utoipa::path]`.
/// Nothing of such a request is recorded under its `Idempotency-Key`, so
/// it runs every time it is sent.
pub const SECRET_EXTENSION: &str = "x-una-secret";

/// `axum::Json` with problem-details rejections.
#[derive(Debug, Clone, FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct Json<T>(pub T);

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

/// A JSON body that has passed its own rules ([`una_core::Validate`]):
/// what checking made of it. A body that fails answers `422
/// invalid_input` with every failed field, and the handler doesn't run.
/// Like `Json`, it reads the body, so it is the handler's last argument.
#[derive(Debug, Clone)]
pub struct Valid<T: Validate>(pub T::Checked);

impl<T, S> FromRequest<S> for Valid<T>
where
    T: Validate + serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, ApiError> {
        let Json(body) = Json::<T>::from_request(req, state).await?;
        body.validate()
            .map(Valid)
            .map_err(|errors| Error::Invalid(errors).into())
    }
}

/// A query string's parameters, read as `axum::extract::Query` reads them
/// except that a name given more than once fills a list (`where=a&where=b`
/// into a `Vec<String>`, an array the document describes with `explode`),
/// and with problem-details rejections (`invalid_query`).
#[derive(Debug, Clone)]
pub struct Query<T>(pub T);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        crate::query::from_str(parts.uri.query().unwrap_or_default())
            .map(Query)
            .map_err(|e| {
                ApiError::new(StatusCode::BAD_REQUEST, "invalid_query")
                    .with_detail(format!("Failed to deserialize query string: {e}"))
            })
    }
}

/// `axum::extract::Path` with problem-details rejections.
#[derive(Debug, Clone, FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(ApiError))]
pub struct Path<T>(pub T);

/// A module's extension as a handler's argument: `Ext(acl): Ext<Acl>` in
/// place of `state.ext::<Acl>()`. The module declares it with
/// [`Registrar::requires`], so a site without the module that registers
/// `T` doesn't start.
///
/// [`Registrar::requires`]: crate::Registrar::requires
#[derive(Debug)]
pub struct Ext<T>(pub Arc<T>);

impl<T: Send + Sync + 'static> FromRequestParts<AppState> for Ext<T> {
    type Rejection = ApiError;

    async fn from_request_parts(_: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let missing = || {
            Error::Internal(anyhow::anyhow!(
                "extension {} is not registered; its reader lacks `Registrar::requires`",
                std::any::type_name::<T>()
            ))
        };
        Ok(Self(state.try_ext::<T>().ok_or_else(missing)?))
    }
}

/// The client's address: the peer, or the entry in `X-Forwarded-For` added
/// by the outermost trusted proxy when `http.trusted_proxy_hops` is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub Option<IpAddr>);

/// What a removed route answers for a release after its sunset: `410 Gone`
/// with the code `gone`. Mount it where the route was, with
/// `OpenApiRouter::route`, so it leaves the API document:
/// `.route("/posts/{id}/moderation", gone(MethodFilter::POST))`. Take the
/// handler out of `routes!` first: two handlers for one method and path
/// panic at startup.
pub fn gone<S: Clone + Send + Sync + 'static>(
    methods: axum::routing::MethodFilter,
) -> axum::routing::MethodRouter<S> {
    axum::routing::on(methods, || async { ApiError::gone() })
}

/// Whether an `If-None-Match` value names `tag`, compared weakly (RFC
/// 9110, 13.1.2: `W/` aside, the same opaque value), in a list or as `*`.
/// The API's JSON answers and the web app's files both use it.
pub fn if_none_match(wanted: &HeaderValue, tag: &HeaderValue) -> bool {
    let bare = |t: &str| t.trim().trim_start_matches("W/").to_owned();
    let (Ok(wanted), Ok(tag)) = (wanted.to_str(), tag.to_str()) else {
        return false;
    };
    let tag = bare(tag);
    wanted.split(',').any(|w| w.trim() == "*" || bare(w) == tag)
}

/// When a route was deprecated and when it stops working: the
/// `x-una-deprecation` extension of its `#[utoipa::path]`. The API document
/// and the `Deprecation`, `Sunset` and `Link` headers are both made from it,
/// so they can't disagree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deprecation {
    /// The day it was deprecated, UTC.
    pub deprecated: chrono::NaiveDate,
    /// The day it stops working, UTC.
    pub sunset: chrono::NaiveDate,
    /// The changelog entry that says what to use instead.
    pub link: String,
}

impl Deprecation {
    pub const EXTENSION: &'static str = "x-una-deprecation";
    /// The least notice a deprecation gives (docs/api-versioning.md).
    pub const NOTICE_MONTHS: u32 = 6;

    /// The operation's marker: `None` without one, `Err` for one that is
    /// malformed.
    pub fn of(operation: &utoipa::openapi::path::Operation) -> Option<Result<Self, String>> {
        let value = operation.extensions.as_ref()?.get(Self::EXTENSION)?;
        Some(Self::parse(value))
    }

    /// The marker from its JSON, as the API document carries it.
    pub fn parse(value: &serde_json::Value) -> Result<Self, String> {
        let deprecation =
            <Self as serde::Deserialize>::deserialize(value).map_err(|e| e.to_string())?;
        if deprecation.sunset <= deprecation.deprecated {
            return Err("sunset must be after deprecated".to_owned());
        }
        // The link goes into a header between `<` and `>`, so it may hold
        // nothing that would end the value or the header.
        let link = &deprecation.link;
        if !link.starts_with("https://")
            || !link.chars().all(|c| c.is_ascii_graphic())
            || link.contains(['<', '>', '"'])
        {
            return Err("link must be an https URL".to_owned());
        }
        Ok(deprecation)
    }

    /// Whether the sunset is at least [`Self::NOTICE_MONTHS`] after the
    /// deprecation.
    pub fn gives_notice(&self) -> bool {
        self.deprecated
            .checked_add_months(chrono::Months::new(Self::NOTICE_MONTHS))
            .is_some_and(|earliest| earliest <= self.sunset)
    }

    /// `Deprecation` (RFC 9745), `Sunset` (RFC 8594) and `Link`, with each
    /// day taken as its first second, UTC.
    pub fn headers(&self) -> [(HeaderName, HeaderValue); 3] {
        let start = |day: chrono::NaiveDate| day.and_time(chrono::NaiveTime::MIN).and_utc();
        // `parse` leaves nothing a header value can't hold.
        let value = |text: String| {
            HeaderValue::from_str(&text).unwrap_or_else(|_| HeaderValue::from_static(""))
        };
        [
            (
                HeaderName::from_static("deprecation"),
                value(format!("@{}", start(self.deprecated).timestamp())),
            ),
            (
                HeaderName::from_static("sunset"),
                value(
                    start(self.sunset)
                        .format("%a, %d %b %Y %H:%M:%S GMT")
                        .to_string(),
                ),
            ),
            (
                header::LINK,
                value(format!("<{}>; rel=\"deprecation\"", self.link)),
            ),
        ]
    }
}

/// The API routes without the outer HTTP layers, for in-process requests
/// such as filling page blocks. The HTTP app puts it in every request's
/// extensions; keeping it out of `AppState` avoids a reference cycle that
/// would keep the state, and its database pool, alive forever.
#[derive(Clone)]
pub struct ApiRouter(pub axum::Router);

/// Put in an in-process request's extensions, an [`ApiRouter`] GET reads
/// from the primary, as a write does: one made for a request that reads the
/// primary (a page's blocks, filled for a write's answer), or for the change
/// stream, which reads what it compares from the primary as every source
/// does, since a replica that is behind would answer "unchanged".
#[derive(Clone, Copy, Debug)]
pub struct ReadsPrimary;

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self::of(
            &parts.headers,
            &parts.extensions,
            state.config().http.trusted_proxy_hops,
        ))
    }
}

impl ClientIp {
    /// The address a request came from, read from its parts: for
    /// middleware, which runs before any extractor does. `hops` is
    /// `http.trusted_proxy_hops`.
    pub fn of(headers: &HeaderMap, extensions: &Extensions, hops: usize) -> Self {
        let peer = extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip());
        if hops == 0 {
            if headers.contains_key("x-forwarded-for") {
                static WARNED: std::sync::Once = std::sync::Once::new();
                WARNED.call_once(|| {
                    tracing::warn!(
                        "requests carry X-Forwarded-For but http.trusted_proxy_hops is 0: \
                         behind a proxy every visitor shares one rate limit until it is set"
                    );
                });
            }
            return Self(peer);
        }
        let forwarded: Vec<&str> = headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .collect();
        let ip = forwarded
            .len()
            .checked_sub(hops)
            .and_then(|i| forwarded.get(i))
            .and_then(|v| v.parse().ok())
            .or(peer);
        Self(ip)
    }

    /// A stable string for rate-limit keys, the same for every address of
    /// one client ([`one_client`]).
    pub fn key(&self) -> String {
        self.0
            .map_or_else(|| "unknown".to_owned(), |ip| one_client(ip).to_string())
    }
}

/// `text` as one part of a URL, whatever it holds: a query value, a file's
/// name. Everything but RFC 3986's unreserved characters is escaped, a space
/// as `%20`.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// What counts as one client: an IPv4 address, or an IPv6 /64, which is
/// what one subscriber is given and can take any address in.
pub fn one_client(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from_bits(v6.to_bits() & (!0u128 << 64))),
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn only_unreserved_characters_are_left_in_a_url() {
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(
            percent_encode("Отчёт 1+1/2%.pdf"),
            "%D0%9E%D1%82%D1%87%D1%91%D1%82%201%2B1%2F2%25.pdf"
        );
        assert_eq!(percent_encode("a b&c=é\n"), "a%20b%26c%3D%C3%A9%0A");
    }

    #[test]
    fn a_client_is_an_ipv4_address_or_an_ipv6_64() {
        let key = |ip: &str| ClientIp(Some(ip.parse().unwrap())).key();
        assert_eq!(key("192.0.2.7"), "192.0.2.7");
        assert_eq!(key("::ffff:192.0.2.7"), "192.0.2.7");
        assert_eq!(key("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::");
        assert_eq!(key("2001:db8:1:2::1"), key("2001:db8:1:2:ffff::9"));
        assert_ne!(key("2001:db8:1:2::1"), key("2001:db8:1:3::1"));
        assert_eq!(ClientIp(None).key(), "unknown");
    }

    #[test]
    fn tags_match_weakly_in_lists_and_as_a_star() {
        let tag = HeaderValue::from_static("W/\"abc\"");
        for wanted in ["W/\"abc\"", "\"abc\"", "\"x\", W/\"abc\"", "*"] {
            assert!(
                if_none_match(&HeaderValue::from_static(wanted), &tag),
                "{wanted}"
            );
        }
        for wanted in ["\"abd\"", "W/\"ab\"", ""] {
            assert!(
                !if_none_match(&HeaderValue::from_static(wanted), &tag),
                "{wanted}"
            );
        }
    }

    fn marker(deprecated: &str, sunset: &str, link: &str) -> serde_json::Value {
        json!({ "deprecated": deprecated, "sunset": sunset, "link": link })
    }

    /// Out of reserved ids: the client is told to try again, not that
    /// the server is broken.
    #[test]
    fn no_id_is_a_503_to_retry() {
        let error = ApiError::from(Error::from(una_core::NoId::Exhausted));
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(error.code(), "ids_unavailable");
        let response = error.into_response();
        assert_eq!(response.headers()["retry-after"], "1");
    }

    #[test]
    fn a_deprecation_makes_its_three_headers() {
        let link = "https://example.com/docs/api-changelog#old";
        let deprecation = Deprecation::parse(&marker("2026-01-01", "2026-09-01", link)).unwrap();
        let [(d, at), (s, until), (l, see)] = deprecation.headers();
        assert_eq!(
            (d.as_str(), at.to_str().unwrap()),
            ("deprecation", "@1767225600")
        );
        assert_eq!(
            (s.as_str(), until.to_str().unwrap()),
            ("sunset", "Tue, 01 Sep 2026 00:00:00 GMT")
        );
        assert_eq!(
            (l.as_str(), see.to_str().unwrap()),
            (
                "link",
                "<https://example.com/docs/api-changelog#old>; rel=\"deprecation\""
            )
        );
    }

    #[test]
    fn a_malformed_deprecation_is_refused() {
        let link = "https://example.com/changes";
        let refused = [
            marker("2026-09-01", "2026-01-01", link),
            marker("2026-01-01", "2026-01-01", link),
            marker("2026-01-01", "soon", link),
            marker("2026-01-01", "2026-09-01", "http://example.com/changes"),
            marker("2026-01-01", "2026-09-01", "/docs/api-changelog"),
            // Would end the header's `<...>` early, or the header itself.
            marker(
                "2026-01-01",
                "2026-09-01",
                "https://example.com/>; rel=\"next\"",
            ),
            marker(
                "2026-01-01",
                "2026-09-01",
                "https://example.com/a\r\nSet-Cookie: x",
            ),
            json!({ "deprecated": "2026-01-01", "sunset": "2026-09-01" }),
            json!({ "deprecated": "2026-01-01", "sunset": "2026-09-01", "link": link, "note": "" }),
        ];
        for value in refused {
            assert!(Deprecation::parse(&value).is_err(), "{value}");
        }
    }

    #[test]
    fn notice_is_six_calendar_months() {
        let notice = |deprecated, sunset| {
            Deprecation::parse(&marker(deprecated, sunset, "https://example.com/changes"))
                .unwrap()
                .gives_notice()
        };
        assert!(notice("2026-01-01", "2026-07-01"));
        assert!(!notice("2026-01-01", "2026-06-30"));
        // The end of a month counts from the end of the month.
        assert!(notice("2025-08-31", "2026-02-28"));
        assert!(!notice("2025-08-31", "2026-02-27"));
    }

    #[derive(serde::Deserialize)]
    struct Greeting {
        name: String,
        times: u8,
    }

    impl Validate for Greeting {
        type Checked = String;

        fn validate(self) -> Result<String, Vec<FieldError>> {
            let name = self.name.trim();
            let mut errors = Vec::new();
            if name.is_empty() {
                errors.push(FieldError::new("name", "empty", "Name someone."));
            }
            if self.times == 0 {
                errors.push(FieldError::new("times", "too_small", "At least once."));
            }
            if errors.is_empty() {
                Ok(name.repeat(self.times.into()))
            } else {
                Err(errors)
            }
        }
    }

    async fn greeting(body: &str) -> Result<String, ApiError> {
        let req = axum::extract::Request::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_owned()))
            .unwrap();
        Valid::<Greeting>::from_request(req, &()).await.map(|v| v.0)
    }

    #[tokio::test]
    async fn a_valid_body_arrives_checked() {
        let checked = greeting(r#"{"name": " ab ", "times": 2}"#).await.unwrap();
        assert_eq!(checked, "abab");
    }

    #[tokio::test]
    async fn an_invalid_body_names_every_failed_field() {
        let e = greeting(r#"{"name": " ", "times": 0}"#).await.unwrap_err();
        assert_eq!(e.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(e.code(), "invalid_input");
        let fields: Vec<_> = e.errors.iter().map(|f| f.field.as_str()).collect();
        assert_eq!(fields, ["name", "times"]);
    }

    #[tokio::test]
    async fn a_body_that_isnt_its_type_is_refused_before_its_rules() {
        let e = greeting(r#"{"name": "ab"}"#).await.unwrap_err();
        assert_eq!(e.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(e.code(), "invalid_body");
        assert!(e.errors.is_empty());
    }
}
