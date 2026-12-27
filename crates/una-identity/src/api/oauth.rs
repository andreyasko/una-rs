//! OAuth 2 sign-in for public clients, such as UNA's desktop app: the
//! authorization code grant with PKCE (RFC 6749, RFC 7636), redirect URIs
//! as RFC 8252 has native apps use them.
//!
//! The client opens the site's `/oauth/authorize` page in a browser. The
//! page, signed in as the viewer, asks whether to let the client in and
//! sends the answer to `POST /oauth/authorize`, which says where to send
//! the browser back to: the client's redirect URI with a code, or with
//! `error=access_denied`. The client trades the code and its PKCE verifier
//! at `POST /oauth/token` for a bearer session token, the same as a native
//! sign-in gets.
//!
//! Clients are listed in the `oauth` settings; there are none until an
//! admin adds one. Codes are single-use, last ten minutes and are stored
//! hashed with the other one-time tokens.

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, PRAGMA};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use una_core::{Error, FieldError, Id};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use una_kernel::{AppState, SettingsGroup, rate};
use utoipa::ToSchema;

use super::client_info;
use crate::IdentitySettings;
use crate::model::{AccountStatus, SessionKind, TokenPurpose};
use crate::service;
use crate::viewer::Viewer;

const CODE_TTL: Duration = Duration::from_mins(10);
const MAX_CLIENTS: usize = 20;
const MAX_REDIRECTS: usize = 10;
const MAX_URI: usize = 512;
const MAX_STATE: usize = 500;

/// Apps that may ask people to sign in with this site.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct OAuthSettings {
    pub clients: Vec<OAuthClient>,
}

/// A public client: an app that can't keep a secret, so it proves itself
/// with PKCE and by where it's sent back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OAuthClient {
    /// What the app sends as `client_id`: lowercase letters, digits, `.`,
    /// `_` and `-`.
    pub id: String,
    /// Shown to people asked to let it in.
    pub name: String,
    /// Where it may be sent back to, exactly: `https://…`, a loopback
    /// address without a port (`http://127.0.0.1/callback`, which then
    /// takes any port), or a scheme of its own named like a domain
    /// backwards (`com.example.app:/callback`).
    pub redirect_uris: Vec<String>,
}

impl SettingsGroup for OAuthSettings {
    const KEY: &'static str = "oauth";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        let mut fail = |field: String, code: &'static str, message: &'static str| {
            errors.push(FieldError::new(field, code, message));
        };
        if self.clients.len() > MAX_CLIENTS {
            fail("clients".into(), "too_many", "At most 20 clients.");
        }
        for (i, client) in self.clients.iter().enumerate() {
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
            if !(1..=64).contains(&client.id.len()) || !client.id.chars().all(plain) {
                fail(
                    format!("clients[{i}].id"),
                    "invalid_id",
                    "1 to 64 lowercase letters, digits, dots, dashes and underscores.",
                );
            }
            if self.clients[..i].iter().any(|c| c.id == client.id) {
                fail(format!("clients[{i}].id"), "duplicate", "Already a client.");
            }
            if !(1..=100).contains(&client.name.trim().chars().count()) {
                fail(
                    format!("clients[{i}].name"),
                    "invalid_length",
                    "1 to 100 characters.",
                );
            }
            if client.redirect_uris.is_empty() || client.redirect_uris.len() > MAX_REDIRECTS {
                fail(
                    format!("clients[{i}].redirect_uris"),
                    "invalid_length",
                    "1 to 10 redirect URIs.",
                );
            }
            for (j, uri) in client.redirect_uris.iter().enumerate() {
                if Redirect::parse(uri).is_none() {
                    fail(
                        format!("clients[{i}].redirect_uris[{j}]"),
                        "invalid_redirect_uri",
                        "An https URL, a loopback http URL without a port, or a reverse-domain scheme.",
                    );
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// A registered redirect URI, split where a loopback port may go.
#[derive(Debug, PartialEq, Eq)]
enum Redirect<'a> {
    /// Matched exactly.
    Exact(&'a str),
    /// `http://127.0.0.1` or `http://[::1]`, then the path: any port.
    Loopback { host: &'a str, path: &'a str },
}

impl<'a> Redirect<'a> {
    fn parse(uri: &'a str) -> Option<Self> {
        if uri.len() > MAX_URI || uri.contains('#') || uri.chars().any(|c| c.is_whitespace()) {
            return None;
        }
        for host in ["http://127.0.0.1", "http://[::1]"] {
            if let Some(path) = uri.strip_prefix(host) {
                return (path.is_empty() || path.starts_with('/'))
                    .then_some(Redirect::Loopback { host, path });
            }
        }
        if let Some(rest) = uri.strip_prefix("https://") {
            let host = rest.split(['/', '?']).next().unwrap_or_default();
            return (!host.is_empty() && !host.contains('@')).then_some(Redirect::Exact(uri));
        }
        // A private-use scheme, named like a domain backwards (RFC 8252, 7.1).
        let (scheme, rest) = uri.split_once(':')?;
        let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || ".+-".contains(c);
        (scheme.contains('.')
            && scheme.starts_with(|c: char| c.is_ascii_lowercase())
            && scheme.chars().all(fine)
            && rest.starts_with('/'))
        .then_some(Redirect::Exact(uri))
    }

    /// Whether a client asking to go back to `asked` may.
    fn allows(&self, asked: &str) -> bool {
        match self {
            Redirect::Exact(uri) => *uri == asked,
            Redirect::Loopback { host, path } => {
                let Some(rest) = asked.strip_prefix(host) else {
                    return false;
                };
                let rest = match rest.strip_prefix(':') {
                    Some(port) => {
                        let digits = port
                            .find(|c: char| !c.is_ascii_digit())
                            .unwrap_or(port.len());
                        if !(1..=5).contains(&digits) {
                            return false;
                        }
                        &port[digits..]
                    }
                    None => rest,
                };
                rest == *path
            }
        }
    }
}

/// The client `id` may go back to `redirect_uri`.
fn client<'a>(
    settings: &'a OAuthSettings,
    id: &str,
    redirect_uri: &str,
) -> Option<&'a OAuthClient> {
    settings.clients.iter().find(|c| {
        c.id == id
            && c.redirect_uris
                .iter()
                .filter_map(|u| Redirect::parse(u))
                .any(|r| r.allows(redirect_uri))
    })
}

/// `uri` with `params` added to its query.
fn with_query(uri: &str, params: &[(&str, &str)]) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    for (name, value) in params {
        query.append_pair(name, value);
    }
    let separator = if uri.contains('?') { '&' } else { '?' };
    format!("{uri}{separator}{}", query.finish())
}

/// What the consent page shows of a client.
#[derive(Debug, Serialize, ToSchema)]
pub struct OAuthClientInfo {
    pub id: String,
    pub name: String,
}

/// A client people may be asked to let in, by its `client_id`.
#[utoipa::path(
    get, path = "/oauth/clients/{id}", tag = "auth", operation_id = "getOAuthClient", security((), ("session" = []), ("bearer" = [])),
    params(("id" = String, Path)),
    responses((status = 200, body = OAuthClientInfo), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn get_client(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<OAuthClientInfo>> {
    let settings = state.settings().get::<OAuthSettings>();
    let client = settings
        .clients
        .iter()
        .find(|c| c.id == id)
        .ok_or(Error::not_found("client"))?;
    Ok(Json(OAuthClientInfo {
        id: client.id.clone(),
        name: client.name.clone(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AuthorizeRequest {
    pub client_id: String,
    pub redirect_uri: String,
    /// `S256` of the client's code verifier, base64url without padding.
    pub code_challenge: String,
    /// Only `S256`.
    pub code_challenge_method: String,
    /// Sent back unchanged.
    pub state: Option<String>,
    /// The viewer said no: the client is told `access_denied`.
    #[serde(default)]
    pub deny: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuthorizeResult {
    /// Where to send the browser: the client's redirect URI with a `code`
    /// (or an `error`) and the `state`.
    pub redirect_to: String,
}

/// Lets a client sign in as the viewer's account, acting as the profile
/// the viewer acts as now, or tells it the viewer said no. A client or
/// redirect URI that isn't registered is refused here, never redirected to.
#[utoipa::path(
    post, path = "/oauth/authorize", tag = "auth", operation_id = "authorizeOAuth",
    request_body = AuthorizeRequest,
    responses(
        (status = 200, body = AuthorizeResult),
        (status = 422, description = "`invalid_client`, `invalid_redirect_uri` or an invalid challenge.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn authorize(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<AuthorizeRequest>,
) -> ApiResult<Json<AuthorizeResult>> {
    let settings = state.settings().get::<OAuthSettings>();
    let Some(client) = client(&settings, &request.client_id, &request.redirect_uri) else {
        return Err(Error::invalid(
            "redirect_uri",
            "invalid_redirect_uri",
            "Not a registered client and redirect URI.",
        )
        .into());
    };
    let given_state = request.state.as_deref().unwrap_or_default();
    if given_state.len() > MAX_STATE {
        return Err(Error::invalid("state", "invalid_length", "At most 500 characters.").into());
    }
    let back = |params: &[(&str, &str)]| {
        let mut params = params.to_vec();
        if !given_state.is_empty() {
            params.push(("state", given_state));
        }
        with_query(&request.redirect_uri, &params)
    };
    if request.deny {
        return Ok(Json(AuthorizeResult {
            redirect_to: back(&[("error", "access_denied")]),
        }));
    }
    if request.code_challenge_method != "S256" {
        return Err(
            Error::invalid("code_challenge_method", "unsupported_method", "Only S256.").into(),
        );
    }
    if !base64url(&request.code_challenge, 43..=128) {
        return Err(Error::invalid(
            "code_challenge",
            "invalid_challenge",
            "43 to 128 base64url characters.",
        )
        .into());
    }
    let mut tx = state.db().rw().begin().await?;
    let code = service::issue_token(
        &mut tx,
        &state,
        viewer.account_id,
        TokenPurpose::OauthCode,
        CODE_TTL,
        json!({
            "client_id": client.id,
            "redirect_uri": request.redirect_uri,
            "challenge": request.code_challenge,
            "profile_id": viewer.profile_id,
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(AuthorizeResult {
        redirect_to: back(&[("code", &code)]),
    }))
}

/// Characters of base64url only, and a length in `range`: PKCE's verifiers
/// and S256 challenges.
fn base64url(value: &str, range: std::ops::RangeInclusive<usize>) -> bool {
    range.contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~')
}

/// A token request, form-encoded as RFC 6749 says, or JSON.
#[derive(Debug, Deserialize, ToSchema)]
pub struct OAuthTokenRequest {
    /// `authorization_code`.
    pub grant_type: String,
    pub code: String,
    pub redirect_uri: String,
    pub client_id: String,
    pub code_verifier: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OAuthTokenResponse {
    /// A session token: send it as `Authorization: Bearer`.
    pub access_token: String,
    /// `Bearer`.
    pub token_type: &'static str,
    /// Seconds until it expires unused.
    pub expires_in: i64,
    pub session_id: Id,
}

/// An OAuth error: a problem document that also has RFC 6749's `error`.
struct OAuthError(&'static str);

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let status = if self.0 == "invalid_client" {
            StatusCode::UNAUTHORIZED
        } else {
            StatusCode::BAD_REQUEST
        };
        let body = json!({
            "type": format!("urn:una:problem:{}", self.0),
            "title": status.canonical_reason(),
            "status": status.as_u16(),
            "code": self.0,
            "error": self.0,
        });
        let mut response = (status, Json(body)).into_response();
        no_store(response.headers_mut());
        response
    }
}

fn no_store(headers: &mut HeaderMap) {
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
}

/// Trades an authorization code and its PKCE verifier for a bearer
/// session, once. A code tried with the wrong verifier, client or redirect
/// URI is spent.
#[utoipa::path(
    post, path = "/oauth/token", tag = "auth", operation_id = "oauthToken", security((), ("session" = []), ("bearer" = [])),
    request_body(content = OAuthTokenRequest, content_type = "application/x-www-form-urlencoded"),
    responses(
        (status = 200, body = OAuthTokenResponse),
        (status = 400, description = "RFC 6749's `invalid_request`, `invalid_grant` or `unsupported_grant_type`, in `error` and `code`.", body = Problem),
        (status = 401, description = "`invalid_client`.", body = Problem),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn token(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Response> {
    rate::hit(
        state.db(),
        &format!("oauth:ip:{}", ip.key()),
        30,
        Duration::from_mins(10),
    )
    .await?;
    let request = token_request(&headers, &body);
    let Some(request) = request else {
        return Ok(OAuthError("invalid_request").into_response());
    };
    if request.grant_type != "authorization_code" {
        return Ok(OAuthError("unsupported_grant_type").into_response());
    }
    if !base64url(&request.code_verifier, 43..=128) {
        return Ok(OAuthError("invalid_request").into_response());
    }
    let settings = state.settings().get::<OAuthSettings>();
    if !settings.clients.iter().any(|c| c.id == request.client_id) {
        return Ok(OAuthError("invalid_client").into_response());
    }
    let mut tx = state.db().rw().begin().await?;
    let Some(code) = service::find_token(&mut tx, TokenPurpose::OauthCode, &request.code).await?
    else {
        return Ok(OAuthError("invalid_grant").into_response());
    };
    // Whatever happens next, the code is spent.
    service::use_token(&mut tx, code.id).await?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(request.code_verifier.as_bytes()));
    let fits = code.data["client_id"] == request.client_id.as_str()
        && code.data["redirect_uri"] == request.redirect_uri.as_str()
        && code.data["challenge"] == challenge.as_str()
        && client(&settings, &request.client_id, &request.redirect_uri).is_some();
    let status = sqlx::query_scalar!(
        r#"SELECT status AS "status: AccountStatus" FROM accounts WHERE id = $1"#,
        code.account_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    // Only an active account: one suspended or deleted since the code was
    // issued gets no new session from it.
    if !fits || status != Some(AccountStatus::Active) {
        tx.commit().await?;
        return Ok(OAuthError("invalid_grant").into_response());
    }
    let profile = session_profile(&mut tx, &code).await?;
    let ttl = state.settings().get::<IdentitySettings>().session_ttl();
    let session = service::create_session(
        &mut tx,
        &state,
        code.account_id,
        SessionKind::Native,
        profile,
        &client_info(ip, &headers),
        ttl,
    )
    .await?;
    // The sessions list names the app by it.
    sqlx::query!(
        "UPDATE sessions SET oauth_client = $2 WHERE id = $1",
        session.id.get(),
        request.client_id,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let expires_in = (session.expires_at - state.clock().database_now())
        .num_seconds()
        .max(0);
    let mut response = Json(OAuthTokenResponse {
        access_token: session.token,
        token_type: "Bearer",
        expires_in,
        session_id: session.id,
    })
    .into_response();
    no_store(response.headers_mut());
    Ok(response)
}

/// The request, sent as a form or as JSON.
fn token_request(headers: &HeaderMap, body: &[u8]) -> Option<OAuthTokenRequest> {
    let json = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/json"));
    if json {
        serde_json::from_slice(body).ok()
    } else {
        let fields: serde_json::Map<String, serde_json::Value> = form_urlencoded::parse(body)
            .map(|(k, v)| (k.into_owned(), serde_json::Value::String(v.into_owned())))
            .collect();
        serde_json::from_value(serde_json::Value::Object(fields)).ok()
    }
}

/// The profile the new session acts as.
async fn session_profile(
    conn: &mut sqlx::PgConnection,
    code: &service::OpenToken,
) -> una_core::Result<Option<Id>> {
    // The profile the viewer acted as, if it's still the account's.
    let asked: Option<Id> = serde_json::from_value(code.data["profile_id"].clone())
        .ok()
        .flatten();
    let profile = match asked {
        Some(id) => sqlx::query_scalar!(
            r#"SELECT id AS "id: Id" FROM profiles WHERE id = $1 AND account_id = $2 AND kind <> 'group'"#,
            id.get(),
            code.account_id.get(),
        )
        .fetch_optional(&mut *conn)
        .await?,
        None => None,
    };
    Ok(match profile {
        Some(id) => Some(id),
        None => service::default_profile(conn, code.account_id).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::Redirect;

    #[test]
    fn redirect_uris_match_as_rfc_8252_says() {
        let loopback = Redirect::parse("http://127.0.0.1/callback").unwrap();
        assert!(loopback.allows("http://127.0.0.1/callback"));
        assert!(loopback.allows("http://127.0.0.1:53682/callback"));
        assert!(!loopback.allows("http://127.0.0.1:53682/other"));
        assert!(!loopback.allows("http://127.0.0.1:/callback"));
        assert!(!loopback.allows("http://127.0.0.1.evil.com/callback"));
        assert!(!loopback.allows("http://127.0.0.1:123456/callback"));

        let app = Redirect::parse("com.unacms.desktop:/oauth").unwrap();
        assert!(app.allows("com.unacms.desktop:/oauth"));
        assert!(!app.allows("com.unacms.desktop:/oauth?x=1"));

        assert!(Redirect::parse("https://app.example.com/cb").is_some());
        for bad in [
            "http://example.com/cb",
            "https://app.example.com/cb#x",
            "https://user@evil.com/cb",
            "myapp:/cb",
            "javascript:alert(1)",
            "https:///cb",
            "http://127.0.0.1:8080/cb",
        ] {
            assert!(Redirect::parse(bad).is_none(), "{bad}");
        }
    }
}
