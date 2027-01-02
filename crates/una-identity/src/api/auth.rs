//! Registration, sign-in, two-factor verification, sign-out, email
//! verification and password reset.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::{Error, Id};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Problem};
use una_kernel::{AppState, publish, rate};
use una_mail::SendEmail;
use utoipa::ToSchema;

use super::{ClientKind, SessionInfo, client_info, session_parts, with_cookies};
use crate::crypto::{self, PasswordCheck};
use crate::events::{AccountRegistered, ProfileCreated};
use crate::fields::{
    FieldAudience, FieldInput, FieldsForm, FieldsSave, FieldsWrite, ProfileFields,
};
use crate::model::{AccountStatus, ProfileKind, ProfileStatus, SessionKind, TokenPurpose};
use crate::service::{self, ImagePath, Profile, Validator};
use crate::signup::{SignupAttempt, SignupChecks};
use crate::viewer::{MaybeViewer, Viewer, clear_cookies};
use crate::{Identity, IdentitySettings, totp};

pub(super) const VERIFY_TTL: Duration = Duration::from_hours(48);
const RESET_TTL: Duration = Duration::from_hours(1);
pub(crate) const CHALLENGE_TTL: Duration = Duration::from_mins(5);
pub(super) const MAX_CODE_ATTEMPTS: i32 = 5;
const MINUTE: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);

/// Whether the site signs people in with passwords (`sign_in.password`).
pub(super) fn passwords_on(state: &AppState) -> bool {
    state
        .settings()
        .get::<crate::external::SignInSettings>()
        .password
}

/// Refuses a password sign-in or sign-up on a site that turned
/// passwords off (`sign_in.password`), which signs people in only through
/// providers.
fn require_password_sign_in(state: &AppState) -> una_core::Result<()> {
    if passwords_on(state) {
        Ok(())
    } else {
        Err(Error::forbidden("password_sign_in_off"))
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
    pub handle: Option<String>,
    /// The new member's language, a BCP 47 tag: normally the device's.
    /// One the site doesn't serve, itself or by its language (`GET
    /// /i18n`), becomes the site's default; absent is the default too.
    pub locale: Option<String>,
    #[serde(default)]
    pub client: ClientKind,
    /// An invitation code, from the link in an invitation email.
    pub invite: Option<String>,
    /// Values of the person fields shown at sign-up (`GET
    /// /profiles/fields?kind=person`); the required ones must be given.
    #[serde(default)]
    pub fields: Vec<FieldInput>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Registered {
    pub account_id: Id,
    pub profile: Profile,
    pub session: SessionInfo,
}

/// Creates an account with a person profile and signs it in. A
/// verification email goes out; until it's confirmed the account may act
/// only as `unconfirmed` if the site requires verified emails.
#[utoipa::path(
    post,
    path = "/auth/register",
    tag = "auth",
    operation_id = "register", security((), ("session" = []), ("bearer" = [])),
    request_body = RegisterRequest,
    responses(
        (status = 201, body = Registered),
        (status = 403, description = "`registration_closed`, or `password_sign_in_off` on a site that signs people in only through providers.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`email_taken`, `handle_taken` or `field_value_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn register(
    State(state): State<AppState>,
    Ext(checks): Ext<SignupChecks>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(request): Json<RegisterRequest>,
) -> ApiResult<Response> {
    require_password_sign_in(&state)?;
    let settings = state.settings().get::<IdentitySettings>();
    if !settings.allow_registration {
        return Err(Error::forbidden("registration_closed").into());
    }
    rate::hit(state.db(), &format!("register:ip:{}", ip.key()), 10, HOUR).await?;
    let password = request.password.clone();
    let signup = Signup::check(&state, &settings, request.into(), ip)?;
    checks.check(&state, &signup.attempt).await?;
    let password_hash = crypto::hash_password(password).await?;

    let mut tx = state.db().rw().begin().await?;
    let (account_id, profile) = create_account(
        &mut tx,
        &state,
        &signup,
        Credential::Password(password_hash),
    )
    .await?;
    checks
        .joined(&state, &mut tx, &signup.attempt, account_id, profile.id)
        .await?;
    let session = service::create_session(
        &mut tx,
        &state,
        account_id,
        signup.client.into(),
        Some(profile.id),
        &client_info(ip, &headers),
        settings.session_ttl(),
    )
    .await?;
    tx.commit().await?;

    let (session, cookies) = session_parts(&state, session);
    Ok(with_cookies(
        StatusCode::CREATED,
        Registered {
            account_id,
            profile,
            session,
        },
        cookies,
    ))
}

/// What a sign-up gives, by a password, through a provider or with a mailed
/// code.
pub(crate) struct SignupInput {
    pub(crate) email: String,
    /// `None` for an account made through a provider or with a mailed code,
    /// which has none.
    pub(crate) password: Option<String>,
    pub(crate) display_name: String,
    pub(crate) handle: Option<String>,
    pub(crate) locale: Option<String>,
    pub(crate) client: ClientKind,
    pub(crate) invite: Option<String>,
    pub(crate) fields: Vec<FieldInput>,
}

impl From<RegisterRequest> for SignupInput {
    fn from(request: RegisterRequest) -> Self {
        Self {
            email: request.email,
            password: Some(request.password),
            display_name: request.display_name,
            handle: request.handle,
            locale: request.locale,
            client: request.client,
            invite: request.invite,
            fields: request.fields,
        }
    }
}

/// A sign-up whose fields have been checked.
pub(crate) struct Signup {
    pub(crate) email: String,
    pub(crate) display_name: String,
    pub(crate) handle: Option<String>,
    pub(crate) locale: String,
    pub(crate) client: ClientKind,
    pub(crate) attempt: SignupAttempt,
    /// The person profile's fields, checked.
    pub(crate) fields: Box<dyn FieldsSave>,
}

impl Signup {
    pub(crate) fn check(
        state: &AppState,
        settings: &IdentitySettings,
        request: SignupInput,
        ip: ClientIp,
    ) -> una_core::Result<Self> {
        let mut v = Validator::default();
        let email = v.check(service::validate_email(&request.email));
        if let Some(password) = &request.password {
            v.check(service::validate_password(
                "password",
                password,
                &request.email,
                settings.min_password_length,
            ));
        }
        let display_name = v.check(service::validate_display_name(&request.display_name));
        let handle = request
            .handle
            .as_deref()
            .and_then(|h| v.check(service::validate_handle(h)));
        // The roles the new account will have, which decide what its
        // fields may set (choosing who sees a value).
        let roles = crate::new_account_roles(settings);
        let fields = state.ext::<ProfileFields>().check(
            state,
            &FieldsWrite {
                kind: ProfileKind::Person,
                form: FieldsForm::Signup,
                roles: &roles,
                inputs: &request.fields,
            },
            v.errors(),
        )?;
        // Clients send the device's language. One the site doesn't serve,
        // itself or by its language, becomes the site's default: an account
        // is never left in a language the site can't word.
        let locale = match request.locale.as_deref() {
            Some(locale) => v
                .check(service::validate_locale(locale))
                .map(|locale| state.wording_locale(&locale)),
            None => Some(state.site_locale()),
        };
        v.finish()?;
        let (Some(email), Some(display_name), Some(locale)) = (email, display_name, locale) else {
            unreachable!("validated above");
        };
        let attempt = SignupAttempt {
            email: email.clone(),
            ip: ip.0.map(|ip| ip.to_string()),
            invite: request.invite.filter(|code| !code.trim().is_empty()),
        };
        Ok(Self {
            email,
            display_name,
            handle,
            locale,
            client: request.client,
            attempt,
            fields,
        })
    }
}

/// How a new account signs in.
pub(crate) enum Credential<'a> {
    /// A password, hashed.
    Password(String),
    /// A provider's person, linked in the same transaction; the account has
    /// no password.
    External(&'a crate::external::flow::ExternalIdentity),
    /// A code mailed to the address, which it just proved; the account has
    /// no password.
    Mailbox,
}

/// The account and its person profile, the verification email, and the
/// events that announce them. An account made through a provider whose
/// verified address it takes (and whose word on it is trusted), or with an
/// invitation that was sent to the address, starts verified, with no email;
/// any other is sent the link.
pub(crate) async fn create_account(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    signup: &Signup,
    credential: Credential<'_>,
) -> ApiResult<(Id, Profile)> {
    let settings = state.settings().get::<IdentitySettings>();
    let account_id = state.new_id()?;
    let profile_id = state.new_id()?;
    let placed = state
        .ext::<crate::SignupPlaces>()
        .place(state, conn, &signup.attempt, &signup.display_name)
        .await?;
    let status = if settings.auto_approve_profiles || placed.approved() {
        ProfileStatus::Active
    } else {
        ProfileStatus::Pending
    };
    let (password_hash, verified) = match &credential {
        Credential::Password(hash) => (Some(hash.as_str()), placed.email_proven),
        Credential::Mailbox => (None, true),
        Credential::External(identity) => (
            None,
            placed.email_proven
                || identity.trusted
                    && identity
                        .email
                        .as_deref()
                        .is_some_and(|email| email.eq_ignore_ascii_case(&signup.email)),
        ),
    };
    let inserted = sqlx::query!(
        "INSERT INTO accounts (id, email, password_hash, password_changed_at, email_verified_at, locale)
         VALUES ($1, $2::text, $3::text, CASE WHEN $3::text IS NOT NULL THEN now() END,
                 CASE WHEN $5 THEN now() END, $4)",
        account_id.get(),
        signup.email,
        password_hash,
        signup.locale,
        verified,
    )
    .execute(&mut *conn)
    .await;
    match inserted {
        Err(e) if service::is_unique_violation(&e, "accounts_email_key") => {
            return Err(Error::conflict("email_taken").into());
        }
        other => other?,
    };
    let profile = insert_profile(
        &mut *conn,
        NewProfile {
            id: profile_id,
            account_id,
            workspace_id: placed.workspace_id,
            workspace_role: placed.role,
            kind: ProfileKind::Person,
            handle: signup.handle.as_deref(),
            display_name: &signup.display_name,
            status,
            visible_to: FieldAudience::Public,
            contactable_by: FieldAudience::Public,
        },
    )
    .await?;
    signup.fields.save(&mut *conn, profile_id).await?;
    if let Credential::External(identity) = credential {
        crate::external::resolve::link(&mut *conn, state, account_id, identity).await?;
    }
    if !verified {
        send_verification(
            &mut *conn,
            state,
            account_id,
            &signup.email,
            &signup.display_name,
            &signup.locale,
            false,
        )
        .await?;
    }
    announce_account(conn, state, account_id, profile_id).await?;
    Ok((account_id, profile))
}

async fn announce_account(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account_id: Id,
    profile_id: Id,
) -> una_core::Result<()> {
    publish(
        &mut *conn,
        state.ids(),
        &AccountRegistered {
            account_id,
            profile_id,
        },
    )
    .await?;
    publish(
        &mut *conn,
        state.ids(),
        &ProfileCreated {
            profile_id,
            account_id,
            kind: ProfileKind::Person,
        },
    )
    .await?;
    Ok(())
}

/// A profile to add to an account.
pub(crate) struct NewProfile<'a> {
    pub(crate) id: Id,
    pub(crate) account_id: Id,
    pub(crate) workspace_id: Id,
    pub(crate) workspace_role: crate::WorkspaceRole,
    pub(crate) kind: ProfileKind,
    pub(crate) handle: Option<&'a str>,
    pub(crate) display_name: &'a str,
    pub(crate) status: ProfileStatus,
    pub(crate) visible_to: FieldAudience,
    pub(crate) contactable_by: FieldAudience,
}

pub(crate) async fn insert_profile(
    conn: &mut sqlx::PgConnection,
    new: NewProfile<'_>,
) -> ApiResult<Profile> {
    let inserted = sqlx::query_as!(
        Profile,
        r#"INSERT INTO profiles (id, account_id, kind, handle, display_name, status, visible_to, contactable_by,
                                 workspace_id, workspace_role)
           VALUES ($1, $2, $3, $4::text, $5, $6, $7, $8, $9, $10)
           RETURNING id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                     handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                  contactable_by AS "contactable_by: FieldAudience""#,
        new.id.get(),
        new.account_id.get(),
        new.kind as ProfileKind,
        new.handle,
        new.display_name,
        new.status as ProfileStatus,
        new.visible_to as FieldAudience,
        new.contactable_by as FieldAudience,
        new.workspace_id.get(),
        new.workspace_role as crate::WorkspaceRole,
    )
    .fetch_one(&mut *conn)
    .await;
    match inserted {
        Err(e) if service::is_unique_violation(&e, "profiles_handle_key") => {
            Err(Error::conflict("handle_taken").into())
        }
        other => Ok(other?),
    }
}

/// Mails `email` the link that confirms it. `change`: the address is one
/// the account asked to change to (`pending_email`), which the link makes
/// the account's; otherwise it is the address in use, which the link
/// confirms.
pub(super) async fn send_verification(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account_id: Id,
    email: &str,
    name: &str,
    locale: &str,
    change: bool,
) -> ApiResult<()> {
    let token = service::issue_token(
        conn,
        state,
        account_id,
        TokenPurpose::EmailVerify,
        VERIFY_TTL,
        // The address this link confirms: after a change, only the new one's link counts.
        json!({ "email": email, "change": change }),
    )
    .await?;
    let link = format!(
        "{}/verify-email?token={token}",
        state.config().http.app_url()
    );
    SendEmail {
        to: email.to_owned(),
        locale: locale.to_owned(),
        template: "identity.email.verify".into(),
        args: BTreeMap::from([("name".into(), name.to_owned()), ("link".into(), link)]),
        ..Default::default()
    }
    .queue(conn, state.ids())
    .await?;
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub client: ClientKind,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum LoginResult {
    SignedIn {
        session: SessionInfo,
    },
    /// Send a code from the authenticator app (or a recovery code) to
    /// `/auth/2fa/verify` with this challenge within five minutes.
    TwoFactorRequired {
        challenge: String,
    },
}

/// Signs in with email and password.
#[utoipa::path(
    post,
    path = "/auth/login",
    tag = "auth",
    operation_id = "login", security((), ("session" = []), ("bearer" = [])),
    request_body = LoginRequest,
    responses(
        (status = 200, body = LoginResult),
        (status = 401, description = "`invalid_credentials`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`account_suspended`, or `password_sign_in_off` on a site that signs people in only through providers.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn login(
    State(state): State<AppState>,
    Ext(identity): Ext<Identity>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(request): Json<LoginRequest>,
) -> ApiResult<Response> {
    require_password_sign_in(&state)?;
    let email_key = request.email.trim().to_lowercase();
    rate::hit(
        state.db(),
        &format!("login:ip:{}", ip.key()),
        30,
        10 * MINUTE,
    )
    .await?;
    // Per address and email, so one visitor guessing can't lock the owner out from
    // elsewhere; the wider count bounds guessing from many addresses.
    rate::hit(
        state.db(),
        &format!("login:email:{email_key}:{}", ip.key()),
        10,
        15 * MINUTE,
    )
    .await?;
    rate::hit(
        state.db(),
        &format!("login:email:{email_key}"),
        50,
        15 * MINUTE,
    )
    .await?;

    let account = service::find_account_by_email(state.db(), &request.email).await?;
    let check = crypto::verify_password(
        request.password.clone(),
        account.as_ref().and_then(|a| a.password_hash.clone()),
        identity.dummy_hash.clone(),
    )
    .await?;
    let account = match (account, check) {
        (Some(account), PasswordCheck::Valid | PasswordCheck::ValidNeedsRehash)
            if account.status != AccountStatus::Deleted =>
        {
            account
        }
        _ => return Err(Error::unauthenticated_because("invalid_credentials").into()),
    };
    if account.status == AccountStatus::Suspended {
        return Err(Error::forbidden("account_suspended").into());
    }
    if check == PasswordCheck::ValidNeedsRehash {
        let hash = crypto::hash_password(request.password).await?;
        sqlx::query!(
            "UPDATE accounts SET password_hash = $2 WHERE id = $1",
            account.id.get(),
            hash
        )
        .execute(state.db().rw())
        .await?;
    }

    let mut tx = state.db().rw().begin().await?;
    if account.totp_enabled {
        let challenge = service::issue_token(
            &mut tx,
            &state,
            account.id,
            TokenPurpose::MfaChallenge,
            CHALLENGE_TTL,
            json!({ "client": SessionKind::from(request.client), "method": "password" }),
        )
        .await?;
        tx.commit().await?;
        return Ok(Json(LoginResult::TwoFactorRequired { challenge }).into_response());
    }
    let result = start_session(
        &mut tx,
        &state,
        account.id,
        request.client.into(),
        ip,
        &headers,
    )
    .await?;
    tx.commit().await?;
    let (session, cookies) = session_parts(&state, result);
    Ok(with_cookies(
        StatusCode::OK,
        LoginResult::SignedIn { session },
        cookies,
    ))
}

pub(crate) async fn start_session(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account_id: Id,
    kind: SessionKind,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<service::NewSession> {
    let profile = service::default_profile(conn, account_id).await?;
    let ttl = state.settings().get::<IdentitySettings>().session_ttl();
    Ok(service::create_session(
        conn,
        state,
        account_id,
        kind,
        profile,
        &client_info(ip, headers),
        ttl,
    )
    .await?)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TwoFactorRequest {
    pub challenge: String,
    /// Six-digit authenticator code, or a recovery code.
    pub code: String,
}

/// Completes a sign-in that needs a second factor.
#[utoipa::path(
    post,
    path = "/auth/2fa/verify",
    tag = "auth",
    operation_id = "verifyTwoFactor", security((), ("session" = []), ("bearer" = [])),
    request_body = TwoFactorRequest,
    responses(
        (status = 200, body = LoginResult),
        (status = 401, description = "`invalid_code`, or `invalid_token`: the challenge is unknown, spent or expired, or the provider's person it signs in is no longer linked to the account.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`password_sign_in_off`: the site turned passwords off after the challenge was issued; `provider_disabled`: the provider a sign-in came through was switched off since; `account_suspended` or `account_not_active`: the account was suspended or deleted since.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`contended`: the provider's person this sign-in links was linked to an account since.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn verify_two_factor(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(request): Json<TwoFactorRequest>,
) -> ApiResult<Response> {
    rate::hit(state.db(), &format!("2fa:ip:{}", ip.key()), 30, 10 * MINUTE).await?;
    let mut tx = state.db().rw().begin().await?;
    let Some(challenge) =
        service::find_token(&mut tx, TokenPurpose::MfaChallenge, &request.challenge).await?
    else {
        return Err(Error::unauthenticated_because("invalid_token").into());
    };
    let link = check_challenge(&mut tx, &state, &challenge).await?;
    let kind: SessionKind =
        serde_json::from_value(challenge.data["client"].clone()).unwrap_or(SessionKind::Web);
    // Each sign-in gets a fresh challenge, so codes are also counted per
    // account. A wrong code commits the count with the attempt; anything
    // answered without a commit must not tell whether the code was right.
    rate::hit_in(
        &mut *tx,
        &format!("2fa:account:{}", challenge.account_id),
        10,
        HOUR,
    )
    .await?;

    if !check_second_factor(&mut tx, &state, challenge.account_id, &request.code).await? {
        let attempts = challenge.attempts + 1;
        sqlx::query!(
            "UPDATE auth_tokens SET attempts = $2::int, used_at = CASE WHEN $2::int >= $3::int THEN now() END WHERE id = $1",
            challenge.id.get(),
            attempts,
            MAX_CODE_ATTEMPTS,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Err(Error::unauthenticated_because("invalid_code").into());
    }

    service::use_token(&mut tx, challenge.id).await?;
    if let Some(identity) = &link {
        let id =
            crate::external::resolve::link(&mut tx, &state, challenge.account_id, identity).await?;
        crate::external::links::tell_added(
            &mut tx,
            &state,
            challenge.account_id,
            &identity.provider,
            id,
        )
        .await?;
    }
    let session = start_session(&mut tx, &state, challenge.account_id, kind, ip, &headers).await?;
    tx.commit().await?;
    let (session, cookies) = session_parts(&state, session);
    Ok(with_cookies(
        StatusCode::OK,
        LoginResult::SignedIn { session },
        cookies,
    ))
}

/// Whether a challenge may still finish its sign-in; the person it links,
/// if any.
async fn check_challenge(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    challenge: &service::OpenToken,
) -> ApiResult<Option<crate::external::flow::ExternalIdentity>> {
    // The second step of a password sign-in is one too: a challenge issued
    // before passwords were turned off doesn't complete. Every challenge
    // so far is a password sign-in's, those issued before `method` was
    // recorded included.
    // A provider's likewise: one switched off since doesn't finish its
    // sign-ins, as its callback wouldn't.
    // A recovery's needs neither: the mailed link it came from proved the
    // mailbox.
    let method = challenge.data["method"].as_str().unwrap_or("password");
    match method {
        "external" => super::external::require_offered_id(
            state,
            challenge.data["provider"].as_str().unwrap_or_default(),
        )?,
        "recovery" => {}
        "email_code" => super::email_code::require_email_code(state)?,
        _ => require_password_sign_in(state)?,
    }
    // A person to link by a verified email, linked only now that the
    // account's second factor was given too.
    let link: Option<crate::external::flow::ExternalIdentity> =
        serde_json::from_value(challenge.data["link"].clone()).unwrap_or(None);
    // A sign-in through a link finishes only while the account still has
    // that link: a recovery may have dropped it since.
    if method == "external" && link.is_none() {
        let identity = challenge.data["identity"]
            .as_str()
            .and_then(|id| id.parse::<Id>().ok());
        let Some(identity) = identity else {
            return Err(Error::unauthenticated_because("invalid_token").into());
        };
        if !crate::external::resolve::holds(&mut *conn, challenge.account_id, identity).await? {
            return Err(Error::unauthenticated_because("invalid_token").into());
        }
    }
    // Nor for an account suspended since the challenge was issued.
    match service::find_account(&mut *conn, challenge.account_id)
        .await?
        .status
    {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(Error::forbidden("account_suspended").into()),
        AccountStatus::Deleted => return Err(Error::forbidden("account_not_active").into()),
    }
    Ok(link)
}

/// Accepts a TOTP code (once per time step) or an unused recovery code. Locks
/// the account first ([`service::lock_account`]): the two kinds of code lock
/// different rows, and what turns two-factor off locks both.
pub(crate) async fn check_second_factor(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account_id: Id,
    code: &str,
) -> ApiResult<bool> {
    service::lock_account(conn, account_id).await?;
    let code = code.trim();
    if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        let Some(credential) = sqlx::query!(
            "SELECT secret_enc, last_used_step FROM totp_credentials
             WHERE account_id = $1 AND enabled_at IS NOT NULL FOR UPDATE",
            account_id.get(),
        )
        .fetch_optional(&mut *conn)
        .await?
        else {
            return Ok(false);
        };
        let secret = state.ext::<Identity>().keys.open(&credential.secret_enc)?;
        let now_step = totp::step_at(state.clock().now().timestamp());
        let Some(step) = totp::verify(&secret, code, now_step, credential.last_used_step) else {
            return Ok(false);
        };
        sqlx::query!(
            "UPDATE totp_credentials SET last_used_step = $2 WHERE account_id = $1",
            account_id.get(),
            step
        )
        .execute(&mut *conn)
        .await?;
        return Ok(true);
    }
    let normalized: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let used = sqlx::query!(
        "UPDATE recovery_codes SET used_at = now()
         WHERE account_id = $1 AND code_hash = $2 AND used_at IS NULL",
        account_id.get(),
        crypto::hash_token(&normalized),
    )
    .execute(&mut *conn)
    .await?;
    Ok(used.rows_affected() == 1)
}

/// Ends the current session.
#[utoipa::path(post, path = "/auth/logout", tag = "auth", operation_id = "logout", security((), ("session" = []), ("bearer" = [])), responses((status = 204)))]
pub(crate) async fn logout(
    State(state): State<AppState>,
    viewer: MaybeViewer,
) -> ApiResult<Response> {
    if let Some(viewer) = viewer.0 {
        sqlx::query!(
            "UPDATE sessions SET revoked_at = now() WHERE id = $1",
            viewer.session_id.get()
        )
        .execute(state.db().rw())
        .await?;
        crate::forget_sessions(&state, viewer.account_id);
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in clear_cookies(&state) {
        response
            .headers_mut()
            .append(axum::http::header::SET_COOKIE, cookie);
    }
    Ok(response)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TokenRequest {
    /// The token from the emailed link.
    pub token: String,
}

/// Confirms the email address from a verification link. Doesn't sign in.
/// A link mailed to an address the account asked to change to makes it the
/// account's, confirmed, and tells the address it replaces.
#[utoipa::path(
    post,
    path = "/auth/email/verify",
    tag = "auth",
    operation_id = "verifyEmail", security((), ("session" = []), ("bearer" = [])),
    request_body = TokenRequest,
    responses(
        (status = 204),
        (status = 401, description = "`invalid_token`: unknown, used or expired, for an address the account no longer has, or for a change cancelled or asked again since.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`email_taken`: another account took the new address since the change was asked.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn verify_email(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(request): Json<TokenRequest>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    let Some(token) =
        service::find_token(&mut tx, TokenPurpose::EmailVerify, &request.token).await?
    else {
        return Err(Error::unauthenticated_because("invalid_token").into());
    };
    service::use_token(&mut tx, token.id).await?;
    // Links sent before the address changed don't confirm the new one.
    let address = token.data.get("email").and_then(|e| e.as_str());
    if token
        .data
        .get("change")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
    {
        super::account::finish_email_change(&mut tx, &state, ip, token.account_id, address).await?;
        tx.commit().await?;
        crate::forget_sessions(&state, token.account_id);
        return Ok(StatusCode::NO_CONTENT);
    }
    let confirmed = sqlx::query!(
        "UPDATE accounts SET email_verified_at = COALESCE(email_verified_at, now()), updated_at = now()
         WHERE id = $1 AND ($2::text IS NULL OR email = ($2::text)::citext)",
        token.account_id.get(),
        address,
    )
    .execute(&mut *tx)
    .await?;
    if confirmed.rows_affected() == 0 {
        return Err(Error::unauthenticated_because("invalid_token").into());
    }
    tx.commit().await?;
    crate::forget_sessions(&state, token.account_id);
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a new verification email to the signed-in account: to the address
/// it asked to change to while that change waits, else to its own while
/// that is unconfirmed. Three an hour.
#[utoipa::path(post, path = "/auth/email/resend", tag = "auth", operation_id = "resendVerification", responses((status = 202), (status = 204, description = "Already verified, and no change waits.")))]
pub(crate) async fn resend_verification(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    let (to, change) = match account.pending_email {
        Some(pending) => (pending, true),
        None if account.email_verified => return Ok(StatusCode::NO_CONTENT),
        None => (account.email.clone(), false),
    };
    rate::hit(
        state.db(),
        &format!("verify:account:{}", viewer.account_id),
        3,
        HOUR,
    )
    .await?;
    let name = service::mail_name(state.db().rw(), viewer.account_id).await?;
    let mut tx = state.db().rw().begin().await?;
    if change {
        // The link is new, and so is how long it works.
        sqlx::query!(
            "UPDATE accounts SET pending_email_until = now() + make_interval(secs => $2)
             WHERE id = $1 AND pending_email IS NOT NULL",
            account.id.get(),
            VERIFY_TTL.as_secs_f64(),
        )
        .execute(&mut *tx)
        .await?;
    }
    send_verification(
        &mut tx,
        &state,
        account.id,
        &to,
        &name,
        &account.locale,
        change,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ForgotPasswordRequest {
    pub email: String,
}

/// Emails a reset link if an account uses that address. Always answers 202
/// so it can't be used to find out which emails have accounts. On a site
/// that turned passwords off the link recovers the account instead
/// (`resetPassword` without a password): the mailbox's holder takes it
/// back from anyone a provider let in without proving the address. An
/// account linked to a provider still offered that vouches for its address
/// gets no link there: the mail names the provider to sign in through.
#[utoipa::path(
    post, path = "/auth/password/forgot", tag = "auth", operation_id = "forgotPassword",
    security((), ("session" = []), ("bearer" = [])), request_body = ForgotPasswordRequest,
    responses(
        (status = 202),
    ),
)]
pub(crate) async fn forgot_password(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(request): Json<ForgotPasswordRequest>,
) -> ApiResult<StatusCode> {
    // With passwords off the mail recovers the account rather than
    // resetting a password: the way back for the mailbox's holder when
    // someone signed up with their address through a provider that never
    // proved it (docs/sign-in-providers.md, "Links that vouch").
    let passwords = passwords_on(&state);
    rate::hit(state.db(), &format!("forgot:ip:{}", ip.key()), 10, HOUR).await?;
    let email_key = request.email.trim().to_lowercase();
    if rate::hit(state.db(), &format!("forgot:email:{email_key}"), 3, HOUR)
        .await
        .is_err()
    {
        return Ok(StatusCode::ACCEPTED);
    }
    let Some(account) = service::find_account_by_email(state.db(), &request.email).await? else {
        return Ok(StatusCode::ACCEPTED);
    };
    if account.status != AccountStatus::Active {
        return Ok(StatusCode::ACCEPTED);
    }
    let name = service::mail_name(state.db().rw(), account.id).await?;
    let mut tx = state.db().rw().begin().await?;
    if !passwords {
        // A mail alone never stands for a provider that still vouches for
        // the address: it would skip the provider's own checks (its second
        // factor, its conditional access) and outlive the provider turning
        // the person off. The mail names the provider instead, with no
        // link, and the answer is the same.
        let providers = crate::external::resolve::vouching_providers(
            &mut tx,
            &state,
            account.id,
            &account.email,
        )
        .await?;
        if !providers.is_empty() {
            SendEmail {
                to: account.email.clone(),
                locale: account.locale.clone(),
                template: "identity.email.recover_with_provider".into(),
                args: BTreeMap::from([
                    ("name".into(), name),
                    ("provider".into(), providers.join(", ")),
                ]),
                ..Default::default()
            }
            .queue(&mut tx, state.ids())
            .await?;
            tx.commit().await?;
            return Ok(StatusCode::ACCEPTED);
        }
    }
    let token = service::issue_token(
        &mut tx,
        &state,
        account.id,
        TokenPurpose::PasswordReset,
        RESET_TTL,
        // The address it went to: only that one is confirmed by it.
        json!({ "email": account.email }),
    )
    .await?;
    let (template, page) = if passwords {
        ("identity.email.reset", "reset-password")
    } else {
        ("identity.email.recover", "recover-account")
    };
    SendEmail {
        to: account.email.clone(),
        locale: account.locale.clone(),
        template: template.into(),
        args: BTreeMap::from([
            ("name".into(), name),
            (
                "link".into(),
                format!("{}/{page}?token={token}", state.config().http.app_url()),
            ),
        ]),
        ..Default::default()
    }
    .queue(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize, ToSchema)]
pub struct ResetPasswordRequest {
    pub token: String,
    /// The new password. Required where the site signs people in with
    /// passwords; left out where it turned them off, which recovers the
    /// account instead (`password_sign_in_off` if one is given).
    #[serde(default)]
    pub password: Option<String>,
    /// The session a recovery starts. A reset that sets a password starts
    /// none.
    #[serde(default)]
    pub client: ClientKind,
}

/// Sets a new password from a reset link and signs out every session. The
/// link proves the mailbox, so the address is confirmed if it was the one
/// mailed, and the account's links to sign-in providers that never vouched
/// for its address go too: their provider didn't verify it, or isn't
/// trusted to. When such a link went, or the account has no password and
/// the link is what confirms the address, the authenticator and recovery
/// codes go as well, since whoever set them may never have proved it, and
/// a mail tells the address so. Open two-factor challenges and mailed
/// confirmations are retired with the sessions. Where passwords are off it
/// recovers the account the same way without setting one, clears any it
/// had, and signs the mailbox's holder in (`200`, or a two-factor challenge
/// if the account keeps one): from there they link a provider, change the
/// address or delete the account, confirming by mail. An account linked to
/// a provider still offered that vouches for its address isn't recovered
/// there (`sign_in_with_provider`): its holder signs in through it.
#[utoipa::path(
    post,
    path = "/auth/password/reset",
    tag = "auth",
    operation_id = "resetPassword", security((), ("session" = []), ("bearer" = [])),
    request_body = ResetPasswordRequest,
    responses(
        (status = 200, description = "The account was recovered (passwords off): signed in, or a second factor is asked.", body = LoginResult),
        (status = 204, description = "The password was set."),
        (status = 401, description = "`invalid_token`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`password_sign_in_off`: a password was given on a site that signs people in only through providers; `account_suspended` or `account_not_active`: an account that isn't active isn't recovered; `sign_in_with_provider`: the account is linked to a provider the site offers that vouches for its address, and signs in through it.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The password is too weak, or missing.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn reset_password(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(request): Json<ResetPasswordRequest>,
) -> ApiResult<Response> {
    let passwords = passwords_on(&state);
    if !passwords && request.password.is_some() {
        return Err(Error::forbidden("password_sign_in_off").into());
    }
    let mut tx = state.db().rw().begin().await?;
    let Some(token) =
        service::find_token(&mut tx, TokenPurpose::PasswordReset, &request.token).await?
    else {
        return Err(Error::unauthenticated_because("invalid_token").into());
    };
    let account = service::find_account(&mut *tx, token.account_id).await?;
    let hash = reset_hash(&mut tx, &state, &account, request.password, passwords).await?;

    service::use_token(&mut tx, token.id).await?;
    // The link proves the mailbox it went to, as a verification link does:
    // a recovered account then links by its address. One mailed before
    // the address changed doesn't confirm the new one. `confirmed` is
    // whether this link is what confirms it.
    let address = token.data.get("email").and_then(|e| e.as_str());
    let confirmed = sqlx::query_scalar!(
        r#"UPDATE accounts a SET password_hash = $2, password_changed_at = now(), updated_at = now(),
                email_verified_at = CASE WHEN a.email = ($3::text)::citext
                                         THEN COALESCE(a.email_verified_at, now())
                                         ELSE a.email_verified_at END
           FROM (SELECT email_verified_at FROM accounts WHERE id = $1 FOR NO KEY UPDATE) before
           WHERE a.id = $1
           RETURNING (before.email_verified_at IS NULL AND a.email_verified_at IS NOT NULL) AS "confirmed!""#,
        account.id.get(),
        hash,
        address,
    )
    .fetch_one(&mut *tx)
    .await?;
    let dropped = retire_ways_in(&mut tx, &state, &account).await?;
    // Whether whoever turned the second factor on may never have proved
    // the address: someone came in by a link that doesn't vouch for it
    // (just dropped, whether or not its provider verified the link's own
    // address: a squatter's verified link to her own mailbox, from which
    // she changed the account's address to someone else's, looks like an
    // owner's), or the account had no password and nobody had confirmed
    // the address before this link. Their second factor would keep the
    // holder out, so it goes. Otherwise it stays, also for an address
    // never verified, or a phished mailbox alone would take an account
    // that had two-factor on.
    let squatted = dropped > 0 || (confirmed && account.password_hash.is_none());
    if squatted && service::forget_second_factor(&mut tx, account.id).await? {
        tell_two_factor_off(&mut tx, &state, &account, token.id).await?;
    }
    if passwords {
        // Told as a new password from settings is, under a key of its own
        // (the reset's own, the link, keys the mail about the second
        // factor): someone who can read the mailbox can set it too.
        tell_password_reset(&mut tx, &state, &account, &ip).await?;
        tx.commit().await?;
        crate::forget_sessions(&state, account.id);
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    // A recovery signs the mailbox's holder in: the link proved it, and
    // the account may have no other way in left (no provider links by its
    // address, or the only link went).
    let kind = SessionKind::from(request.client);
    if !squatted && account.totp_enabled {
        let challenge = service::issue_token(
            &mut tx,
            &state,
            account.id,
            TokenPurpose::MfaChallenge,
            CHALLENGE_TTL,
            json!({ "client": kind, "method": "recovery" }),
        )
        .await?;
        tx.commit().await?;
        crate::forget_sessions(&state, account.id);
        return Ok(Json(LoginResult::TwoFactorRequired { challenge }).into_response());
    }
    let session = start_session(&mut tx, &state, account.id, kind, ip, &headers).await?;
    tx.commit().await?;
    crate::forget_sessions(&state, account.id);
    let (session, cookies) = session_parts(&state, session);
    Ok(with_cookies(
        StatusCode::OK,
        LoginResult::SignedIn { session },
        cookies,
    ))
}

/// The new password's hash; `None` for a recovery, which only an active
/// account that no vouching provider signs in gets.
async fn reset_hash(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: &service::AccountRow,
    password: Option<String>,
    passwords: bool,
) -> ApiResult<Option<String>> {
    let settings = state.settings().get::<IdentitySettings>();
    Ok(match password {
        Some(password) if passwords => {
            let mut v = Validator::default();
            v.check(service::validate_password(
                "password",
                &password,
                &account.email,
                settings.min_password_length,
            ));
            v.finish()?;
            Some(crypto::hash_password(password).await?)
        }
        // Recovery: whoever set a password before never proved the
        // mailbox either, and it would let them in once passwords are on
        // again. It signs the holder in, so only an active account is
        // recovered.
        _ if !passwords => {
            match account.status {
                AccountStatus::Active => {}
                AccountStatus::Suspended => {
                    return Err(Error::forbidden("account_suspended").into());
                }
                AccountStatus::Deleted => {
                    return Err(Error::forbidden("account_not_active").into());
                }
            }
            // A link mailed before the account was linked to a provider
            // that vouches for its address (or while passwords were on)
            // doesn't stand for that provider either: it signs in there.
            if !crate::external::resolve::vouching_providers(
                conn,
                state,
                account.id,
                &account.email,
            )
            .await?
            .is_empty()
            {
                return Err(Error::forbidden("sign_in_with_provider").into());
            }
            None
        }
        _ => {
            return Err(Error::invalid("password", "required", "Choose a new password.").into());
        }
    })
}

/// Signs out every session and retires what would sign one back in; how
/// many links to providers that don't vouch for the address went.
pub(super) async fn retire_ways_in(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: &service::AccountRow,
) -> ApiResult<u64> {
    service::revoke_sessions(conn, account.id, None).await?;
    // A challenge someone was holding open, a confirmation mailed to a
    // session, or an app's authorization code not yet exchanged, doesn't
    // outlive the sessions: it would sign them back in.
    service::retire_tokens(conn, account.id, TokenPurpose::MfaChallenge).await?;
    service::retire_tokens(conn, account.id, TokenPurpose::EmailConfirm).await?;
    service::retire_tokens(conn, account.id, TokenPurpose::OauthCode).await?;
    // Whoever reset it holds the mailbox, and has the account now: a
    // provider's person who never proved that address (someone who signed
    // up with it through a provider that doesn't verify it, or a link
    // the address changed away from) loses their way in with the sessions.
    Ok(crate::external::resolve::forget_unvouched(conn, state, account.id, &account.email).await?)
}

pub(super) async fn tell_two_factor_off(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: &service::AccountRow,
    link: Id,
) -> ApiResult<()> {
    // The holder hears of it, once (keyed by the link, spent here).
    let name = service::mail_name(&mut *conn, account.id).await?;
    SendEmail {
        to: account.email.clone(),
        locale: account.locale.clone(),
        template: "identity.email.two_factor_off".into(),
        args: BTreeMap::from([
            ("name".into(), name),
            (
                "link".into(),
                format!(
                    "{}{}",
                    state.config().http.app_url(),
                    super::account::SECURITY_SETTINGS
                ),
            ),
        ]),
        ..Default::default()
    }
    .queue_once(conn, state.ids(), link)
    .await?;
    Ok(())
}

async fn tell_password_reset(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: &service::AccountRow,
    ip: &ClientIp,
) -> ApiResult<()> {
    let first = account.password_hash.is_none();
    super::account::tell(
        conn,
        state,
        account.id,
        (&account.email, &account.locale),
        if first {
            "identity.email.password_set"
        } else {
            "identity.email.password_changed"
        },
        super::account::SECURITY_SETTINGS,
        &[],
    )
    .await?;
    super::account::audit_own(
        conn,
        state,
        account.id,
        None,
        ip,
        "account.password_change",
        json!({ "first": first, "by": "reset" }),
    )
    .await?;
    Ok(())
}
