//! The signed-in account: `/me`, active profile, password, sessions and
//! two-factor setup.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use una_acl::{Acl, Limited, RoleSet};
use una_core::{Error, FieldError, Id};
use una_kernel::http::{ApiError, ApiResult, ClientIp, Ext, Json, Path, Problem};
use una_kernel::{AppState, SiteSettings, rate};
use utoipa::ToSchema;

use crate::crypto::{self, PasswordCheck};
use crate::model::{SessionKind, TokenPurpose};
use crate::service::{self, Profile, Validator};
use crate::viewer::Viewer;
use crate::{Identity, IdentitySettings, totp};

const RECOVERY_CODES: usize = 10;

/// How long a confirmation lets a session make sensitive changes.
pub const CONFIRM_WINDOW_SECS: i64 = 600;

/// Where the mails about how an account signs in send their reader: the
/// app's settings, by section (docs/web-member-settings.md).
pub(crate) const SECURITY_SETTINGS: &str = "/settings/security";
pub(crate) const ACCOUNT_SETTINGS: &str = "/settings/account";

/// Wrong codes a mailed confirmation takes before it stops working.
const MAX_MAIL_CODE_ATTEMPTS: i32 = 5;

/// How often an account may make new recovery codes.
const RECOVERY_CODE_RENEWALS: (u32, std::time::Duration) = (5, std::time::Duration::from_hours(1));

/// `403 confirmation_required` unless this session confirmed it's the
/// account's owner in the last ten minutes (`confirmIdentity`).
async fn require_confirmed(state: &AppState, viewer: &Viewer) -> ApiResult<()> {
    if recently_confirmed(state, viewer.session_id).await? {
        Ok(())
    } else {
        Err(Error::forbidden("confirmation_required").into())
    }
}

/// Mails `to` (an address, and the language to word it in) about a change
/// to how the account signs in, worded by `template` with the account's
/// name and `args`, its button
/// leading to `page` of the app's settings. Queued in the change's
/// transaction, under a key of its own, so its job sends it once however
/// often it runs.
///
/// It names no account, so it stays with the address the account had then:
/// someone who takes an account over may change its password and then its
/// address, and the address it has by the time this is sent would be theirs.
pub(crate) async fn tell(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    (to, locale): (&str, &str),
    template: &str,
    page: &str,
    args: &[(&str, &str)],
) -> una_core::Result<()> {
    let name = service::mail_name(&mut *conn, account).await?;
    let mut all = std::collections::BTreeMap::from([
        ("name".to_owned(), name),
        (
            "link".to_owned(),
            format!("{}{page}", state.config().http.app_url()),
        ),
    ]);
    for (key, value) in args {
        all.insert((*key).to_owned(), (*value).to_owned());
    }
    una_mail::SendEmail {
        to: to.to_owned(),
        locale: locale.to_owned(),
        template: template.into(),
        args: all,
        ..Default::default()
    }
    .queue(conn, state.ids())
    .await?;
    Ok(())
}

/// Records a change the account's owner made to how it signs in, in the
/// change's transaction: `account.<what>`, about the account, by it.
pub(crate) async fn audit_own(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    profile: Option<Id>,
    ip: &ClientIp,
    action: &str,
    details: serde_json::Value,
) -> una_core::Result<()> {
    una_acl::Record {
        action,
        target: account.to_string(),
        details,
        account: Some(account),
        profile,
        ip: ip.0,
        subject: una_acl::Subject::account(account),
        elevation: None,
    }
    .write_in(conn, state.ids())
    .await?;
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Account {
    pub id: Id,
    pub email: String,
    pub email_verified: bool,
    /// The member's language, always one the site serves (`GET /i18n`):
    /// emails and notifications are worded in it, and clients show the
    /// site in it. It is the account's stored choice as the site serves
    /// it: the tag itself, else its base language (`en-US` as `en`), else
    /// the site's default, as when the site switched the chosen language
    /// off or removed it. The stored choice is kept, and answers again
    /// once the site serves it.
    pub locale: String,
    pub two_factor: bool,
    /// Emails about activity (notifications by email), UNA's "receive
    /// updates". Each kind of notification also has its own switch
    /// (`/me/notification-settings`).
    pub email_notifications: bool,
    /// News and announcements from the site, UNA's "receive news".
    pub email_news: bool,
    /// Whether the account has a password. One made through a sign-in
    /// provider has none: where a password is asked (`current_password`,
    /// `password`), it confirms with its provider instead
    /// (`startExternalSignIn` with `purpose: confirm`), and may set a first
    /// password within ten minutes of that.
    pub has_password: bool,
    /// Recovery codes not used yet, for saying when to make new ones
    /// (`POST /me/2fa/recovery-codes`); `null` without two-factor.
    pub recovery_codes_left: Option<u32>,
}

impl Account {
    fn of(state: &AppState, account: service::AccountRow) -> Self {
        Self {
            id: account.id,
            email: account.email,
            email_verified: account.email_verified,
            locale: state.wording_locale(&account.locale),
            two_factor: account.totp_enabled,
            email_notifications: account.email_notifications,
            email_news: account.email_news,
            has_password: account.password_hash.is_some(),
            recovery_codes_left: account
                .recovery_codes_left
                .map(|n| u32::try_from(n).unwrap_or(0)),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Me {
    pub account: Account,
    /// The profile this session acts as.
    pub active_profile_id: Option<Id>,
    /// The account's people and organizations, which a session may act
    /// as; groups it created aren't among them.
    pub profiles: Vec<Profile>,
    pub roles: RoleSet,
    /// Every permission this session holds, for showing or hiding actions:
    /// the member permissions of its roles, then the Studio permissions
    /// (`studio.*`) of its account's Studio roles, which open Studio's
    /// parts and don't change with the acting profile.
    pub permissions: Vec<String>,
    /// The account's Studio roles (`owner`, `operator` and the site's).
    pub studio_roles: Vec<String>,
    /// For web sessions: the token to send as `X-CSRF-Token`.
    pub csrf_token: Option<String>,
    /// Names `roles`, `permissions` and `studio_roles` together: another
    /// value, others. The realtime socket's first `sync` frame says it as it
    /// is then, in its own `rights`, and a later one once it is another, so a
    /// client that got something else here asks again.
    pub rights: String,
    /// Until when this session may make sensitive changes without
    /// confirming again (`confirmIdentity`); `null` when it may not.
    pub confirmed_until: Option<DateTime<Utc>>,
    /// What limits the account now, and what it can do about it; `state`
    /// is `null` in good standing. Clients say why from it (a notice, an
    /// empty feed that names the reason, disabled writes) and keep it
    /// current from the realtime socket's `me` frames.
    pub standing: AccountStanding,
}

/// A standing that limits an account (`Limited`), as codes a client words:
/// the roles it holds meanwhile are only `unconfirmed`, `pending` or
/// `suspended`, so writes it would otherwise make answer
/// `email_unverified`, `profile_pending` or `account_suspended`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountStanding {
    /// `null` in good standing.
    pub state: Option<Limited>,
    /// What the account may do about it: for `unconfirmed`, have the link
    /// sent again (`resendVerification`) or change the address
    /// (`changeEmail`). Nothing for `pending` and `suspended`, which a
    /// moderator lifts.
    pub actions: Vec<StandingAction>,
    /// For `unconfirmed`: the address the link goes to, the one it asked
    /// to change to while that change waits.
    pub email: Option<String>,
    /// When the standing ends by itself. Always `null` for now: a
    /// suspension lasts until a moderator lifts it.
    pub until: Option<DateTime<Utc>>,
}

/// Something an account may do about its standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StandingAction {
    /// `POST /auth/email/resend`, three an hour.
    ResendVerification,
    /// `PUT /me/email`, from the Email settings.
    ChangeEmail,
}

impl AccountStanding {
    fn of(roles: &RoleSet, account: &service::AccountRow) -> Self {
        let state = roles.limited();
        let unconfirmed = state == Some(Limited::Unconfirmed);
        Self {
            state,
            actions: if unconfirmed {
                vec![
                    StandingAction::ResendVerification,
                    StandingAction::ChangeEmail,
                ]
            } else {
                Vec::new()
            },
            email: unconfirmed.then(|| {
                account
                    .pending_email
                    .clone()
                    .unwrap_or_else(|| account.email.clone())
            }),
            until: None,
        }
    }
}

/// The signed-in account, its profiles, roles and permissions. A Studio
/// permission listed here may still be refused with
/// `two_factor_required` where the site asks Studio's users for
/// two-factor authentication (`studio.require_two_factor`).
#[utoipa::path(
    get,
    path = "/me",
    tag = "account",
    operation_id = "getMe",
    responses(
        (status = 200, body = Me),
        (status = 401, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn me(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Me>> {
    Ok(Json(me_of(&state, viewer).await?))
}

/// `/me` for `viewer`, as `getMe` answers it: also what the realtime
/// socket sends in a `me` frame when the account's standing changes.
pub async fn me_of(state: &AppState, viewer: Viewer) -> una_core::Result<Me> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    let profiles = service::load_profiles(state.db(), viewer.account_id).await?;
    let acl = state.ext::<Acl>();
    let studio_roles = viewer.studio_roles.clone();
    let permissions = held(&acl, &viewer).map(str::to_owned).collect();
    let rights = rights_of(state, &viewer);
    let csrf_token = (viewer.session_kind == SessionKind::Web)
        .then(|| state.ext::<Identity>().keys.csrf_token(viewer.session_id));
    let confirmed_until = confirmed_until(state, viewer.session_id).await?;
    let standing = AccountStanding::of(&viewer.roles, &account);
    Ok(Me {
        account: Account::of(state, account),
        active_profile_id: viewer.profile_id,
        profiles,
        roles: viewer.roles,
        permissions,
        studio_roles,
        csrf_token,
        rights,
        confirmed_until,
        standing,
    })
}

/// Every permission `viewer` holds: the member ones, then Studio's.
fn held<'a>(acl: &'a Acl, viewer: &Viewer) -> impl Iterator<Item = &'a str> {
    acl.allowed(&viewer.roles)
        .into_iter()
        .chain(acl.studio_permissions(&viewer.studio_roles))
}

/// `Me.rights` for `viewer` now, read from memory alone.
pub fn rights_of(state: &AppState, viewer: &Viewer) -> String {
    let acl = state.ext::<Acl>();
    let mut held: Vec<&str> = held(&acl, viewer)
        .chain(viewer.roles.iter())
        .chain(viewer.studio_roles.iter().map(String::as_str))
        .collect();
    held.sort_unstable();
    let digest = Sha256::digest(held.join("\n").as_bytes());
    una_kernel::digest::hex(digest.get(..8).unwrap_or_default())
}

/// Until when `session`'s confirmation lets it make sensitive changes, if
/// it still does.
async fn confirmed_until(state: &AppState, session: Id) -> una_core::Result<Option<DateTime<Utc>>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT confirmed_at + make_interval(secs => $2) AS "until!" FROM sessions
           WHERE id = $1 AND confirmed_at > now() - make_interval(secs => $2)"#,
        session.get(),
        CONFIRM_WINDOW_SECS as f64,
    )
    .fetch_optional(state.db().rw())
    .await?)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AccountUpdate {
    /// Emails about activity; absent leaves it as it is.
    pub email_notifications: Option<bool>,
    /// News and announcements from the site; absent leaves it as it is.
    pub email_news: Option<bool>,
    /// The member's language, a BCP 47 tag; absent leaves it as it is. It
    /// is stored as the language the site serves it in: the tag itself, or
    /// its language for a region the site has no messages of (`de-AT` as
    /// `de`).
    pub locale: Option<String>,
}

/// Changes the account's language and email switches; answers the
/// account.
#[utoipa::path(
    patch,
    path = "/me",
    tag = "account",
    operation_id = "updateMe",
    request_body = AccountUpdate,
    responses(
        (status = 200, body = Account),
        (status = 422, description = "`locale_not_served`: the site serves neither that locale nor its language (`GET /i18n` lists those it does).", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_me(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(update): Json<AccountUpdate>,
) -> ApiResult<Json<Account>> {
    let locale = match update.locale.as_deref() {
        Some(locale) => Some(
            service::validate_locale(locale)
                .ok()
                .and_then(|locale| state.resolve_locale(&locale))
                .ok_or_else(|| {
                    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "locale_not_served")
                        .with_detail("The site doesn't serve that language.")
                        .with_errors(vec![FieldError::new(
                            "locale",
                            "locale_not_served",
                            "One of the languages `GET /i18n` lists, or a region of one.",
                        )])
                })?,
        ),
        None => None,
    };
    sqlx::query!(
        "UPDATE accounts SET email_notifications = coalesce($2, email_notifications),
                             email_news = coalesce($3, email_news),
                             locale = coalesce($4, locale), updated_at = now()
         WHERE id = $1",
        viewer.account_id.get(),
        update.email_notifications,
        update.email_news,
        locale,
    )
    .execute(state.db().rw())
    .await?;
    if locale.is_some() {
        // The session carries the language; other servers hear of the
        // change from the database.
        crate::forget_sessions(&state, viewer.account_id);
    }
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    Ok(Json(Account::of(&state, account)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ActiveProfileRequest {
    pub profile_id: Id,
}

/// Switches the profile this session acts as. Each session has its own.
#[utoipa::path(
    put,
    path = "/me/active-profile",
    tag = "account",
    operation_id = "setActiveProfile",
    request_body = ActiveProfileRequest,
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn set_active_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<ActiveProfileRequest>,
) -> ApiResult<Response> {
    let updated = sqlx::query!(
        "UPDATE sessions SET active_profile_id = p.id
         FROM profiles p
         WHERE sessions.id = $1 AND p.id = $2 AND p.account_id = $3 AND p.kind <> 'group'
           AND p.status <> 'deleted'",
        viewer.session_id.get(),
        request.profile_id.get(),
        viewer.account_id.get(),
    )
    .execute(state.db().rw())
    .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::not_found("profile").into());
    }
    crate::forget_sessions(&state, viewer.account_id);
    // Its `Idempotency-Key` is kept as the profile it acts as now, which a
    // retry of the switch comes as.
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .extensions_mut()
        .insert(una_kernel::ActsAsNow(Some(request.profile_id)));
    Ok(response)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChangePasswordRequest {
    /// Required when the account has a password (`has_password`); an
    /// account without one sets its first after confirming with its
    /// provider.
    #[serde(default)]
    pub current_password: Option<String>,
    pub new_password: String,
}

/// Changes the password and signs out every other session. An account
/// without a password sets its first within ten minutes of confirming
/// with its provider. The account's address is told either way.
#[utoipa::path(
    post,
    path = "/me/password",
    tag = "account",
    operation_id = "changePassword",
    extensions(("x-una-secret" = json!(true))),
    request_body = ChangePasswordRequest,
    responses(
        (status = 204),
        (status = 401, description = "`invalid_credentials`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: an account without a password confirms with its provider first.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn change_password(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(request): Json<ChangePasswordRequest>,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    confirm_password(
        &state,
        &viewer,
        request.current_password.as_deref(),
        account.password_hash.clone(),
    )
    .await?;
    let settings = state.settings().get::<IdentitySettings>();
    let mut v = Validator::default();
    v.check(service::validate_password(
        "new_password",
        &request.new_password,
        &account.email,
        settings.min_password_length,
    ));
    v.finish()?;

    let hash = crypto::hash_password(request.new_password).await?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE accounts SET password_hash = $2, password_changed_at = now(), updated_at = now() WHERE id = $1",
        account.id.get(),
        hash,
    )
    .execute(&mut *tx)
    .await?;
    service::retire_tokens(&mut tx, account.id, TokenPurpose::PasswordReset).await?;
    // A second step someone holds open, a mailed confirmation, or an
    // app's authorization code not yet exchanged, would let back in a
    // session this change signs out.
    service::retire_tokens(&mut tx, account.id, TokenPurpose::MfaChallenge).await?;
    service::retire_tokens(&mut tx, account.id, TokenPurpose::EmailConfirm).await?;
    service::retire_tokens(&mut tx, account.id, TokenPurpose::OauthCode).await?;
    service::revoke_sessions(&mut tx, account.id, Some(viewer.session_id)).await?;
    let first = account.password_hash.is_none();
    tell(
        &mut tx,
        &state,
        account.id,
        (&account.email, &account.locale),
        if first {
            "identity.email.password_set"
        } else {
            "identity.email.password_changed"
        },
        SECURITY_SETTINGS,
        &[],
    )
    .await?;
    audit_own(
        &mut tx,
        &state,
        account.id,
        viewer.profile_id,
        &ip,
        "account.password_change",
        serde_json::json!({ "first": first }),
    )
    .await?;
    tx.commit().await?;
    crate::forget_sessions(&state, account.id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountEmail {
    pub email: String,
    pub email_verified: bool,
    /// The address the account asked to change to, while the link mailed
    /// to it works: `email` stays the account's, for signing in and for
    /// mail, until that link is opened (`verifyEmail`). `null` when no
    /// change waits.
    pub pending: Option<String>,
}

/// The account's email, and the address it asked to change to, for the
/// form that changes it.
#[utoipa::path(
    get,
    path = "/me/email",
    tag = "account",
    operation_id = "getEmail",
    responses((status = 200, body = AccountEmail), (status = 401, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn get_email(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<AccountEmail>> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    Ok(Json(AccountEmail {
        email: account.email,
        email_verified: account.email_verified,
        pending: account.pending_email,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChangeEmailRequest {
    pub email: String,
    /// Required when the account has a password (`has_password`); an
    /// account without one confirms with its provider first.
    #[serde(default)]
    pub current_password: Option<String>,
}

/// Changes the account's email. While the address in use is confirmed, the
/// new one waits (`getEmail`'s `pending`) until its owner opens the link
/// mailed to it, and the address in use is told; until then it stays the
/// account's, so a typo doesn't take away the way back in by mail. An
/// unconfirmed address is replaced at once, the new one unconfirmed until
/// its link is opened, as for a new account. Asking for the address in use
/// drops a change that waits. Five an hour.
#[utoipa::path(
    post,
    path = "/me/email",
    tag = "account",
    operation_id = "changeEmail",
    extensions(("x-una-secret" = json!(true))),
    request_body = ChangeEmailRequest,
    responses(
        (status = 204),
        (status = 401, description = "`invalid_credentials`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: an account without a password confirms with its provider first.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`email_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn change_email(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(request): Json<ChangeEmailRequest>,
) -> ApiResult<StatusCode> {
    rate::hit(
        state.db(),
        &format!("email:account:{}", viewer.account_id),
        5,
        std::time::Duration::from_hours(1),
    )
    .await?;
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    confirm_password(
        &state,
        &viewer,
        request.current_password.as_deref(),
        account.password_hash.clone(),
    )
    .await?;
    let mut v = Validator::default();
    let email = v.check(service::validate_email(&request.email));
    v.finish()?;
    let Some(email) = email else {
        return Err(Error::invalid("email", "invalid", "Enter an email address.").into());
    };
    if email.eq_ignore_ascii_case(&account.email) {
        if account.pending_email.is_some() {
            drop_pending_email(&state, &viewer, &ip).await?;
        }
        return Ok(StatusCode::NO_CONTENT);
    }
    let taken = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM accounts WHERE email = ($1::text)::citext AND id <> $2) AS "taken!""#,
        email,
        account.id.get(),
    )
    .fetch_one(state.db().rw())
    .await?;
    if taken {
        return Err(Error::conflict("email_taken").into());
    }
    let name = service::mail_name(state.db().rw(), account.id).await?;
    let mut tx = state.db().rw().begin().await?;
    let change = EmailChange {
        account: &account,
        email: &email,
        name: &name,
        profile: viewer.profile_id,
        ip: &ip,
    };
    if account.email_verified {
        request_email_change(&mut tx, &state, &change).await?;
        tx.commit().await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    replace_email(&mut tx, &state, &change).await?;
    tx.commit().await?;
    // Sessions hold whether the email is confirmed (the `unconfirmed` role).
    crate::forget_sessions(&state, account.id);
    Ok(StatusCode::NO_CONTENT)
}

/// A change of address: whose, to what, by whom.
struct EmailChange<'a> {
    account: &'a service::AccountRow,
    email: &'a str,
    /// The name the mail to the new address greets.
    name: &'a str,
    profile: Option<Id>,
    ip: &'a ClientIp,
}

/// Mails the new address its link, and tells the address in use, which
/// stays the account's until then.
async fn request_email_change(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    change: &EmailChange<'_>,
) -> ApiResult<()> {
    let EmailChange {
        account,
        email,
        name,
        profile,
        ip,
    } = *change;
    // The address in use stays the account's until the new one is
    // proved, and hears of the change while it can still stop it.
    sqlx::query!(
        "UPDATE accounts SET pending_email = ($2::text)::citext,
                 pending_email_until = now() + make_interval(secs => $3), updated_at = now()
             WHERE id = $1",
        account.id.get(),
        email,
        super::auth::VERIFY_TTL.as_secs_f64(),
    )
    .execute(&mut *conn)
    .await?;
    super::auth::send_verification(conn, state, account.id, email, name, &account.locale, true)
        .await?;
    tell(
        conn,
        state,
        account.id,
        (&account.email, &account.locale),
        "identity.email.email_change_requested",
        ACCOUNT_SETTINGS,
        &[("email", email)],
    )
    .await?;
    audit_own(
        conn,
        state,
        account.id,
        profile,
        ip,
        "account.email_change_request",
        serde_json::json!({ "to": email }),
    )
    .await?;
    Ok(())
}

/// Replaces an address nobody proved, and mails the new one its link.
async fn replace_email(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    change: &EmailChange<'_>,
) -> ApiResult<()> {
    let EmailChange {
        account,
        email,
        name,
        profile,
        ip,
    } = *change;
    // An address nobody proved is no way back in to keep, and isn't told:
    // it may be a stranger's.
    let updated = sqlx::query!(
        "UPDATE accounts SET email = ($2::text)::citext, email_verified_at = NULL,
             pending_email = NULL, pending_email_until = NULL, updated_at = now()
         WHERE id = $1",
        account.id.get(),
        email,
    )
    .execute(&mut *conn)
    .await;
    match updated {
        Err(e) if service::is_unique_violation(&e, "accounts_email_key") => {
            return Err(Error::conflict("email_taken").into());
        }
        other => {
            other?;
        }
    }
    // A reset link sent to the old address must not outlive it.
    service::retire_tokens(conn, account.id, TokenPurpose::PasswordReset).await?;
    super::auth::send_verification(conn, state, account.id, email, name, &account.locale, false)
        .await?;
    audit_own(
        conn,
        state,
        account.id,
        profile,
        ip,
        "account.email_change",
        serde_json::json!({ "to": email, "confirmed": false }),
    )
    .await?;
    Ok(())
}

/// Drops the change of address that waits, if one does: the link mailed to
/// the new address stops working, and the address in use stays.
#[utoipa::path(
    delete,
    path = "/me/email/pending",
    tag = "account",
    operation_id = "cancelEmailChange",
    responses((status = 204), (status = 401, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn cancel_email_change(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
) -> ApiResult<StatusCode> {
    drop_pending_email(&state, &viewer, &ip).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn drop_pending_email(state: &AppState, viewer: &Viewer, ip: &ClientIp) -> ApiResult<()> {
    let mut tx = state.db().rw().begin().await?;
    let dropped = sqlx::query_scalar!(
        r#"UPDATE accounts a SET pending_email = NULL, pending_email_until = NULL, updated_at = now()
           FROM (SELECT pending_email FROM accounts WHERE id = $1 FOR UPDATE) before
           WHERE a.id = $1 AND before.pending_email IS NOT NULL
           RETURNING before.pending_email::text AS "pending!""#,
        viewer.account_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(pending) = dropped {
        // Only a change's link was open: the address in use is confirmed.
        service::retire_tokens(&mut tx, viewer.account_id, TokenPurpose::EmailVerify).await?;
        audit_own(
            &mut tx,
            state,
            viewer.account_id,
            viewer.profile_id,
            ip,
            "account.email_change_cancel",
            serde_json::json!({ "to": pending }),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Makes the address a change waits for the account's, from the link
/// mailed to it (`verifyEmail`, in its transaction): only while that change
/// waits for `address`, the one the link went to. The address it replaces
/// is told, and the links mailed to it stop working.
pub(super) async fn finish_email_change(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    ip: ClientIp,
    account: Id,
    address: Option<&str>,
) -> ApiResult<()> {
    let invalid = || Error::unauthenticated_because("invalid_token");
    let Some(address) = address else {
        return Err(invalid().into());
    };
    let swapped = sqlx::query!(
        r#"UPDATE accounts a SET email = a.pending_email, email_verified_at = now(),
               pending_email = NULL, pending_email_until = NULL, updated_at = now()
           FROM (SELECT email FROM accounts WHERE id = $1 FOR UPDATE) before
           WHERE a.id = $1 AND a.pending_email = ($2::text)::citext
             AND a.pending_email_until > now()
           RETURNING before.email::text AS "old!", a.email::text AS "new!", a.locale"#,
        account.get(),
        address,
    )
    .fetch_optional(&mut *conn)
    .await;
    let swapped = match swapped {
        Err(e) if service::is_unique_violation(&e, "accounts_email_key") => {
            return Err(Error::conflict("email_taken").into());
        }
        other => other?.ok_or_else(invalid)?,
    };
    // A reset link or a confirmation mailed to the old address must not
    // outlive it.
    service::retire_tokens(&mut *conn, account, TokenPurpose::PasswordReset).await?;
    service::retire_tokens(&mut *conn, account, TokenPurpose::EmailConfirm).await?;
    tell(
        &mut *conn,
        state,
        account,
        (&swapped.old, &swapped.locale),
        "identity.email.email_changed",
        ACCOUNT_SETTINGS,
        &[("email", &swapped.new)],
    )
    .await?;
    audit_own(
        &mut *conn,
        state,
        account,
        None,
        &ip,
        "account.email_change",
        serde_json::json!({ "to": swapped.new, "confirmed": true }),
    )
    .await?;
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteAccountRequest {
    /// Not needed when this session confirmed in the last ten minutes
    /// (`confirmIdentity`). Otherwise an account with a password and
    /// two-factor off may send it instead; with two-factor on, or with no
    /// password, the answer is `403 confirmation_required`.
    #[serde(default)]
    pub current_password: Option<String>,
    /// Erase what the account's profiles wrote too: their items are
    /// deleted with what hangs on them, others' comments and an event's
    /// chat included, and their uploads with their files; their comments
    /// on others' items are deleted, or left as placeholders with no words
    /// or author while replies hang under them; their messages become
    /// "deleted" in their conversations. A batch at a time in the
    /// background, starting at once. Otherwise what they wrote stays,
    /// under profiles no one can open.
    #[serde(default)]
    pub delete_content: bool,
}

/// Deletes the account, at once and for good (there is no grace period to
/// change one's mind): every session ends, its profiles are hidden, its
/// email is freed and its links to sign-in providers go. In the
/// background its profiles' ties go, the others' counts with them (follows
/// both ways, friendships, friend requests, the mutes and blocks they made,
/// group memberships but an owner's), and so does what they marked:
/// reactions, votes, poll votes, favorites, reactions to and saves of
/// messages, with the counts they added to. So do its chats with agents,
/// the notifications it received, its preferences and roles, and its
/// address on invitations. What its profiles wrote stays
/// unless `delete_content` asks for it to go too, under a profile with no
/// handle or about text and a name that says it was deleted; the groups it
/// made stay, with their owners. The site's last administrator can't
/// delete theirs, nor its last permanent one (an active account holding
/// `admin` with no end date) while the others' roles have end dates, and
/// the same goes for Studio's owners; the other owners are emailed when an
/// owner goes.
#[utoipa::path(
    post,
    path = "/me/delete",
    tag = "account",
    operation_id = "deleteAccount",
    extensions(("x-una-secret" = json!(true))),
    request_body = DeleteAccountRequest,
    responses(
        (status = 204),
        (status = 401, description = "`invalid_credentials`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: this session hasn't confirmed in the last ten minutes, and the account has two-factor on, has no password, or sent none.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_admin`: no other administrator, or no other permanent one, would be left; `last_owner`: likewise for Studio's owners.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_account(
    State(state): State<AppState>,
    Ext(profile_fields): Ext<crate::fields::ProfileFields>,
    viewer: Viewer,
    Json(request): Json<DeleteAccountRequest>,
) -> ApiResult<Response> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    confirm_deletion(
        &state,
        &viewer,
        &account,
        request.current_password.as_deref(),
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    leave_staff(&mut tx, &state, account.id).await?;
    // Before the account's row: a reset or a confirmation locks its token
    // first and the account after.
    service::retire_all_tokens(&mut tx, account.id).await?;
    // Marking it deleted also drops its links to sign-in providers and the
    // answers kept under its writes' `Idempotency-Key`s (triggers, so every
    // path that deletes an account does).
    sqlx::query!(
        "UPDATE accounts SET status = 'deleted', password_hash = NULL, email_verified_at = NULL,
             email = ('deleted-' || id || '@deleted.invalid')::citext,
             pending_email = NULL, pending_email_until = NULL, updated_at = now()
         WHERE id = $1",
        account.id.get(),
    )
    .execute(&mut *tx)
    .await?;
    let suspended = sqlx::query_scalar!(
        // A group outlives the account that created it; its owner is a member.
        r#"UPDATE profiles SET status = 'suspended', updated_at = now()
           WHERE account_id = $1 AND kind <> 'group' AND status <> 'deleted'
           RETURNING id AS "id: Id""#,
        account.id.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    // What the profiles said about the person goes with the account, and
    // the unique values they held are free for others.
    profile_fields.forget(&mut tx, &suspended).await?;
    // Other modules hear of each profile that goes: its ties go, what it
    // marked goes, and what it wrote when asked to; also for profiles
    // deleted before, which were the account's too.
    let earlier = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM profiles
           WHERE account_id = $1 AND kind <> 'group' AND status = 'deleted'"#,
        account.id.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    for profile in suspended.iter().chain(&earlier) {
        una_kernel::publish(
            &mut tx,
            state.ids(),
            &crate::events::ProfileDeleted {
                profile_id: *profile,
                account_id: account.id,
                delete_content: request.delete_content,
                account_deleted: true,
            },
        )
        .await?;
    }
    service::forget_second_factor(&mut tx, account.id).await?;
    service::revoke_sessions(&mut tx, account.id, None).await?;
    tx.commit().await?;
    crate::forget_sessions(&state, account.id);
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in crate::viewer::clear_cookies(&state) {
        response
            .headers_mut()
            .append(axum::http::header::SET_COOKIE, cookie);
    }
    Ok(response)
}

/// Refuses unless this session confirmed recently, or the password does
/// for an account without two-factor.
async fn confirm_deletion(
    state: &AppState,
    viewer: &Viewer,
    account: &service::AccountRow,
    password: Option<&str>,
) -> ApiResult<()> {
    // This session's recent confirmation is enough, and with two-factor on
    // it's the only way: a password alone doesn't delete an account whose
    // owner turned a second factor on. Without two-factor a password still
    // does (an older client's form sends it); sent without one, the answer
    // asks for a confirmation, which `confirmIdentity` gives with the code.
    if !recently_confirmed(state, viewer.session_id).await? {
        let two_factor = service::two_factor(state.db().rw(), account.id).await?;
        let password = password.filter(|p| !p.is_empty());
        match password {
            Some(password) if !two_factor && account.password_hash.is_some() => {
                confirm_password(state, viewer, Some(password), account.password_hash.clone())
                    .await?;
            }
            _ => return Err(Error::forbidden("confirmation_required").into()),
        }
    }
    Ok(())
}

/// Refuses to take the last administrator or owner, and tells the owners
/// of one that goes.
async fn leave_staff(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    state: &AppState,
    account: Id,
) -> ApiResult<()> {
    // The site's last administrator keeps their account, and so does its
    // last permanent one while others have end dates; the check locks the
    // admins, so two of them deleting theirs at once can't leave the site
    // with none.
    una_acl::keep_an_admin(tx, account).await?;
    // So does its last owner, and the owners hear of one that goes (while
    // its address is still its own).
    una_acl::keep_an_owner(tx, account).await?;
    if una_acl::holds_owner(tx, account).await? {
        una_acl::tell_owners_in(tx, state.ids(), account, una_acl::OwnerChange::Removed).await?;
        // In the log the email points the owners to, as the owner's own.
        una_acl::audit_owner_change_in(
            tx,
            state.ids(),
            Some(account),
            account,
            "studio_role.revoke",
            serde_json::json!({ "role": una_acl::OWNER, "reason": "account_deleted" }),
        )
        .await?;
    }
    Ok(())
}

/// How often an account's password may be asked again by a signed-in session.
const PASSWORD_CHECKS: (u32, std::time::Duration) = (10, std::time::Duration::from_mins(15));

/// Checks the signed-in account's password again. Counted per account, so a
/// borrowed session can't guess it without limit. An account without a
/// password (made through a sign-in provider) confirms with its provider
/// instead: this session's confirmation in the last ten minutes stands for
/// the password, and without one the answer is `403
/// confirmation_required`.
async fn confirm_password(
    state: &AppState,
    viewer: &Viewer,
    password: Option<&str>,
    stored: Option<String>,
) -> ApiResult<()> {
    if stored.is_none() {
        return if recently_confirmed(state, viewer.session_id).await? {
            Ok(())
        } else {
            Err(Error::forbidden("confirmation_required").into())
        };
    }
    rate::hit(
        state.db(),
        &format!("password:account:{}", viewer.account_id),
        PASSWORD_CHECKS.0,
        PASSWORD_CHECKS.1,
    )
    .await?;
    let dummy = state.ext::<Identity>().dummy_hash.clone();
    let password = password.unwrap_or_default().to_owned();
    match crypto::verify_password(password, stored, dummy).await? {
        PasswordCheck::Invalid => Err(Error::unauthenticated_because("invalid_credentials").into()),
        _ => Ok(()),
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionSummary {
    pub id: Id,
    pub kind: SessionKind,
    /// The session making this request.
    pub current: bool,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// The app whose session it is, by the name the site gave it: an OAuth
    /// client (`authorizeOAuth`) the account let in. `null` for a session
    /// signed in to directly, whose `user_agent` says what it is.
    pub client: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// The devices it takes push notifications on.
    pub push_devices: Vec<crate::PushDevice>,
}

/// The account's live sessions, most recently used first, each with the
/// devices it takes push notifications on.
#[utoipa::path(get, path = "/me/sessions", tag = "account", operation_id = "listSessions", responses((status = 200, body = Vec<SessionSummary>)))]
pub(crate) async fn list_sessions(
    State(state): State<AppState>,
    Ext(session_devices): Ext<crate::SessionDevices>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<SessionSummary>>> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", kind AS "kind: SessionKind", ip, user_agent, oauth_client,
                  created_at, last_seen_at, expires_at
           FROM sessions
           WHERE account_id = $1 AND revoked_at IS NULL AND expires_at > now()
           ORDER BY last_seen_at DESC LIMIT 100"#,
        viewer.account_id.get(),
    )
    .fetch_all(state.db().rw())
    .await?;
    let ids: Vec<Id> = rows.iter().map(|s| s.id).collect();
    let mut devices = session_devices.of(&state, &ids).await?;
    let clients = state.settings().get::<super::OAuthSettings>();
    let sessions = rows
        .into_iter()
        .map(|s| SessionSummary {
            current: s.id == viewer.session_id,
            push_devices: devices.remove(&s.id).unwrap_or_default(),
            // A client the site has since removed is still named, by its id.
            client: s.oauth_client.map(|id| {
                clients
                    .clients
                    .iter()
                    .find(|c| c.id == id)
                    .map_or(id, |c| c.name.clone())
            }),
            id: s.id,
            kind: s.kind,
            ip: s.ip,
            user_agent: s.user_agent,
            created_at: s.created_at,
            last_seen_at: s.last_seen_at,
            expires_at: s.expires_at,
        })
        .collect();
    Ok(Json(sessions))
}

/// Signs out one of the account's sessions.
#[utoipa::path(
    delete,
    path = "/me/sessions/{id}",
    tag = "account",
    operation_id = "revokeSession",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn revoke_session(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let revoked = sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL",
        id.get(),
        viewer.account_id.get(),
    )
    .execute(state.db().rw())
    .await?;
    if revoked.rows_affected() == 0 {
        return Err(Error::not_found("session").into());
    }
    crate::forget_sessions(&state, viewer.account_id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RevokedSessions {
    /// How many sessions were signed out.
    pub revoked: u64,
}

/// Signs out every session of the account but this one, in one statement,
/// and the push devices they registered with them. What a borrowed session
/// could do with a second step or a mailed confirmation of another's ends
/// too, as with a new password.
#[utoipa::path(
    post,
    path = "/me/sessions/revoke-others",
    tag = "account",
    operation_id = "revokeOtherSessions",
    responses((status = 200, body = RevokedSessions)),
)]
pub(crate) async fn revoke_other_sessions(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
) -> ApiResult<Json<RevokedSessions>> {
    let mut tx = state.db().rw().begin().await?;
    let revoked = sqlx::query!(
        "UPDATE sessions SET revoked_at = now()
         WHERE account_id = $1 AND revoked_at IS NULL AND id <> $2",
        viewer.account_id.get(),
        viewer.session_id.get(),
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    service::retire_tokens(&mut tx, viewer.account_id, TokenPurpose::MfaChallenge).await?;
    service::retire_tokens(&mut tx, viewer.account_id, TokenPurpose::OauthCode).await?;
    // The confirmations mailed to other sessions; this one's may stay.
    sqlx::query!(
        "UPDATE auth_tokens SET used_at = now()
         WHERE account_id = $1 AND purpose = 'email_confirm' AND used_at IS NULL
           AND data->>'session' IS DISTINCT FROM $2",
        viewer.account_id.get(),
        viewer.session_id.to_string(),
    )
    .execute(&mut *tx)
    .await?;
    if revoked > 0 {
        audit_own(
            &mut tx,
            &state,
            viewer.account_id,
            viewer.profile_id,
            &ip,
            "account.sessions_revoke",
            serde_json::json!({ "revoked": revoked }),
        )
        .await?;
    }
    tx.commit().await?;
    crate::forget_sessions(&state, viewer.account_id);
    Ok(Json(RevokedSessions { revoked }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TotpSetup {
    /// Base32 secret, for typing into an authenticator app.
    pub secret: String,
    /// `otpauth://` URI, for a QR code.
    pub otpauth_uri: String,
}

/// Starts setting up an authenticator app. Two-factor stays off until
/// `/me/2fa/totp/confirm` receives a valid code. Needs this session's
/// recent confirmation (`confirmIdentity`), as turning it on and off do: a
/// borrowed session can't put its own authenticator in front of the owner.
#[utoipa::path(
    post,
    path = "/me/2fa/totp",
    tag = "account",
    operation_id = "startTotp",
    extensions(("x-una-secret" = json!(true))),
    responses(
        (status = 200, body = TotpSetup),
        (status = 403, description = "`confirmation_required`: this session hasn't confirmed it's the account's owner in the last ten minutes.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`totp_enabled`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn start_totp(
    State(state): State<AppState>,
    Ext(identity): Ext<Identity>,
    viewer: Viewer,
) -> ApiResult<Json<TotpSetup>> {
    require_confirmed(&state, &viewer).await?;
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    if account.totp_enabled {
        return Err(Error::conflict("totp_enabled").into());
    }
    let secret = crypto::random_bytes::<{ totp::SECRET_LEN }>()?;
    let sealed = identity.keys.seal(&secret)?;
    sqlx::query!(
        "INSERT INTO totp_credentials (account_id, secret_enc) VALUES ($1, $2)
         ON CONFLICT (account_id) DO UPDATE SET secret_enc = EXCLUDED.secret_enc, enabled_at = NULL,
             last_used_step = NULL, created_at = now()",
        account.id.get(),
        sealed,
    )
    .execute(state.db().rw())
    .await?;
    let issuer = state.settings().get::<SiteSettings>().name.clone();
    Ok(Json(TotpSetup {
        secret: totp::encode_secret(&secret),
        otpauth_uri: totp::otpauth_uri(&secret, &issuer, &account.email),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TotpConfirmRequest {
    pub code: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecoveryCodes {
    /// Shown once. Each works one time in place of an authenticator code.
    pub codes: Vec<String>,
}

/// Replaces the account's recovery codes with ten new ones, answered once.
async fn new_recovery_codes(conn: &mut sqlx::PgConnection, account: Id) -> ApiResult<Vec<String>> {
    sqlx::query!(
        "DELETE FROM recovery_codes WHERE account_id = $1",
        account.get()
    )
    .execute(&mut *conn)
    .await?;
    let mut codes = Vec::with_capacity(RECOVERY_CODES);
    let mut hashes = Vec::with_capacity(RECOVERY_CODES);
    for _ in 0..RECOVERY_CODES {
        // 80 random bits: beyond guessing even from a copy of the hashes.
        let raw = BASE32_NOPAD
            .encode(&crypto::random_bytes::<10>()?)
            .to_ascii_lowercase();
        hashes.push(crypto::hash_token(&raw));
        codes.push(format!(
            "{}-{}-{}-{}",
            &raw[..4],
            &raw[4..8],
            &raw[8..12],
            &raw[12..]
        ));
    }
    sqlx::query!(
        "INSERT INTO recovery_codes (account_id, code_hash) SELECT $1, unnest($2::bytea[])",
        account.get(),
        &hashes,
    )
    .execute(&mut *conn)
    .await?;
    Ok(codes)
}

/// Turns two-factor on after checking a code from the app, within this
/// session's recent confirmation. The account's address is told.
#[utoipa::path(
    post,
    path = "/me/2fa/totp/confirm",
    tag = "account",
    operation_id = "confirmTotp",
    extensions(("x-una-secret" = json!(true))),
    request_body = TotpConfirmRequest,
    responses(
        (status = 200, body = RecoveryCodes),
        (status = 401, description = "`invalid_code`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: this session hasn't confirmed it's the account's owner in the last ten minutes.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "No setup in progress, or already on.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn confirm_totp(
    State(state): State<AppState>,
    Ext(identity): Ext<Identity>,
    viewer: Viewer,
    ip: ClientIp,
    Json(request): Json<TotpConfirmRequest>,
) -> ApiResult<Json<RecoveryCodes>> {
    require_confirmed(&state, &viewer).await?;
    una_kernel::rate::hit(
        state.db(),
        &format!("totp-confirm:{}", viewer.account_id),
        10,
        std::time::Duration::from_mins(10),
    )
    .await?;
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    let mut tx = state.db().rw().begin().await?;
    let pending = sqlx::query!(
        "SELECT secret_enc, enabled_at FROM totp_credentials WHERE account_id = $1 FOR UPDATE",
        viewer.account_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(pending) = pending.filter(|p| p.enabled_at.is_none()) else {
        return Err(Error::conflict("totp_not_pending").into());
    };
    let secret = identity.keys.open(&pending.secret_enc)?;
    let now_step = totp::step_at(state.clock().now().timestamp());
    let Some(step) = totp::verify(&secret, &request.code, now_step, None) else {
        return Err(Error::unauthenticated_because("invalid_code").into());
    };
    sqlx::query!(
        "UPDATE totp_credentials SET enabled_at = now(), last_used_step = $2 WHERE account_id = $1",
        viewer.account_id.get(),
        step,
    )
    .execute(&mut *tx)
    .await?;
    let codes = new_recovery_codes(&mut tx, account.id).await?;
    tell(
        &mut tx,
        &state,
        account.id,
        (&account.email, &account.locale),
        "identity.email.two_factor_on",
        SECURITY_SETTINGS,
        &[],
    )
    .await?;
    audit_own(
        &mut tx,
        &state,
        account.id,
        viewer.profile_id,
        &ip,
        "account.two_factor_on",
        serde_json::json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RecoveryCodes { codes }))
}

/// Makes ten new recovery codes, answered once; the old ones stop working.
/// Needs this session's recent confirmation and two-factor on; the
/// account's address is told. Five an hour.
#[utoipa::path(
    post,
    path = "/me/2fa/recovery-codes",
    tag = "account",
    operation_id = "renewRecoveryCodes",
    extensions(("x-una-secret" = json!(true))),
    responses(
        (status = 200, body = RecoveryCodes),
        (status = 403, description = "`confirmation_required`: this session hasn't confirmed it's the account's owner in the last ten minutes.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`totp_not_enabled`: two-factor is off, so there are no recovery codes.", body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn renew_recovery_codes(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
) -> ApiResult<Json<RecoveryCodes>> {
    require_confirmed(&state, &viewer).await?;
    rate::hit(
        state.db(),
        &format!("recovery-codes:account:{}", viewer.account_id),
        RECOVERY_CODE_RENEWALS.0,
        RECOVERY_CODE_RENEWALS.1,
    )
    .await?;
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    let mut tx = state.db().rw().begin().await?;
    // Locked, so two-factor can't go off between the check and the codes.
    let on = sqlx::query_scalar!(
        r#"SELECT enabled_at IS NOT NULL AS "on!" FROM totp_credentials
           WHERE account_id = $1 FOR UPDATE"#,
        account.id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(false);
    if !on {
        return Err(Error::conflict("totp_not_enabled").into());
    }
    let codes = new_recovery_codes(&mut tx, account.id).await?;
    tell(
        &mut tx,
        &state,
        account.id,
        (&account.email, &account.locale),
        "identity.email.recovery_codes_new",
        SECURITY_SETTINGS,
        &[],
    )
    .await?;
    audit_own(
        &mut tx,
        &state,
        account.id,
        viewer.profile_id,
        &ip,
        "account.recovery_codes",
        serde_json::json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RecoveryCodes { codes }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TotpDisableRequest {
    /// Required when the account has a password (`has_password`) and this
    /// session hasn't confirmed it's the owner in the last ten minutes; an
    /// account without one confirms first (`confirmIdentity`).
    #[serde(default)]
    pub password: Option<String>,
    /// A code from the authenticator app, or a recovery code.
    pub code: String,
}

/// Turns two-factor off. Needs a code, and the account's password or this
/// session's recent confirmation, so the password alone never removes the
/// second factor. The account's address is told.
#[utoipa::path(
    post,
    path = "/me/2fa/totp/disable",
    tag = "account",
    operation_id = "disableTotp",
    extensions(("x-una-secret" = json!(true))),
    request_body = TotpDisableRequest,
    responses(
        (status = 204),
        (status = 401, description = "`invalid_credentials` or `invalid_code`.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: an account without a password confirms first.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn disable_totp(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(request): Json<TotpDisableRequest>,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    if !recently_confirmed(&state, viewer.session_id).await? {
        confirm_password(
            &state,
            &viewer,
            request.password.as_deref(),
            account.password_hash.clone(),
        )
        .await?;
    }
    let mut tx = state.db().rw().begin().await?;
    if !super::auth::check_second_factor(&mut tx, &state, account.id, &request.code).await? {
        // A used recovery code or time step stays used.
        tx.commit().await?;
        return Err(Error::unauthenticated_because("invalid_code").into());
    }
    service::forget_second_factor(&mut tx, account.id).await?;
    tell(
        &mut tx,
        &state,
        account.id,
        (&account.email, &account.locale),
        "identity.email.two_factor_disabled",
        SECURITY_SETTINGS,
        &[],
    )
    .await?;
    audit_own(
        &mut tx,
        &state,
        account.id,
        viewer.profile_id,
        &ip,
        "account.two_factor_off",
        serde_json::json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct ConfirmRequest {
    /// Required when the account has a password (`has_password`).
    #[serde(default)]
    pub password: Option<String>,
    /// A code from the authenticator app, or a recovery code. Required when
    /// two-factor is on.
    pub code: Option<String>,
    /// For an account without a password: the token from the link
    /// `sendConfirmationEmail` mailed, posted by the session that asked.
    #[serde(default)]
    pub email_token: Option<String>,
    /// For an account without a password: the code in the same mail, typed
    /// into the session that asked (eight characters; case, spaces and
    /// dashes don't matter). Tried as `email_token` is, and five wrong ones
    /// spend it.
    #[serde(default)]
    pub email_code: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Confirmed {
    /// Sensitive changes are allowed from this session until then.
    pub until: DateTime<Utc>,
}

/// Confirms it's still the account's owner at the keyboard: the password,
/// and a code when two-factor is on. For the next ten minutes this session
/// may make admin changes. An account without a password confirms with its
/// provider (`startExternalSignIn` with `purpose: confirm`), and here is
/// answered the window that gave it, or `403 confirmation_required`; or
/// with the mail `sendConfirmationEmail` sent: its link (`email_token`) or
/// its code (`email_code`), and the authenticator's code when two-factor is
/// on, which opens the window here.
#[utoipa::path(
    post, path = "/me/confirm", tag = "account", operation_id = "confirmIdentity", request_body = ConfirmRequest,
    extensions(("x-una-secret" = json!(true))),
    responses(
        (status = 200, body = Confirmed),
        (status = 401, description = "`invalid_credentials`, `invalid_code`, `invalid_token`: the mailed link is unknown, used, expired, another session's or for an address the account no longer has; or `invalid_email_code`: the mailed code is wrong, used, expired or another session's.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: an account without a password confirms with its provider or a mail.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`code_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn confirm(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<ConfirmRequest>,
) -> ApiResult<Json<Confirmed>> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    if account.password_hash.is_none() {
        let proof = match (
            request.email_token.as_deref(),
            request.email_code.as_deref(),
        ) {
            (Some(token), _) => Some(MailProof::Link(token)),
            (None, Some(code)) => Some(MailProof::Code(code)),
            (None, None) => None,
        };
        if let Some(proof) = proof {
            return confirm_by_mail(&state, &viewer, &account, proof, request.code.as_deref())
                .await
                .map(Json);
        }
        // Its provider confirmed it, or nothing did: the window isn't
        // stretched here.
        return match confirmed_until(&state, viewer.session_id).await? {
            Some(until) => Ok(Json(Confirmed { until })),
            None => Err(Error::forbidden("confirmation_required").into()),
        };
    }
    confirm_password(
        &state,
        &viewer,
        request.password.as_deref(),
        account.password_hash,
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    if service::two_factor(&mut *tx, account.id).await? {
        let Some(code) = request.code.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Err(Error::invalid(
                "code",
                "code_required",
                "Enter the code from your authenticator app.",
            )
            .into());
        };
        if !super::auth::check_second_factor(&mut tx, &state, account.id, code).await? {
            tx.commit().await?;
            return Err(Error::unauthenticated_because("invalid_code").into());
        }
    }
    let until = sqlx::query_scalar!(
        r#"UPDATE sessions SET confirmed_at = now() WHERE id = $1
           RETURNING confirmed_at + make_interval(secs => $2) AS "until!""#,
        viewer.session_id.get(),
        CONFIRM_WINDOW_SECS as f64,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Confirmed { until }))
}

/// How long a mailed confirmation link works.
const CONFIRM_MAIL_TTL: std::time::Duration = std::time::Duration::from_mins(15);

/// Mails a link and a code that confirm this session, for an account
/// without a password whose provider can't confirm it (a provider that
/// doesn't say when the person signed in, `auth_time`, or one switched
/// off). It goes to the account's address, which must be verified; the
/// session that asked posts the link's token (`email_token`) or the code
/// (`email_code`) to `confirmIdentity` within 15 minutes, with its
/// authenticator's code when two-factor is on. The code is typed where the
/// link can't be opened, as when the mail is read on a phone. A new mail
/// replaces the one before. An account with a password confirms with it.
/// Five an hour.
#[utoipa::path(
    post, path = "/me/confirm/email", tag = "account", operation_id = "sendConfirmationEmail",
    responses(
        (status = 202),
        (status = 403, description = "`email_unverified`: the account's address isn't confirmed, so it can't confirm the account.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`confirm_with_password`: the account has a password, which confirms it.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn send_confirmation_email(
    State(state): State<AppState>,
    Ext(identity): Ext<Identity>,
    viewer: Viewer,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db().rw(), viewer.account_id).await?;
    if account.password_hash.is_some() {
        return Err(Error::conflict("confirm_with_password").into());
    }
    if !account.email_verified {
        return Err(Error::forbidden("email_unverified").into());
    }
    rate::hit(
        state.db(),
        &format!("confirm-mail:account:{}", account.id),
        5,
        std::time::Duration::from_hours(1),
    )
    .await?;
    let name = service::mail_name(state.db().rw(), account.id).await?;
    let code = crypto::mail_code()?;
    let code_mac = identity
        .keys
        .mail_code_mac(account.id, viewer.session_id, &code);
    let mut tx = state.db().rw().begin().await?;
    let token = service::issue_token(
        &mut tx,
        &state,
        account.id,
        TokenPurpose::EmailConfirm,
        CONFIRM_MAIL_TTL,
        serde_json::json!({ "session": viewer.session_id, "email": account.email, "code": code_mac }),
    )
    .await?;
    una_mail::SendEmail {
        to: account.email.clone(),
        locale: account.locale.clone(),
        template: "identity.email.confirm".into(),
        args: std::collections::BTreeMap::from([
            ("name".into(), name),
            ("code".into(), format!("{}-{}", &code[..4], &code[4..])),
            (
                "link".into(),
                format!("{}/confirm?token={token}", state.config().http.app_url()),
            ),
        ]),
        ..Default::default()
    }
    .queue(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

/// What came back from a mailed confirmation: its link's token, or its code.
enum MailProof<'a> {
    Link(&'a str),
    Code(&'a str),
}

/// Confirms the session from a mailed confirmation: its link or its code,
/// only for the session that asked, only while the account still has the
/// verified address it went to, and with the second factor when two-factor
/// is on, as a password would be asked with it. Tries are counted with the
/// password's; a code also counts its own, and five wrong ones spend it.
async fn confirm_by_mail(
    state: &AppState,
    viewer: &Viewer,
    account: &service::AccountRow,
    proof: MailProof<'_>,
    code: Option<&str>,
) -> ApiResult<Confirmed> {
    rate::hit(
        state.db(),
        &format!("password:account:{}", viewer.account_id),
        PASSWORD_CHECKS.0,
        PASSWORD_CHECKS.1,
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    let invalid = || match proof {
        MailProof::Link(_) => Error::unauthenticated_because("invalid_token"),
        MailProof::Code(_) => Error::unauthenticated_because("invalid_email_code"),
    };
    let open = match proof {
        MailProof::Link(token) => {
            service::find_token(&mut tx, TokenPurpose::EmailConfirm, token).await?
        }
        // The one open: a new mail retires the one before.
        MailProof::Code(_) => sqlx::query_as!(
            service::OpenToken,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", data, attempts FROM auth_tokens
               WHERE account_id = $1 AND purpose = 'email_confirm' AND used_at IS NULL
                 AND expires_at > now()
               ORDER BY created_at DESC LIMIT 1
               FOR UPDATE"#,
            account.id.get(),
        )
        .fetch_optional(&mut *tx)
        .await?,
    };
    let Some(open) = open else {
        return Err(invalid().into());
    };
    let session: Option<Id> = serde_json::from_value(open.data["session"].clone()).ok();
    let address = open.data.get("email").and_then(|e| e.as_str());
    if open.account_id != account.id
        || session != Some(viewer.session_id)
        || !account.email_verified
        || !address.is_some_and(|a| a.eq_ignore_ascii_case(&account.email))
    {
        return Err(invalid().into());
    }
    if let MailProof::Code(typed) = proof {
        let keys = &state.ext::<Identity>().keys;
        let matches = crypto::normalize_mail_code(typed)
            .zip(open.data.get("code").and_then(|c| c.as_str()))
            .is_some_and(|(typed, stored)| {
                keys.mail_code_matches(account.id, viewer.session_id, &typed, stored)
            });
        if !matches {
            sqlx::query!(
                "UPDATE auth_tokens SET attempts = attempts + 1,
                     used_at = CASE WHEN attempts + 1 >= $2 THEN now() END
                 WHERE id = $1",
                open.id.get(),
                MAX_MAIL_CODE_ATTEMPTS,
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Err(invalid().into());
        }
    }
    if account.totp_enabled {
        let Some(code) = code.filter(|c| !c.trim().is_empty()) else {
            return Err(Error::invalid(
                "code",
                "code_required",
                "Enter the code from your authenticator app.",
            )
            .into());
        };
        if !super::auth::check_second_factor(&mut tx, state, account.id, code).await? {
            tx.commit().await?;
            return Err(Error::unauthenticated_because("invalid_code").into());
        }
    }
    service::use_token(&mut tx, open.id).await?;
    let until = sqlx::query_scalar!(
        r#"UPDATE sessions SET confirmed_at = now() WHERE id = $1
           RETURNING confirmed_at + make_interval(secs => $2) AS "until!""#,
        viewer.session_id.get(),
        CONFIRM_WINDOW_SECS as f64,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Confirmed { until })
}

/// Whether the session's owner confirmed it's them in the last ten minutes.
pub async fn recently_confirmed(state: &AppState, session: Id) -> una_core::Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(confirmed_at > now() - make_interval(secs => $2), false) AS "recent!"
           FROM sessions WHERE id = $1"#,
        session.get(),
        CONFIRM_WINDOW_SECS as f64,
    )
    .fetch_optional(state.db().rw())
    .await?
    .unwrap_or(false))
}

/// How the viewer stands with one permission: whether they hold it, its
/// quota and how many uses are left, so clients can say so before an
/// action is refused.
#[utoipa::path(
    get, path = "/me/permissions/{permission}", tag = "account", operation_id = "getMyPermission",
    params(("permission" = String, Path)),
    responses((status = 200, body = una_acl::Usage), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(super) async fn my_permission(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(permission): Path<String>,
) -> ApiResult<Json<una_acl::Usage>> {
    if !acl.specs().iter().any(|s| s.key == permission) {
        return Err(Error::not_found("permission").into());
    }
    // Held through the account's Studio roles, with no quota.
    if una_kernel::is_studio(&permission) {
        let allowed = viewer
            .studio_permissions(&state)
            .contains(permission.as_str());
        return Ok(Json(una_acl::Usage {
            allowed,
            quota: None,
            used: 0,
            remaining: (!allowed).then_some(0),
            resets_at: None,
        }));
    }
    Ok(Json(
        acl.usage(state.db(), viewer.account_id, &viewer.roles, &permission)
            .await?,
    ))
}
