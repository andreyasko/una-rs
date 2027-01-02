//! Who is making a request.
//!
//! Browsers authenticate with an HttpOnly session cookie and must echo the
//! session's CSRF token in `X-CSRF-Token` on every unsafe request. Other
//! clients send `Authorization: Bearer <token>`. A web session is only
//! accepted from its cookie and a native session only as a bearer token.

use std::collections::HashMap;

use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use chrono::{DateTime, Utc};
use una_acl::{RoleSet, Standing};
use una_core::{Error, Id, Result};
use una_kernel::AppState;
use una_kernel::http::ApiError;

use crate::model::{AccountStatus, ProfileStatus, SessionKind};
use crate::service::NewSession;
use crate::{HOME_WORKSPACE, Identity, IdentitySettings, WorkspaceRole, crypto};

pub(crate) const SESSION_COOKIE: &str = una_kernel::http::SESSION_COOKIE;
pub(crate) const CSRF_COOKIE: &str = "una_csrf";
pub(crate) const CSRF_HEADER: &str = "x-csrf-token";
/// Sessions slide forward at most this often, to keep reads cheap.
const TOUCH_AFTER_SECS: i64 = 600;

/// A signed-in requester. Extracting it fails with 401 for guests.
#[derive(Debug, Clone)]
pub struct Viewer {
    pub account_id: Id,
    pub session_id: Id,
    pub session_kind: SessionKind,
    /// The profile this session acts as; `None` before one exists.
    pub profile_id: Option<Id>,
    /// The workspace that profile is in, which is all the request sees:
    /// the site's own before one exists.
    pub workspace_id: Id,
    /// What that profile is there. In the site's own everyone is a member.
    pub workspace_role: WorkspaceRole,
    /// The active profile's roles, and the account's own where it acts in
    /// the site's own workspace: what the site gave a person has no part in
    /// others. `account` in
    /// place of `member` while it acts as no profile.
    pub roles: RoleSet,
    /// The account's Studio roles: none while it is suspended, or its
    /// email unverified where the site asks for that. They don't change
    /// with the acting profile.
    pub studio_roles: Vec<String>,
    pub locale: String,
    pub email_verified: bool,
}

impl Viewer {
    /// The acting profile, or 403 `profile_required`.
    pub fn require_profile(&self) -> Result<Id> {
        self.profile_id.ok_or(Error::forbidden("profile_required"))
    }

    /// Whose profiles the request may know of.
    pub fn place(&self) -> crate::Place {
        crate::Place::of(self)
    }

    /// The Studio permissions the viewer's account holds through its
    /// Studio roles: which parts of Studio it may open.
    pub fn studio_permissions(&self, state: &AppState) -> std::collections::BTreeSet<&'static str> {
        state
            .ext::<una_acl::Acl>()
            .studio_permissions(&self.studio_roles)
    }
}

/// The requester, who may be a guest.
#[derive(Debug, Clone)]
pub struct MaybeViewer(pub Option<Viewer>);

impl MaybeViewer {
    pub fn roles(&self) -> RoleSet {
        self.0
            .as_ref()
            .map_or_else(RoleSet::guest, |v| v.roles.clone())
    }

    pub fn account_id(&self) -> Option<Id> {
        self.0.as_ref().map(|v| v.account_id)
    }

    /// The workspace the request sees: a guest's is the site's own.
    pub fn workspace_id(&self) -> Id {
        self.0.as_ref().map_or(HOME_WORKSPACE, |v| v.workspace_id)
    }

    /// Whose profiles the request may know of.
    pub fn place(&self) -> crate::Place {
        self.0.as_ref().map_or(
            crate::Place {
                workspace: HOME_WORKSPACE,
                guest: None,
            },
            Viewer::place,
        )
    }
}

impl FromRequestParts<AppState> for MaybeViewer {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> std::result::Result<Self, ApiError> {
        if let Some(cached) = parts.extensions.get::<MaybeViewer>() {
            return Ok(cached.clone());
        }
        let viewer = Self(resolve(parts, state).await?);
        parts.extensions.insert(viewer.clone());
        Ok(viewer)
    }
}

impl FromRequestParts<AppState> for Viewer {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> std::result::Result<Self, ApiError> {
        MaybeViewer::from_request_parts(parts, state)
            .await?
            .0
            .ok_or_else(|| Error::unauthenticated().into())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SessionRow {
    pub(crate) id: Id,
    pub(crate) account_id: Id,
    pub(crate) kind: SessionKind,
    pub(crate) active_profile_id: Option<Id>,
    /// The active profile's. Kept with the session: a profile never leaves
    /// its workspace.
    pub(crate) workspace_id: Option<Id>,
    pub(crate) workspace_role: Option<WorkspaceRole>,
    pub(crate) last_seen_at: DateTime<Utc>,
    pub(crate) account_status: AccountStatus,
    pub(crate) email_verified: bool,
    pub(crate) locale: String,
    pub(crate) profile_status: Option<ProfileStatus>,
    /// Unexpired rows of `account_roles` and of the active profile's
    /// `profile_roles`.
    pub(crate) roles: Vec<String>,
    /// Unexpired rows of `account_studio_roles`.
    pub(crate) studio_roles: Vec<String>,
    /// When the session or the first of its roles, Studio ones too, ends.
    pub(crate) valid_until: DateTime<Utc>,
}

/// The session a request presents, by bearer token or else by cookie.
enum Presented {
    /// No credential at all.
    Nothing,
    /// A credential that isn't a live session of its kind.
    Unknown(SessionKind),
    Session(SessionRow, Vec<u8>),
}

async fn presented(headers: &HeaderMap, state: &AppState) -> Result<Presented> {
    let (token, kind) = match headers.get(AUTHORIZATION) {
        Some(header) => {
            let token = header
                .to_str()
                .ok()
                .and_then(|v| v.strip_prefix("Bearer "))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .ok_or(Error::unauthenticated_because("invalid_token"))?;
            (token.to_owned(), SessionKind::Native)
        }
        None => match cookie(headers, SESSION_COOKIE) {
            Some(token) => (token, SessionKind::Web),
            None => return Ok(Presented::Nothing),
        },
    };

    let identity = state.ext::<Identity>();
    let token_hash = crypto::hash_token(&token);
    let now = state.clock().database_now();
    let row = match identity.sessions.get(&token_hash, now) {
        Some(row) => Some(row),
        None => {
            let generation = identity.sessions.generation();
            let row = lookup(state, &token_hash, None).await?;
            if let Some(row) = &row {
                identity
                    .sessions
                    .insert(token_hash.clone(), row.clone(), generation);
            }
            row
        }
    }
    .filter(|row| row.kind == kind);
    Ok(match row {
        Some(row) => Presented::Session(row, token_hash),
        None => Presented::Unknown(kind),
    })
}

/// Whose a request's credential is, when it is a live session: its account
/// and the profile it acts as, for layers that run before the handler and
/// act only for signed-in requests (`Idempotency-Key`'s records).
pub(crate) async fn live_credential(
    state: &AppState,
    headers: &HeaderMap,
) -> Option<una_kernel::KeyOwner> {
    match presented(headers, state).await {
        Ok(Presented::Session(row, _)) => Some(una_kernel::KeyOwner {
            account: row.account_id,
            profile: row.active_profile_id,
        }),
        _ => None,
    }
}

async fn resolve(parts: &Parts, state: &AppState) -> std::result::Result<Option<Viewer>, ApiError> {
    let (row, token_hash) = match presented(&parts.headers, state).await? {
        Presented::Session(row, token_hash) => (row, token_hash),
        // A stale cookie just means a signed-out browser.
        Presented::Nothing | Presented::Unknown(SessionKind::Web) => return Ok(None),
        Presented::Unknown(SessionKind::Native) => {
            return Err(Error::unauthenticated_because("invalid_token").into());
        }
    };
    let identity = state.ext::<Identity>();
    let kind = row.kind;

    if kind == SessionKind::Web && !parts.method.is_safe() {
        let presented = parts
            .headers
            .get(CSRF_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !identity.keys.csrf_matches(row.id, presented) {
            return Err(Error::forbidden("csrf_failed").into());
        }
    }

    let settings = state.settings().get::<IdentitySettings>();
    let now = state.clock().database_now();
    if (now - row.last_seen_at).num_seconds() > TOUCH_AFTER_SECS
        && identity.sessions.touch(&token_hash, row.last_seen_at, now)
        && let Err(e) = mark_seen(state, &row, &settings).await
    {
        identity.sessions.untouch(&token_hash, row.last_seen_at);
        return Err(e.into());
    }

    Ok(Some(viewer_of(row, &settings)))
}

/// Slides a session forward and records its account as in use. The cache
/// lets one request of a server do it; the age is asked again here for
/// other servers' and for sessions that aren't kept, which find it done
/// once they have waited for the row. The account comes first, as whatever
/// signs its sessions out (a new password, a reset, its deletion) locks it.
async fn mark_seen(state: &AppState, row: &SessionRow, settings: &IdentitySettings) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    crate::service::mark_active(&mut tx, state, row.account_id).await?;
    let marked = sqlx::query!(
        "UPDATE sessions SET last_seen_at = now(), expires_at = now() + make_interval(secs => $2)
         WHERE id = $1 AND last_seen_at < now() - make_interval(secs => $3)",
        row.id.get(),
        settings.session_ttl().as_secs_f64(),
        TOUCH_AFTER_SECS as f64,
    )
    .execute(&mut *tx)
    .await?;
    if marked.rows_affected() > 0
        && let Some(profile) = row.active_profile_id
    {
        crate::workspace::mark_acting(&mut tx, profile).await?;
    }
    tx.commit().await?;
    Ok(())
}

fn viewer_of(row: SessionRow, settings: &IdentitySettings) -> Viewer {
    // Studio is the account's: its state counts, not the acting profile's.
    let studio = row.account_status == AccountStatus::Active
        && (row.email_verified || !settings.require_verified_email);
    let studio_roles = if studio { row.studio_roles } else { Vec::new() };
    let workspace_id = row.workspace_id.unwrap_or(HOME_WORKSPACE);
    let workspace_role = row.workspace_role.unwrap_or_default();
    let roles = Standing {
        signed_in: true,
        account_suspended: row.account_status != AccountStatus::Active,
        email_verified: row.email_verified,
        require_verified_email: settings.require_verified_email,
        no_profile: row.active_profile_id.is_none(),
        profile_pending: row.profile_status == Some(ProfileStatus::Pending),
        profile_suspended: row
            .profile_status
            .is_some_and(|s| s == ProfileStatus::Suspended || s.over()),
        workspace_guest: workspace_role == WorkspaceRole::Guest,
        workspace_admin: workspace_id != HOME_WORKSPACE && workspace_role.runs(),
        assigned: row.roles,
    }
    .roles();
    Viewer {
        account_id: row.account_id,
        session_id: row.id,
        session_kind: row.kind,
        profile_id: row.active_profile_id,
        workspace_id,
        workspace_role,
        roles,
        studio_roles,
        locale: row.locale,
        email_verified: row.email_verified,
    }
}

/// The viewer a session is now, or `None` once it is signed out or expired:
/// exactly when a request with it would be answered 401. A suspended
/// account's session answers with the roles it has left, as a request's
/// does. For connections that outlive the request that opened them: roles
/// and the active profile can change meanwhile.
pub async fn viewer_for_session(state: &AppState, session: Id) -> Result<Option<Viewer>> {
    let settings = state.settings().get::<IdentitySettings>();
    Ok(lookup(state, &[], Some(session))
        .await?
        .map(|row| viewer_of(row, &settings)))
}

/// The roles a request acting as `profile` would have, for decisions made
/// outside a request (what a notification's recipient may see): the
/// profile's own and, in the site's own workspace, its account's.
pub async fn profile_roles(state: &AppState, profile: Id) -> Result<RoleSet> {
    Ok(roles_of_profiles(state, &[profile])
        .await?
        .remove(&profile)
        .unwrap_or_else(RoleSet::guest))
}

/// [`profile_roles`] of each of `profiles`, in one query; a guest's for
/// one that isn't there.
pub async fn roles_of_profiles(state: &AppState, profiles: &[Id]) -> Result<HashMap<Id, RoleSet>> {
    let ids: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id: Id", a.status AS "account_status: AccountStatus",
                  a.email_verified_at IS NOT NULL AS "email_verified!",
                  p.status AS "profile_status: ProfileStatus",
                  p.workspace_id AS "workspace_id: Id",
                  p.workspace_role AS "workspace_role: WorkspaceRole",
                  ARRAY(SELECT r.role FROM account_roles r
                        WHERE r.account_id = a.id AND p.workspace_id = 1 AND (r.expires_at IS NULL OR r.expires_at > now())
                        UNION
                        SELECT r.role FROM profile_roles r
                        WHERE r.profile_id = p.id AND (r.expires_at IS NULL OR r.expires_at > now()))
                      AS "roles!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = ANY($1)"#,
        &ids,
    )
    .fetch_all(state.db().ro())
    .await?;
    let settings = state.settings().get::<IdentitySettings>();
    let mut roles: HashMap<Id, RoleSet> =
        profiles.iter().map(|id| (*id, RoleSet::guest())).collect();
    roles.extend(rows.into_iter().map(|row| {
        let standing = Standing {
            signed_in: true,
            account_suspended: row.account_status != AccountStatus::Active,
            email_verified: row.email_verified,
            require_verified_email: settings.require_verified_email,
            no_profile: false,
            profile_pending: row.profile_status == ProfileStatus::Pending,
            profile_suspended: row.profile_status == ProfileStatus::Suspended
                || row.profile_status.over(),
            workspace_guest: row.workspace_role == WorkspaceRole::Guest,
            workspace_admin: row.workspace_id != HOME_WORKSPACE && row.workspace_role.runs(),
            assigned: row.roles,
        };
        (row.id, standing.roles())
    }));
    Ok(roles)
}

/// A live session by its token's hash, or by its id (an empty hash matches none).
async fn lookup(state: &AppState, token_hash: &[u8], id: Option<Id>) -> Result<Option<SessionRow>> {
    Ok(sqlx::query_as!(
        SessionRow,
        r#"SELECT s.id AS "id: Id", s.account_id AS "account_id: Id", s.kind AS "kind: SessionKind",
                  p.id AS "active_profile_id?: Id", p.workspace_id AS "workspace_id?: Id",
                  p.workspace_role AS "workspace_role?: WorkspaceRole", s.last_seen_at,
                  a.status AS "account_status: AccountStatus",
                  a.email_verified_at IS NOT NULL AS "email_verified!", a.locale,
                  p.status AS "profile_status?: ProfileStatus",
                  ARRAY(SELECT r.role FROM account_roles r
                        WHERE r.account_id = a.id AND COALESCE(p.workspace_id, 1) = 1
                          AND (r.expires_at IS NULL OR r.expires_at > now())
                        UNION
                        SELECT r.role FROM profile_roles r
                        WHERE r.profile_id = p.id AND r.account_id = s.account_id
                          AND (r.expires_at IS NULL OR r.expires_at > now()))
                      AS "roles!",
                  ARRAY(SELECT r.role FROM account_studio_roles r
                        WHERE r.account_id = a.id AND (r.expires_at IS NULL OR r.expires_at > now())
                        ORDER BY r.role)
                      AS "studio_roles!",
                  LEAST(s.expires_at,
                        (SELECT min(r.expires_at) FROM account_roles r
                         WHERE r.account_id = a.id AND r.expires_at > now()),
                        (SELECT min(r.expires_at) FROM profile_roles r
                         WHERE r.profile_id = s.active_profile_id AND r.account_id = s.account_id
                           AND r.expires_at > now()),
                        (SELECT min(r.expires_at) FROM account_studio_roles r
                         WHERE r.account_id = a.id AND r.expires_at > now())) AS "valid_until!"
           FROM sessions s
           JOIN accounts a ON a.id = s.account_id
           LEFT JOIN profiles p ON p.id = s.active_profile_id AND p.status <> 'left'
           WHERE (s.token_hash = $1 OR s.id = $2) AND s.revoked_at IS NULL AND s.expires_at > now()"#,
        token_hash,
        id.map(Id::get),
    )
    .fetch_optional(state.db().rw())
    .await?)
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
        .filter(|v| !v.is_empty())
}

/// `Set-Cookie` headers for a new web session: the HttpOnly session cookie
/// and a script-readable copy of its CSRF token.
pub(crate) fn session_cookies(
    state: &AppState,
    session: &NewSession,
    csrf: &str,
) -> Vec<HeaderValue> {
    let max_age = (session.expires_at - state.clock().database_now())
        .num_seconds()
        .max(0);
    vec![
        set_cookie(state, SESSION_COOKIE, &session.token, max_age, true),
        set_cookie(state, CSRF_COOKIE, csrf, max_age, false),
    ]
}

pub(crate) fn clear_cookies(state: &AppState) -> Vec<HeaderValue> {
    vec![
        set_cookie(state, SESSION_COOKIE, "", 0, true),
        set_cookie(state, CSRF_COOKIE, "", 0, false),
    ]
}

fn set_cookie(
    state: &AppState,
    name: &str,
    value: &str,
    max_age: i64,
    http_only: bool,
) -> HeaderValue {
    let mut cookie = format!("{name}={value}; Path=/; SameSite=Lax; Max-Age={max_age}");
    if http_only {
        cookie.push_str("; HttpOnly");
    }
    if state.config().http.secure_cookies() {
        cookie.push_str("; Secure");
    }
    // Tokens are base64url, so the value is always a valid header.
    HeaderValue::from_str(&cookie).unwrap_or_else(|_| HeaderValue::from_static(""))
}
