//! `Idempotency-Key`: a client that resends a request after a dropped
//! connection gets the first answer again instead of running it twice.
//!
//! Signed-in requests that change something and carry the header are
//! recorded by session and key before they run; a credential that isn't a
//! live session ([`SessionCheck`]) records and replays nothing. A repeat with the same key
//! replays the stored answer (with `Idempotent-Replayed: true`); one still
//! running answers 409 `idempotency_in_progress`; one with a different
//! method, path or body answers 422 `idempotency_key_reused`. Server errors,
//! conflicts and rate limits aren't stored, so the client can retry them,
//! and neither are streamed answers, sign-in routes (`/auth/…`) or answers
//! that set cookies, which carry credentials. Keys are kept for a day.
//!
//! A refusal that asks the client to do something first and then send the
//! request again (`403 confirmation_required`: confirm it's them;
//! `403 two_factor_required`: turn two-factor on) isn't stored either, so
//! the same key sent again once that is done runs the request.
//!
//! A route whose body or answer carries a secret (a password, a one-time
//! code, a new two-factor secret, an API key) says so in its
//! `#[utoipa::path]` with `extensions(("x-una-secret" = json!(true)))`
//! ([`SECRET_EXTENSION`]): nothing of it is recorded, neither the fingerprint
//! of its body (a fast hash of a password is what the slow one it's checked
//! against is there to prevent) nor its answer. Such a request runs every
//! time it is sent, key or not; the document tells clients the same.
//!
//! The answer is stored after the handler commits, so a server that dies in
//! between leaves the key pending; after a minute a repeat runs again.

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{Request, State};
use axum::http::header::{
    AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, ETAG, LOCATION, SET_COOKIE,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::http::{ApiError, ProblemCode, SECRET_EXTENSION, SESSION_COOKIE};
use crate::jobs::Job;
use crate::state::AppState;

/// Says whether a request's credential is a live session. The module that
/// owns sessions installs it; without one every credential counts, as in a
/// server with no accounts.
pub struct SessionCheck(Box<dyn Fn(AppState, HeaderMap) -> BoxFuture<'static, bool> + Send + Sync>);

impl SessionCheck {
    pub fn new<F, Fut>(check: F) -> Self
    where
        F: Fn(AppState, HeaderMap) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
    {
        Self(Box::new(move |state, headers| {
            Box::pin(check(state, headers))
        }))
    }
}

pub const HEADER: HeaderName = HeaderName::from_static("idempotency-key");
const REPLAYED: HeaderName = HeaderName::from_static("idempotent-replayed");
/// Answers larger than this run normally but aren't stored.
const MAX_STORED: u64 = 1024 * 1024;
/// A pending key older than this belongs to a request that died.
const ABANDONED_SECS: f64 = 60.0;
/// Refusals that ask for a step before the request is sent again: storing
/// one would answer the same key with it after the step was taken.
const NOT_STORED: &[&str] = &["confirmation_required", "two_factor_required"];

/// The routes whose bodies or answers carry a secret, from the
/// `x-una-secret` marker of their operations: nothing of them is recorded.
#[derive(Debug, Default)]
pub(crate) struct Secrets(Vec<(Method, Vec<String>)>);

impl Secrets {
    /// From the routes' document, whose paths are relative to the API's
    /// prefix as the requests this middleware sees are.
    pub(crate) fn of(doc: &utoipa::openapi::OpenApi) -> Self {
        let mut routes = Vec::new();
        for (path, item) in &doc.paths.paths {
            for (method, operation) in [
                (Method::PUT, &item.put),
                (Method::POST, &item.post),
                (Method::DELETE, &item.delete),
                (Method::PATCH, &item.patch),
            ] {
                if operation.as_ref().is_some_and(is_secret) {
                    routes.push((method, path.split('/').map(str::to_owned).collect()));
                }
            }
        }
        Self(routes)
    }

    fn covers(&self, method: &Method, path: &str) -> bool {
        let segments: Vec<&str> = path.split('/').collect();
        self.0.iter().any(|(m, template)| {
            m == method
                && template.len() == segments.len()
                && template.iter().zip(&segments).all(|(t, s)| {
                    (t.starts_with('{') && t.ends_with('}') && !s.is_empty()) || t == s
                })
        })
    }
}

/// Whether an operation is marked `x-una-secret: true`.
fn is_secret(operation: &utoipa::openapi::path::Operation) -> bool {
    operation
        .extensions
        .as_ref()
        .and_then(|e| e.get(SECRET_EXTENSION))
        .is_some_and(|v| v == &serde_json::Value::Bool(true))
}

pub(crate) async fn check(
    State((state, secrets)): State<(AppState, std::sync::Arc<Secrets>)>,
    request: Request,
    next: Next,
) -> Response {
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let Some(key) = request.headers().get(HEADER) else {
        return next.run(request).await;
    };
    let Some(key) = key
        .to_str()
        .ok()
        .filter(|k| (1..=255).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned)
    else {
        return ApiError::new(StatusCode::BAD_REQUEST, "invalid_idempotency_key").into_response();
    };
    let Some(scope) = credential(request.headers()) else {
        return next.run(request).await;
    };
    // A guessed or signed-out credential records nothing and replays nothing.
    if let Some(check) = state.try_ext::<SessionCheck>()
        && !(check.0)(state.clone(), request.headers().clone()).await
    {
        return next.run(request).await;
    }
    // Sign-in and session answers carry credentials, which aren't stored,
    // and so do the routes marked secret. This runs inside the nested API
    // router, which strips its prefix.
    let path = request.uri().path();
    if path.starts_with("/auth/") || secrets.covers(request.method(), path) {
        return next.run(request).await;
    }
    // Uploads stream their bodies; they're made idempotent by upload sessions.
    let multipart = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("multipart/"));
    if multipart {
        return next.run(request).await;
    }

    let (parts, body) = request.into_parts();
    let limit = state.config().http.body_limit_bytes;
    let Ok(bytes) = axum::body::to_bytes(body, limit).await else {
        return ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large").into_response();
    };
    let mut hasher = Sha256::new();
    hasher.update(parts.method.as_str());
    hasher.update([0]);
    hasher.update(parts.uri.path());
    hasher.update([0]);
    hasher.update(parts.uri.query().unwrap_or(""));
    hasher.update([0]);
    hasher.update(&bytes);
    let fingerprint = hasher.finalize().to_vec();

    match claim(&state, &scope, &key, &fingerprint).await {
        Ok(Claim::Run) => {}
        Ok(Claim::Replay(response)) => return response,
        Ok(Claim::Refuse(error)) => return error.into_response(),
        Err(e) => return ApiError::from(e).into_response(),
    }

    let response = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    let status = response.status();
    let asks_a_step = response
        .extensions()
        .get::<ProblemCode>()
        .is_some_and(|code| NOT_STORED.contains(&code.0.as_ref()));
    let keep = !status.is_server_error()
        && !asks_a_step
        && !response.headers().contains_key(SET_COOKIE)
        && !matches!(
            status,
            StatusCode::REQUEST_TIMEOUT
                | StatusCode::CONFLICT
                | StatusCode::TOO_EARLY
                | StatusCode::TOO_MANY_REQUESTS
        )
        && response
            .body()
            .size_hint()
            .upper()
            .is_some_and(|n| n <= MAX_STORED);
    if !keep {
        release(&state, &scope, &key).await;
        return response;
    }
    let (parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MAX_STORED as usize).await else {
        release(&state, &scope, &key).await;
        return ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response();
    };
    let headers: Vec<(String, String)> = [CONTENT_TYPE, LOCATION, ETAG]
        .iter()
        .filter_map(|name| {
            let value = parts.headers.get(name)?.to_str().ok()?;
            Some((name.as_str().to_owned(), value.to_owned()))
        })
        .collect();
    let stored = sqlx::query!(
        "UPDATE idempotency_keys SET status = $3, headers = $4, body = $5 WHERE scope = $1 AND key = $2",
        &scope,
        &key,
        i16::try_from(status.as_u16()).unwrap_or(0),
        serde_json::json!(headers),
        bytes.as_ref(),
    )
    .execute(state.db().rw())
    .await;
    if let Err(e) = stored {
        tracing::warn!(error = %e, "couldn't store an idempotent answer");
    }
    Response::from_parts(parts, Body::from(bytes))
}

enum Claim {
    Run,
    Replay(Response),
    Refuse(ApiError),
}

async fn claim(
    state: &AppState,
    scope: &[u8],
    key: &str,
    fingerprint: &[u8],
) -> sqlx::Result<Claim> {
    let fresh = sqlx::query!(
        "INSERT INTO idempotency_keys (scope, key, fingerprint) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        scope,
        key,
        fingerprint,
    )
    .execute(state.db().rw())
    .await?;
    if fresh.rows_affected() == 1 {
        return Ok(Claim::Run);
    }
    let Some(row) = sqlx::query!(
        r#"SELECT fingerprint, status, headers, body,
                  extract(epoch FROM now() - created_at)::float8 AS "age!"
           FROM idempotency_keys WHERE scope = $1 AND key = $2"#,
        scope,
        key,
    )
    .fetch_optional(state.db().rw())
    .await?
    else {
        // Pruned or released between the two statements.
        return Ok(Claim::Refuse(conflict()));
    };
    if row.fingerprint != fingerprint {
        return Ok(Claim::Refuse(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused",
        )));
    }
    let Some(status) = row.status else {
        if row.age < ABANDONED_SECS {
            return Ok(Claim::Refuse(conflict()));
        }
        let taken = sqlx::query!(
            "UPDATE idempotency_keys SET created_at = now()
             WHERE scope = $1 AND key = $2 AND status IS NULL
               AND created_at < now() - make_interval(secs => $3)",
            scope,
            key,
            ABANDONED_SECS,
        )
        .execute(state.db().rw())
        .await?;
        return Ok(if taken.rows_affected() == 1 {
            Claim::Run
        } else {
            Claim::Refuse(conflict())
        });
    };
    let mut response = Response::new(Body::from(Bytes::from(row.body.unwrap_or_default())));
    *response.status_mut() =
        StatusCode::from_u16(u16::try_from(status).unwrap_or(500)).unwrap_or(StatusCode::OK);
    let headers = response.headers_mut();
    let stored: Vec<(String, String)> = row
        .headers
        .and_then(|h| serde_json::from_value(h).ok())
        .unwrap_or_default();
    for (name, value) in stored {
        if let (Ok(name), Ok(value)) = (
            HeaderName::try_from(name.as_str()),
            HeaderValue::try_from(value.as_str()),
        ) {
            headers.insert(name, value);
        }
    }
    headers.remove(CONTENT_LENGTH);
    headers.insert(REPLAYED, HeaderValue::from_static("true"));
    Ok(Claim::Replay(response))
}

fn conflict() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "idempotency_in_progress").retry_after(1)
}

/// Forgets a key whose request shouldn't be replayed, so it can be retried.
async fn release(state: &AppState, scope: &[u8], key: &str) {
    let result = sqlx::query!(
        "DELETE FROM idempotency_keys WHERE scope = $1 AND key = $2",
        scope,
        key
    )
    .execute(state.db().rw())
    .await;
    if let Err(e) = result {
        tracing::warn!(error = %e, "couldn't release an idempotency key");
    }
}

/// SHA-256 of the session credential: the bearer token, else the session
/// cookie. Keys belong to the session that sent them.
fn credential(headers: &axum::http::HeaderMap) -> Option<Vec<u8>> {
    let token = match headers.get(AUTHORIZATION) {
        Some(value) => value
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")?
            .trim()
            .to_owned(),
        None => headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .find_map(|pair| {
                let (name, value) = pair.trim().split_once('=')?;
                (name == SESSION_COOKIE).then(|| value.to_owned())
            })?,
    };
    (!token.is_empty()).then(|| Sha256::digest(token.as_bytes()).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets(routes: &[(Method, &str)]) -> Secrets {
        Secrets(
            routes
                .iter()
                .map(|(m, p)| (m.clone(), p.split('/').map(str::to_owned).collect()))
                .collect(),
        )
    }

    #[test]
    fn a_marked_route_is_matched_by_method_and_template() {
        let s = secrets(&[
            (Method::POST, "/me/confirm"),
            (Method::PATCH, "/admin/agents/providers/{id}"),
        ]);
        assert!(s.covers(&Method::POST, "/me/confirm"));
        assert!(!s.covers(&Method::PUT, "/me/confirm"));
        assert!(!s.covers(&Method::POST, "/me/confirm/more"));
        assert!(!s.covers(&Method::POST, "/me"));
        assert!(s.covers(&Method::PATCH, "/admin/agents/providers/123"));
        assert!(!s.covers(&Method::PATCH, "/admin/agents/providers/"));
        assert!(!s.covers(&Method::PATCH, "/admin/agents/other/123"));
    }
}

/// Forgets keys older than a day.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneIdempotencyKeys;

impl Job for PruneIdempotencyKeys {
    const KIND: &'static str = "kernel.prune_idempotency_keys";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        loop {
            let done = sqlx::query!(
                "DELETE FROM idempotency_keys WHERE ctid IN (
                     SELECT ctid FROM idempotency_keys
                     WHERE created_at < now() - interval '1 day' LIMIT 5000)"
            )
            .execute(state.db().rw())
            .await?;
            if done.rows_affected() < 5000 {
                return Ok(());
            }
        }
    }
}
