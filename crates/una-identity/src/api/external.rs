//! Signing in, signing up, confirming and linking through an identity
//! provider (docs/sign-in-providers.md, O3 and O4).
//!
//! The client starts a sign-in (`start`), keeps the `flow` secret it is
//! given (the web app in `sessionStorage`) and sends the person to the
//! provider. The provider sends them back to `{origin}/auth/callback/{id}`
//! with a code and the state, which the client posts with its secret
//! (`callback`); a callback that reaches another browser, or comes twice,
//! finds nothing. The answer is JSON, never tokens in a URL. A person a
//! link names signs in; one whose verified email is an account's that
//! verified it too may be linked to it (`link_by_verified_email`); anyone
//! else signs up, where the site and the provider allow it, finishing on a
//! form (`complete`) when the provider didn't give what an account needs.
//! A signed-in account whose session was confirmed in the last ten minutes
//! links a provider to itself the same way (`purpose: link`): the session
//! that started is the only one that finishes, and the person linked is
//! who the provider says, never whoever an email matches.

use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::{Error, Id};
use una_kernel::http::{ApiError, ApiResult, ClientIp, Ext, Json, Path, Problem};
use una_kernel::outbound::Url;
use una_kernel::{AppState, jose, rate};
use utoipa::ToSchema;

use super::auth::{self, Credential, Signup, SignupInput};
use super::{ClientKind, SessionInfo, client_info, session_parts, with_cookies};
use crate::IdentitySettings;
use crate::external::config::Provider;
use crate::external::flow::{self, ExternalIdentity, Flow, NewFlow, Purpose};
use crate::external::{
    ExternalError, ExternalIdentityLink, ExternalProviders, SignInSettings, flows_ready, links,
    resolve,
};
use crate::fields::FieldInput;
use crate::model::{AccountStatus, SessionKind, TokenPurpose};
use crate::service::{self, NewSession};
use crate::signup::SignupChecks;
use crate::viewer::{MaybeViewer, Viewer};

const MINUTE: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);

fn provider_unknown() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "provider_unknown")
        .with_detail("No sign-in provider has that id.")
}

fn provider_disabled() -> Error {
    Error::forbidden("provider_disabled")
}

fn state_invalid() -> Error {
    Error::unauthenticated_because("external_state_invalid")
}

/// What a provider's failure is to the client: the provider out of reach
/// (`503 provider_unavailable`, try again), or its answer refused (`401
/// external_token_invalid`, start again). Why is logged, never sent.
fn provider_error(provider: &str, error: ExternalError) -> ApiError {
    tracing::info!(
        provider,
        code = error.code(),
        "a sign-in through a provider failed"
    );
    match error {
        ExternalError::UnknownProvider => provider_unknown(),
        ExternalError::Unsupported => provider_disabled().into(),
        ExternalError::Call { .. } | ExternalError::WrongIssuer | ExternalError::Insecure => {
            Error::Unavailable {
                reason: "provider_unavailable",
            }
            .into()
        }
        ExternalError::Token(_) | ExternalError::TenantNotAllowed | ExternalError::CodeRefused => {
            Error::unauthenticated_because("external_token_invalid").into()
        }
    }
}

/// The registry, which has every configured provider.
fn registry(state: &AppState) -> ApiResult<std::sync::Arc<ExternalProviders>> {
    state
        .try_ext::<ExternalProviders>()
        .ok_or_else(provider_unknown)
}

/// Refuses a provider not offered: of a kind this server can't sign in
/// with yet, or switched off in the sign-in settings.
pub(crate) fn require_offered(state: &AppState, provider: &Provider) -> una_core::Result<()> {
    let settings = state.settings().get::<SignInSettings>();
    if flows_ready(provider.kind) && settings.switches(&provider.id, provider.kind).enabled {
        Ok(())
    } else {
        Err(provider_disabled())
    }
}

/// Refuses the provider `id` unless it is still configured and offered:
/// the second step of a sign-in through it doesn't finish once it is
/// switched off.
pub(crate) fn require_offered_id(state: &AppState, id: &str) -> una_core::Result<()> {
    let providers = state
        .try_ext::<ExternalProviders>()
        .ok_or_else(provider_disabled)?;
    let provider = providers.get(id).ok_or_else(provider_disabled)?;
    require_offered(state, provider)
}

/// Counts a sign-up from `ip` as `/auth/register` counts one: a provider
/// is no faster a way to make accounts (and send their mail).
async fn count_signup(state: &AppState, ip: ClientIp) -> una_core::Result<()> {
    rate::hit(state.db(), &format!("register:ip:{}", ip.key()), 10, HOUR).await
}

/// Refuses a sign-up the site (`allow_registration`) or the provider
/// (`allow_signup`) doesn't take. Passwords being off doesn't matter.
fn require_signup(state: &AppState, provider: &Provider) -> una_core::Result<()> {
    if !state
        .settings()
        .get::<IdentitySettings>()
        .allow_registration
    {
        return Err(Error::forbidden("registration_closed"));
    }
    let settings = state.settings().get::<SignInSettings>();
    if !settings.switches(&provider.id, provider.kind).allow_signup {
        return Err(Error::forbidden("external_signup_off"));
    }
    Ok(())
}

/// Where the provider sends the person back: the callback page at the
/// origin of `return_to` (the web app's when absent), which must be the
/// API's, the web app's or a CORS origin, and registered with the
/// provider.
fn redirect_uri(
    state: &AppState,
    return_to: Option<&str>,
    provider: &str,
) -> una_core::Result<String> {
    let http = &state.config().http;
    let untrusted = || {
        Error::invalid(
            "return_to",
            "untrusted_origin",
            "The page returned to is on the API's, the web app's or a CORS origin.",
        )
    };
    let url = Url::parse(return_to.unwrap_or_else(|| http.app_url())).map_err(|_| untrusted())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(untrusted());
    }
    let origin = url.origin().ascii_serialization();
    if !http.is_trusted_origin(&origin) {
        return Err(untrusted());
    }
    Ok(format!("{origin}/auth/callback/{provider}"))
}

// No `Debug` on the requests and answers that carry secrets (a code, a
// state, a flow secret, a sign-up token), so none reaches a log.
#[derive(Deserialize, ToSchema)]
pub struct ExternalStartRequest {
    #[serde(default)]
    pub purpose: Purpose,
    /// The session a sign-in makes. A confirmation confirms the session
    /// asking, and a link is made for the account of the session asking.
    #[serde(default)]
    pub client: ClientKind,
    /// The page the person comes back to. Only its origin counts: the
    /// provider sends them to `{origin}/auth/callback/{provider}`, which
    /// must be the API's, the web app's or a CORS origin and registered
    /// with the provider. Absent, the web app's.
    pub return_to: Option<String>,
    /// An invitation code, for a sign-up on a site that asks for one.
    pub invite: Option<String>,
    /// A confirmation of an account with two-factor on: a code from the
    /// authenticator app, or a recovery code.
    pub code: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ExternalStart {
    /// Where to send the person: the provider's sign-in page.
    pub authorize_url: String,
    /// The secret the client keeps (the web app in `sessionStorage`) and
    /// sends with the callback; nobody else has it, so a callback that
    /// reaches another browser does nothing.
    pub flow: String,
    /// Where the provider sends the person back, with `code` and `state`.
    pub redirect_uri: String,
    /// The callback must come before then (ten minutes).
    pub expires_at: DateTime<Utc>,
}

/// Starts a sign-in, sign-up, confirmation or link through a provider:
/// answers the provider's page to send the person to and the secret the
/// callback needs. A confirmation (`purpose: confirm`) needs a signed-in
/// account linked to the provider (one with a password too), and its code
/// when two-factor is on; its callback needs the provider to say the
/// person signed in there after it began (`auth_time`). A link (`purpose:
/// link`) needs a signed-in account that isn't linked to the provider
/// yet and a session confirmed in the last ten minutes (`confirmIdentity`,
/// or a confirmation through a provider it is linked to); only that
/// session finishes it.
#[utoipa::path(
    post,
    path = "/auth/external/{provider}/start",
    tag = "auth",
    operation_id = "startExternalSignIn", security((), ("session" = []), ("bearer" = [])),
    params(("provider" = String, Path, description = "The provider's id, as discovery lists it.")),
    request_body = ExternalStartRequest,
    responses(
        (status = 200, body = ExternalStart),
        (status = 401, description = "A confirmation or a link without a session (`unauthenticated`), or `invalid_code`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`provider_disabled`; `confirmation_required`: a link from a session that didn't confirm it's the account's owner in the last ten minutes.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`provider_unknown`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`external_identity_mismatch`: a confirmation through a provider the account isn't linked to. `external_provider_linked`: a link to a provider the account is linked to already; remove that link first.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`code_required`, or `return_to` on an untrusted origin.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`provider_unavailable`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn start(
    State(state): State<AppState>,
    ip: ClientIp,
    viewer: MaybeViewer,
    Path(provider): Path<String>,
    Json(request): Json<ExternalStartRequest>,
) -> ApiResult<Json<ExternalStart>> {
    rate::hit(
        state.db(),
        &format!("external-start:ip:{}", ip.key()),
        30,
        10 * MINUTE,
    )
    .await?;
    let providers = registry(&state)?;
    let p = providers.get(&provider).ok_or_else(provider_unknown)?;
    require_offered(&state, p)?;
    let confirming = match request.purpose {
        Purpose::Confirm => Some(viewer.0.clone().ok_or_else(Error::unauthenticated)?),
        Purpose::SignIn | Purpose::Link => None,
    };
    // A link is as sensitive a change as a new password: the session
    // confirmed it's the owner's a moment ago (with the second factor,
    // where the account has one), and is the one the link is made for.
    let linking = match request.purpose {
        Purpose::Link => {
            let viewer = viewer.0.ok_or_else(Error::unauthenticated)?;
            if !super::account::recently_confirmed(&state, viewer.session_id).await? {
                return Err(Error::forbidden("confirmation_required").into());
            }
            Some(viewer)
        }
        Purpose::SignIn | Purpose::Confirm => None,
    };
    let redirect_uri = redirect_uri(&state, request.return_to.as_deref(), &provider)?;
    let metadata = providers
        .metadata(&provider)
        .await
        .map_err(|e| provider_error(&provider, e))?;
    let second_factor = match &confirming {
        Some(viewer) => may_confirm(&state, viewer, &provider).await?,
        None => false,
    };
    let mut tx = state.db().rw().begin().await?;
    if let Some(viewer) = &linking
        && links::linked_to(&mut tx, viewer.account_id, &provider).await?
    {
        return Err(Error::conflict("external_provider_linked").into());
    }
    if let Some(viewer) = confirming.as_ref().filter(|_| second_factor) {
        let Some(code) = request.code.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Err(Error::invalid(
                "code",
                "code_required",
                "Enter the code from your authenticator app.",
            )
            .into());
        };
        if !auth::check_second_factor(&mut tx, &state, viewer.account_id, code).await? {
            tx.commit().await?;
            return Err(Error::unauthenticated_because("invalid_code").into());
        }
    }
    let of_session = confirming.as_ref().or(linking.as_ref());
    let client = match of_session {
        Some(viewer) => viewer.session_kind,
        None => request.client.into(),
    };
    let started = flow::start(
        &mut tx,
        &state,
        NewFlow {
            provider: p,
            metadata: &metadata,
            purpose: request.purpose,
            client,
            redirect_uri: redirect_uri.clone(),
            session: of_session.map(|v| (v.account_id, v.session_id)),
            invite: request
                .invite
                .filter(|code| !code.trim().is_empty() && code.len() <= 200),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(ExternalStart {
        authorize_url: started.authorize_url,
        flow: started.flow,
        redirect_uri,
        expires_at: started.expires_at,
    }))
}

/// Whether a confirmation through `provider` takes the account's code too,
/// which this counts as tried; refused where the account isn't linked to it.
/// Asked before the transaction, whose end doesn't change the count.
async fn may_confirm(state: &AppState, viewer: &Viewer, provider: &str) -> ApiResult<bool> {
    if !resolve::has_link(state, viewer.account_id, provider).await? {
        return Err(Error::conflict("external_identity_mismatch").into());
    }
    let second_factor = service::two_factor(state.db().rw(), viewer.account_id).await?;
    if second_factor {
        rate::hit(
            state.db(),
            &format!("2fa:account:{}", viewer.account_id),
            10,
            60 * MINUTE,
        )
        .await?;
    }
    Ok(second_factor)
}

#[derive(Deserialize, ToSchema)]
pub struct ExternalCallbackRequest {
    /// The `code` the provider sent back.
    pub code: String,
    /// The `state` the provider sent back.
    pub state: String,
    /// The secret `start` answered.
    pub flow: String,
}

/// What the person's details from the provider suggest for the sign-up
/// form.
#[derive(Debug, Serialize, ToSchema)]
pub struct ExternalSignupSuggestion {
    pub display_name: Option<String>,
    /// The provider's address, which the account takes; `null` when it
    /// gave none, and the form asks for one.
    pub email: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ExternalResult {
    SignedIn {
        session: SessionInfo,
        /// The account was made by this sign-in.
        new_account: bool,
    },
    /// Send a code from the authenticator app (or a recovery code) to
    /// `/auth/2fa/verify` with this challenge within five minutes.
    TwoFactorRequired { challenge: String },
    /// Nobody has an account for this person yet, and the provider didn't
    /// give everything one needs: fill in the form
    /// `identity.external_signup` and send it, with `token`, to
    /// `/auth/external/complete` before `expires_at` (30 minutes).
    SignupRequired {
        token: String,
        expires_at: DateTime<Utc>,
        suggested: ExternalSignupSuggestion,
        /// The provider gave no email: the form asks for one.
        email_required: bool,
    },
    /// A confirmation: the session may make sensitive changes until then.
    Confirmed { until: DateTime<Utc> },
    /// A link (`purpose: link`): the account signs in through the
    /// provider too from now on. No session is made or changed.
    Linked { identity: ExternalIdentityLink },
}

/// What a callback came to, before it is answered.
enum Outcome {
    SignedIn {
        session: NewSession,
        new_account: bool,
    },
    TwoFactor {
        challenge: String,
    },
    Signup {
        token: String,
        until: DateTime<Utc>,
        suggested: ExternalSignupSuggestion,
        email_required: bool,
    },
    Confirmed {
        until: DateTime<Utc>,
    },
    Linked {
        identity: Box<ExternalIdentityLink>,
    },
}

fn respond(state: &AppState, outcome: Outcome) -> Response {
    let (result, cookies) = match outcome {
        Outcome::SignedIn {
            session,
            new_account,
        } => {
            let (session, cookies) = session_parts(state, session);
            (
                ExternalResult::SignedIn {
                    session,
                    new_account,
                },
                cookies,
            )
        }
        Outcome::TwoFactor { challenge } => {
            (ExternalResult::TwoFactorRequired { challenge }, Vec::new())
        }
        Outcome::Signup {
            token,
            until,
            suggested,
            email_required,
        } => (
            ExternalResult::SignupRequired {
                token,
                expires_at: until,
                suggested,
                email_required,
            },
            Vec::new(),
        ),
        Outcome::Confirmed { until } => (ExternalResult::Confirmed { until }, Vec::new()),
        Outcome::Linked { identity } => (
            ExternalResult::Linked {
                identity: *identity,
            },
            Vec::new(),
        ),
    };
    with_cookies(StatusCode::OK, result, cookies)
}

/// Completes a sign-in through a provider: the client posts the code and
/// state the provider sent back, with its `flow` secret. A person linked
/// to an account signs in to it (or is asked for their second factor); a
/// confirmation confirms the session that started it, and a link
/// (`purpose: link`) links the person to the account of the session that
/// started it, whatever their email; anyone else is linked by a verified
/// email or signed up, as the site allows.
#[utoipa::path(
    post,
    path = "/auth/external/{provider}/callback",
    tag = "auth",
    operation_id = "completeExternalSignIn", security((), ("session" = []), ("bearer" = [])),
    params(("provider" = String, Path, description = "The provider's id, as discovery lists it.")),
    request_body = ExternalCallbackRequest,
    responses(
        (status = 200, body = ExternalResult),
        (status = 401, description = "`external_state_invalid`: no sign-in of this client is waiting for this state (unknown, used, expired, another provider's, another session's), or a link's session ended while the provider answered; `external_token_invalid`: the provider's code or token was refused, or a confirmation's token says no fresh sign-in at the provider (`auth_time`). Start again.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`account_suspended`, `account_not_active`, `registration_closed`, `external_signup_off` (the provider signs nobody up), or `provider_disabled`; a sign-up's own checks may refuse it too (`invite_required`).", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`provider_unknown`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`external_link_required`: an account has this person's email but isn't linked to them, and isn't linked by it (an account with a password never is); sign in to it with the password, or have a link mailed to the address (`forgotPassword`), which resets the password (signing every other session out) or, where passwords are off, recovers the account, clearing its password, and link the provider from that session (`purpose: link`). `external_identity_mismatch`: a confirmation by someone the account isn't linked to. `external_identity_taken`: a link of someone another account is linked to already. `external_provider_linked`: a link for an account linked to the provider already. `contended`: another sign-in of the same person got there first.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts, or more than five links made from one account's settings in an hour.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`provider_unavailable`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn callback(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    viewer: MaybeViewer,
    Path(provider): Path<String>,
    Json(request): Json<ExternalCallbackRequest>,
) -> ApiResult<Response> {
    rate::hit(
        state.db(),
        &format!("external:ip:{}", ip.key()),
        30,
        10 * MINUTE,
    )
    .await?;
    let sized = |s: &str| !s.is_empty() && s.len() <= flow::MAX_PARAM_LEN;
    if !(sized(&request.code) && sized(&request.state) && sized(&request.flow)) {
        return Err(state_invalid().into());
    }
    let providers = registry(&state)?;
    let p = providers.get(&provider).ok_or_else(provider_unknown)?;
    let flow = flow::take(
        &state,
        &provider,
        &request.state,
        &request.flow,
        viewer.0.as_ref().map(|v| v.session_id),
    )
    .await?;
    // Switched off since the sign-in started: it doesn't finish.
    require_offered(&state, p)?;
    let tokens = providers
        .exchange_code(&provider, &request.code, &flow.verifier, &flow.redirect_uri)
        .await
        .map_err(|e| provider_error(&provider, e))?;
    let id_token = tokens.id_token.as_deref().unwrap_or_default();
    let claims = providers
        .verify_id_token(
            &provider,
            id_token,
            Some(&flow.nonce),
            state.clock().now().timestamp(),
        )
        .await
        .map_err(|e| provider_error(&provider, e))?;
    // A confirmation asked the provider to sign the person in afresh
    // (`max_age=0`): it says when they did, after the flow began, or the
    // provider answered from a session someone left signed in.
    if flow.purpose == Purpose::Confirm
        && !claims
            .auth_time
            .is_some_and(|at| at >= flow.started_at.timestamp() - jose::LEEWAY_SECS)
    {
        tracing::info!(
            provider,
            "a confirmation through a provider came without a fresh sign-in there"
        );
        return Err(Error::unauthenticated_because("external_token_invalid").into());
    }
    let userinfo = match &tokens.access_token {
        Some(access) if !claims.all.contains_key("email") => providers
            .userinfo(&provider, access)
            .await
            .map_err(|e| provider_error(&provider, e))?,
        _ => None,
    };
    let identity = ExternalIdentity::of(p, &claims, userinfo.as_ref())?;
    let outcome = resolve_flow(&state, &flow, p, identity, ip, &headers).await?;
    Ok(respond(&state, outcome))
}

/// The account a provider's person signs in to, or a confirmation, a link
/// by verified email or a sign-up: one decision for every way a person
/// comes back from a provider.
async fn resolve_flow(
    state: &AppState,
    flow: &Flow,
    provider: &Provider,
    identity: ExternalIdentity,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<Outcome> {
    let mut tx = state.db().rw().begin().await?;
    if flow.purpose == Purpose::Link {
        return link_flow(tx, state, flow, &identity).await;
    }
    let linked = resolve::find(&mut tx, &identity).await?;
    if flow.purpose == Purpose::Confirm {
        return confirm_flow(tx, state, flow, linked, &identity).await;
    }
    if let Some(linked) = linked {
        require_active(linked.status)?;
        resolve::used(&mut tx, linked.id, &identity).await?;
        // A link that vouches for the account's address verifies it, as
        // signing up through it would have.
        let vouched = resolve::vouch(&mut tx, linked.account_id, &identity).await?;
        let outcome = sign_in(
            &mut tx,
            state,
            Arrival {
                account: linked.account_id,
                provider,
                via: Via::Link(linked.id),
            },
            flow.client,
            ip,
            headers,
        )
        .await?;
        tx.commit().await?;
        if vouched {
            crate::forget_sessions(state, linked.account_id);
        }
        return Ok(outcome);
    }
    if let Some(email) = &identity.email
        && let Some(account) = service::find_account_by_email_in(&mut *tx, email).await?
    {
        check_email_link(&mut tx, state, provider, &identity, &account, email).await?;
        require_active(account.status)?;
        let outcome = sign_in(
            &mut tx,
            state,
            Arrival {
                account: account.id,
                provider,
                via: Via::Email(&identity),
            },
            flow.client,
            ip,
            headers,
        )
        .await?;
        tx.commit().await?;
        return Ok(outcome);
    }
    // Nobody's: nothing was written, and signing up asks what mustn't hold
    // a connection.
    tx.rollback().await?;
    sign_up_flow(state, flow, provider, identity, ip, headers).await
}

/// Links the provider's person to the account whose session started the flow.
async fn link_flow(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    state: &AppState,
    flow: &Flow,
    identity: &ExternalIdentity,
) -> ApiResult<Outcome> {
    // The flow is its session's (`flow::take`), started while that
    // session was confirmed, and lasts ten minutes: the link is the
    // account's whose session it is, and the person whoever the
    // provider says. Their email decides nothing here.
    let (Some(account), Some(session)) = (flow.account_id, flow.session_id) else {
        return Err(state_invalid().into());
    };
    let link = links::add(&mut tx, state, account, session, identity).await?;
    // Each link mails the account's address, which nobody may have
    // verified: so many an hour, counted where one is made, and the
    // one past them isn't.
    rate::hit_in(
        &mut *tx,
        &format!("external-link:account:{account}"),
        links::CHANGES_AN_HOUR,
        HOUR,
    )
    .await?;
    tx.commit().await?;
    // The link may have verified the address, which sessions carry.
    crate::forget_sessions(state, account);
    Ok(Outcome::Linked {
        identity: Box::new(link),
    })
}

/// Confirms the session that started the flow, by the person linked to its account.
async fn confirm_flow(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    state: &AppState,
    flow: &Flow,
    linked: Option<resolve::Linked>,
    identity: &ExternalIdentity,
) -> ApiResult<Outcome> {
    let (Some(account), Some(session)) = (flow.account_id, flow.session_id) else {
        return Err(state_invalid().into());
    };
    let Some(linked) = linked.filter(|l| l.account_id == account) else {
        return Err(Error::conflict("external_identity_mismatch").into());
    };
    require_active(linked.status)?;
    let Some(until) = resolve::confirm_session(&mut tx, account, session).await? else {
        return Err(state_invalid().into());
    };
    resolve::used(&mut tx, linked.id, identity).await?;
    let vouched = resolve::vouch(&mut tx, account, identity).await?;
    tx.commit().await?;
    if vouched {
        crate::forget_sessions(state, account);
    }
    Ok(Outcome::Confirmed { until })
}

/// Refuses to join the provider's person to an account by its address
/// unless the address is surely the same person's.
async fn check_email_link(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    provider: &Provider,
    identity: &ExternalIdentity,
    account: &service::AccountRow,
    email: &str,
) -> ApiResult<()> {
    // Only an address both sides verified links: an account someone
    // made with another's address, unverified, isn't theirs to sign in
    // to, nor is one whose provider anyone can set the address of. The
    // address is the account's exactly, but for ASCII case: citext also
    // folds other letters (U+212A KELVIN SIGN is `k`), which can make
    // another mailbox equal. And an account someone else can reach
    // through a provider that never proved this address isn't joined
    // to it either: the person who verified it resets the password
    // first (or recovers the account, where passwords are off), which
    // drops that link and confirms the address. Nor is an account
    // with a password: whoever set it may not be whoever holds the
    // address (she signed up with it, and the owner opened the
    // verification mail later), and joining the owner to it would give
    // both of them the account. The owner signs in with the password,
    // or resets it, which signs everyone else out and replaces it,
    // and links the provider from that session (`purpose: link`).
    // Nor is an account that has a link to this provider already:
    // it keeps the one it has.
    let switches = state
        .settings()
        .get::<SignInSettings>()
        .switches(&provider.id, provider.kind);
    if !(switches.link_by_verified_email
        && identity.trusted
        && account.email_verified
        && account.password_hash.is_none()
        && email.eq_ignore_ascii_case(&account.email))
        || links::linked_to(&mut *conn, account.id, &provider.id).await?
        || !resolve::unvouched(&mut *conn, state, account.id, &account.email)
            .await?
            .is_empty()
    {
        return Err(Error::conflict("external_link_required").into());
    }
    Ok(())
}

/// Signs the provider's person up, or holds what they gave for a form.
async fn sign_up_flow(
    state: &AppState,
    flow: &Flow,
    provider: &Provider,
    identity: ExternalIdentity,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<Outcome> {
    require_signup(state, provider)?;
    let settings = state.settings().get::<IdentitySettings>();
    let input = SignupInput {
        email: identity.email.clone().unwrap_or_default(),
        password: None,
        display_name: identity.name.clone().unwrap_or_default(),
        handle: None,
        locale: served_locale(&identity),
        client: flow.client.into(),
        invite: flow.invite.clone(),
        fields: Vec::new(),
    };
    match Signup::check(state, &settings, input, ip) {
        Ok(signup) => {
            // Counted where an account is made: here, or by the form.
            count_signup(state, ip).await?;
            state
                .ext::<SignupChecks>()
                .check(state, &signup.attempt)
                .await?;
            let mut tx = state.db().rw().begin().await?;
            let outcome =
                sign_up(&mut tx, state, &signup, &identity, flow.client, ip, headers).await?;
            tx.commit().await?;
            Ok(outcome)
        }
        // The provider didn't give what an account needs (a name, an
        // email, the fields the site asks at sign-up): a form does.
        Err(Error::Invalid(_)) => {
            let mut tx = state.db().rw().begin().await?;
            let (token, until) = resolve::hold_signup(&mut tx, state, flow.id, &identity).await?;
            tx.commit().await?;
            Ok(Outcome::Signup {
                token,
                until,
                email_required: identity.email.is_none(),
                suggested: ExternalSignupSuggestion {
                    display_name: identity
                        .name
                        .as_deref()
                        .and_then(|n| service::validate_display_name(n).ok()),
                    email: identity.email.clone(),
                },
            })
        }
        Err(e) => Err(e.into()),
    }
}

/// The provider's `locale` claim, when it is a tag at all.
fn served_locale(identity: &ExternalIdentity) -> Option<String> {
    identity
        .locale
        .as_deref()
        .and_then(|l| service::validate_locale(l).ok())
}

fn require_active(status: AccountStatus) -> una_core::Result<()> {
    match status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended => Err(Error::forbidden("account_suspended")),
        AccountStatus::Deleted => Err(Error::forbidden("account_not_active")),
    }
}

/// How a provider's person reaches the account they sign in to.
#[derive(Clone, Copy)]
enum Via<'a> {
    /// Their link to it.
    Link(Id),
    /// A verified email, linking them to it.
    Email(&'a ExternalIdentity),
}

/// A provider's person arriving at an account.
struct Arrival<'a> {
    account: Id,
    provider: &'a Provider,
    via: Via<'a>,
}

/// Signs `account` in, or asks for its second factor as a password sign-in
/// does: the challenge goes to `/auth/2fa/verify`, which passwords being
/// off doesn't refuse for it (`method: external`) while the provider is
/// still offered, and while the account still holds the link it came
/// through. A person to link to the account by a verified email
/// (`Via::Email`) is linked once the account is signed in to: now, or with
/// the second factor, so someone without it gets no link either.
async fn sign_in(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    arrival: Arrival<'_>,
    client: SessionKind,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<Outcome> {
    let Arrival {
        account,
        provider,
        via,
    } = arrival;
    let link = match via {
        Via::Email(identity) => Some(identity),
        Via::Link(_) => None,
    };
    if service::two_factor(&mut *conn, account).await? {
        let through = match via {
            Via::Link(id) => Some(id),
            Via::Email(_) => None,
        };
        let challenge = service::issue_token(
            conn,
            state,
            account,
            TokenPurpose::MfaChallenge,
            auth::CHALLENGE_TTL,
            json!({
                "client": client, "method": "external", "provider": provider.id,
                "link": link, "identity": through,
            }),
        )
        .await?;
        return Ok(Outcome::TwoFactor { challenge });
    }
    if let Some(identity) = link {
        service::lock_account(conn, account).await?;
        // The address hears of the new way in, once.
        let id = resolve::link(conn, state, account, identity).await?;
        links::tell_added(conn, state, account, &identity.provider, id).await?;
    }
    let session = auth::start_session(conn, state, account, client, ip, headers).await?;
    Ok(Outcome::SignedIn {
        session,
        new_account: false,
    })
}

/// Makes the account, linked to the provider's person and with no
/// password, and signs it in.
async fn sign_up(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    signup: &Signup,
    identity: &ExternalIdentity,
    client: SessionKind,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<Outcome> {
    let (account_id, profile) =
        auth::create_account(conn, state, signup, Credential::External(identity)).await?;
    state
        .ext::<SignupChecks>()
        .joined(state, conn, &signup.attempt, account_id, profile.id)
        .await?;
    let ttl = state.settings().get::<IdentitySettings>().session_ttl();
    let session = service::create_session(
        conn,
        state,
        account_id,
        client,
        Some(profile.id),
        &client_info(ip, headers),
        ttl,
    )
    .await?;
    Ok(Outcome::SignedIn {
        session,
        new_account: true,
    })
}

#[derive(Deserialize, ToSchema)]
pub struct ExternalSignupRequest {
    /// The `token` of a `signup_required` answer.
    pub token: String,
    pub display_name: String,
    pub handle: Option<String>,
    /// Only when the provider gave none (`email_required`); otherwise the
    /// account takes the provider's address.
    pub email: Option<String>,
    /// The new member's language, a BCP 47 tag; absent, the provider's, or
    /// the site's default.
    pub locale: Option<String>,
    /// An invitation code; absent, the one the sign-in started with.
    pub invite: Option<String>,
    /// Values of the person fields shown at sign-up (`GET
    /// /profiles/fields?kind=person`); the required ones must be given.
    #[serde(default)]
    pub fields: Vec<FieldInput>,
}

/// Finishes a sign-up through a provider with the form `identity.external_signup`:
/// makes the account, with no password and linked to the provider, and
/// signs it in. An address the provider verified (and whose word on it
/// the site takes) is the account's verified; any other is sent a link.
/// The token works until it succeeds or 30 minutes pass.
#[utoipa::path(
    post,
    path = "/auth/external/complete",
    tag = "auth",
    operation_id = "completeExternalSignup", security((), ("session" = []), ("bearer" = [])),
    request_body = ExternalSignupRequest,
    responses(
        (status = 200, body = ExternalResult),
        (status = 401, description = "`signup_token_invalid`: unknown, used or expired.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`registration_closed`, `external_signup_off` or `provider_disabled`, if changed since; a sign-up's own checks may refuse it too (`invite_required`).", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`email_taken`, `handle_taken`, `field_value_taken`; `external_link_required` when an account took the provider's address since; `contended`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn complete(
    State(state): State<AppState>,
    Ext(signup_checks): Ext<SignupChecks>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(request): Json<ExternalSignupRequest>,
) -> ApiResult<Response> {
    rate::hit(
        state.db(),
        &format!("external-signup:ip:{}", ip.key()),
        30,
        10 * MINUTE,
    )
    .await?;
    if request.token.is_empty() || request.token.len() > flow::MAX_PARAM_LEN {
        return Err(Error::unauthenticated_because("signup_token_invalid").into());
    }
    // Read, and what it asks checked, with no connection held: the checks
    // take their own. The transaction then locks the token and spends it.
    let Some(held) = resolve::held_signup(
        &mut *state.db().rw().acquire().await?,
        &state,
        &request.token,
    )
    .await?
    else {
        return Err(Error::unauthenticated_because("signup_token_invalid").into());
    };
    let identity = held.identity;
    let providers = registry(&state)?;
    let p = providers
        .get(&identity.provider)
        .ok_or_else(provider_unknown)?;
    require_offered(&state, p)?;
    require_signup(&state, p)?;
    count_signup(&state, ip).await?;
    if resolve::owner(&mut *state.db().rw().acquire().await?, &identity)
        .await?
        .is_some()
    {
        return Err(Error::conflict("contended").into());
    }
    if let Some(email) = &identity.email
        && service::find_account_by_email(state.db(), email)
            .await?
            .is_some()
    {
        return Err(Error::conflict("external_link_required").into());
    }
    let settings = state.settings().get::<IdentitySettings>();
    let input = SignupInput {
        email: identity.email.clone().or(request.email).unwrap_or_default(),
        password: None,
        display_name: request.display_name,
        handle: request.handle,
        locale: request.locale.or_else(|| served_locale(&identity)),
        client: held.client.into(),
        invite: request
            .invite
            .filter(|code| !code.trim().is_empty())
            .or(held.invite),
        fields: request.fields,
    };
    let signup = Signup::check(&state, &settings, input, ip)?;
    signup_checks.check(&state, &signup.attempt).await?;
    let mut tx = state.db().rw().begin().await?;
    // Another request with the token may have spent it meanwhile.
    let Some(held) = resolve::held_signup(&mut tx, &state, &request.token).await? else {
        return Err(Error::unauthenticated_because("signup_token_invalid").into());
    };
    let outcome = sign_up(
        &mut tx,
        &state,
        &signup,
        &identity,
        held.client,
        ip,
        &headers,
    )
    .await?;
    resolve::spend_signup(&mut tx, held.flow).await?;
    tx.commit().await?;
    Ok(respond(&state, outcome).into_response())
}
