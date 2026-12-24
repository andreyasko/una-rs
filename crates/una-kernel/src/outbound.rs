//! Addresses the server may call when the URL comes from someone else: a
//! link a member wrote, an endpoint an admin typed. Everything a host
//! resolves to must be on the public internet, and the caller connects to
//! the addresses that were checked (`reqwest`'s `resolve_to_addrs`), so DNS
//! can't answer differently between the check and the connection.
//!
//! [`pinned`] is that client, and [`get_json`] and [`post_form`] are the two
//! calls made with it most: each follows no redirect and reads at most a
//! given number of bytes. [`send`] is how a request of any other is sent.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::bail;
pub use reqwest::Url;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::redirect;
use serde::de::DeserializeOwned;

use crate::trace::Span;

/// The addresses to connect to for `host` (a name or an address literal,
/// with or without brackets). Unless `allow_private`, all of them must be
/// public.
pub async fn addrs(host: &str, port: u16, allow_private: bool) -> anyhow::Result<Vec<SocketAddr>> {
    match resolve(host, port, allow_private).await {
        Ok(addrs) => Ok(addrs),
        Err(Refusal::Lookup) => bail!("no addresses"),
        Err(Refusal::NotPublic) => bail!("not a public address"),
    }
}

/// Why [`resolve`] gave no addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The name didn't resolve, now, or not within [`CONNECT_TIMEOUT`]:
    /// worth asking again later.
    Lookup,
    /// It resolved to an address that isn't on the public internet.
    NotPublic,
}

/// [`addrs`], telling a failed lookup from a private answer.
pub async fn resolve(
    host: &str,
    port: u16,
    allow_private: bool,
) -> Result<Vec<SocketAddr>, Refusal> {
    // The system's resolver may retry for half a minute; a lookup gets as
    // long as a connection would.
    let lookup = tokio::net::lookup_host((host.trim_matches(['[', ']']), port));
    let addrs: Vec<SocketAddr> = tokio::time::timeout(CONNECT_TIMEOUT, lookup)
        .await
        .map_err(|_| Refusal::Lookup)?
        .map_err(|_| Refusal::Lookup)?
        .collect();
    if addrs.is_empty() {
        return Err(Refusal::Lookup);
    }
    if !allow_private && !addrs.iter().all(|a| is_public(a.ip())) {
        return Err(Refusal::NotPublic);
    }
    Ok(addrs)
}

/// Whether an address is on the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Only global unicast (2000::/3) is public; this also
                // refuses IPv4-compatible ::/96 (::7f00:1), the rest of
                // ::/8 and site-local fec0::/10.
                || (s[0] & 0xe000) != 0x2000
                || (s[0] == 0x2001 && s[1] < 0x0200) // IETF protocol assignments, Teredo 2001::/32 (embeds an IPv4 address), ORCHID 2001:10::/28 and 2001:20::/28
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64
                || (s[0] == 0x2002) // 6to4 embeds any IPv4 address
                || (s[0] == 0x3fff && s[1] < 0x1000) // documentation, 3fff::/20
                || v6 == Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 1))
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
        || (a == 192 && b == 0) // IETF protocol assignments
        || (a == 198 && (18..20).contains(&b)) // benchmarking
        || a >= 240)
}

/// How long [`pinned`] waits for a connection.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a call made with [`pinned`] may take in all.
pub const TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = concat!("una-rs/", env!("CARGO_PKG_VERSION"));

/// Why a call through [`pinned`] gave no answer. [`CallError::code`] names
/// it in a word, for metrics and status pages; the message is for the log.
#[derive(Debug, thiserror::Error)]
pub enum CallError {
    /// The URL isn't one the server calls: not http(s), credentials in it,
    /// or a host that resolves to an address that isn't public.
    #[error("refused: {0}")]
    Refused(String),
    /// The host's name didn't resolve, or the connection failed.
    #[error("unreachable: {0}")]
    Network(String),
    #[error("timed out")]
    Timeout,
    /// An answer other than 2xx; a redirect is one too.
    #[error("status {0}")]
    Status(u16),
    #[error("the answer is over {0} bytes")]
    TooLarge(usize),
    /// The body isn't the JSON expected. The message says what kind of
    /// error and where, never what the body held: a token endpoint's
    /// answer carries tokens.
    #[error("malformed answer: {0}")]
    Malformed(String),
}

impl CallError {
    /// One word: `refused`, `network`, `timeout`, `status`, `too_large` or
    /// `malformed`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(_) => "refused",
            Self::Network(_) => "network",
            Self::Timeout => "timeout",
            Self::Status(_) => "status",
            Self::TooLarge(_) => "too_large",
            Self::Malformed(_) => "malformed",
        }
    }

    fn from_reqwest(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            Self::Timeout
        } else {
            // Without the URL: its query may be someone else's.
            Self::Network(e.without_url().to_string())
        }
    }
}

/// The builder of a client for `url`: tied to the addresses its host
/// resolves to (all public unless `allow_private`), with no proxy (one
/// would connect where it likes), no redirects and [`CONNECT_TIMEOUT`]. It
/// has no overall timeout, for a caller that streams; set one, as
/// [`pinned`] does. The client is for URLs on this host and port only.
pub async fn pinned_builder(
    url: &Url,
    allow_private: bool,
) -> Result<reqwest::ClientBuilder, CallError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(CallError::Refused("not http or https".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(CallError::Refused("credentials in the URL".into()));
    }
    let host = url
        .host_str()
        .ok_or_else(|| CallError::Refused("no host".into()))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| CallError::Refused("no port".into()))?;
    let addrs = match resolve(host, port, allow_private).await {
        Ok(addrs) => addrs,
        Err(Refusal::Lookup) => return Err(CallError::Network("no addresses".into())),
        Err(Refusal::NotPublic) => return Err(CallError::Refused("not a public address".into())),
    };
    Ok(reqwest::Client::builder()
        .redirect(redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(USER_AGENT)
        .no_proxy()
        .resolve_to_addrs(host, &addrs))
}

/// A client for `url`, as [`pinned_builder`] makes it, that gives up on a
/// call after [`TIMEOUT`].
pub async fn pinned(url: &Url, allow_private: bool) -> Result<reqwest::Client, CallError> {
    pinned_builder(url, allow_private)
        .await?
        .timeout(TIMEOUT)
        .build()
        .map_err(CallError::from_reqwest)
}

/// Sends a request in a span of its own: what every request to another
/// server is sent with, instead of `RequestBuilder::send`, whether its
/// client is a [`pinned`] one or the caller's own for a service the site is
/// set up with. The span ends when the answer's headers are in; it says
/// nothing of the URL, and the other server isn't told of the trace. The
/// error is reqwest's, which does quote the URL (`without_url`).
pub async fn send(request: reqwest::RequestBuilder) -> reqwest::Result<reqwest::Response> {
    let (client, request) = request.build_split();
    let request = request?;
    let span = Span::outbound(request.method());
    let answer = span.run(client.execute(request)).await;
    match &answer {
        Ok(response) => {
            span.status(response.status());
            // Unlike a server's, a client's span failed on any refusal.
            if response.status().is_client_error() || response.status().is_server_error() {
                span.failed("status");
            }
        }
        Err(e) if e.is_timeout() => span.failed("timeout"),
        Err(_) => span.failed("network"),
    }
    answer
}

/// A JSON answer and the headers it came with.
#[derive(Debug)]
pub struct JsonAnswer<T> {
    pub value: T,
    pub headers: HeaderMap,
}

/// GETs `url` through [`pinned`] and reads its JSON body, at most
/// `max_bytes` of it.
pub async fn get_json<T: DeserializeOwned>(
    url: &Url,
    allow_private: bool,
    max_bytes: usize,
) -> Result<JsonAnswer<T>, CallError> {
    get_json_with(url, allow_private, HeaderMap::new(), max_bytes).await
}

/// [`get_json`] with `headers` besides (an `Authorization`, say).
pub async fn get_json_with<T: DeserializeOwned>(
    url: &Url,
    allow_private: bool,
    headers: HeaderMap,
    max_bytes: usize,
) -> Result<JsonAnswer<T>, CallError> {
    let client = pinned(url, allow_private).await?;
    let request = client
        .get(url.clone())
        .headers(headers)
        .header(header::ACCEPT, "application/json");
    json_answer(request, max_bytes).await
}

/// POSTs `form` to `url` as `application/x-www-form-urlencoded` through
/// [`pinned`], with `headers` besides (an `Authorization`, say), and reads
/// the JSON answer, at most `max_bytes` of it.
pub async fn post_form<T: DeserializeOwned>(
    url: &Url,
    allow_private: bool,
    form: &[(&str, &str)],
    headers: HeaderMap,
    max_bytes: usize,
) -> Result<JsonAnswer<T>, CallError> {
    let client = pinned(url, allow_private).await?;
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let request = client
        .post(url.clone())
        .headers(headers)
        .header(header::ACCEPT, "application/json")
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        )
        .body(body);
    json_answer(request, max_bytes).await
}

async fn json_answer<T: DeserializeOwned>(
    request: reqwest::RequestBuilder,
    max_bytes: usize,
) -> Result<JsonAnswer<T>, CallError> {
    let mut response = send(request).await.map_err(CallError::from_reqwest)?;
    if !response.status().is_success() {
        return Err(CallError::Status(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err(CallError::TooLarge(max_bytes));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(CallError::from_reqwest)? {
        if body.len() + chunk.len() > max_bytes {
            return Err(CallError::TooLarge(max_bytes));
        }
        body.extend_from_slice(&chunk);
    }
    let value = serde_json::from_slice(&body).map_err(|e| {
        // Not `e.to_string()`, which quotes the value it didn't expect.
        let kind = match e.classify() {
            serde_json::error::Category::Io => "unreadable",
            serde_json::error::Category::Syntax => "not JSON",
            serde_json::error::Category::Data => "not of the shape expected",
            serde_json::error::Category::Eof => "cut short",
        };
        CallError::Malformed(format!(
            "{kind}, at line {} column {}",
            e.line(),
            e.column()
        ))
    })?;
    Ok(JsonAnswer {
        value,
        headers: response.headers().clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_refused() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:1",
            "2002:7f00:1::",
            "::7f00:1",
            "::a00:1",
            "fec0::1",
            "2001::5efe:7f00:1",
            "2001:10::1",
            "2001:20::1",
            "2001:db8::1",
            "3fff::1",
            "4000::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "93.184.216.34",
            "1.1.1.1",
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
            "2a00:1450:4001::1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn names_for_this_machine_are_refused() {
        assert!(addrs("localhost", 80, false).await.is_err());
        assert!(addrs("[::1]", 80, false).await.is_err());
        assert!(addrs("127.0.0.1", 80, true).await.is_ok());
        assert_eq!(
            resolve("localhost", 80, false).await.err(),
            Some(Refusal::NotPublic)
        );
        assert_eq!(
            resolve("no-such-host.invalid", 80, false).await.err(),
            Some(Refusal::Lookup)
        );
    }

    /// A server on this machine: `/json` answers a small document, `/moved`
    /// redirects to it, `/big` answers more than a kilobyte, `/streamed`
    /// as much in chunks with no `Content-Length`, `/token` a token where
    /// a number belongs, `/form` echoes the form it was posted.
    async fn serve() -> String {
        use axum::Router;
        use axum::response::{IntoResponse, Redirect};
        use axum::routing::{get, post};
        let app = Router::new()
            .route(
                "/json",
                get(|| async { axum::Json(serde_json::json!({ "ok": true })) }),
            )
            .route("/moved", get(|| async { Redirect::temporary("/json") }))
            .route(
                "/streamed",
                get(|| async {
                    let chunks = (0..8).map(|_| Ok::<_, std::io::Error>("x".repeat(256)));
                    axum::body::Body::from_stream(futures::stream::iter(chunks))
                }),
            )
            .route(
                "/token",
                get(|| async {
                    axum::Json(serde_json::json!({ "expires_in": "SECRET-TOKEN-VALUE" }))
                }),
            )
            .route(
                "/big",
                get(|| async {
                    axum::Json(serde_json::json!({ "pad": "x".repeat(2048) })).into_response()
                }),
            )
            .route(
                "/form",
                post(|headers: axum::http::HeaderMap, body: String| async move {
                    axum::Json(serde_json::json!({
                        "body": body,
                        "type": headers.get("content-type").and_then(|v| v.to_str().ok()),
                        "auth": headers.get("authorization").and_then(|v| v.to_str().ok()),
                    }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    fn url(base: &str, path: &str) -> Url {
        Url::parse(&format!("{base}{path}")).unwrap()
    }

    #[tokio::test]
    async fn this_machine_is_called_only_when_private_networks_are_allowed() {
        let base = serve().await;
        let refused = get_json::<serde_json::Value>(&url(&base, "/json"), false, 1024).await;
        assert!(matches!(refused, Err(CallError::Refused(_))), "{refused:?}");
        assert_eq!(refused.unwrap_err().code(), "refused");
        let answer = get_json::<serde_json::Value>(&url(&base, "/json"), true, 1024)
            .await
            .unwrap();
        assert_eq!(answer.value["ok"], true);
        assert!(answer.headers.contains_key("content-type"));
        for refused in ["ftp://127.0.0.1/", "http://user:pw@127.0.0.1/"] {
            let answer = pinned(&Url::parse(refused).unwrap(), true).await;
            assert!(matches!(answer, Err(CallError::Refused(_))), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let base = serve().await;
        let moved = get_json::<serde_json::Value>(&url(&base, "/moved"), true, 1024).await;
        assert!(matches!(moved, Err(CallError::Status(307))), "{moved:?}");
    }

    #[tokio::test]
    async fn a_body_over_the_cap_is_an_error() {
        let base = serve().await;
        let big = get_json::<serde_json::Value>(&url(&base, "/big"), true, 1024).await;
        assert!(matches!(big, Err(CallError::TooLarge(1024))), "{big:?}");
        assert!(
            get_json::<serde_json::Value>(&url(&base, "/big"), true, 4096)
                .await
                .is_ok()
        );
        // JSON of another shape.
        let shape = get_json::<Vec<u32>>(&url(&base, "/json"), true, 1024).await;
        assert_eq!(shape.unwrap_err().code(), "malformed");
    }

    #[tokio::test]
    async fn a_streamed_body_over_the_cap_is_an_error() {
        let base = serve().await;
        let client = pinned(&url(&base, "/streamed"), true).await.unwrap();
        let response = client.get(url(&base, "/streamed")).send().await.unwrap();
        assert_eq!(response.content_length(), None, "sent in chunks");
        let streamed = get_json::<serde_json::Value>(&url(&base, "/streamed"), true, 1024).await;
        assert!(
            matches!(streamed, Err(CallError::TooLarge(1024))),
            "{streamed:?}"
        );
    }

    #[tokio::test]
    async fn a_malformed_answer_does_not_say_what_it_held() {
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct Exchange {
            expires_in: u32,
        }
        let base = serve().await;
        let error = get_json::<Exchange>(&url(&base, "/token"), true, 1024)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "malformed");
        let text = format!("{error} {error:?}");
        assert!(!text.contains("SECRET-TOKEN-VALUE"), "{text}");
        assert!(text.contains("line 1"), "{text}");
    }

    #[tokio::test]
    async fn a_form_is_posted_encoded_with_its_headers() {
        let base = serve().await;
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic abc"));
        let answer = post_form::<serde_json::Value>(
            &url(&base, "/form"),
            true,
            &[("grant_type", "authorization_code"), ("code", "a b&c")],
            headers,
            1024,
        )
        .await
        .unwrap();
        assert_eq!(
            answer.value["body"],
            "grant_type=authorization_code&code=a+b%26c"
        );
        assert_eq!(answer.value["type"], "application/x-www-form-urlencoded");
        assert_eq!(answer.value["auth"], "Basic abc");
    }
}
