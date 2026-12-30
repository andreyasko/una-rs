//! Accounts, their profiles and the member roles given to them: what `una
//! admin grant-role` does from the command line, for Studio. A role is given
//! to one of an account's person or organization profiles, which holds it
//! while it acts, or to the account itself, which holds it whichever
//! profile it acts as. Studio roles are given and taken in `studio_roles`.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use una_acl::Grantee;
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{ProfileKind, ProfileStatus, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{audit_in, require_role_assigner};

/// Roles only holders of `studio.users` give: they hold moderation and
/// member-staff powers.
const STAFF: [&str; 2] = [una_kernel::roles::MODERATOR, una_kernel::roles::ADMIN];

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_accounts))
        .routes(routes!(grant_role, revoke_role))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AccountsQuery {
    /// An email address, or a profile handle (with or without `@`), matched exactly.
    pub q: Option<String>,
    /// Only accounts holding this role, themselves or through a profile.
    pub role: Option<String>,
    /// Only accounts holding this Studio role, such as `owner`.
    pub studio_role: Option<String>,
    /// One account by its id, as a client reloads a card it shows; the
    /// other filters are ignored.
    pub id: Option<Id>,
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AssignedRole {
    pub role: String,
    pub granted_at: DateTime<Utc>,
    /// Absent: until taken away.
    pub expires_at: Option<DateTime<Utc>>,
}

/// One of an account's person and organization profiles, with the member
/// roles given to it.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminProfile {
    pub id: Id,
    pub kind: ProfileKind,
    pub display_name: String,
    pub handle: Option<String>,
    pub status: ProfileStatus,
    /// Roles given to this profile, which it holds while it acts; expired
    /// ones left out.
    pub roles: Vec<AssignedRole>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminAccount {
    pub id: Id,
    /// The address, masked (`b***@e***.com`) unless `email_shown`.
    pub email: String,
    /// Whether `email` is the whole address: the viewer's own, the one
    /// searched for (the lookup recorded), or read under an elevation of the sensitive
    /// `identity.accounts.view_email` (recorded).
    pub email_shown: bool,
    pub email_verified: bool,
    /// `active`, `suspended` or `deleted`.
    pub status: String,
    /// The account's first person profile.
    pub display_name: Option<String>,
    pub handle: Option<String>,
    /// Roles given to the account itself, which it holds whichever profile
    /// it acts as (and while it acts as none); expired ones left out.
    pub roles: Vec<AssignedRole>,
    /// The account's person and organization profiles, oldest first, each
    /// with its own roles.
    pub profiles: Vec<AdminProfile>,
    /// Studio roles, expired ones left out.
    pub studio_roles: Vec<AssignedRole>,
    pub created_at: DateTime<Utc>,
}

struct Row {
    id: Id,
    email: String,
    email_verified: bool,
    status: String,
    display_name: Option<String>,
    handle: Option<String>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Accounts, newest first: one by id, email or handle, the holders of a role
/// (given to the account or to one of its profiles) or of a Studio role,
/// or all of them. Each comes with its profiles and every role given to it
/// and to them.
///
/// Others' addresses are masked: an address is personal data, read under
/// an elevation of the sensitive `identity.accounts.view_email`, each
/// account's on the page recorded (`elevation.read`, about it) before the
/// page is served. The viewer's own, and the one searched for by address,
/// are shown as they are; a search by address that finds someone else's
/// account is recorded as a lookup of it (`account.lookup`), since it
/// tells whose the address is.
#[utoipa::path(
    get, path = "/admin/accounts", tag = "admin", operation_id = "listAccounts", params(AccountsQuery),
    extensions(("x-una-permission" = json!(["studio.users", "admin.assign_roles"]))),
    responses((status = 200, body = Page<AdminAccount>)),
)]
async fn list_accounts(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Query(query): Query<AccountsQuery>,
) -> ApiResult<Json<Page<AdminAccount>>> {
    require_role_assigner(&state, &viewer, false).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let before = request.after::<Cursor>()?.map_or(i64::MAX, |c| c.0.get());
    let db = state.db().ro();
    let q = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    // No email address or handle is longer, and no role name.
    let too_long = |r: &Option<String>| r.as_ref().is_some_and(|r| r.len() > 32);
    if q.is_some_and(|q| q.len() > 320) || too_long(&query.role) || too_long(&query.studio_role) {
        return Err(Error::invalid("q", "too_long", "Search for one address or handle.").into());
    }
    let search = Search {
        id: query.id,
        q,
        role: query.role.as_deref(),
        studio_role: query.studio_role.as_deref(),
        before,
        limit: request.fetch_limit(),
    };
    let rows = find_accounts(db, &search).await?;

    // Who may see whole addresses: the searcher of one, which the row
    // matched, and the holder of an open elevation, each read recorded.
    let by_address =
        query.id.is_none() && q.is_some_and(|q| !q.starts_with('@') && q.contains('@'));
    let elevated =
        reveal_addresses(&state, &viewer, &ip, &rows, by_address, request.limit()).await?;
    let shown = |id: Id| by_address || id == viewer.account_id || elevated;
    let mut held = held_roles(db, &rows).await?;
    let accounts = rows
        .into_iter()
        .map(|r| AdminAccount {
            roles: held.roles.remove(&r.id).unwrap_or_default(),
            profiles: held.profiles.remove(&r.id).unwrap_or_default(),
            studio_roles: held.studio_roles.remove(&r.id).unwrap_or_default(),
            email_shown: shown(r.id),
            email: if shown(r.id) {
                r.email
            } else {
                mask_email(&r.email)
            },
            id: r.id,
            email_verified: r.email_verified,
            status: r.status,
            display_name: r.display_name,
            handle: r.handle,
            created_at: r.created_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        accounts,
        request.limit(),
        |a: &AdminAccount| Cursor(a.id),
    )))
}

/// What a page of accounts is looked for by.
struct Search<'a> {
    id: Option<Id>,
    q: Option<&'a str>,
    role: Option<&'a str>,
    studio_role: Option<&'a str>,
    before: i64,
    limit: i64,
}

async fn find_accounts(db: &PgPool, search: &Search<'_>) -> sqlx::Result<Vec<Row>> {
    // Each case is one indexed lookup: by email, by handle, by role (the
    // accounts' grants and the profiles', each read newest first up to a
    // page), by Studio role, by id (first: a card's reload).
    match (search.q, search.role, search.studio_role) {
        _ if search.id.is_some() => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM accounts a
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE a.id = $1 AND a.id < $2"#,
            search.id.map(Id::get),
            search.before,
        )
        .fetch_all(db)
        .await,
        (Some(q), _, _) if !q.starts_with('@') && q.contains('@') => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM accounts a
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE a.email = $1::text::citext AND a.id < $2"#,
            q,
            search.before,
        )
        .fetch_all(db)
        .await,
        (Some(q), _, _) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM profiles p JOIN accounts a ON a.id = p.account_id
               WHERE p.handle = $1::text::citext AND p.kind = 'person' AND a.id < $2"#,
            q.trim_start_matches('@'),
            search.before,
        )
        .fetch_all(db)
        .await,
        (None, role, studio_role) => find_holders(db, search, role, studio_role).await,
    }
}

/// Accounts holding a role or a Studio role, or all of them.
async fn find_holders(
    db: &PgPool,
    search: &Search<'_>,
    role: Option<&str>,
    studio_role: Option<&str>,
) -> sqlx::Result<Vec<Row>> {
    match (role, studio_role) {
        (Some(role), _) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM accounts a
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE a.id IN ((SELECT account_id FROM account_roles
                               WHERE role = $1 AND (expires_at IS NULL OR expires_at > now()) AND account_id < $2
                               ORDER BY account_id DESC LIMIT $3)
                              UNION
                              (SELECT DISTINCT account_id FROM profile_roles
                               WHERE role = $1 AND (expires_at IS NULL OR expires_at > now()) AND account_id < $2
                               ORDER BY account_id DESC LIMIT $3))
               ORDER BY a.id DESC LIMIT $3"#,
            role,
            search.before,
            search.limit,
        )
        .fetch_all(db)
        .await,
        (None, Some(role)) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM account_studio_roles r JOIN accounts a ON a.id = r.account_id
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE r.role = $1 AND (r.expires_at IS NULL OR r.expires_at > now()) AND r.account_id < $2
               ORDER BY r.account_id DESC LIMIT $3"#,
            role,
            search.before,
            search.limit,
        )
        .fetch_all(db)
        .await,
        (None, None) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM accounts a
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE a.id < $1 ORDER BY a.id DESC LIMIT $2"#,
            search.before,
            search.limit,
        )
        .fetch_all(db)
        .await,
    }
}

/// Records a lookup by address of someone else's account, and the reads
/// of addresses under an open elevation; whether one is open.
async fn reveal_addresses(
    state: &AppState,
    viewer: &Viewer,
    ip: &ClientIp,
    rows: &[Row],
    by_address: bool,
    limit: u32,
) -> ApiResult<bool> {
    // Finding whose an address is reads the address-to-person mapping as
    // much as reading a known account's address does: recorded, about the
    // account found, before it is served (`account.lookup`). An address
    // that matches no one, or the viewer's own, is about nobody else.
    if by_address && let Some(found) = rows.first().filter(|r| r.id != viewer.account_id) {
        let mut conn = state.db().rw().acquire().await?;
        una_acl::Record {
            action: "account.lookup",
            target: found.id.to_string(),
            details: json!({ "by": "email", "operation": "listAccounts" }),
            account: Some(viewer.account_id),
            profile: viewer.profile_id,
            ip: ip.0,
            subject: una_acl::Subject::account(found.id),
            elevation: None,
        }
        .write_in(&mut conn, state.ids())
        .await?;
    }
    let elevation = if !by_address
        && state.ext::<una_acl::Acl>().allows(
            &viewer.roles,
            una_identity::permissions::ACCOUNTS_VIEW_EMAIL,
        ) {
        una_acl::elevation::open_for(
            state.db(),
            viewer.session_id,
            una_identity::permissions::ACCOUNTS_VIEW_EMAIL,
        )
        .await?
    } else {
        None
    };
    if let Some(elevation) = &elevation {
        let reads: Vec<(String, una_acl::Subject)> = rows
            .iter()
            .take(usize::try_from(limit).unwrap_or(usize::MAX))
            .filter(|r| r.id != viewer.account_id)
            .map(|r| (r.id.to_string(), una_acl::Subject::account(r.id)))
            .collect();
        let mut conn = state.db().rw().acquire().await?;
        una_acl::elevation::record_reads(
            &mut conn,
            state.ids(),
            una_acl::Reader {
                account: viewer.account_id,
                profile: viewer.profile_id,
                session: viewer.session_id,
            },
            elevation,
            &reads,
            json!({ "read": "email", "operation": "listAccounts" }),
        )
        .await?;
    }
    Ok(elevation.is_some())
}

/// The roles given to some accounts and to their profiles, and the profiles.
struct Held {
    roles: HashMap<Id, Vec<AssignedRole>>,
    studio_roles: HashMap<Id, Vec<AssignedRole>>,
    profiles: HashMap<Id, Vec<AdminProfile>>,
}

async fn held_roles(db: &PgPool, rows: &[Row]) -> sqlx::Result<Held> {
    let ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
    // Every kind of role, and the profiles (each once, with or without
    // roles), in one query.
    let mut roles: HashMap<Id, Vec<AssignedRole>> = HashMap::new();
    let mut studio_roles: HashMap<Id, Vec<AssignedRole>> = HashMap::new();
    let mut profiles: HashMap<Id, Vec<AdminProfile>> = HashMap::new();
    for r in sqlx::query!(
        r#"SELECT account_id AS "account_id!: Id", profile_id AS "profile_id?: Id",
                  kind AS "kind?: ProfileKind", display_name, handle,
                  profile_status AS "profile_status?: ProfileStatus",
                  role AS "role?", granted_at AS "granted_at?", expires_at, source AS "source!"
           FROM (SELECT account_id, NULL::bigint AS profile_id, NULL::profile_kind AS kind,
                        NULL::text AS display_name, NULL::text AS handle,
                        NULL::profile_status AS profile_status,
                        role, granted_at, expires_at, 'account' AS source
                 FROM account_roles
                 WHERE account_id = ANY($1) AND (expires_at IS NULL OR expires_at > now())
                 UNION ALL
                 SELECT account_id, NULL, NULL, NULL, NULL, NULL, role, granted_at, expires_at, 'studio'
                 FROM account_studio_roles
                 WHERE account_id = ANY($1) AND (expires_at IS NULL OR expires_at > now())
                 UNION ALL
                 SELECT p.account_id, p.id, p.kind, p.display_name, p.handle::text, p.status,
                        r.role, r.granted_at, r.expires_at, 'profile'
                 FROM profiles p
                 LEFT JOIN profile_roles r ON r.profile_id = p.id
                                          AND (r.expires_at IS NULL OR r.expires_at > now())
                 WHERE p.account_id = ANY($1) AND p.kind IN ('person', 'organization')
                   AND p.status <> 'deleted') r
           ORDER BY profile_id NULLS FIRST, granted_at, role"#,
        &ids,
    )
    .fetch_all(db)
    .await?
    {
        let assigned = match (r.role, r.granted_at) {
            (Some(role), Some(granted_at)) => Some(AssignedRole {
                role,
                granted_at,
                expires_at: r.expires_at,
            }),
            _ => None,
        };
        match (r.source.as_str(), r.profile_id) {
            ("profile", Some(profile)) => {
                let held = profiles.entry(r.account_id).or_default();
                if held.last().is_none_or(|p| p.id != profile) {
                    let (Some(kind), Some(status)) = (r.kind, r.profile_status) else {
                        continue;
                    };
                    held.push(AdminProfile {
                        id: profile,
                        kind,
                        display_name: r.display_name.unwrap_or_default(),
                        handle: r.handle,
                        status,
                        roles: Vec::new(),
                    });
                }
                if let (Some(assigned), Some(last)) = (assigned, held.last_mut()) {
                    last.roles.push(assigned);
                }
            }
            ("studio", _) => {
                if let Some(assigned) = assigned {
                    studio_roles.entry(r.account_id).or_default().push(assigned);
                }
            }
            _ => {
                if let Some(assigned) = assigned {
                    roles.entry(r.account_id).or_default().push(assigned);
                }
            }
        }
    }
    Ok(Held {
        roles,
        studio_roles,
        profiles,
    })
}

/// An address with all but the first letter of its name and of its
/// domain hidden, and the domain's last label kept: `b***@e***.com`.
fn mask_email(email: &str) -> String {
    let (name, domain) = email.rsplit_once('@').unwrap_or((email, ""));
    let (host, top) = domain.rsplit_once('.').unwrap_or((domain, ""));
    let first = |s: &str| s.chars().next().map(String::from).unwrap_or_default();
    let top = if top.is_empty() {
        String::new()
    } else {
        format!(".{top}")
    };
    format!("{}***@{}***{top}", first(name), first(host))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default)]
pub struct RoleGrant {
    /// When the role ends; absent: until taken away.
    pub expires_at: Option<DateTime<Utc>>,
    /// One of the account's person or organization profiles, which holds
    /// the role while it acts. Absent: the account itself, which holds it
    /// whichever profile it acts as.
    pub profile: Option<Id>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RoleHolder {
    /// The profile of the account to take the role from; the account
    /// itself and its other profiles keep theirs. Absent: the role is taken
    /// from the account and every profile of it, unless `account_only`.
    pub profile: Option<Id>,
    /// Without `profile`: take only the account's own grant, which holds
    /// whichever profile it acts as; its profiles keep theirs.
    #[serde(default)]
    pub account_only: bool,
}

/// Whom a role change of the account `id` is for: `profile` when it is one
/// of the account's person or organization profiles (`404 profile`
/// otherwise), else the account itself.
async fn grantee(state: &AppState, id: Id, profile: Option<Id>) -> una_core::Result<Grantee> {
    let Some(profile) = profile else {
        exists(state, id).await?;
        return Ok(Grantee::Account(id));
    };
    let owner = sqlx::query_scalar!(
        r#"SELECT account_id AS "account: Id" FROM profiles
           WHERE id = $1 AND kind IN ('person', 'organization') AND status <> 'deleted'"#,
        profile.get(),
    )
    .fetch_optional(state.db().ro())
    .await?;
    match owner {
        Some(owner) if owner == id => Ok(Grantee::Profile(profile)),
        _ => Err(Error::not_found("profile")),
    }
}

/// Gives a member role to one of an account's profiles, or to the account
/// itself, or changes when it ends. The staff roles (`moderator`, `admin`)
/// need `studio.users`; other roles `admin.assign_roles` will do. A role
/// holding a sensitive permission only an owner gives (`403 owners_only`),
/// and every owner is mailed of the new holder.
///
/// The site's last permanent admin (an active account holding `admin`
/// with no end date, itself or through a profile) can't be given an end
/// date while no other one is left.
#[utoipa::path(
    put, path = "/admin/accounts/{id}/roles/{role}", tag = "admin", operation_id = "grantRole",
    extensions(("x-una-permission" = json!(["studio.users", "admin.assign_roles"]))),
    params(("id" = Id, Path), ("role" = String, Path)), request_body = RoleGrant,
    responses(
        (status = 204),
        (status = 403, description = "`staff_role`: a staff role needs `studio.users`; `owners_only`: the role holds a sensitive permission.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such account, profile of it or role.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_admin`: no other permanent administrator would be left.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`role_not_assignable`, `invalid_expiry`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn grant_role(
    State(state): State<AppState>,
    Ext(acl): Ext<una_acl::Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, role)): Path<(Id, String)>,
    Json(grant): Json<RoleGrant>,
) -> ApiResult<StatusCode> {
    let (by, full) = require_role_assigner(&state, &viewer, true).await?;
    if !full && STAFF.contains(&role.as_str()) {
        return Err(Error::forbidden("staff_role").into());
    }
    // A role holding a sensitive permission reaches members' private data:
    // handing it out is the owners' choice, as giving the permission is
    // (setGrant), and the owners hear of each new holder.
    let sensitive = acl.sensitive_held(&una_acl::RoleSet::from_names([role.clone()]));
    if !sensitive.is_empty() && !crate::is_owner(&viewer) {
        return Err(Error::forbidden("owners_only").into());
    }
    let expires_in = match grant.expires_at {
        Some(at) => Some(
            (at - state.clock().database_now())
                .to_std()
                .ok()
                .filter(|d| !d.is_zero())
                .ok_or_else(|| {
                    Error::invalid("expires_at", "invalid_expiry", "Pick a time in the future.")
                })?,
        ),
        None => None,
    };
    let to = grantee(&state, id, grant.profile).await?;
    let mut tx = state.db().rw().begin().await?;
    una_acl::grant_role_in(&mut tx, to, &role, expires_in, Some(by)).await?;
    let details = json!({
        "role": role, "expires_at": grant.expires_at, "profile": grant.profile, "sensitive": sensitive,
    });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "role.grant",
        &id.to_string(),
        details,
    )
    .await?;
    if !sensitive.is_empty() {
        una_acl::tell_owners_sensitive_holder_in(&mut tx, state.ids(), id, &role, &sensitive)
            .await?;
    }
    tx.commit().await?;
    if state.settings().get::<crate::RoleSettings>().email_on_grant {
        tell_granted(&state, id, grant.profile, &role, grant.expires_at).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a member role away from an account: from the account and every
/// profile of it (no `profile`), as taking an account's role did before
/// roles were held by profiles; from one of its profiles (`profile`); or
/// from the account's own grant alone (`account_only`). Taking a role
/// that isn't held there succeeds and changes nothing. Admins can't take
/// their own admin role, from their account or any of its profiles, so a
/// site always keeps the admin who is changing it.
///
/// Nor can anyone take the last permanent admin's (an active account
/// holding `admin` with no end date, itself or through an active profile).
#[utoipa::path(
    delete, path = "/admin/accounts/{id}/roles/{role}", tag = "admin", operation_id = "revokeRole",
    extensions(("x-una-permission" = json!(["studio.users", "admin.assign_roles"]))),
    params(("id" = Id, Path), ("role" = String, Path), RoleHolder),
    responses(
        (status = 204),
        (status = 403, description = "`own_admin_role`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_admin`: no other permanent administrator would be left.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`profile_or_account_only`: both were given.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn revoke_role(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, role)): Path<(Id, String)>,
    Query(holder): Query<RoleHolder>,
) -> ApiResult<StatusCode> {
    let (by, full) = require_role_assigner(&state, &viewer, true).await?;
    if !full && STAFF.contains(&role.as_str()) {
        return Err(Error::forbidden("staff_role").into());
    }
    if id == by && role == una_kernel::roles::ADMIN {
        return Err(Error::forbidden("own_admin_role").into());
    }
    if holder.profile.is_some() && holder.account_only {
        return Err(Error::invalid(
            "account_only",
            "profile_or_account_only",
            "Name a profile or the account alone, not both.",
        )
        .into());
    }
    let from = grantee(&state, id, holder.profile).await?;
    let mut tx = state.db().rw().begin().await?;
    if holder.profile.is_some() || holder.account_only {
        una_acl::take_role_in(&mut tx, from, &role).await?;
    } else {
        una_acl::take_role_everywhere_in(&mut tx, id, &role).await?;
    }
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "role.revoke",
        &id.to_string(),
        json!({ "role": role, "profile": holder.profile, "account_only": holder.account_only }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn exists(state: &AppState, id: Id) -> una_core::Result<()> {
    let found = sqlx::query_scalar!("SELECT 1 AS \"one!\" FROM accounts WHERE id = $1", id.get())
        .fetch_optional(state.db().ro())
        .await?;
    found.map(|_| ()).ok_or(Error::not_found("account"))
}

/// Emails the account that it, or its profile, holds `role` now.
async fn tell_granted(
    state: &AppState,
    account: Id,
    profile: Option<Id>,
    role: &str,
    until: Option<DateTime<Utc>>,
) -> una_core::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"SELECT a.email::text AS "email!", a.locale, x.title,
                  a.status = 'active' AND a.email_verified_at IS NOT NULL AS "reachable!",
                  (SELECT display_name FROM profiles WHERE id = $3 AND account_id = a.id) AS "profile?"
           FROM accounts a, roles x WHERE a.id = $1 AND x.key = $2"#,
        account.get(),
        role,
        profile.map(Id::get),
    )
    .fetch_one(&mut *tx)
    .await?;
    // Two templates rather than a clause joined on in English: a
    // language puts the date where its own sentence wants it.
    let mut args = std::collections::BTreeMap::from([("role".to_owned(), row.title)]);
    let template = match (until, row.profile) {
        (Some(at), profile) => {
            args.insert("date".to_owned(), at.format("%Y-%m-%d").to_string());
            match profile {
                Some(name) => {
                    args.insert("profile".to_owned(), name);
                    "admin.email.profile_role_granted_until"
                }
                None => "admin.email.role_granted_until",
            }
        }
        (None, Some(name)) => {
            args.insert("profile".to_owned(), name);
            "admin.email.profile_role_granted"
        }
        (None, None) => "admin.email.role_granted",
    };
    una_mail::SendEmail {
        to: row.email,
        locale: row.locale,
        template: template.into(),
        args,
        account: row.reachable.then_some(account),
        ..Default::default()
    }
    .queue(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}
