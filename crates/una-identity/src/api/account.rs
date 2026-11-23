//! The signed-in account: `/me`, active profile, password, sessions and
//! two-factor setup.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};
use una_acl::{Acl, RoleSet};
use una_core::{Error, FieldError, Id};
use una_kernel::http::{ApiError, ApiResult, Json, Path, Problem};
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
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Me {
    pub account: Account,
    /// The profile this session acts as.
    pub active_profile_id: Option<Id>,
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
    let account = service::find_account(state.db(), viewer.account_id).await?;
    let profiles = service::load_profiles(state.db(), viewer.account_id).await?;
    let acl = state.ext::<Acl>();
    let studio_roles = viewer.studio_roles.clone();
    let permissions = acl
        .allowed(&viewer.roles)
        .into_iter()
        .chain(acl.studio_permissions(&studio_roles))
        .map(str::to_owned)
        .collect();
    let csrf_token = (viewer.session_kind == SessionKind::Web)
        .then(|| state.ext::<Identity>().keys.csrf_token(viewer.session_id));
    Ok(Json(Me {
        account: Account::of(&state, account),
        active_profile_id: viewer.profile_id,
        profiles,
        roles: viewer.roles,
        permissions,
        studio_roles,
        csrf_token,
    }))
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
    .await
    .map_err(Error::from)?;
    if locale.is_some() {
        // The session carries the language; other servers hear of the
        // change from the database.
        crate::forget_sessions(&state, viewer.account_id);
    }
    let account = service::find_account(state.db(), viewer.account_id).await?;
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
) -> ApiResult<StatusCode> {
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
    .await
    .map_err(Error::from)?;
    if updated.rows_affected() == 0 {
        return Err(Error::not_found("profile").into());
    }
    crate::forget_sessions(&state, viewer.account_id);
    Ok(StatusCode::NO_CONTENT)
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
/// with its provider.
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
    Json(request): Json<ChangePasswordRequest>,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db(), viewer.account_id).await?;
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
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    sqlx::query!(
        "UPDATE accounts SET password_hash = $2, password_changed_at = now(), updated_at = now() WHERE id = $1",
        account.id.get(),
        hash,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    service::retire_tokens(&mut tx, account.id, TokenPurpose::PasswordReset).await?;
    // A second step someone holds open, a mailed confirmation, or an
    // app's authorization code not yet exchanged, would let back in a
    // session this change signs out.
    service::retire_tokens(&mut tx, account.id, TokenPurpose::MfaChallenge).await?;
    service::retire_tokens(&mut tx, account.id, TokenPurpose::EmailConfirm).await?;
    service::retire_tokens(&mut tx, account.id, TokenPurpose::OauthCode).await?;
    service::revoke_sessions(&mut tx, account.id, Some(viewer.session_id)).await?;
    tx.commit().await.map_err(Error::from)?;
    crate::forget_sessions(&state, account.id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountEmail {
    pub email: String,
    pub email_verified: bool,
}

/// The account's email, for the form that changes it.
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
    let account = service::find_account(state.db(), viewer.account_id).await?;
    Ok(Json(AccountEmail {
        email: account.email,
        email_verified: account.email_verified,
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

/// Changes the account's email. The new address is unconfirmed until its
/// owner opens the link emailed to it, as for a new account.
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
    Json(request): Json<ChangeEmailRequest>,
) -> ApiResult<StatusCode> {
    rate::hit(
        state.db(),
        &format!("email:account:{}", viewer.account_id),
        5,
        std::time::Duration::from_secs(3600),
    )
    .await?;
    let account = service::find_account(state.db(), viewer.account_id).await?;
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
        return Ok(StatusCode::NO_CONTENT);
    }
    let name = super::auth::display_name_for(&state, account.id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let updated = sqlx::query!(
        "UPDATE accounts SET email = ($2::text)::citext, email_verified_at = NULL, updated_at = now() WHERE id = $1",
        account.id.get(),
        email,
    )
    .execute(&mut *tx)
    .await;
    match updated {
        Err(e) if service::is_unique_violation(&e, "accounts_email_key") => {
            return Err(Error::conflict("email_taken").into());
        }
        other => {
            other.map_err(Error::from)?;
        }
    }
    // A reset link sent to the old address must not outlive it.
    service::retire_tokens(&mut tx, account.id, TokenPurpose::PasswordReset).await?;
    super::auth::send_verification(&mut tx, &state, account.id, &email, &name, &account.locale)
        .await?;
    tx.commit().await.map_err(Error::from)?;
    // Sessions hold whether the email is confirmed (the `unconfirmed` role).
    crate::forget_sessions(&state, account.id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteAccountRequest {
    /// Required when the account has a password (`has_password`); an
    /// account without one confirms with its provider first.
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
/// messages, with the counts they added to. What its profiles wrote stays
/// unless `delete_content` asks for it to go too; the groups it made stay,
/// with their owners. The site's last administrator can't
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
        (status = 403, description = "`confirmation_required`: an account without a password confirms with its provider first.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_admin`: no other administrator, or no other permanent one, would be left; `last_owner`: likewise for Studio's owners.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_account(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<DeleteAccountRequest>,
) -> ApiResult<Response> {
    let account = service::find_account(state.db(), viewer.account_id).await?;
    confirm_password(
        &state,
        &viewer,
        request.current_password.as_deref(),
        account.password_hash.clone(),
    )
    .await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    // The site's last administrator keeps their account, and so does its
    // last permanent one while others have end dates; the check locks the
    // admins, so two of them deleting theirs at once can't leave the site
    // with none.
    una_acl::keep_an_admin(&mut tx, account.id).await?;
    // So does its last owner, and the owners hear of one that goes (while
    // its address is still its own).
    una_acl::keep_an_owner(&mut tx, account.id).await?;
    if una_acl::holds_owner(&mut tx, account.id).await? {
        una_acl::tell_owners_in(
            &mut tx,
            state.ids(),
            account.id,
            una_acl::OwnerChange::Removed,
        )
        .await?;
        // In the log the email points the owners to, as the owner's own.
        una_acl::audit_owner_change_in(
            &mut tx,
            state.ids(),
            Some(account.id),
            account.id,
            "studio_role.revoke",
            serde_json::json!({ "role": una_acl::OWNER, "reason": "account_deleted" }),
        )
        .await?;
    }
    // Marking it deleted also drops its links to sign-in providers (a
    // trigger, so every path that deletes an account does).
    sqlx::query!(
        "UPDATE accounts SET status = 'deleted', password_hash = NULL, email_verified_at = NULL,
             email = ('deleted-' || id || '@deleted.invalid')::citext, updated_at = now()
         WHERE id = $1",
        account.id.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    let suspended = sqlx::query_scalar!(
        // A group outlives the account that created it; its owner is a member.
        r#"UPDATE profiles SET status = 'suspended', updated_at = now()
           WHERE account_id = $1 AND kind <> 'group' AND status <> 'deleted'
           RETURNING id AS "id: Id""#,
        account.id.get(),
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(Error::from)?;
    // What the profiles said about the person goes with the account, and
    // the unique values they held are free for others.
    state
        .ext::<crate::fields::ProfileFields>()
        .forget(&mut tx, &suspended)
        .await?;
    // Other modules hear of each profile that goes: its ties go, what it
    // marked goes, and what it wrote when asked to; also for profiles
    // deleted before, which were the account's too.
    let earlier = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM profiles
           WHERE account_id = $1 AND kind <> 'group' AND status = 'deleted'"#,
        account.id.get(),
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(Error::from)?;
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
    sqlx::query!(
        "DELETE FROM totp_credentials WHERE account_id = $1",
        account.id.get()
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    service::revoke_sessions(&mut tx, account.id, None).await?;
    tx.commit().await.map_err(Error::from)?;
    crate::forget_sessions(&state, account.id);
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in crate::viewer::clear_cookies(&state) {
        response
            .headers_mut()
            .append(axum::http::header::SET_COOKIE, cookie);
    }
    Ok(response)
}

/// How often an account's password may be asked again by a signed-in session.
const PASSWORD_CHECKS: (u32, std::time::Duration) = (10, std::time::Duration::from_secs(900));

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
    match crypto::verify_password(password, stored, dummy).await {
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
    viewer: Viewer,
) -> ApiResult<Json<Vec<SessionSummary>>> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", kind AS "kind: SessionKind", ip, user_agent, created_at, last_seen_at, expires_at
           FROM sessions
           WHERE account_id = $1 AND revoked_at IS NULL AND expires_at > now()
           ORDER BY last_seen_at DESC LIMIT 100"#,
        viewer.account_id.get(),
    )
    .fetch_all(state.db().rw())
    .await
    .map_err(Error::from)?;
    let ids: Vec<Id> = rows.iter().map(|s| s.id).collect();
    let mut devices = state
        .ext::<crate::SessionDevices>()
        .of(&state, &ids)
        .await?;
    let sessions = rows
        .into_iter()
        .map(|s| SessionSummary {
            current: s.id == viewer.session_id,
            push_devices: devices.remove(&s.id).unwrap_or_default(),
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
    .await
    .map_err(Error::from)?;
    if revoked.rows_affected() == 0 {
        return Err(Error::not_found("session").into());
    }
    crate::forget_sessions(&state, viewer.account_id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TotpSetup {
    /// Base32 secret, for typing into an authenticator app.
    pub secret: String,
    /// `otpauth://` URI, for a QR code.
    pub otpauth_uri: String,
}

/// Starts setting up an authenticator app. Two-factor stays off until
/// `/me/2fa/totp/confirm` receives a valid code.
#[utoipa::path(
    post,
    path = "/me/2fa/totp",
    tag = "account",
    operation_id = "startTotp",
    extensions(("x-una-secret" = json!(true))),
    responses((status = 200, body = TotpSetup), (status = 409, description = "`totp_enabled`.", body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn start_totp(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<TotpSetup>> {
    let account = service::find_account(state.db(), viewer.account_id).await?;
    if account.totp_enabled {
        return Err(Error::conflict("totp_enabled").into());
    }
    let secret = crypto::random_bytes::<{ totp::SECRET_LEN }>()?;
    let sealed = state.ext::<Identity>().keys.seal(&secret)?;
    sqlx::query!(
        "INSERT INTO totp_credentials (account_id, secret_enc) VALUES ($1, $2)
         ON CONFLICT (account_id) DO UPDATE SET secret_enc = EXCLUDED.secret_enc, enabled_at = NULL,
             last_used_step = NULL, created_at = now()",
        account.id.get(),
        sealed,
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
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

/// Turns two-factor on after checking a code from the app.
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
        (status = 409, description = "No setup in progress, or already on.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn confirm_totp(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<TotpConfirmRequest>,
) -> ApiResult<Json<RecoveryCodes>> {
    una_kernel::rate::hit(
        state.db(),
        &format!("totp-confirm:{}", viewer.account_id),
        10,
        std::time::Duration::from_secs(600),
    )
    .await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let pending = sqlx::query!(
        "SELECT secret_enc, enabled_at FROM totp_credentials WHERE account_id = $1 FOR UPDATE",
        viewer.account_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(Error::from)?;
    let Some(pending) = pending.filter(|p| p.enabled_at.is_none()) else {
        return Err(Error::conflict("totp_not_pending").into());
    };
    let secret = state.ext::<Identity>().keys.open(&pending.secret_enc)?;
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
    .await
    .map_err(Error::from)?;

    sqlx::query!(
        "DELETE FROM recovery_codes WHERE account_id = $1",
        viewer.account_id.get()
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    let mut codes = Vec::with_capacity(RECOVERY_CODES);
    for _ in 0..RECOVERY_CODES {
        // 80 random bits: beyond guessing even from a copy of the hashes.
        let raw = BASE32_NOPAD
            .encode(&crypto::random_bytes::<10>()?)
            .to_ascii_lowercase();
        sqlx::query!(
            "INSERT INTO recovery_codes (account_id, code_hash) VALUES ($1, $2)",
            viewer.account_id.get(),
            crypto::hash_token(&raw),
        )
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
        codes.push(format!(
            "{}-{}-{}-{}",
            &raw[..4],
            &raw[4..8],
            &raw[8..12],
            &raw[12..]
        ));
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(RecoveryCodes { codes }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TotpDisableRequest {
    /// Required when the account has a password (`has_password`); an
    /// account without one confirms with its provider first.
    #[serde(default)]
    pub password: Option<String>,
    /// A code from the authenticator app, or a recovery code.
    pub code: String,
}

/// Turns two-factor off. Needs the account password and a code, so the
/// password alone never removes the second factor.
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
        (status = 403, description = "`confirmation_required`: an account without a password confirms with its provider first.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn disable_totp(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<TotpDisableRequest>,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db(), viewer.account_id).await?;
    confirm_password(
        &state,
        &viewer,
        request.password.as_deref(),
        account.password_hash,
    )
    .await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    if !super::auth::check_second_factor(&mut tx, &state, account.id, &request.code).await? {
        // A used recovery code or time step stays used.
        tx.commit().await.map_err(Error::from)?;
        return Err(Error::unauthenticated_because("invalid_code").into());
    }
    sqlx::query!(
        "DELETE FROM totp_credentials WHERE account_id = $1",
        account.id.get()
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    sqlx::query!(
        "DELETE FROM recovery_codes WHERE account_id = $1",
        account.id.get()
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    tx.commit().await.map_err(Error::from)?;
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
/// with the link `sendConfirmationEmail` mailed (`email_token`, and the
/// code when two-factor is on), which opens the window here.
#[utoipa::path(
    post, path = "/me/confirm", tag = "account", operation_id = "confirmIdentity", request_body = ConfirmRequest,
    extensions(("x-una-secret" = json!(true))),
    responses(
        (status = 200, body = Confirmed),
        (status = 401, description = "`invalid_credentials`, `invalid_code`, or `invalid_token`: the mailed link is unknown, used, expired, another session's or for an address the account no longer has.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`confirmation_required`: an account without a password confirms with its provider or a mailed link.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`code_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn confirm(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<ConfirmRequest>,
) -> ApiResult<Json<Confirmed>> {
    let account = service::find_account(state.db(), viewer.account_id).await?;
    if account.password_hash.is_none()
        && let Some(token) = request.email_token.as_deref()
    {
        return confirm_by_mail(&state, &viewer, &account, token, request.code.as_deref())
            .await
            .map(Json);
    }
    if account.password_hash.is_none() {
        // Its provider confirmed it, or nothing did: the window isn't
        // stretched here.
        let until = sqlx::query_scalar!(
            r#"SELECT confirmed_at + make_interval(secs => $2) AS "until!" FROM sessions
               WHERE id = $1 AND confirmed_at > now() - make_interval(secs => $2)"#,
            viewer.session_id.get(),
            CONFIRM_WINDOW_SECS as f64,
        )
        .fetch_optional(state.db().rw())
        .await
        .map_err(Error::from)?;
        return match until {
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
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let two_factor = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM totp_credentials WHERE account_id = $1 AND enabled_at IS NOT NULL) AS "on!""#,
        account.id.get(),
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(Error::from)?;
    if two_factor {
        let Some(code) = request.code.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Err(Error::invalid(
                "code",
                "code_required",
                "Enter the code from your authenticator app.",
            )
            .into());
        };
        if !super::auth::check_second_factor(&mut tx, &state, account.id, code).await? {
            tx.commit().await.map_err(Error::from)?;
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
    .await
    .map_err(Error::from)?;
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(Confirmed { until }))
}

/// How long a mailed confirmation link works.
const CONFIRM_MAIL_TTL: std::time::Duration = std::time::Duration::from_secs(900);

/// Mails a link that confirms this session, for an account without a
/// password whose provider can't confirm it (a provider that doesn't say
/// when the person signed in, `auth_time`, or one switched off). It goes
/// to the account's address, which must be verified; the session that
/// asked posts it to `confirmIdentity` (`email_token`) within 15 minutes,
/// with its code when two-factor is on. An account with a password
/// confirms with it.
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
    viewer: Viewer,
) -> ApiResult<StatusCode> {
    let account = service::find_account(state.db(), viewer.account_id).await?;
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
        std::time::Duration::from_secs(3600),
    )
    .await?;
    let name = super::auth::display_name_for(&state, account.id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let token = service::issue_token(
        &mut tx,
        &state,
        account.id,
        TokenPurpose::EmailConfirm,
        CONFIRM_MAIL_TTL,
        serde_json::json!({ "session": viewer.session_id, "email": account.email }),
    )
    .await?;
    una_mail::SendEmail {
        to: account.email.clone(),
        locale: account.locale.clone(),
        template: "identity.email.confirm".into(),
        args: std::collections::BTreeMap::from([
            ("name".into(), name),
            (
                "link".into(),
                format!("{}/confirm?token={token}", state.config().http.app_url()),
            ),
        ]),
        ..Default::default()
    }
    .queue(&mut tx, state.ids())
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::ACCEPTED)
}

/// Confirms the session from a mailed link: only the session that asked,
/// only while the account still has the verified address it went to, and
/// with the second factor when two-factor is on, as a password would be
/// asked with it. Tries are counted with the password's.
async fn confirm_by_mail(
    state: &AppState,
    viewer: &Viewer,
    account: &service::AccountRow,
    token: &str,
    code: Option<&str>,
) -> ApiResult<Confirmed> {
    rate::hit(
        state.db(),
        &format!("password:account:{}", viewer.account_id),
        PASSWORD_CHECKS.0,
        PASSWORD_CHECKS.1,
    )
    .await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let invalid = || Error::unauthenticated_because("invalid_token");
    let Some(open) = service::find_token(&mut tx, TokenPurpose::EmailConfirm, token).await? else {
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
            tx.commit().await.map_err(Error::from)?;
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
    .await
    .map_err(Error::from)?;
    tx.commit().await.map_err(Error::from)?;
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
    viewer: Viewer,
    Path(permission): Path<String>,
) -> ApiResult<Json<una_acl::Usage>> {
    let acl = state.ext::<Acl>();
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
