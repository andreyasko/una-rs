//! The site's own wording: overrides of the built-in message catalogs, per
//! locale and key (UNA's Polyglot). Every server picks a change up from
//! the database's announcement, `GET /i18n/{locale}` answers with it, and
//! emails are written with it.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::{Error, Page, PageRequest};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query};
use una_kernel::i18n::{self, MessageSource, StoredMessage};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{NEEDS_ADMIN, audit, require_admin, require_admin_change};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_overrides))
        .routes(routes!(set_override, delete_override))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageOverride {
    /// Lower case, as catalogs are looked up: `pt-br`.
    pub locale: String,
    pub key: String,
    /// What the site shows instead of the built-in message. Arguments are
    /// written `{name}`.
    pub message: String,
    /// What the key says without the override, fallbacks applied; `null`
    /// for a key no built-in catalog defines, as imported ones may be.
    pub builtin: Option<String>,
    pub source: MessageSource,
    pub updated_at: DateTime<Utc>,
}

impl MessageOverride {
    fn of(state: &AppState, stored: StoredMessage) -> Self {
        Self {
            builtin: state
                .i18n()
                .builtin_message(&stored.locale, &stored.key)
                .map(str::to_owned),
            locale: stored.locale,
            key: stored.key,
            message: stored.message,
            source: stored.source,
            updated_at: stored.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OverridesQuery {
    /// Only this locale's overrides.
    pub locale: Option<String>,
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

struct Row {
    locale: String,
    key: String,
    message: String,
    source: String,
    updated_at: DateTime<Utc>,
}

/// Where a page ends: its last locale and key.
#[derive(Debug, Serialize, Deserialize)]
struct Cursor(String, String);

/// The site's message overrides, by locale and then key.
#[utoipa::path(
    get, path = "/admin/i18n", tag = "admin", operation_id = "listMessageOverrides",
    params(OverridesQuery),
    responses(
        (status = 200, body = Page<MessageOverride>),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_overrides(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<OverridesQuery>,
) -> ApiResult<Json<Page<MessageOverride>>> {
    require_admin(&state, &viewer).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    // An empty pair sorts before every stored locale and key.
    let Cursor(after_locale, after_key) = request
        .after::<Cursor>()?
        .unwrap_or(Cursor(String::new(), String::new()));
    let db = state.db().ro();
    // Both walk the primary key from the cursor.
    let rows = match query.locale.as_deref().map(i18n::normalize) {
        Some(locale) => {
            sqlx::query_as!(
                Row,
                r#"SELECT locale, key, message, source, updated_at FROM i18n_messages
               WHERE locale = $1 AND (locale, key) > ($2, $3)
               ORDER BY locale, key LIMIT $4"#,
                locale,
                after_locale,
                after_key,
                request.fetch_limit(),
            )
            .fetch_all(db)
            .await
        }
        None => {
            sqlx::query_as!(
                Row,
                r#"SELECT locale, key, message, source, updated_at FROM i18n_messages
               WHERE (locale, key) > ($1, $2)
               ORDER BY locale, key LIMIT $3"#,
                after_locale,
                after_key,
                request.fetch_limit(),
            )
            .fetch_all(db)
            .await
        }
    }
    .map_err(Error::from)?;
    let items = rows
        .into_iter()
        .map(|r| {
            MessageOverride::of(
                &state,
                StoredMessage {
                    locale: r.locale,
                    key: r.key,
                    message: r.message,
                    source: MessageSource::from_column(&r.source),
                    updated_at: r.updated_at,
                },
            )
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |o: &MessageOverride| Cursor(o.locale.clone(), o.key.clone()),
    )))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetMessageRequest {
    /// 1 to 10000 characters. Arguments are written `{name}` and may be
    /// only those the built-in message takes; a literal brace is `{{`.
    pub message: String,
}

/// Sets the site's wording for one message in one locale. The key must
/// be one a built-in catalog defines and the locale one the site serves.
/// Every server shows it once the change reaches it, a moment later.
#[utoipa::path(
    put, path = "/admin/i18n/{locale}/{key}", tag = "admin", operation_id = "setMessageOverride",
    params(
        ("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`."),
        ("key" = String, Path, description = "The message key, for example `identity.email.verify.subject`."),
    ),
    request_body = SetMessageRequest,
    responses(
        (status = 200, body = MessageOverride),
        (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: the locale isn't served (`unserved_locale`), no catalog defines the key (`unknown_key`), or the message is empty, too long, has a broken placeholder (`invalid_placeholder`) or names an argument the message doesn't take (`unknown_argument`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_override(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((locale, key)): Path<(String, String)>,
    Json(request): Json<SetMessageRequest>,
) -> ApiResult<Json<MessageOverride>> {
    let account = require_admin_change(&state, &viewer).await?;
    let locale = state
        .i18n()
        .check_override(&locale, &key, &request.message)
        .map_err(Error::Invalid)?;
    let mut conn = state.db().rw().acquire().await.map_err(Error::from)?;
    let stored = i18n::set_message(
        &mut conn,
        &locale,
        &key,
        &request.message,
        MessageSource::Admin,
    )
    .await
    .map_err(Error::from)?;
    drop(conn);
    audit(
        &state,
        account,
        ip,
        "i18n.set",
        &format!("{locale}:{key}"),
        json!({ "locale": locale, "key": key, "message": request.message }),
    )
    .await?;
    Ok(Json(MessageOverride::of(&state, stored)))
}

/// Removes the site's wording for one message in one locale, so the
/// built-in message shows again. Removing one that isn't there does
/// nothing.
#[utoipa::path(
    delete, path = "/admin/i18n/{locale}/{key}", tag = "admin", operation_id = "deleteMessageOverride",
    params(
        ("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`."),
        ("key" = String, Path),
    ),
    responses(
        (status = 204),
        (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_override(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((locale, key)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer).await?;
    let locale = i18n::normalize(&locale);
    let mut conn = state.db().rw().acquire().await.map_err(Error::from)?;
    let removed = i18n::remove_message(&mut conn, &locale, &key)
        .await
        .map_err(Error::from)?;
    drop(conn);
    if removed {
        audit(
            &state,
            account,
            ip,
            "i18n.delete",
            &format!("{locale}:{key}"),
            json!({ "locale": locale, "key": key }),
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
