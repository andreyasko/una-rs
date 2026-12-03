//! `Idempotency-Key`: a client that resends a request after a dropped
//! connection gets the first answer again instead of running it twice.
//!
//! Signed-in requests that change something and carry the header are
//! recorded by account and key before they run, with the profile the
//! session acts as; a credential that isn't a live session
//! ([`SessionCheck`]) records and replays nothing. A repeat with the same
//! key, from any live session of the account (one signed in since, or on
//! another device), replays the stored answer (with `Idempotent-Replayed:
//! true`); one acting as another profile answers 422
//! `idempotency_key_other_profile`; one still running answers 409
//! `idempotency_in_progress`; one with a different method, path or body
//! answers 422 `idempotency_key_reused`. Another account's same key is
//! another record: it neither sees nor reuses this one. Server errors,
//! conflicts and rate limits aren't stored, so the client can retry them,
//! and neither are streamed answers, sign-in routes (`/auth/…`) or answers
//! that set cookies, which carry credentials.
//!
//! Keys are kept `http.idempotency_key_days`: a week, and never less, since
//! the web app's outbox sends a write again by itself for up to a week
//! (docs/web-offline.md, "The outbox"). One older than that is forgotten
//! when it comes again, whether or not the prune has taken it yet. An
//! account's records go when it is marked deleted (a trigger on `accounts`,
//! migrations/20261201000150_kernel_idempotency_per_account.sql).
//!
//! The record is bound to the profile the session acted as; a write that
//! changes that (a switch, deleting the profile it acts as) says what it
//! acts as now with [`ActsAsNow`], so its own retry is answered.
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
//! between leaves the key pending. A repeat meanwhile answers 409
//! `idempotency_in_progress`; once the record is older than a request may
//! run (twice `http.request_timeout_ms`, a minute at least), a repeat takes
//! it over and runs. That is the one way a key's write runs twice: the
//! server died after the write committed and before its answer was stored.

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

use una_core::Id;

use crate::http::{ApiError, ProblemCode, SECRET_EXTENSION, SESSION_COOKIE};
use crate::jobs::Job;
use crate::state::AppState;

/// Whose a live session is: the account its keys belong to and the profile
/// it acts as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyOwner {
    pub account: Id,
    pub profile: Option<Id>,
}

/// Put in a response's extensions by a write that changes the profile its
/// session acts as (`PUT /me/active-profile`, deleting the profile it acts
/// as): the profile it acts as now, under which the key's answer is kept,
/// so the same write sent again from that session is answered as the first
/// time rather than refused as another profile's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActsAsNow(pub Option<Id>);

/// Says whose a request's credential is when it is a live session, and
/// `None` when it isn't. The module that owns sessions installs it; without
/// one every credential counts, by itself, as in a server with no accounts.
pub struct SessionCheck(
    Box<dyn Fn(AppState, HeaderMap) -> BoxFuture<'static, Option<KeyOwner>> + Send + Sync>,
);

impl SessionCheck {
    pub fn new<F, Fut>(check: F) -> Self
    where
        F: Fn(AppState, HeaderMap) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Option<KeyOwner>> + Send + 'static,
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
/// A pending key is taken to belong to a request that died once it is older
/// than this, or than twice the request timeout when that is longer.
const ABANDONED_SECS: f64 = 60.0;
/// The fewest days a key may be kept: clients send a write again by
/// themselves for up to a week (docs/web-offline.md, "The outbox").
pub const MIN_KEY_DAYS: u32 = 7;
/// The most days a key may be kept: a year.
pub const MAX_KEY_DAYS: u32 = 365;
/// Rows the prune deletes in one statement.
const PRUNE_BATCH: i64 = 5_000;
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
    let Some(credential) = credential(request.headers()) else {
        return next.run(request).await;
    };
    // A guessed or signed-out credential records nothing and replays nothing.
    let owner = match state.try_ext::<SessionCheck>() {
        Some(check) => match (check.0)(state.clone(), request.headers().clone()).await {
            Some(owner) => Owner::of(owner),
            None => return next.run(request).await,
        },
        None => Owner {
            scope: credential,
            profile: None,
        },
    };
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
    let fingerprint = fingerprint(&parts.method, &parts.uri, &bytes);

    match claim(&state, &owner, &key, &fingerprint).await {
        Ok(Claim::Run) => {}
        Ok(Claim::Replay(response)) => return response,
        Ok(Claim::Refuse(error)) => return error.into_response(),
        Err(e) => return ApiError::from(e).into_response(),
    }

    let response = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    keep(&state, &owner, &key, response).await
}

/// The answer to send back, stored under the key when it may be replayed
/// and the key released when it may not.
async fn keep(state: &AppState, owner: &Owner, key: &str, response: Response) -> Response {
    let scope = owner.scope.as_slice();
    let status = response.status();
    if !may_keep(&response) {
        release(state, scope, key).await;
        return response;
    }
    let (parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MAX_STORED as usize).await else {
        release(state, scope, key).await;
        return ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response();
    };
    let headers: Vec<(String, String)> = [CONTENT_TYPE, LOCATION, ETAG]
        .iter()
        .filter_map(|name| {
            let value = parts.headers.get(name)?.to_str().ok()?;
            Some((name.as_str().to_owned(), value.to_owned()))
        })
        .collect();
    // A write that changed the profile its session acts as (switching, or
    // deleting the one it acted as) keeps its key under that profile: sent
    // again, it comes from the session as it is now.
    let profile = parts
        .extensions
        .get::<ActsAsNow>()
        .map_or(owner.profile, |now| now.0)
        .map(Id::get);
    let stored = sqlx::query!(
        "UPDATE idempotency_keys SET status = $3, headers = $4, body = $5, profile_id = $6
         WHERE scope = $1 AND key = $2",
        scope,
        key,
        i16::try_from(status.as_u16()).unwrap_or(0),
        serde_json::json!(headers),
        bytes.as_ref(),
        profile,
    )
    .execute(state.db().rw())
    .await;
    if let Err(e) = stored {
        tracing::warn!(error = %e, "couldn't store an idempotent answer");
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// Whether an answer may be stored and replayed.
fn may_keep(response: &Response) -> bool {
    let status = response.status();
    let asks_a_step = response
        .extensions()
        .get::<ProblemCode>()
        .is_some_and(|code| NOT_STORED.contains(&code.0.as_ref()));
    !status.is_server_error()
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
            .is_some_and(|n| n <= MAX_STORED)
}

/// What a request asked, to tell a retry from a different request with
/// the same key.
fn fingerprint(method: &Method, uri: &axum::http::Uri, bytes: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(method.as_str());
    hasher.update([0]);
    hasher.update(uri.path());
    hasher.update([0]);
    hasher.update(uri.query().unwrap_or(""));
    hasher.update([0]);
    hasher.update(bytes);
    hasher.finalize().to_vec()
}

enum Claim {
    Run,
    Replay(Response),
    Refuse(ApiError),
}

async fn claim(
    state: &AppState,
    owner: &Owner,
    key: &str,
    fingerprint: &[u8],
) -> sqlx::Result<Claim> {
    let scope = owner.scope.as_slice();
    let profile = owner.profile.map(Id::get);
    let config = &state.config().http;
    let kept_days = i32::try_from(config.idempotency_key_days).unwrap_or(i32::MAX);
    // A record older than keys are kept is forgotten here, as the prune
    // would have: the key is this request's now.
    let fresh = sqlx::query!(
        "INSERT INTO idempotency_keys (scope, key, fingerprint, profile_id) VALUES ($1, $2, $3, $4)
         ON CONFLICT (scope, key) DO UPDATE
             SET fingerprint = EXCLUDED.fingerprint, profile_id = EXCLUDED.profile_id,
                 status = NULL, headers = NULL, body = NULL, created_at = now()
             WHERE idempotency_keys.created_at < now() - make_interval(days => $5)",
        scope,
        key,
        fingerprint,
        profile,
        kept_days,
    )
    .execute(state.db().rw())
    .await?;
    if fresh.rows_affected() == 1 {
        return Ok(Claim::Run);
    }
    let Some(row) = sqlx::query!(
        r#"SELECT fingerprint, profile_id, status, headers, body,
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
    // Sent before acting as another profile: what it did, it did as that one.
    if row.profile_id != profile {
        return Ok(Claim::Refuse(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_other_profile",
        )));
    }
    if row.fingerprint != fingerprint {
        return Ok(Claim::Refuse(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused",
        )));
    }
    let Some(status) = row.status else {
        let abandoned = abandoned_secs(config.request_timeout_ms);
        if row.age < abandoned {
            return Ok(Claim::Refuse(conflict()));
        }
        let taken = sqlx::query!(
            "UPDATE idempotency_keys SET created_at = now()
             WHERE scope = $1 AND key = $2 AND status IS NULL
               AND created_at < now() - make_interval(secs => $3)",
            scope,
            key,
            abandoned,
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

/// How old a pending record is before a repeat takes it over: twice as long
/// as a request may run, a minute at least.
fn abandoned_secs(request_timeout_ms: u64) -> f64 {
    (request_timeout_ms as f64 / 1000.0 * 2.0).max(ABANDONED_SECS)
}

/// Whose keys a request's are: the bytes of `idempotency_keys.scope`, and
/// the profile it acts as.
struct Owner {
    scope: Vec<u8>,
    profile: Option<Id>,
}

impl Owner {
    fn of(owner: KeyOwner) -> Self {
        Self {
            scope: account_scope(owner.account),
            profile: owner.profile,
        }
    }
}

/// An account's keys' scope: its id, as `int8send` writes it (the trigger
/// that forgets a deleted account's keys reads it so).
fn account_scope(account: Id) -> Vec<u8> {
    account.get().to_be_bytes().to_vec()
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
/// cookie. Where no module checks sessions, keys belong to the credential
/// that sent them.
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

/// Forgets keys older than `http.idempotency_key_days`, a batch at a time
/// for a minute at most; what's left waits for the next run.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneIdempotencyKeys;

impl Job for PruneIdempotencyKeys {
    const KIND: &'static str = "kernel.prune_idempotency_keys";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let days = i32::try_from(state.config().http.idempotency_key_days).unwrap_or(i32::MAX);
        let db = state.db().rw();
        crate::jobs::in_batches(
            PRUNE_BATCH as u64,
            std::time::Duration::from_mins(1),
            || async {
                let done = sqlx::query!(
                    "DELETE FROM idempotency_keys WHERE ctid IN (
                         SELECT ctid FROM idempotency_keys
                         WHERE created_at < now() - make_interval(days => $1)
                         LIMIT $2)",
                    days,
                    PRUNE_BATCH,
                )
                .execute(db)
                .await?;
                Ok(done.rows_affected())
            },
        )
        .await?;
        Ok(())
    }
}
