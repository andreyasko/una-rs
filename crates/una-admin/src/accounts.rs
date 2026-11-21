//! Accounts and the roles assigned to them: what `una admin grant-role` did
//! from the command line, for Studio. Their Studio roles are given and
//! taken in `studio_roles`.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::{Error, Id, Page, PageRequest};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{audit_in, require_role_assigner};

/// Roles only holders of `studio.users` give: they hold moderation and
/// member-staff powers.
const STAFF: [&str; 2] = [una_kernel::roles::MODERATOR, una_kernel::roles::ADMIN];

/// Roles that follow from an account's state (signed in, email confirmed,
/// suspended) rather than being assigned.
pub(crate) const DERIVED: [&str; 5] = ["guest", "member", "unconfirmed", "pending", "suspended"];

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
    /// Only accounts holding this role.
    pub role: Option<String>,
    /// Only accounts holding this Studio role, such as `owner`.
    pub studio_role: Option<String>,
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

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminAccount {
    pub id: Id,
    pub email: String,
    pub email_verified: bool,
    /// `active`, `suspended` or `deleted`.
    pub status: String,
    /// The account's first person profile.
    pub display_name: Option<String>,
    pub handle: Option<String>,
    /// Assigned roles, expired ones left out.
    pub roles: Vec<AssignedRole>,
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

/// Accounts, newest first: one by email or handle, the holders of a role or
/// of a Studio role, or all of them.
#[utoipa::path(
    get, path = "/admin/accounts", tag = "admin", operation_id = "listAccounts", params(AccountsQuery),
    extensions(("x-una-permission" = json!(["studio.users", "admin.assign_roles"]))),
    responses((status = 200, body = Page<AdminAccount>)),
)]
async fn list_accounts(
    State(state): State<AppState>,
    viewer: Viewer,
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
    // Each case is one indexed lookup: by email, by handle, by role, by
    // Studio role, by id.
    let rows = match (q, query.role.as_deref(), query.studio_role.as_deref()) {
        (Some(q), _, _) if !q.starts_with('@') && q.contains('@') => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM accounts a
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE a.email = $1::text::citext AND a.id < $2"#,
            q,
            before,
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
            before,
        )
        .fetch_all(db)
        .await,
        (None, Some(role), _) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM account_roles r JOIN accounts a ON a.id = r.account_id
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE r.role = $1 AND (r.expires_at IS NULL OR r.expires_at > now()) AND r.account_id < $2
               ORDER BY r.account_id DESC LIMIT $3"#,
            role,
            before,
            request.fetch_limit(),
        )
        .fetch_all(db)
        .await,
        (None, None, Some(role)) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM account_studio_roles r JOIN accounts a ON a.id = r.account_id
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE r.role = $1 AND (r.expires_at IS NULL OR r.expires_at > now()) AND r.account_id < $2
               ORDER BY r.account_id DESC LIMIT $3"#,
            role,
            before,
            request.fetch_limit(),
        )
        .fetch_all(db)
        .await,
        (None, None, None) => sqlx::query_as!(
            Row,
            r#"SELECT a.id AS "id: Id", a.email::text AS "email!", a.email_verified_at IS NOT NULL AS "email_verified!",
                      a.status::text AS "status!", p.display_name AS "display_name?", p.handle::text AS "handle?", a.created_at
               FROM accounts a
               LEFT JOIN LATERAL (SELECT display_name, handle FROM profiles
                                  WHERE account_id = a.id AND kind = 'person' ORDER BY id LIMIT 1) p ON true
               WHERE a.id < $1 ORDER BY a.id DESC LIMIT $2"#,
            before,
            request.fetch_limit(),
        )
        .fetch_all(db)
        .await,
    }
    .map_err(Error::from)?;

    let ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
    // Both kinds of role in one query.
    let mut roles: HashMap<Id, Vec<AssignedRole>> = HashMap::new();
    let mut studio_roles: HashMap<Id, Vec<AssignedRole>> = HashMap::new();
    for r in sqlx::query!(
        r#"SELECT account_id AS "account_id!: Id", role AS "role!", granted_at AS "granted_at!",
                  expires_at, studio AS "studio!"
           FROM (SELECT account_id, role, granted_at, expires_at, false AS studio FROM account_roles
                 WHERE account_id = ANY($1) AND (expires_at IS NULL OR expires_at > now())
                 UNION ALL
                 SELECT account_id, role, granted_at, expires_at, true FROM account_studio_roles
                 WHERE account_id = ANY($1) AND (expires_at IS NULL OR expires_at > now())) r
           ORDER BY granted_at, role"#,
        &ids,
    )
    .fetch_all(db)
    .await
    .map_err(Error::from)?
    {
        let held = if r.studio {
            &mut studio_roles
        } else {
            &mut roles
        };
        held.entry(r.account_id).or_default().push(AssignedRole {
            role: r.role,
            granted_at: r.granted_at,
            expires_at: r.expires_at,
        });
    }
    let accounts = rows
        .into_iter()
        .map(|r| AdminAccount {
            roles: roles.remove(&r.id).unwrap_or_default(),
            studio_roles: studio_roles.remove(&r.id).unwrap_or_default(),
            id: r.id,
            email: r.email,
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

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default)]
pub struct RoleGrant {
    /// When the role ends; absent: until taken away.
    pub expires_at: Option<DateTime<Utc>>,
}

/// Gives an account a member role, or changes when it ends. The staff
/// roles (`moderator`, `admin`) need `studio.users`; other roles
/// `admin.assign_roles` will do.
///
/// The site's last permanent admin (an active account holding `admin`
/// with no end date) can't be given an end date while no other one is
/// left.
#[utoipa::path(
    put, path = "/admin/accounts/{id}/roles/{role}", tag = "admin", operation_id = "grantRole",
    extensions(("x-una-permission" = json!(["studio.users", "admin.assign_roles"]))),
    params(("id" = Id, Path), ("role" = String, Path)), request_body = RoleGrant,
    responses(
        (status = 204),
        (status = 404, description = "No such account or role.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_admin`: no other permanent administrator would be left.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`role_not_assignable`, `invalid_expiry`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn grant_role(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, role)): Path<(Id, String)>,
    Json(grant): Json<RoleGrant>,
) -> ApiResult<StatusCode> {
    let (by, full) = require_role_assigner(&state, &viewer, true).await?;
    if !full && STAFF.contains(&role.as_str()) {
        return Err(Error::forbidden("staff_role").into());
    }
    if DERIVED.contains(&role.as_str()) {
        return Err(Error::invalid(
            "role",
            "role_not_assignable",
            "This role follows from the account's state.",
        )
        .into());
    }
    let expires_in = match grant.expires_at {
        Some(at) => Some(
            (at - Utc::now())
                .to_std()
                .ok()
                .filter(|d| !d.is_zero())
                .ok_or_else(|| {
                    Error::invalid("expires_at", "invalid_expiry", "Pick a time in the future.")
                })?,
        ),
        None => None,
    };
    exists(&state, id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    una_acl::assign_role_in(&mut tx, id, &role, expires_in, Some(by)).await?;
    let details = json!({ "role": role, "expires_at": grant.expires_at });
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
    tx.commit().await.map_err(Error::from)?;
    if state.settings().get::<crate::RoleSettings>().email_on_grant {
        tell_granted(&state, id, &role, grant.expires_at).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a member role away from an account. Admins can't take their own
/// admin role, so a site always keeps the admin who is changing it.
///
/// Nor can anyone take the last permanent admin's (an active account
/// holding `admin` with no end date).
#[utoipa::path(
    delete, path = "/admin/accounts/{id}/roles/{role}", tag = "admin", operation_id = "revokeRole",
    extensions(("x-una-permission" = json!(["studio.users", "admin.assign_roles"]))),
    params(("id" = Id, Path), ("role" = String, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`own_admin_role`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_admin`: no other permanent administrator would be left.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn revoke_role(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, role)): Path<(Id, String)>,
) -> ApiResult<StatusCode> {
    let (by, full) = require_role_assigner(&state, &viewer, true).await?;
    if !full && STAFF.contains(&role.as_str()) {
        return Err(Error::forbidden("staff_role").into());
    }
    if id == by && role == una_kernel::roles::ADMIN {
        return Err(Error::forbidden("own_admin_role").into());
    }
    exists(&state, id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    una_acl::revoke_role_in(&mut tx, id, &role).await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "role.revoke",
        &id.to_string(),
        json!({ "role": role }),
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn exists(state: &AppState, id: Id) -> una_core::Result<()> {
    let found = sqlx::query_scalar!("SELECT 1 AS \"one!\" FROM accounts WHERE id = $1", id.get())
        .fetch_optional(state.db().ro())
        .await?;
    found.map(|_| ()).ok_or(Error::not_found("account"))
}

/// Emails the account that it holds `role` now.
async fn tell_granted(
    state: &AppState,
    account: Id,
    role: &str,
    until: Option<DateTime<Utc>>,
) -> una_core::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"SELECT a.email::text AS "email!", a.locale, x.title
           FROM accounts a, roles x WHERE a.id = $1 AND x.key = $2"#,
        account.get(),
        role,
    )
    .fetch_one(&mut *tx)
    .await?;
    // Two templates rather than a clause joined on in English: a
    // language puts the date where its own sentence wants it.
    let mut args = std::collections::BTreeMap::from([("role".to_owned(), row.title)]);
    let template = match until {
        Some(at) => {
            args.insert("date".to_owned(), at.format("%Y-%m-%d").to_string());
            "admin.email.role_granted_until"
        }
        None => "admin.email.role_granted",
    };
    una_mail::SendEmail {
        to: row.email,
        locale: row.locale,
        template: template.into(),
        args,
        ..Default::default()
    }
    .queue(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}
