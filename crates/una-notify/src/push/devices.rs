//! Devices that take push notifications, registered by the session they
//! run in. A provider's token is one device: registering one already known
//! moves it to the session and account that registered it now, and a
//! session keeps one device per provider, so a token the app replaced goes
//! when the new one comes. Signing the session out or revoking it removes
//! its devices (a trigger on `sessions`).

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde::Deserialize;
use una_core::{Error, FieldError, Id};
use una_identity::{PushDevice, SessionDevicesSource, Viewer};
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem};
use una_kernel::{AppState, PushService};
use utoipa::ToSchema;

use super::Pusher;
use super::webpush::{Refused, Subscription};

/// The longest token taken: FCM's are a few hundred characters, and this
/// leaves room for a web push subscription while the unique index on
/// (provider, token) can still hold it.
const MAX_TOKEN: usize = 2_048;
const MAX_APP: usize = 200;

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterPushDevice {
    /// One of the services discovery lists (`push.providers`).
    pub provider: PushService,
    /// The provider's token for this device: APNs's device token in hex,
    /// FCM's registration token, OneSignal's subscription id, or for
    /// `webpush` the browser's subscription as JSON (`JSON.stringify` of its
    /// `PushSubscription`: `{"endpoint", "keys": {"p256dh", "auth"}}`), whose
    /// endpoint must be a push service the site allows. At most 2048
    /// characters.
    pub token: String,
    /// The app registering it: a bundle id or package name.
    #[serde(default)]
    pub app: Option<String>,
    /// The language to word its notifications in; the account's when
    /// absent.
    #[serde(default)]
    pub locale: Option<String>,
}

fn invalid_token() -> FieldError {
    FieldError::new(
        "token",
        "invalid_token",
        "That isn't a token of this provider.",
    )
}

/// Why a token isn't taken.
enum Refusal {
    /// Something about the token, answered with the form's other problems.
    Field(FieldError),
    /// A web push service whose name didn't resolve: maybe in a moment.
    Unreachable,
}

impl From<FieldError> for Refusal {
    fn from(e: FieldError) -> Self {
        Self::Field(e)
    }
}

/// The token as it's kept, if it's one of `provider`'s. A web push
/// subscription must be a point on the curve, and point to a push service
/// the site allows, at a public address.
async fn check_token(
    pusher: &Pusher,
    provider: PushService,
    token: &str,
) -> Result<String, Refusal> {
    if token.len() > MAX_TOKEN {
        return Err(invalid_token().into());
    }
    let ok = match provider {
        // Hex, 32 bytes today; Apple says it may grow.
        PushService::Apns => {
            (16..=200).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
        }
        PushService::Fcm => {
            !token.is_empty()
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
        }
        PushService::Onesignal => super::onesignal::is_uuid(token),
        PushService::Webpush => {
            let subscription = Subscription::parse(token).ok_or_else(invalid_token)?;
            let refused = |message: &str| FieldError::new("token", "endpoint_not_allowed", message);
            let policy = pusher.webpush_policy();
            let url = policy
                .check(&subscription.endpoint)
                .map_err(|why| match why {
                    Refused::HostNotAllowed => {
                        refused("This site doesn't send to that push service.")
                    }
                    Refused::NotPublic => {
                        refused("That push service isn't on the public internet.")
                    }
                    _ => refused("A subscription's endpoint is an https URL on the usual port."),
                })?;
            match policy.resolve(&url).await {
                Ok(_) => {}
                Err(Refused::Unresolved) => return Err(Refusal::Unreachable),
                Err(_) => {
                    return Err(refused("That push service isn't on the public internet.").into());
                }
            }
            let kept = subscription.token();
            if kept.len() > MAX_TOKEN {
                return Err(invalid_token().into());
            }
            return Ok(kept);
        }
    };
    if ok {
        Ok(match provider {
            PushService::Onesignal => token.to_ascii_lowercase(),
            _ => token.to_owned(),
        })
    } else {
        Err(invalid_token().into())
    }
}

fn check_app(app: &str) -> Result<(), FieldError> {
    if (1..=MAX_APP).contains(&app.len())
        && app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        Ok(())
    } else {
        Err(FieldError::new(
            "app",
            "invalid_app",
            "A bundle id or package name: letters, digits, '.', '-' and '_'.",
        ))
    }
}

/// What a registration asks for, once it passed every check.
struct Checked<'a> {
    token: String,
    app: Option<&'a str>,
    locale: Option<String>,
}

async fn check_request<'a>(
    state: &AppState,
    request: &'a RegisterPushDevice,
) -> una_core::Result<Checked<'a>> {
    let mut errors = Vec::new();
    if !state.ext::<Pusher>().services().contains(&request.provider) {
        errors.push(FieldError::new(
            "provider",
            "not_enabled",
            "This site doesn't send push notifications through this provider.",
        ));
    }
    let token = match check_token(
        &state.ext::<Pusher>(),
        request.provider,
        request.token.trim(),
    )
    .await
    {
        Ok(token) => token,
        Err(Refusal::Field(e)) => {
            errors.push(e);
            String::new()
        }
        // Not the token's fault: the client tries again.
        Err(Refusal::Unreachable) => {
            return Err(Error::Unavailable {
                reason: "push_service_unreachable",
            });
        }
    };
    let app = request
        .app
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty());
    if let Some(Err(e)) = app.map(check_app) {
        errors.push(e);
    }
    let locale = match request.locale.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(locale) => match una_identity::validate_locale(locale) {
            Ok(locale) => Some(locale),
            Err(e) => {
                errors.push(e);
                None
            }
        },
    };
    if !errors.is_empty() {
        return Err(Error::Invalid(errors));
    }
    Ok(Checked { token, app, locale })
}

/// Registers the device this session runs on for push notifications, or
/// registers it again (a token already registered, by this session or
/// another, moves to this one and this account). A web push service whose
/// name doesn't resolve right now is `503 push_service_unreachable`, worth
/// trying again. A session keeps one
/// device per provider: the one it registered before is replaced. An
/// account keeps `push.max_devices` (10 by default): registering one more
/// removes those registered or sent to longest ago. The device is removed
/// when the session is signed out or revoked.
#[utoipa::path(
    post,
    path = "/me/push-devices",
    tag = "notifications",
    operation_id = "registerPushDevice",
    request_body = RegisterPushDevice,
    responses((status = 200, body = PushDevice)),
)]
pub(crate) async fn register(
    State(state): State<AppState>,
    Ext(pusher): Ext<Pusher>,
    viewer: Viewer,
    Json(request): Json<RegisterPushDevice>,
) -> ApiResult<Json<PushDevice>> {
    let Checked { token, app, locale } = check_request(&state, &request).await?;
    let token = token.as_str();
    let provider = request.provider.as_str();
    let mut tx = state.db().rw().begin().await?;
    // The token this session had from the provider before is replaced.
    sqlx::query!(
        "DELETE FROM push_devices WHERE session_id = $1 AND provider = $2 AND token <> $3",
        viewer.session_id.get(),
        provider,
        token,
    )
    .execute(&mut *tx)
    .await?;
    // The account the token was registered to before, if any, read in the
    // same statement.
    let row = sqlx::query!(
        r#"WITH prior AS (SELECT account_id FROM push_devices WHERE provider = $4 AND token = $5)
           INSERT INTO push_devices (id, account_id, session_id, provider, token, app, locale)
           VALUES ($1, $2, $3, $4, $5, $6, $7)
           ON CONFLICT (provider, token) DO UPDATE SET
               account_id = EXCLUDED.account_id,
               session_id = EXCLUDED.session_id,
               app = EXCLUDED.app,
               locale = EXCLUDED.locale,
               last_used_at = now(),
               failures = 0
           RETURNING id AS "id: Id", app, locale, created_at, last_used_at,
                     (SELECT account_id FROM prior) AS "prior_account: Id""#,
        state.new_id()?.get(),
        viewer.account_id.get(),
        viewer.session_id.get(),
        provider,
        token,
        app,
        locale,
    )
    .fetch_one(&mut *tx)
    .await?;
    // The account keeps its newest devices, this one among them.
    sqlx::query!(
        "DELETE FROM push_devices WHERE account_id = $1 AND id NOT IN (
             SELECT id FROM push_devices WHERE account_id = $1
             ORDER BY last_used_at DESC, id DESC LIMIT $2)",
        viewer.account_id.get(),
        i64::from(pusher.max_devices()),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // A phone passed on, or another person signing in on it: kept, since
    // it's theirs now, and said in the log (never the token).
    if let Some(prior) = row.prior_account.filter(|a| *a != viewer.account_id) {
        tracing::info!(
            device = %row.id,
            from_account = %prior,
            to_account = %viewer.account_id,
            "push device moved to another account"
        );
    }
    Ok(Json(PushDevice {
        id: row.id,
        provider: request.provider,
        app: row.app,
        locale: row.locale,
        created_at: row.created_at,
        last_used_at: row.last_used_at,
    }))
}

/// Stops push notifications to one of the account's devices.
#[utoipa::path(
    delete,
    path = "/me/push-devices/{id}",
    tag = "notifications",
    operation_id = "deletePushDevice",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn unregister(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let deleted = sqlx::query!(
        "DELETE FROM push_devices WHERE id = $1 AND account_id = $2",
        id.get(),
        viewer.account_id.get(),
    )
    .execute(state.db().rw())
    .await?;
    if deleted.rows_affected() == 0 {
        return Err(Error::not_found("push_device").into());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The sessions list's devices, from `push_devices`.
pub(crate) struct Devices;

impl SessionDevicesSource for Devices {
    fn devices<'a>(
        &'a self,
        state: &'a AppState,
        sessions: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<HashMap<Id, Vec<PushDevice>>>> {
        Box::pin(async move {
            let ids: Vec<i64> = sessions.iter().map(|s| s.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", session_id AS "session_id: Id", provider, app, locale,
                          created_at, last_used_at
                   FROM push_devices WHERE session_id = ANY($1) ORDER BY created_at, id"#,
                &ids,
            )
            .fetch_all(state.db().rw())
            .await?;
            let mut out: HashMap<Id, Vec<PushDevice>> = HashMap::new();
            for r in rows {
                // A provider no longer known to this build isn't shown.
                let Some(provider) = PushService::parse(&r.provider) else {
                    continue;
                };
                out.entry(r.session_id).or_default().push(PushDevice {
                    id: r.id,
                    provider,
                    app: r.app,
                    locale: r.locale,
                    created_at: r.created_at,
                    last_used_at: r.last_used_at,
                });
            }
            Ok(out)
        })
    }
}
