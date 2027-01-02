//! Studio roles and who holds them (docs/access-model.md, "Studio roles
//! (per account)"), behind `studio.roles`, UNA's `manage roles`. `owner`
//! is given and taken only by another owner; every owner is emailed when
//! the set of owners changes.

use std::collections::BTreeSet;

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_acl::{Acl, Granted, OWNER, OwnerChange, StudioRoleProps};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::accounts::{RoleGrant, exists};
use crate::revisions::announce_change;
use crate::{StudioSettings, audit_in, permissions, require_admin, require_admin_change};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_studio_permissions))
        .routes(routes!(list_studio_roles, create_studio_role))
        .routes(routes!(update_studio_role, delete_studio_role))
        .routes(routes!(grant_studio_role, revoke_studio_role))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StudioPermissionInfo {
    /// `studio.configuration`, for example.
    pub key: &'static str,
    pub description: &'static str,
}

/// The Studio permissions a Studio role may hold: UNA's seven categories of
/// Studio apps, `studio.roles` and `studio.apps`, and any a module adds.
#[utoipa::path(
    get, path = "/admin/studio/permissions", tag = "admin", operation_id = "listStudioPermissions",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    responses((status = 200, body = Vec<StudioPermissionInfo>)),
)]
async fn list_studio_permissions(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<StudioPermissionInfo>>> {
    require_admin(&state, &viewer, permissions::ROLES).await?;
    Ok(Json(
        acl.studio_specs()
            .into_iter()
            .map(|s| StudioPermissionInfo {
                key: s.key,
                description: s.description,
            })
            .collect(),
    ))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StudioRoleInfo {
    pub key: String,
    pub title: String,
    pub description: String,
    pub position: i32,
    /// Built in (`owner`, `operator`); it can't be deleted.
    pub system: bool,
    /// What it holds. `owner` holds every Studio permission and can't be
    /// narrowed.
    pub permissions: Vec<String>,
    /// Accounts holding it now.
    pub holders: i64,
}

struct Row {
    key: String,
    title: String,
    description: String,
    position: i32,
    is_system: bool,
    holders: i64,
}

impl StudioRoleInfo {
    fn of(acl: &Acl, r: Row) -> Self {
        Self {
            permissions: acl
                .studio_role_permissions(&r.key)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            key: r.key,
            title: r.title,
            description: r.description,
            position: r.position,
            system: r.is_system,
            holders: r.holders,
        }
    }
}

/// The site's Studio roles in display order, with what each holds and how
/// many accounts hold it.
#[utoipa::path(
    get, path = "/admin/studio/roles", tag = "admin", operation_id = "listStudioRoles",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    responses((status = 200, body = Vec<StudioRoleInfo>)),
)]
async fn list_studio_roles(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<StudioRoleInfo>>> {
    require_admin(&state, &viewer, permissions::ROLES).await?;
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT r.key, r.title, r.description, r.position, r.is_system,
                  (SELECT count(*) FROM account_studio_roles a JOIN accounts x ON x.id = a.account_id
                   WHERE a.role = r.key AND x.status = 'active'
                     AND (a.expires_at IS NULL OR a.expires_at > now())) AS "holders!"
           FROM studio_roles r ORDER BY r.position, r.created_at, r.key"#
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| StudioRoleInfo::of(&acl, r))
            .collect(),
    ))
}

async fn studio_role(state: &AppState, key: &str) -> una_core::Result<StudioRoleInfo> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT r.key, r.title, r.description, r.position, r.is_system,
                  (SELECT count(*) FROM account_studio_roles a JOIN accounts x ON x.id = a.account_id
                   WHERE a.role = r.key AND x.status = 'active'
                     AND (a.expires_at IS NULL OR a.expires_at > now())) AS "holders!"
           FROM studio_roles r WHERE r.key = $1"#,
        key,
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("studio role"))?;
    Ok(StudioRoleInfo::of(&state.ext::<Acl>(), row))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewStudioRole {
    /// Lowercase letters, digits and `_`, starting with a letter: `editor`.
    #[schema(example = "editor")]
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub position: i32,
    /// The Studio permissions it holds.
    #[serde(default)]
    pub permissions: BTreeSet<String>,
}

fn check_title(checks: &mut Checks, title: &str) {
    checks.fail_if(
        title.trim().is_empty() || title.chars().count() > 100,
        "title",
        "invalid_title",
        "Use 1 to 100 characters.",
    );
}

fn check_description(checks: &mut Checks, description: &str) {
    checks.fail_if(
        description.chars().count() > 1000,
        "description",
        "too_long",
        "Use at most 1000 characters.",
    );
}

fn check_permissions(checks: &mut Checks, permissions: &BTreeSet<String>) {
    checks.fail_if(
        permissions.len() > 100 || permissions.iter().any(|p| p.len() > 100),
        "permissions",
        "too_long",
        "Name each Studio permission once.",
    );
}

impl Validate for NewStudioRole {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        let key_ok = (2..=32).contains(&self.key.len())
            && self.key.starts_with(|c: char| c.is_ascii_lowercase())
            && self
                .key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        checks.fail_if(
            !key_ok,
            "key",
            "invalid_key",
            "Use 2 to 32 lowercase letters, digits and _, starting with a letter.",
        );
        check_title(&mut checks, &self.title);
        check_description(&mut checks, &self.description);
        check_permissions(&mut checks, &self.permissions);
        checks.finish(self)
    }
}

/// Adds a Studio role holding the Studio permissions given.
#[utoipa::path(
    post, path = "/admin/studio/roles", tag = "admin", operation_id = "createStudioRole",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    request_body = NewStudioRole,
    responses(
        (status = 201, body = StudioRoleInfo),
        (status = 404, description = "A permission that isn't a Studio one.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`role_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_studio_role(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<NewStudioRole>,
) -> ApiResult<(StatusCode, Json<StudioRoleInfo>)> {
    let by = require_admin_change(&state, &viewer, permissions::ROLES).await?;
    let props = StudioRoleProps {
        title: input.title.trim().to_owned(),
        description: input.description,
        position: input.position,
    };
    let mut tx = state.db().rw().begin().await?;
    acl.create_studio_role_in(&mut tx, &input.key, &props, &input.permissions)
        .await?;
    let details = json!({ "title": props.title, "permissions": input.permissions });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_role.create",
        &input.key,
        details,
    )
    .await?;
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok((
        StatusCode::CREATED,
        Json(studio_role(&state, &input.key).await?),
    ))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct StudioRoleChanges {
    pub title: Option<String>,
    pub description: Option<String>,
    pub position: Option<i32>,
    /// Replaces what it holds. `owner`'s can't be changed.
    pub permissions: Option<BTreeSet<String>>,
}

/// Only the fields given are checked: the stored ones passed when written.
impl Validate for StudioRoleChanges {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if let Some(title) = &self.title {
            check_title(&mut checks, title);
        }
        if let Some(description) = &self.description {
            check_description(&mut checks, description);
        }
        if let Some(held) = &self.permissions {
            check_permissions(&mut checks, held);
        }
        checks.finish(self)
    }
}

/// Changes a Studio role: its wording, place and what it holds. `owner`
/// holds every Studio permission, and only owners change its wording or
/// place.
#[utoipa::path(
    patch, path = "/admin/studio/roles/{key}", tag = "admin", operation_id = "updateStudioRole",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    params(("key" = String, Path)), request_body = StudioRoleChanges,
    responses(
        (status = 200, body = StudioRoleInfo),
        (status = 403, description = "`owner_holds_everything`: `owner`'s permissions can't be changed; `owners_only`: only an owner changes `owner`'s wording or place; `passkey_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_studio_role(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Valid(changes): Valid<StudioRoleChanges>,
) -> ApiResult<Json<StudioRoleInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::ROLES).await?;
    // How `owner` is named and placed is the owners' too: someone who may
    // not give it can't make it read as something else.
    if key == OWNER {
        owner_change(&state, &viewer).await?;
    }
    let current = studio_role(&state, &key).await?;
    let title = changes.title.clone().unwrap_or(current.title);
    let description = changes.description.clone().unwrap_or(current.description);
    let props = StudioRoleProps {
        title: title.trim().to_owned(),
        description,
        position: changes.position.unwrap_or(current.position),
    };
    let mut tx = state.db().rw().begin().await?;
    acl.update_studio_role_in(&mut tx, &key, &props, changes.permissions.as_ref())
        .await?;
    let details = json!({
        "title": changes.title, "position": changes.position, "permissions": changes.permissions,
    });
    audit_in(&mut tx, &state, by, ip, "studio_role.update", &key, details).await?;
    if changes.permissions.is_some() {
        announce_change(&mut tx).await?;
    }
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok(Json(studio_role(&state, &key).await?))
}

/// Deletes a Studio role nobody holds. Built-in roles can't be deleted.
#[utoipa::path(
    delete, path = "/admin/studio/roles/{key}", tag = "admin", operation_id = "deleteStudioRole",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    params(("key" = String, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`role_built_in`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`role_in_use`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_studio_role(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::ROLES).await?;
    let mut tx = state.db().rw().begin().await?;
    acl.delete_studio_role_in(&mut tx, &key).await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_role.delete",
        &key,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// What giving or taking `owner` needs beyond `studio.roles`: the viewer is
/// an owner itself (`403 owners_only`), and, where the site asks for it, a
/// passkey confirmation, which una-rs can't take yet (`403
/// passkey_required`).
async fn owner_change(state: &AppState, viewer: &Viewer) -> una_core::Result<()> {
    if !viewer.studio_roles.iter().any(|r| r == OWNER) {
        return Err(Error::forbidden("owners_only"));
    }
    if state
        .settings()
        .get::<StudioSettings>()
        .owner_changes_need_passkey
    {
        return Err(Error::forbidden("passkey_required"));
    }
    Ok(())
}

/// Gives an account a Studio role, or changes when it ends. `owner` is
/// given only by another owner, to an active account; each owner, and the
/// account, is emailed when it becomes one, and when an owner's role is
/// given an end date or an earlier one. An owner can be given an end date
/// only while another owner holds the role with none.
#[utoipa::path(
    put, path = "/admin/accounts/{id}/studio-roles/{role}", tag = "admin", operation_id = "grantStudioRole",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    params(("id" = Id, Path), ("role" = String, Path)), request_body = RoleGrant,
    responses(
        (status = 204),
        (status = 403, description = "`owners_only`: only another owner gives `owner`, or changes an owner's end; `passkey_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such account or Studio role.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_owner`: an end date for an owner when no other owner holds the role with none; `account_not_active`: the account is suspended or deleted.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_expiry`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn grant_studio_role(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, role)): Path<(Id, String)>,
    Json(grant): Json<RoleGrant>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::ROLES).await?;
    if role == OWNER {
        owner_change(&state, &viewer).await?;
        // Another owner's to change: an owner who gave themselves an end
        // would step down unchecked by any other.
        if id == by {
            return Err(Error::forbidden("owners_only").into());
        }
    }
    if grant
        .expires_at
        .is_some_and(|at| at <= state.clock().database_now())
    {
        return Err(
            Error::invalid("expires_at", "invalid_expiry", "Pick a time in the future.").into(),
        );
    }
    exists(&state, id).await?;
    let mut tx = state.db().rw().begin().await?;
    // Refuses a suspended or deleted account (`account_not_active`).
    let granted =
        una_acl::grant_studio_role_in(&mut tx, id, &role, grant.expires_at, Some(by)).await?;
    let details = json!({ "role": role, "expires_at": grant.expires_at });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_role.grant",
        &id.to_string(),
        details,
    )
    .await?;
    if role == OWNER {
        let change = match granted {
            Granted::Added => Some(OwnerChange::Added),
            Granted::Ends(at) => Some(OwnerChange::Ends(at)),
            Granted::Kept => None,
        };
        if let Some(change) = change {
            una_acl::tell_owners_in(&mut tx, state.ids(), id, change).await?;
        }
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a Studio role away from an account. `owner` is taken only by
/// another owner, never from the site's last one; each owner, and the
/// account, is emailed.
#[utoipa::path(
    delete, path = "/admin/accounts/{id}/studio-roles/{role}", tag = "admin", operation_id = "revokeStudioRole",
    extensions(("x-una-permission" = json!(["studio.roles"]))),
    params(("id" = Id, Path), ("role" = String, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`owners_only`: only another owner takes `owner`; `passkey_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_owner`: no other owner, or no other permanent one, would be left.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn revoke_studio_role(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, role)): Path<(Id, String)>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::ROLES).await?;
    if role == OWNER {
        owner_change(&state, &viewer).await?;
        // Another owner's to take: one who steps down would be the owner
        // giving it away unchecked by any other.
        if id == by {
            return Err(Error::forbidden("owners_only").into());
        }
    }
    exists(&state, id).await?;
    let mut tx = state.db().rw().begin().await?;
    let held = una_acl::revoke_studio_role_in(&mut tx, id, &role).await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_role.revoke",
        &id.to_string(),
        json!({ "role": role }),
    )
    .await?;
    if held && role == OWNER {
        una_acl::tell_owners_in(&mut tx, state.ids(), id, OwnerChange::Removed).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
