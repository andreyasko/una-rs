//! Storage and validation shared by the identity endpoints.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, PgExecutor};
use una_core::{Error, FieldError, Id, Result};
use una_db::Db;
use una_kernel::{AppState, publish};
use utoipa::ToSchema;

use crate::Place;
use crate::crypto;
use crate::fields::FieldAudience;
use crate::model::{AccountStatus, ProfileKind, ProfileStatus, SessionKind, TokenPurpose};

pub(crate) const MAX_PASSWORD_CHARS: usize = 128;
const RESERVED_HANDLES: &[&str] = &[
    "about",
    "admin",
    "administrator",
    "api",
    "help",
    "login",
    "logout",
    "me",
    "moderator",
    "root",
    "settings",
    "signin",
    "signup",
    "support",
    "system",
    "una",
];

/// An image served at a stable path, `/api/v1/images/{id}`, relative to the
/// API's origin. Add `?size=thumb`, `medium` or `large` for a copy of that size;
/// without one it is the largest. Never the upload itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, ToSchema)]
#[sqlx(transparent)]
#[schema(value_type = String, example = "/api/v1/images/1203897410298712064")]
pub struct ImagePath(pub Id);

impl Serialize for ImagePath {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&format!("/api/v1/images/{}", self.0))
    }
}

/// A profile as anyone allowed to see it sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Profile {
    pub id: Id,
    #[serde(skip)]
    pub account_id: Id,
    /// The workspace it is in, for good.
    #[serde(skip)]
    pub workspace_id: Id,
    pub kind: ProfileKind,
    pub handle: Option<String>,
    pub display_name: String,
    pub about: String,
    pub status: ProfileStatus,
    /// Square picture, if set.
    pub avatar: Option<ImagePath>,
    /// Wide banner, if set.
    pub cover: Option<ImagePath>,
    pub created_at: DateTime<Utc>,
    /// Featured by staff, for showcases such as Explore.
    pub featured: bool,
    /// Who may see the profile beyond its name and picture: its page, its
    /// information, its timeline and its connections. Groups are always
    /// `public` here; a group's own `visibility` is its privacy.
    pub visible_to: FieldAudience,
    /// `about` and `cover` are withheld in this copy. Always so for a
    /// profile that isn't `public` where it is embedded (an author, a
    /// member, a row of a list), which is the same for every viewer; and in
    /// `GET /profiles/{id}` for a viewer `visible_to` doesn't reach, who
    /// shows a private profile with its name and picture.
    pub restricted: bool,
    /// Who may start a conversation with it. Only the edit form is told.
    #[serde(skip)]
    pub contactable_by: FieldAudience,
}

impl Profile {
    /// The copy anyone may be shown: a profile that isn't public keeps its
    /// name, handle and picture, and loses `about` and `cover`.
    pub fn withheld(mut self) -> Self {
        if self.visible_to != FieldAudience::Public {
            self.about.clear();
            self.cover = None;
            self.restricted = true;
        }
        self
    }

    /// The copy a profile across a block is shown to the one blocking it:
    /// withheld as a private profile is, whatever its `visible_to`.
    pub fn closed(mut self) -> Self {
        self.about.clear();
        self.cover = None;
        self.restricted = true;
        self
    }
}

/// The account's people and organizations, the profiles it may act as: a
/// group it created is the group's, not one of the account's.
pub async fn load_profiles(db: &Db, account_id: Id) -> Result<Vec<Profile>> {
    Ok(sqlx::query_as!(
        Profile,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                  handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                  contactable_by AS "contactable_by: FieldAudience"
           FROM profiles WHERE account_id = $1 AND kind <> 'group' AND status NOT IN ('deleted', 'left') ORDER BY id"#,
        account_id.get(),
    )
    .fetch_all(db.rw())
    .await?)
}

/// A profile as it is, `about` and `cover` included whatever `visible_to`
/// says: for its owner, for writes, and for reads that go on to check who
/// asks ([`crate::may_view`]). One out of `place` isn't there.
pub async fn load_profile(db: &Db, place: Place, id: Id) -> Result<Option<Profile>> {
    Ok(sqlx::query_as!(
        Profile,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                  handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                  contactable_by AS "contactable_by: FieldAudience"
           FROM profiles WHERE id = $1 AND workspace_id = $2
             AND ($3::bigint IS NULL OR workspace_guest_sees($3, id))"#,
        id.get(),
        place.workspace.get(),
        place.guest.map(Id::get),
    )
    .fetch_optional(db.ro())
    .await?)
}

/// How the acting profile and another one block each other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Blocking {
    /// The acting profile blocks the other.
    pub blocks: bool,
    /// The other blocks the acting profile. Nothing a client gets says it.
    pub blocked_by: bool,
}

impl Blocking {
    pub fn either(self) -> bool {
        self.blocks || self.blocked_by
    }
}

struct FacingRow {
    id: Id,
    account_id: Id,
    workspace_id: Id,
    kind: ProfileKind,
    handle: Option<String>,
    display_name: String,
    about: String,
    status: ProfileStatus,
    avatar: Option<ImagePath>,
    cover: Option<ImagePath>,
    created_at: DateTime<Utc>,
    featured: bool,
    visible_to: FieldAudience,
    contactable_by: FieldAudience,
    blocks: bool,
    blocked_by: bool,
}

impl FacingRow {
    fn split(self) -> (Profile, Blocking) {
        (
            Profile {
                id: self.id,
                account_id: self.account_id,
                workspace_id: self.workspace_id,
                kind: self.kind,
                handle: self.handle,
                display_name: self.display_name,
                about: self.about,
                status: self.status,
                avatar: self.avatar,
                cover: self.cover,
                created_at: self.created_at,
                featured: self.featured,
                visible_to: self.visible_to,
                restricted: false,
                contactable_by: self.contactable_by,
            },
            Blocking {
                blocks: self.blocks,
                blocked_by: self.blocked_by,
            },
        )
    }
}

/// [`load_profile`], with how `acting` and the profile block each other,
/// in the same one query. No block is read for a guest (`None`).
pub async fn load_profile_facing(
    db: &Db,
    place: Place,
    id: Id,
    acting: Option<Id>,
) -> Result<Option<(Profile, Blocking)>> {
    Ok(sqlx::query_as!(
        FacingRow,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                  handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at,
                  featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience",
                  contactable_by AS "contactable_by: FieldAudience",
                  EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $2 AND blocked_id = p.id) AS "blocks!",
                  EXISTS (SELECT 1 FROM blocks WHERE blocker_id = p.id AND blocked_id = $2) AS "blocked_by!"
           FROM profiles p WHERE id = $1 AND workspace_id = $3
             AND ($4::bigint IS NULL OR workspace_guest_sees($4, p.id))"#,
        id.get(),
        acting.map(Id::get),
        place.workspace.get(),
        place.guest.map(Id::get),
    )
    .fetch_optional(db.ro())
    .await?
    .map(FacingRow::split))
}

/// [`load_profile_facing`] by handle.
pub(crate) async fn load_profile_by_handle_facing(
    db: &Db,
    place: Place,
    handle: &str,
    acting: Option<Id>,
) -> Result<Option<(Profile, Blocking)>> {
    Ok(sqlx::query_as!(
        FacingRow,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                  handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at,
                  featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience",
                  contactable_by AS "contactable_by: FieldAudience",
                  EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $2 AND blocked_id = p.id) AS "blocks!",
                  EXISTS (SELECT 1 FROM blocks WHERE blocker_id = p.id AND blocked_id = $2) AS "blocked_by!"
           FROM profiles p WHERE handle = ($1::text)::citext AND workspace_id = $3
             AND ($4::bigint IS NULL OR workspace_guest_sees($4, p.id))"#,
        handle,
        acting.map(Id::get),
        place.workspace.get(),
        place.guest.map(Id::get),
    )
    .fetch_optional(db.ro())
    .await?
    .map(FacingRow::split))
}

#[derive(Debug)]
pub struct AccountRow {
    pub id: Id,
    pub email: String,
    pub email_verified: bool,
    pub password_hash: Option<String>,
    pub status: AccountStatus,
    pub locale: String,
    pub totp_enabled: bool,
    pub email_notifications: bool,
    pub email_news: bool,
    /// The address it asked to change to, while the link mailed there works.
    pub pending_email: Option<String>,
    /// Recovery codes not used yet; `None` without two-factor.
    pub recovery_codes_left: Option<i64>,
}

pub async fn find_account_by_email(db: &Db, email: &str) -> Result<Option<AccountRow>> {
    find_account_by_email_in(db.rw(), email).await
}

/// [`find_account_by_email`] in the caller's transaction.
pub(crate) async fn find_account_by_email_in(
    db: impl PgExecutor<'_>,
    email: &str,
) -> Result<Option<AccountRow>> {
    Ok(sqlx::query_as!(
        AccountRow,
        r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                  a.password_hash, a.status AS "status: AccountStatus", a.locale,
                  EXISTS (SELECT 1 FROM totp_credentials t
                          WHERE t.account_id = a.id AND t.enabled_at IS NOT NULL) AS "totp_enabled!",
                  a.email_notifications, a.email_news,
                  CASE WHEN a.pending_email_until > now() THEN a.pending_email::text END AS pending_email,
                  CASE WHEN EXISTS (SELECT 1 FROM totp_credentials t
                                    WHERE t.account_id = a.id AND t.enabled_at IS NOT NULL)
                       THEN (SELECT count(*) FROM recovery_codes r
                             WHERE r.account_id = a.id AND r.used_at IS NULL) END AS recovery_codes_left
           FROM accounts a WHERE a.email = ($1::text)::citext"#,
        email.trim(),
    )
    .fetch_optional(db)
    .await?)
}

/// One of an account's person or organization profiles, named by its id
/// or its handle (with or without `@`): whom `una admin grant-role
/// --profile` gives a role to.
pub async fn find_own_profile(db: &Db, account: Id, name: &str) -> Result<Option<Id>> {
    let name = name.trim();
    let id = name.parse::<i64>().ok();
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM profiles
           WHERE account_id = $1 AND kind IN ('person', 'organization') AND status NOT IN ('deleted', 'left')
             AND (id = $2 OR handle = $3::text::citext)
           ORDER BY id LIMIT 1"#,
        account.get(),
        id,
        name.trim_start_matches('@'),
    )
    .fetch_optional(db.rw())
    .await?)
}

pub(crate) async fn find_account(db: impl PgExecutor<'_>, id: Id) -> Result<AccountRow> {
    sqlx::query_as!(
        AccountRow,
        r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                  a.password_hash, a.status AS "status: AccountStatus", a.locale,
                  EXISTS (SELECT 1 FROM totp_credentials t
                          WHERE t.account_id = a.id AND t.enabled_at IS NOT NULL) AS "totp_enabled!",
                  a.email_notifications, a.email_news,
                  CASE WHEN a.pending_email_until > now() THEN a.pending_email::text END AS pending_email,
                  CASE WHEN EXISTS (SELECT 1 FROM totp_credentials t
                                    WHERE t.account_id = a.id AND t.enabled_at IS NOT NULL)
                       THEN (SELECT count(*) FROM recovery_codes r
                             WHERE r.account_id = a.id AND r.used_at IS NULL) END AS recovery_codes_left
           FROM accounts a WHERE a.id = $1"#,
        id.get(),
    )
    .fetch_optional(db)
    .await?
    .ok_or(Error::not_found("account"))
}

pub(crate) struct NewSession {
    pub(crate) id: Id,
    pub(crate) token: String,
    pub(crate) kind: SessionKind,
    pub(crate) expires_at: DateTime<Utc>,
}

pub(crate) async fn create_session(
    conn: &mut PgConnection,
    state: &AppState,
    account_id: Id,
    kind: SessionKind,
    profile_id: Option<Id>,
    client: &ClientInfo,
    ttl: Duration,
) -> Result<NewSession> {
    let id = state.new_id()?;
    let token = crypto::random_token()?;
    // The account before what refers to it: see `lock_account`.
    sqlx::query!(
        "UPDATE accounts SET last_login_at = now() WHERE id = $1",
        account_id.get()
    )
    .execute(&mut *conn)
    .await?;
    mark_active(&mut *conn, state, account_id).await?;
    let expires_at = sqlx::query_scalar!(
        r#"INSERT INTO sessions (id, account_id, token_hash, kind, active_profile_id, ip, user_agent, expires_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(secs => $8))
           RETURNING expires_at"#,
        id.get(),
        account_id.get(),
        crypto::hash_token(&token),
        kind as SessionKind,
        profile_id.map(Id::get),
        client.ip.as_deref(),
        client.user_agent.as_deref(),
        ttl.as_secs_f64(),
    )
    .fetch_one(&mut *conn)
    .await?;
    if let Some(profile) = profile_id {
        crate::workspace::mark_acting(&mut *conn, profile).await?;
    }
    Ok(NewSession {
        id,
        token,
        kind,
        expires_at,
    })
}

/// Records that the account is in use, at most once an hour, and announces
/// its return when it had been away longer than `dormant_days`.
///
/// The row is locked `FOR NO KEY UPDATE`, as [`lock_account`] does: whatever
/// was written that refers to the account holds its key until it commits, and
/// may wait for this row itself, so a lock that waited for it might never be
/// granted.
pub(crate) async fn mark_active(
    conn: &mut PgConnection,
    state: &AppState,
    account_id: Id,
) -> Result<()> {
    let previous = sqlx::query_scalar!(
        r#"WITH prev AS (SELECT active_at FROM accounts WHERE id = $1 FOR NO KEY UPDATE)
           UPDATE accounts a SET active_at = now() FROM prev
           WHERE a.id = $1 AND prev.active_at < now() - interval '1 hour'
           RETURNING prev.active_at"#,
        account_id.get()
    )
    .fetch_optional(&mut *conn)
    .await?;
    let dormant = i64::from(
        state
            .settings()
            .get::<crate::IdentitySettings>()
            .dormant_days,
    );
    if let Some(away_since) = previous
        && away_since < state.clock().database_now() - chrono::Duration::days(dormant)
    {
        publish(
            &mut *conn,
            state.ids(),
            &crate::events::AccountReturned {
                account_id,
                away_since,
            },
        )
        .await?;
    }
    Ok(())
}

/// The profile a new session starts with: the oldest person profile, else
/// the oldest organization.
pub(crate) async fn default_profile(conn: &mut PgConnection, account_id: Id) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM profiles
           WHERE account_id = $1 AND kind <> 'group' AND status NOT IN ('deleted', 'left')
           ORDER BY kind = 'person' DESC, id LIMIT 1"#,
        account_id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The name mail to an account greets it by: its [`default_profile`]'s,
/// empty without one.
pub(crate) async fn mail_name(db: impl PgExecutor<'_>, account_id: Id) -> Result<String> {
    Ok(sqlx::query_scalar!(
        "SELECT display_name FROM profiles
         WHERE account_id = $1 AND kind <> 'group' AND status <> 'deleted'
         ORDER BY kind = 'person' DESC, id LIMIT 1",
        account_id.get(),
    )
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

pub(crate) async fn revoke_sessions(
    conn: &mut PgConnection,
    account_id: Id,
    except: Option<Id>,
) -> Result<()> {
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now()
         WHERE account_id = $1 AND revoked_at IS NULL AND id IS DISTINCT FROM $2",
        account_id.get(),
        except.map(Id::get),
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Locks the account for the caller's transaction, before it touches the
/// account's tokens, sessions, links or second factor. Everything that
/// changes more than one of them takes the account first, so of two such
/// changes one waits here holding nothing the other needs. What refers to the account can still be
/// written meanwhile; a change of its address needs `FOR UPDATE` instead,
/// from the start.
pub(crate) async fn lock_account(conn: &mut PgConnection, account_id: Id) -> Result<()> {
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE",
        account_id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(())
}

/// Spends the account's open tokens of `purpose`, so links sent earlier stop working.
pub(crate) async fn retire_tokens(
    conn: &mut PgConnection,
    account_id: Id,
    purpose: TokenPurpose,
) -> Result<()> {
    sqlx::query!(
        "UPDATE auth_tokens SET used_at = now() WHERE account_id = $1 AND purpose = $2 AND used_at IS NULL",
        account_id.get(),
        purpose as TokenPurpose,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Spends every open token of the account, whatever it was issued for: no
/// link, code or challenge from before works any more.
pub(crate) async fn retire_all_tokens(conn: &mut PgConnection, account_id: Id) -> Result<()> {
    sqlx::query!(
        "UPDATE auth_tokens SET used_at = now() WHERE account_id = $1 AND used_at IS NULL",
        account_id.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether two-factor is on for `account`.
pub async fn two_factor(db: impl PgExecutor<'_>, account: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM totp_credentials WHERE account_id = $1 AND enabled_at IS NOT NULL) AS "on!""#,
        account.get(),
    )
    .fetch_one(db)
    .await?)
}

/// Turns the account's second factor off: the authenticator and its
/// recovery codes. Answers whether it was on.
pub(crate) async fn forget_second_factor(conn: &mut PgConnection, account: Id) -> Result<bool> {
    let was_on = sqlx::query_scalar!(
        r#"WITH gone AS (DELETE FROM totp_credentials WHERE account_id = $1 RETURNING enabled_at)
           SELECT EXISTS (SELECT 1 FROM gone WHERE enabled_at IS NOT NULL) AS "on!""#,
        account.get()
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM recovery_codes WHERE account_id = $1",
        account.get()
    )
    .execute(&mut *conn)
    .await?;
    Ok(was_on)
}

/// Clears an account's second factor for an operator (`una admin
/// clear-second-factor`): its authenticator and recovery codes go, with any
/// second step open on it, and the address is mailed that they went. The
/// way out for an owner asked for a code someone else set
/// (docs/sign-in-providers.md, "Not done"). Answers whether it was on;
/// when it wasn't, nothing changes and nothing is mailed. The caller
/// records it (`una_admin::audit_cli_in`) in the same transaction.
pub async fn clear_second_factor_in(
    conn: &mut PgConnection,
    state: &AppState,
    account: &AccountRow,
) -> Result<bool> {
    lock_account(conn, account.id).await?;
    if !forget_second_factor(conn, account.id).await? {
        return Ok(false);
    }
    retire_tokens(conn, account.id, TokenPurpose::MfaChallenge).await?;
    let name = mail_name(&mut *conn, account.id).await?;
    una_mail::SendEmail {
        to: account.email.clone(),
        locale: account.locale.clone(),
        template: "identity.email.two_factor_cleared".into(),
        args: std::collections::BTreeMap::from([
            ("name".into(), name),
            (
                "link".into(),
                format!(
                    "{}{}",
                    state.config().http.app_url(),
                    crate::api::SECURITY_SETTINGS
                ),
            ),
        ]),
        ..Default::default()
    }
    .queue(conn, state.ids())
    .await?;
    Ok(true)
}

/// Issues a single-use token, retiring earlier open tokens of the same purpose.
pub(crate) async fn issue_token(
    conn: &mut PgConnection,
    state: &AppState,
    account_id: Id,
    purpose: TokenPurpose,
    ttl: Duration,
    data: serde_json::Value,
) -> Result<String> {
    lock_account(&mut *conn, account_id).await?;
    retire_tokens(&mut *conn, account_id, purpose).await?;
    let token = crypto::random_token()?;
    sqlx::query!(
        "INSERT INTO auth_tokens (id, account_id, purpose, token_hash, data, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(secs => $6))",
        state.new_id()?.get(),
        account_id.get(),
        purpose as TokenPurpose,
        crypto::hash_token(&token),
        data,
        ttl.as_secs_f64(),
    )
    .execute(&mut *conn)
    .await?;
    Ok(token)
}

pub(crate) struct OpenToken {
    pub(crate) id: Id,
    pub(crate) account_id: Id,
    pub(crate) data: serde_json::Value,
    pub(crate) attempts: i32,
}

/// Locks an unused, unexpired token for `purpose`, and its account before it
/// ([`lock_account`]).
pub(crate) async fn find_token(
    conn: &mut PgConnection,
    purpose: TokenPurpose,
    token: &str,
) -> Result<Option<OpenToken>> {
    let Some(account) = sqlx::query_scalar!(
        r#"SELECT account_id AS "account_id: Id" FROM auth_tokens
           WHERE token_hash = $1 AND purpose = $2 AND used_at IS NULL AND expires_at > now()"#,
        crypto::hash_token(token),
        purpose as TokenPurpose,
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    if purpose == TokenPurpose::EmailVerify {
        // It may give the account another address.
        sqlx::query!(
            "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
            account.get(),
        )
        .fetch_optional(&mut *conn)
        .await?;
    } else {
        lock_account(&mut *conn, account).await?;
    }
    // Read again: whoever had the account may have spent it.
    Ok(sqlx::query_as!(
        OpenToken,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", data, attempts FROM auth_tokens
           WHERE token_hash = $1 AND purpose = $2 AND used_at IS NULL AND expires_at > now()
           FOR UPDATE"#,
        crypto::hash_token(token),
        purpose as TokenPurpose,
    )
    .fetch_optional(&mut *conn)
    .await?)
}

pub(crate) async fn use_token(conn: &mut PgConnection, id: Id) -> Result<()> {
    sqlx::query!(
        "UPDATE auth_tokens SET used_at = now() WHERE id = $1",
        id.get()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Where a request came from, recorded on sessions.
#[derive(Debug, Clone, Default)]
pub(crate) struct ClientInfo {
    pub(crate) ip: Option<String>,
    pub(crate) user_agent: Option<String>,
}

pub(crate) fn is_unique_violation(e: &sqlx::Error, constraint: &str) -> bool {
    matches!(e, sqlx::Error::Database(db) if db.is_unique_violation() && db.constraint() == Some(constraint))
}

/// A trimmed, well-formed email address, or the field error forms show.
pub fn validate_email(email: &str) -> std::result::Result<String, FieldError> {
    let email = email.trim();
    let invalid = || FieldError::new("email", "invalid_email", "Enter a valid email address.");
    let (local, domain) = email.split_once('@').ok_or_else(invalid)?;
    let well_formed = (3..=254).contains(&email.len())
        && !local.is_empty()
        && local.len() <= 64
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && !email.chars().any(|c| c.is_whitespace() || c.is_control())
        // Reserved for addresses that can't receive mail, such as service
        // accounts' (see `service_accounts`).
        && !domain.to_ascii_lowercase().ends_with(".invalid");
    if well_formed {
        Ok(email.to_owned())
    } else {
        Err(invalid())
    }
}

pub(crate) fn validate_password(
    field: &str,
    password: &str,
    email: &str,
    min: u32,
) -> std::result::Result<(), FieldError> {
    let chars = password.chars().count();
    if chars < min as usize {
        return Err(FieldError::new(
            field,
            "too_short",
            format!("Use at least {min} characters."),
        ));
    }
    if chars > MAX_PASSWORD_CHARS {
        return Err(FieldError::new(
            field,
            "too_long",
            format!("Use at most {MAX_PASSWORD_CHARS} characters."),
        ));
    }
    if password.eq_ignore_ascii_case(email.trim()) {
        return Err(FieldError::new(
            field,
            "same_as_email",
            "Don't use your email as your password.",
        ));
    }
    Ok(())
}

/// A profile's name, a person's or a group's, trimmed, or why not.
pub fn validate_display_name(name: &str) -> std::result::Result<String, FieldError> {
    let name = name.trim();
    let chars = name.chars().count();
    if (1..=100).contains(&chars) && !name.chars().any(char::is_control) {
        Ok(name.to_owned())
    } else {
        Err(FieldError::new(
            "display_name",
            "invalid_length",
            "Use 1 to 100 characters.",
        ))
    }
}

/// A handle, lowercased, or why not. People, organizations and groups take
/// theirs from one set, so none takes one the site reserves.
pub fn validate_handle(handle: &str) -> std::result::Result<String, FieldError> {
    let handle = handle.trim().to_ascii_lowercase();
    if !(3..=30).contains(&handle.len())
        || !handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(FieldError::new(
            "handle",
            "invalid_handle",
            "Use 3 to 30 letters, digits or underscores.",
        ));
    }
    if RESERVED_HANDLES.contains(&handle.as_str()) {
        return Err(FieldError::new(
            "handle",
            "reserved",
            "That handle is reserved.",
        ));
    }
    Ok(handle)
}

/// A BCP 47 language tag, normalized (`pt_BR` is `pt-br`), or why not.
pub fn validate_locale(locale: &str) -> std::result::Result<String, FieldError> {
    let locale = locale.trim().replace('_', "-").to_ascii_lowercase();
    if (2..=35).contains(&locale.len())
        && locale
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        Ok(locale)
    } else {
        Err(FieldError::new(
            "locale",
            "invalid_locale",
            "Use a BCP 47 language tag.",
        ))
    }
}

/// Collects field errors into one `Invalid` error.
#[derive(Default)]
pub(crate) struct Validator(Vec<FieldError>);

impl Validator {
    pub(crate) fn check<T>(&mut self, result: std::result::Result<T, FieldError>) -> Option<T> {
        result.map_err(|e| self.0.push(e)).ok()
    }

    /// Where another check (a profile's fields) adds its problems, so they
    /// are answered with these.
    pub(crate) fn errors(&mut self) -> &mut Vec<FieldError> {
        &mut self.0
    }

    pub(crate) fn finish(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(self.0))
        }
    }
}

/// Marks an account's email as verified; for operators and imports.
pub async fn mark_email_verified(db: &Db, account_id: Id) -> Result<()> {
    sqlx::query!(
        "UPDATE accounts SET email_verified_at = COALESCE(email_verified_at, now()) WHERE id = $1",
        account_id.get(),
    )
    .execute(db.rw())
    .await?;
    Ok(())
}

/// Profiles for `ids`, in no particular order; unknown ids are skipped.
/// Kept in memory for `[cache] items_seconds`, so feeds and lists don't ask
/// for the same authors again and again. These are the copies anyone may
/// be shown ([`Profile::withheld`]): a profile that isn't public comes
/// without `about` and `cover`, whoever asks.
pub async fn load_profiles_by_ids(state: &AppState, ids: &[Id]) -> Result<Vec<Profile>> {
    let profiles = state
        .ext::<crate::Identity>()
        .profiles
        .get_or_load(ids, None, |missing| async move {
            let raw: Vec<i64> = missing.iter().map(|id| id.get()).collect();
            // From the primary: what's read here is kept.
            let rows = sqlx::query_as!(
                Profile,
                r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                          handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                          avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                  contactable_by AS "contactable_by: FieldAudience"
                   FROM profiles WHERE id = ANY($1)"#,
                &raw,
            )
            .fetch_all(state.db().rw())
            .await?;
            // What's kept is the same for every viewer: see `Profile::withheld`.
            Ok::<_, una_core::Error>(rows.into_iter().map(|p| (p.id, p.withheld())).collect())
        })
        .await?;
    Ok(profiles.into_values().collect())
}

/// The change topic whose detail is a profile that changed.
pub(crate) const PROFILES_CHANGED: &str = "identity.profiles";

/// Ids of every profile an account owns in a workspace. Groups are left out:
/// the account that created one keeps it in `account_id`, but owning a group
/// is a role in its membership, which can pass to someone else. So are
/// profiles it deleted, which are no longer its to act as or to see as their
/// owner.
pub async fn owned_profile_ids(
    db: impl PgExecutor<'_>,
    account_id: Id,
    workspace: Id,
) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM profiles
           WHERE account_id = $1 AND workspace_id = $2 AND kind <> 'group' AND status NOT IN ('deleted', 'left')"#,
        account_id.get(),
        workspace.get(),
    )
    .fetch_all(db)
    .await?)
}

/// [`owned_profile_ids`] in every workspace: for work done for the account
/// as a whole, never for what a request sees.
pub async fn account_profile_ids(db: impl PgExecutor<'_>, account_id: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM profiles
           WHERE account_id = $1 AND kind <> 'group' AND status <> 'deleted'"#,
        account_id.get(),
    )
    .fetch_all(db)
    .await?)
}

/// The workspace a profile is in, and every profile its account owns there.
#[derive(Debug, Clone)]
pub struct Beside {
    pub workspace: Id,
    /// It is a guest of it.
    pub guest: bool,
    pub owned: Vec<Id>,
}

/// [`owned_profile_ids`] of the account of each of `profiles`, in that
/// profile's workspace, by profile, in one query; a profile that isn't there
/// is left out.
pub async fn owned_beside(db: &Db, profiles: &[Id]) -> Result<HashMap<Id, Beside>> {
    let ids: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.workspace_id AS "workspace: Id",
                  p.workspace_role = 'guest' AS "guest!",
                  ARRAY(SELECT o.id FROM profiles o
                        WHERE o.account_id = p.account_id AND o.workspace_id = p.workspace_id
                          AND o.kind <> 'group' AND o.status NOT IN ('deleted', 'left'))
                      AS "owned!"
           FROM profiles p WHERE p.id = ANY($1)"#,
        &ids,
    )
    .fetch_all(db.rw())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let owned = r.owned.into_iter().map(Id::from_raw).collect();
            let beside = Beside {
                workspace: r.workspace,
                guest: r.guest,
                owned,
            };
            (r.id, beside)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy anyone may be shown keeps a public profile whole, and of
    /// any other only what a private profile shows: its name, handle and
    /// picture.
    #[test]
    fn a_profile_that_isnt_public_is_withheld() {
        let profile = |visible_to| Profile {
            id: Id::from_raw(1),
            account_id: Id::from_raw(2),
            workspace_id: crate::HOME_WORKSPACE,
            kind: ProfileKind::Person,
            handle: Some("ana".into()),
            display_name: "Ana".into(),
            about: "Sails.".into(),
            status: ProfileStatus::Active,
            avatar: Some(ImagePath(Id::from_raw(3))),
            cover: Some(ImagePath(Id::from_raw(4))),
            created_at: Utc::now(),
            featured: false,
            visible_to,
            restricted: false,
            contactable_by: FieldAudience::Friends,
        };
        let open = profile(FieldAudience::Public).withheld();
        assert_eq!(
            (open.about.as_str(), open.cover.is_some(), open.restricted),
            ("Sails.", true, false)
        );
        for audience in [
            FieldAudience::Members,
            FieldAudience::Followers,
            FieldAudience::Friends,
            FieldAudience::Private,
        ] {
            let closed = profile(audience).withheld();
            assert_eq!(
                (closed.about.as_str(), closed.cover, closed.restricted),
                ("", None, true),
                "{audience:?}"
            );
            assert_eq!(closed.display_name, "Ana");
            assert_eq!(closed.handle.as_deref(), Some("ana"));
            assert!(closed.avatar.is_some());
            assert_eq!(closed.visible_to, audience);
            // Never told, withheld or not.
            let sent = serde_json::to_value(&closed).unwrap();
            assert!(sent.get("contactable_by").is_none(), "{sent}");
            assert!(sent.get("account_id").is_none(), "{sent}");
        }
    }

    #[test]
    fn validates_inputs() {
        assert_eq!(
            validate_email("  Ana@Example.com ").unwrap(),
            "Ana@Example.com"
        );
        for bad in [
            "ana",
            "ana@",
            "@example.com",
            "ana@example",
            "an a@example.com",
            "ana@.com",
            "a@b@c.com",
        ] {
            assert!(validate_email(bad).is_err(), "{bad}");
        }
        assert!(validate_password("password", "short", "a@b.co", 10).is_err());
        assert!(validate_password("password", "a@b.co.example", "A@B.co.example", 10).is_err());
        assert!(validate_password("password", &"x".repeat(129), "a@b.co", 10).is_err());
        assert!(validate_password("password", "long enough phrase", "a@b.co", 10).is_ok());
        assert_eq!(validate_handle("Ana_Lee").unwrap(), "ana_lee");
        assert!(validate_handle("admin").is_err());
        assert!(validate_handle("ana-lee").is_err());
        assert!(validate_display_name("   ").is_err());
        assert_eq!(validate_locale("pt_BR").unwrap(), "pt-br");
    }
}
