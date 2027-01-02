//! Signing in with a code sent by email, without a password: for someone who
//! has an account, and for someone who gets one by it, as a guest asked into
//! a workspace does (docs/workspaces.md, "Coming in without a password").

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_core::{Error, Id};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Problem};
use una_kernel::{AppState, rate};
use una_mail::SendEmail;
use utoipa::ToSchema;

use super::account::{SECURITY_SETTINGS, audit_own, tell};
use super::auth::{
    CHALLENGE_TTL, Credential, MAX_CODE_ATTEMPTS, Signup, SignupInput, create_account,
    passwords_on, retire_ways_in, start_session, tell_two_factor_off,
};
use super::{ClientKind, SessionInfo, client_info, session_parts, with_cookies};
use crate::external::SignInSettings;
use crate::fields::FieldInput;
use crate::model::{AccountStatus, SessionKind, TokenPurpose};
use crate::service::{self, AccountRow, NewSession};
use crate::signup::{SignupAttempt, SignupChecks};
use crate::{Identity, IdentitySettings, SignupPlaces, crypto};

const CODE_TTL: Duration = Duration::from_mins(15);
const MINUTE: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);

/// Refuses where the site doesn't sign people in with emailed codes.
pub(super) fn require_email_code(state: &AppState) -> una_core::Result<()> {
    if state.settings().get::<SignInSettings>().email_code {
        Ok(())
    } else {
        Err(Error::forbidden("email_code_off"))
    }
}

// No `Debug` on what carries a code, a flow secret or an invitation, so none
// reaches a log.
#[derive(Deserialize, ToSchema)]
pub struct EmailCodeRequest {
    pub email: String,
    /// The language of the mail to someone without an account: normally the
    /// device's. An account's mail is in its own.
    pub locale: Option<String>,
    /// An invitation's code, for someone who may not have an account.
    pub invite: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct EmailCodeSent {
    /// The secret the client keeps (the web app in `sessionStorage`) and
    /// sends with the code, which works with no other.
    pub flow: String,
    /// How long the code works, in seconds.
    pub expires_in: u64,
}

/// Emails a code to sign in with, to an address that has an account or may
/// make one: with an invitation, or where the site takes new accounts. The
/// answer is the same either way, so it can't be used to find out which
/// addresses have accounts. With an invitation to a workspace it is refused
/// when the invitation can't be used with the address.
#[utoipa::path(
    post, path = "/auth/email-code", tag = "auth", operation_id = "sendSignInCode",
    security((), ("session" = []), ("bearer" = [])), request_body = EmailCodeRequest,
    extensions(("x-una-secret" = json!(true))),
    responses(
        (status = 202, body = EmailCodeSent),
        (status = 403, description = "`email_code_off`: the site doesn't sign people in this way; `invitation_ended` or `invitation_other_address`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many codes asked for, for the address or from here.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn send(
    State(state): State<AppState>,
    Ext(identity): Ext<Identity>,
    Ext(checks): Ext<SignupChecks>,
    ip: ClientIp,
    Json(request): Json<EmailCodeRequest>,
) -> ApiResult<(StatusCode, Json<EmailCodeSent>)> {
    require_email_code(&state)?;
    let email = service::validate_email(&request.email).map_err(|e| Error::Invalid(vec![e]))?;
    limit_sending(&state, ip, &email).await?;
    let attempt = SignupAttempt {
        email: email.clone(),
        ip: ip.0.map(|ip| ip.to_string()),
        invite: request.invite.filter(|code| !code.trim().is_empty()),
    };
    // Said whether or not the address has an account, so it tells nothing
    // about that.
    let invited = state.ext::<SignupPlaces>().asked(&attempt);
    if invited {
        checks.check(&state, &attempt).await?;
    }
    let account = service::find_account_by_email(state.db(), &email).await?;
    // To the account's own address, never to the one typed: letters the
    // database takes for the same (a Kelvin sign for a K) can be another
    // mailbox.
    let to = account.as_ref().map_or(&email, |a| &a.email).clone();
    let mail = match account {
        Some(account) => mail_account(&state, account).await?,
        None if !state
            .settings()
            .get::<IdentitySettings>()
            .allow_registration =>
        {
            Mail::None
        }
        None if invited || checks.check(&state, &attempt).await.is_ok() => {
            Mail::Code(newcomers_locale(&state, request.locale.as_deref()))
        }
        None => Mail::None,
    };
    let flow = issue(&state, &identity, &to, mail).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(EmailCodeSent {
            flow,
            expires_in: CODE_TTL.as_secs(),
        }),
    ))
}

async fn limit_sending(state: &AppState, ip: ClientIp, email: &str) -> una_core::Result<()> {
    let address = email.to_lowercase();
    let from = ip.key();
    rate::hit(state.db(), &format!("email-code:ip:{from}"), 20, HOUR).await?;
    // Per address and where it is asked from, so a stranger asking doesn't
    // keep the owner out; the wider count bounds what a mailbox is sent.
    let here = format!("email-code:email:{address}:{from}");
    rate::hit(state.db(), &here, 5, 15 * MINUTE).await?;
    rate::hit(state.db(), &format!("email-code:email:{address}"), 15, HOUR).await
}

/// What an address is sent.
enum Mail {
    /// A code, in this language.
    Code(String),
    /// Which providers to sign in through, and no code.
    Providers(Box<AccountRow>, Vec<String>),
    None,
}

async fn mail_account(state: &AppState, account: AccountRow) -> una_core::Result<Mail> {
    if account.status != AccountStatus::Active {
        return Ok(Mail::None);
    }
    let mut conn = state.db().rw().acquire().await?;
    let providers = providers_instead(&mut conn, state, &account).await?;
    if providers.is_empty() {
        return Ok(Mail::Code(account.locale));
    }
    Ok(Mail::Providers(Box::new(account), providers))
}

/// The providers that sign the account in rather than its mailbox, as for a
/// recovery (`auth::forgot_password`): where passwords are off, a mail never
/// stands for a provider that vouches for the address.
async fn providers_instead(
    conn: &mut PgConnection,
    state: &AppState,
    account: &AccountRow,
) -> una_core::Result<Vec<String>> {
    if passwords_on(state) {
        return Ok(Vec::new());
    }
    crate::external::resolve::vouching_providers(conn, state, account.id, &account.email).await
}

fn newcomers_locale(state: &AppState, asked: Option<&str>) -> String {
    asked
        .and_then(|locale| service::validate_locale(locale).ok())
        .map_or_else(
            || state.site_locale(),
            |locale| state.wording_locale(&locale),
        )
}

/// Keeps the code, sent or not, and queues its mail; the flow's secret.
async fn issue(
    state: &AppState,
    identity: &Identity,
    email: &str,
    mail: Mail,
) -> una_core::Result<String> {
    let id = state.new_id()?;
    let flow = crypto::random_token()?;
    let code = crypto::mail_code()?;
    let mac = matches!(mail, Mail::Code(_)).then(|| identity.keys.sign_in_code_mac(id, &code));
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO sign_in_codes (id, flow_hash, email, code_mac, expires_at)
         VALUES ($1, $2, $3::text::citext, $4, now() + make_interval(secs => $5))",
        id.get(),
        crypto::hash_token(&flow),
        email,
        mac,
        CODE_TTL.as_secs_f64(),
    )
    .execute(&mut *tx)
    .await?;
    let (to, locale, template, args) = match mail {
        Mail::Code(locale) => {
            let code = format!("{}-{}", &code[..4], &code[4..]);
            let args = BTreeMap::from([("code".to_owned(), code)]);
            (
                email.to_owned(),
                locale,
                "identity.email.sign_in_code",
                args,
            )
        }
        Mail::Providers(account, providers) => {
            let args = BTreeMap::from([
                (
                    "name".to_owned(),
                    service::mail_name(&mut *tx, account.id).await?,
                ),
                ("provider".to_owned(), providers.join(", ")),
            ]);
            let template = "identity.email.recover_with_provider";
            (account.email, account.locale, template, args)
        }
        Mail::None => {
            tx.commit().await?;
            return Ok(flow);
        }
    };
    SendEmail {
        to,
        locale,
        template: template.into(),
        args,
        ..Default::default()
    }
    .queue(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(flow)
}

#[derive(Deserialize, ToSchema)]
pub struct EmailCodeSignIn {
    /// The secret `sendSignInCode` answered.
    pub flow: String,
    /// The code from the mail, with or without its dash.
    pub code: String,
    #[serde(default)]
    pub client: ClientKind,
    /// What someone without an account is called. Left out, they are asked
    /// for it (`422`, `display_name`), and the code still works.
    pub display_name: Option<String>,
    /// A new account's language, as in `register`.
    pub locale: Option<String>,
    /// The invitation's code, which a new account takes with it. Somebody who
    /// has an account takes it once signed in (`acceptWorkspaceInvitation`).
    pub invite: Option<String>,
    /// A new account's fields, as in `register`.
    #[serde(default)]
    pub fields: Vec<FieldInput>,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EmailCodeResult {
    SignedIn {
        session: SessionInfo,
        /// The account was made by this sign-in.
        new_account: bool,
    },
    /// Send a code from the authenticator app (or a recovery code) to
    /// `/auth/2fa/verify` with this challenge within five minutes.
    TwoFactorRequired { challenge: String },
}

/// Signs in with the emailed code, which works once. An address nobody has
/// an account with gets one, with no password and its address confirmed,
/// where a sign-up would be taken. An account whose address nobody had
/// confirmed loses its password and every other way in: whoever set them may
/// never have read its mail. Five wrong codes end the flow.
#[utoipa::path(
    post, path = "/auth/email-code/verify", tag = "auth", operation_id = "signInWithCode",
    security((), ("session" = []), ("bearer" = [])), request_body = EmailCodeSignIn,
    responses(
        (status = 200, body = EmailCodeResult),
        (status = 401, description = "`invalid_code`, or `invalid_token`: the flow is unknown, spent or expired, and a new code is needed.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`email_code_off`, `account_suspended`, `account_not_active`, or `sign_in_with_provider`: the account signs in through its provider. For a new account also `registration_closed`, `invite_required`, `invitation_ended` or `invitation_other_address`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields of a new account; `display_name` is `required`.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn verify(
    State(state): State<AppState>,
    Ext(identity): Ext<Identity>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(request): Json<EmailCodeSignIn>,
) -> ApiResult<Response> {
    require_email_code(&state)?;
    let key = format!("email-code:verify:{}", ip.key());
    rate::hit(state.db(), &key, 30, 10 * MINUTE).await?;
    let code = check_code(&state, &identity, &request).await?;
    let signed_in = match service::find_account_by_email(state.db(), &code.email).await? {
        Some(account) => {
            let kind = request.client.into();
            sign_in(&state, &code, account.id, kind, ip, &headers).await?
        }
        None => sign_up(&state, &code, request, ip, &headers).await?,
    };
    let (session, new_account) = match signed_in {
        SignedIn::Session(session, new_account) => (session, new_account),
        SignedIn::Challenge(challenge) => {
            return Ok(Json(EmailCodeResult::TwoFactorRequired { challenge }).into_response());
        }
    };
    let (session, cookies) = session_parts(&state, session);
    let result = EmailCodeResult::SignedIn {
        session,
        new_account,
    };
    Ok(with_cookies(StatusCode::OK, result, cookies))
}

/// A code typed right, not used yet.
struct Right {
    id: Id,
    email: String,
}

impl Right {
    /// Uses it up, which one sign-in does.
    async fn spend(&self, conn: &mut PgConnection) -> una_core::Result<()> {
        let spent = sqlx::query!("DELETE FROM sign_in_codes WHERE id = $1", self.id.get())
            .execute(conn)
            .await?;
        if spent.rows_affected() == 0 {
            return Err(Error::unauthenticated_because("invalid_token"));
        }
        Ok(())
    }
}

/// The address the code proves. A wrong one is counted before it is answered.
async fn check_code(
    state: &AppState,
    identity: &Identity,
    request: &EmailCodeSignIn,
) -> una_core::Result<Right> {
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"SELECT id AS "id: Id", email::text AS "email!", code_mac FROM sign_in_codes
           WHERE flow_hash = $1 AND expires_at > now() AND attempts < $2 FOR UPDATE"#,
        crypto::hash_token(&request.flow),
        MAX_CODE_ATTEMPTS,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::unauthenticated_because("invalid_token"))?;
    let right = crypto::normalize_mail_code(&request.code)
        .zip(row.code_mac)
        .is_some_and(|(code, mac)| identity.keys.sign_in_code_matches(row.id, &code, &mac));
    if !right {
        sqlx::query!(
            "UPDATE sign_in_codes SET attempts = attempts + 1 WHERE id = $1",
            row.id.get()
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Err(Error::unauthenticated_because("invalid_code"));
    }
    Ok(Right {
        id: row.id,
        email: row.email,
    })
}

enum SignedIn {
    /// The session, and whether its account is new.
    Session(NewSession, bool),
    Challenge(String),
}

async fn sign_in(
    state: &AppState,
    code: &Right,
    account: Id,
    kind: SessionKind,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<SignedIn> {
    let mut tx = state.db().rw().begin().await?;
    code.spend(&mut tx).await?;
    // Read again under the lock: the address may have gone to another
    // account since, or the account out of use.
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
        account.get()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let account = service::find_account(&mut *tx, account).await?;
    if !account.email.eq_ignore_ascii_case(&code.email) {
        return Err(Error::unauthenticated_because("invalid_token").into());
    }
    match account.status {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(Error::forbidden("account_suspended").into()),
        AccountStatus::Deleted => return Err(Error::forbidden("account_not_active").into()),
    }
    if !providers_instead(&mut tx, state, &account)
        .await?
        .is_empty()
    {
        return Err(Error::forbidden("sign_in_with_provider").into());
    }
    let squatted = !account.email_verified && claim(&mut tx, state, &account, code, ip).await?;
    let signed_in = if account.totp_enabled && !squatted {
        let data = json!({ "client": kind, "method": "email_code" });
        let purpose = TokenPurpose::MfaChallenge;
        SignedIn::Challenge(
            service::issue_token(&mut tx, state, account.id, purpose, CHALLENGE_TTL, data).await?,
        )
    } else {
        SignedIn::Session(
            start_session(&mut tx, state, account.id, kind, ip, headers).await?,
            false,
        )
    };
    tx.commit().await?;
    crate::forget_sessions(state, account.id);
    Ok(signed_in)
}

/// The address is confirmed by this code and by nothing before it, so
/// whoever set the account up may be someone else, who would go on reading
/// it: their password, sessions and unproven links go, as with a mailed
/// recovery (`auth::reset_password`). Answers whether a second factor set up
/// on it is theirs too, and gone.
async fn claim(
    conn: &mut PgConnection,
    state: &AppState,
    account: &AccountRow,
    code: &Right,
    ip: ClientIp,
) -> ApiResult<bool> {
    sqlx::query!(
        "UPDATE accounts SET email_verified_at = now(), password_hash = NULL,
                password_changed_at = now(), updated_at = now() WHERE id = $1",
        account.id.get(),
    )
    .execute(&mut *conn)
    .await?;
    let dropped = retire_ways_in(conn, state, account).await?;
    let had_password = account.password_hash.is_some();
    let squatted = dropped > 0 || !had_password;
    if squatted && service::forget_second_factor(conn, account.id).await? {
        tell_two_factor_off(conn, state, account, code.id).await?;
    }
    if had_password {
        let to = (account.email.as_str(), account.locale.as_str());
        let template = "identity.email.password_removed";
        tell(
            conn,
            state,
            account.id,
            to,
            template,
            SECURITY_SETTINGS,
            &[],
        )
        .await?;
        let details = json!({ "removed": true, "by": "email_code" });
        let action = "account.password_change";
        audit_own(conn, state, account.id, None, &ip, action, details).await?;
    }
    Ok(squatted)
}

/// Makes the account the code's address has none of, as `auth::register`
/// does.
async fn sign_up(
    state: &AppState,
    code: &Right,
    request: EmailCodeSignIn,
    ip: ClientIp,
    headers: &HeaderMap,
) -> ApiResult<SignedIn> {
    let settings = state.settings().get::<IdentitySettings>();
    if !settings.allow_registration {
        return Err(Error::forbidden("registration_closed").into());
    }
    let name = request.display_name.filter(|n| !n.trim().is_empty());
    let Some(display_name) = name else {
        return Err(Error::invalid("display_name", "required", "Enter your name.").into());
    };
    let key = format!("register:ip:{}", ip.key());
    rate::hit(state.db(), &key, 10, HOUR).await?;
    let input = SignupInput {
        email: code.email.clone(),
        password: None,
        display_name,
        handle: None,
        locale: request.locale,
        client: request.client,
        invite: request.invite,
        fields: request.fields,
    };
    let signup = Signup::check(state, &settings, input, ip)?;
    let checks = state.ext::<SignupChecks>();
    checks.check(state, &signup.attempt).await?;
    let mut tx = state.db().rw().begin().await?;
    code.spend(&mut tx).await?;
    let (account_id, profile) =
        create_account(&mut tx, state, &signup, Credential::Mailbox).await?;
    checks
        .joined(state, &mut tx, &signup.attempt, account_id, profile.id)
        .await?;
    let session = service::create_session(
        &mut tx,
        state,
        account_id,
        signup.client.into(),
        Some(profile.id),
        &client_info(ip, headers),
        settings.session_ttl(),
    )
    .await?;
    tx.commit().await?;
    Ok(SignedIn::Session(session, true))
}
