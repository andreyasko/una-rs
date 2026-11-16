//! Unsubscribing from an emailed link, signed in or not.
//!
//! Notification and news emails carry a token over the account and the
//! kind of email (`una_mail`). Mail apps that offer "Unsubscribe" send it
//! as RFC 8058's one-click POST, with the token in the address and the
//! form-encoded body `List-Unsubscribe=One-Click`; the web page that the
//! email's own link opens (`/unsubscribe?token=`) sends it as JSON. One
//! that opens the `List-Unsubscribe` address instead is sent on to that
//! page, which asks before anything changes.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use serde::Deserialize;
use una_core::Error;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Problem, Query};
use una_mail::{EmailClass, Mailer};
use utoipa::{IntoParams, ToSchema};

/// The longest token looked at; real ones are 34 characters.
const MAX_TOKEN_LEN: usize = 256;

#[derive(Debug, Deserialize, ToSchema)]
pub struct UnsubscribeRequest {
    /// The token from the emailed link.
    pub token: String,
}

/// What a mail app sends for a one-click unsubscribe (RFC 8058). For the
/// document: the handler reads the body itself.
#[allow(dead_code)]
#[derive(Debug, ToSchema)]
pub struct OneClickUnsubscribe {
    /// Always `One-Click`.
    #[serde(rename = "List-Unsubscribe")]
    pub list_unsubscribe: String,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UnsubscribeQuery {
    /// The token, as the `List-Unsubscribe` header's address carries it.
    pub token: Option<String>,
}

/// Sends a mail app or browser that opens the `List-Unsubscribe` address
/// (instead of posting to it, RFC 8058) on to the web page that
/// unsubscribes, `{app_url}/unsubscribe?token=`, with the token. It changes
/// nothing: links are opened by mail scanners as well as people, so only
/// the page's own request (`unsubscribeEmail`) switches emails off.
///
/// Open to everyone, as the link must work signed out. Any token is sent
/// on alike; without one, or one too long to be real, to the page alone.
#[utoipa::path(
    get,
    path = "/email/unsubscribe",
    tag = "account",
    operation_id = "openUnsubscribeLink",
    security((), ("session" = []), ("bearer" = [])),
    params(UnsubscribeQuery),
    responses(
        (status = 303, description = "On to the web page that unsubscribes.",
         headers(("Location" = String, description = "`{app_url}/unsubscribe`, with `?token=` when one was given."))),
    ),
)]
pub(crate) async fn unsubscribe_page(
    State(state): State<AppState>,
    Query(query): Query<UnsubscribeQuery>,
) -> ApiResult<impl IntoResponse> {
    let mut page = format!("{}/unsubscribe", state.config().http.app_url());
    if let Some(token) = query
        .token
        .filter(|t| !t.is_empty() && t.len() <= MAX_TOKEN_LEN)
    {
        page.push('?');
        page.push_str(
            &form_urlencoded::Serializer::new(String::new())
                .append_pair("token", &token)
                .finish(),
        );
    }
    let location = HeaderValue::try_from(page).map_err(|e| Error::Internal(e.into()))?;
    Ok((StatusCode::SEE_OTHER, [(LOCATION, location)]))
}

/// The token in the body, whichever way it was sent.
fn token_in(headers: &HeaderMap, body: &[u8]) -> Option<String> {
    let kind = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if kind.starts_with("application/json") {
        serde_json::from_slice::<UnsubscribeRequest>(body)
            .ok()
            .map(|r| r.token)
    } else if kind.starts_with("application/x-www-form-urlencoded") {
        form_urlencoded::parse(body)
            .find(|(key, _)| key == "token")
            .map(|(_, value)| value.into_owned())
    } else {
        None
    }
}

/// Switches off the emails an unsubscribe link was sent with: notification
/// emails (`email_notifications`) or the site's news (`email_news`), for
/// the account the email went to. Each kind of notification can then be
/// switched back on, by email or not, on the notification settings page.
///
/// Open to everyone, as the link must work signed out and mail apps send
/// no session. It answers 204 for every token, so it never says whether an
/// account exists, nor whether the token was one the site made. The token
/// comes in the address (`?token=`, as mail apps send it) or in the body.
///
/// This route reads its own body instead of taking JSON only: mail apps
/// post the form-encoded `List-Unsubscribe=One-Click` (RFC 8058).
#[utoipa::path(
    post,
    path = "/email/unsubscribe",
    tag = "account",
    operation_id = "unsubscribeEmail",
    security((), ("session" = []), ("bearer" = [])),
    params(UnsubscribeQuery),
    request_body(content(
        (UnsubscribeRequest = "application/json"),
        (OneClickUnsubscribe = "application/x-www-form-urlencoded"),
    )),
    responses(
        (status = 204, description = "Done, or nothing to do."),
        (status = 422, description = "No `token`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn unsubscribe(
    State(state): State<AppState>,
    Query(query): Query<UnsubscribeQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let Some(token) = query
        .token
        .or_else(|| token_in(&headers, &body))
        .filter(|t| !t.is_empty())
    else {
        return Err(Error::invalid("token", "required", "The token from the emailed link.").into());
    };
    if token.len() > MAX_TOKEN_LEN {
        return Ok(StatusCode::NO_CONTENT);
    }
    let Some((account, class)) = state.ext::<Mailer>().check_unsubscribe(&token) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    match class {
        EmailClass::Notification => {
            sqlx::query!(
                "UPDATE accounts SET email_notifications = false, updated_at = now()
                 WHERE id = $1 AND email_notifications",
                account.get(),
            )
            .execute(state.db().rw())
            .await
            .map_err(Error::from)?;
        }
        EmailClass::News => {
            sqlx::query!(
                "UPDATE accounts SET email_news = false, updated_at = now()
                 WHERE id = $1 AND email_news",
                account.get(),
            )
            .execute(state.db().rw())
            .await
            .map_err(Error::from)?;
        }
        EmailClass::System => {}
    }
    Ok(StatusCode::NO_CONTENT)
}
