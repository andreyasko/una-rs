//! Roles themselves: UNA's membership levels, with a title, description,
//! icon, order, whether they can be given now, and storage limits.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_acl::{Acl, RoleProps, StorageLimits};
use una_core::{Error, FieldError, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{ASSIGN_ROLES, audit_in, permissions, require_admin_any, require_admin_change};
use una_kernel::roles::{DERIVED, WORKSPACE_ADMIN, WORKSPACE_GUEST};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_roles, create_role))
        .routes(routes!(update_role, delete_role))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoleInfo {
    pub key: String,
    pub title: String,
    pub description: String,
    /// A Lucide icon name, such as `crown`.
    pub icon: Option<String>,
    /// Inactive roles can't be given; holders keep them.
    pub active: bool,
    pub position: i32,
    /// Built in; it can't be deleted.
    pub system: bool,
    /// Admins can give it to accounts; the others follow from an account's state.
    pub assignable: bool,
    /// Accounts holding it now, themselves or through a profile.
    pub holders: i64,
    /// Storage for each holder; absent: no limit from this role.
    pub storage: StorageLimits,
}

/// The site's member roles in display order, with how many accounts hold
/// each (given to the account or to one of its profiles). The two that come
/// with a part in a workspace are left out while the site has only its own.
#[utoipa::path(
    get, path = "/admin/roles", tag = "admin", operation_id = "listRoles",
    extensions(("x-una-permission" = json!(["studio.configuration", "studio.users", "admin.assign_roles"]))),
    responses((status = 200, body = Vec<RoleInfo>)),
)]
async fn list_roles(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<RoleInfo>>> {
    // Role assigners need the list to choose from.
    require_admin_any(
        &state,
        &viewer,
        &[permissions::CONFIGURATION, permissions::USERS, ASSIGN_ROLES],
    )
    .await?;
    // Nobody can have these on a site with one workspace.
    let only_in_workspaces = [WORKSPACE_GUEST, WORKSPACE_ADMIN];
    let rows = sqlx::query_as!(
        RoleRow,
        r#"SELECT r.key, r.title, r.description, r.icon, r.active, r.position, r.is_system,
                  r.storage_bytes, r.storage_files, r.max_file_bytes,
                  (SELECT count(*) FROM (SELECT account_id FROM account_roles a
                                         WHERE a.role = r.key AND (a.expires_at IS NULL OR a.expires_at > now())
                                         UNION
                                         SELECT account_id FROM profile_roles p
                                         WHERE p.role = r.key AND (p.expires_at IS NULL OR p.expires_at > now())) h)
                      AS "holders!"
           FROM roles r
           WHERE r.key <> ALL($1) OR EXISTS (SELECT 1 FROM workspaces WHERE id <> 1)
           ORDER BY r.position, r.created_at, r.key"#,
        &only_in_workspaces as &[&str],
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(rows.into_iter().map(RoleInfo::from).collect()))
}

struct RoleRow {
    key: String,
    title: String,
    description: String,
    icon: Option<String>,
    active: bool,
    position: i32,
    is_system: bool,
    storage_bytes: Option<i64>,
    storage_files: Option<i32>,
    max_file_bytes: Option<i64>,
    holders: i64,
}

impl From<RoleRow> for RoleInfo {
    fn from(r: RoleRow) -> Self {
        Self {
            assignable: !DERIVED.contains(&r.key.as_str()),
            key: r.key,
            title: r.title,
            description: r.description,
            icon: r.icon,
            active: r.active,
            position: r.position,
            system: r.is_system,
            holders: r.holders,
            storage: StorageLimits {
                bytes: r.storage_bytes,
                files: r.storage_files,
                max_file_bytes: r.max_file_bytes,
            },
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewRole {
    /// Lowercase letters, digits and `_`, starting with a letter: `gold`.
    #[schema(example = "gold")]
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub icon: Option<String>,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub active: bool,
    #[serde(default)]
    pub position: i32,
    #[serde(default)]
    pub storage: StorageInput,
    /// Start with what this role may do.
    pub copy_from: Option<String>,
}

fn yes() -> bool {
    true
}

/// Storage limits in a request; `null` or absent is no limit.
#[derive(Debug, Clone, Copy, Default, Deserialize, ToSchema)]
#[serde(default)]
pub struct StorageInput {
    pub bytes: Option<i64>,
    pub files: Option<i32>,
    pub max_file_bytes: Option<i64>,
}

impl StorageInput {
    fn limits(self, errors: &mut Vec<FieldError>) -> StorageLimits {
        if self.bytes.is_some_and(|b| b < 0) || self.files.is_some_and(|f| f < 0) {
            errors.push(FieldError::new(
                "storage",
                "out_of_range",
                "Limits can't be negative.",
            ));
        }
        if self.max_file_bytes.is_some_and(|b| b <= 0) {
            errors.push(FieldError::new(
                "storage.max_file_bytes",
                "out_of_range",
                "Must be positive.",
            ));
        }
        StorageLimits {
            bytes: self.bytes,
            files: self.files,
            max_file_bytes: self.max_file_bytes,
        }
    }
}

fn check_text(title: &str, description: &str, icon: Option<&str>, errors: &mut Vec<FieldError>) {
    if title.trim().is_empty() || title.chars().count() > 100 {
        errors.push(FieldError::new(
            "title",
            "invalid_title",
            "Use 1 to 100 characters.",
        ));
    }
    if description.chars().count() > 1000 {
        errors.push(FieldError::new(
            "description",
            "too_long",
            "Use at most 1000 characters.",
        ));
    }
    let icon_ok = |i: &str| {
        (1..=40).contains(&i.len())
            && i.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if icon.is_some_and(|i| !icon_ok(i)) {
        errors.push(FieldError::new(
            "icon",
            "invalid_icon",
            "Use a Lucide icon name, such as crown.",
        ));
    }
}

/// A new role that has passed its own rules, its storage limits read.
pub struct CheckedRole {
    input: NewRole,
    limits: StorageLimits,
}

impl Validate for NewRole {
    type Checked = CheckedRole;

    fn validate(self) -> std::result::Result<CheckedRole, Vec<FieldError>> {
        let mut errors = Vec::new();
        let key_ok = (2..=32).contains(&self.key.len())
            && self.key.starts_with(|c: char| c.is_ascii_lowercase())
            && self
                .key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !key_ok {
            errors.push(FieldError::new(
                "key",
                "invalid_key",
                "Use 2 to 32 lowercase letters, digits and _, starting with a letter.",
            ));
        }
        check_text(
            &self.title,
            &self.description,
            self.icon.as_deref(),
            &mut errors,
        );
        let limits = self.storage.limits(&mut errors);
        if errors.is_empty() {
            Ok(CheckedRole {
                input: self,
                limits,
            })
        } else {
            Err(errors)
        }
    }
}

/// Adds a role, optionally holding what another role holds.
#[utoipa::path(
    post, path = "/admin/roles", tag = "admin", operation_id = "createRole", request_body = NewRole,
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses(
        (status = 201, body = RoleInfo),
        (status = 409, description = "`role_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_role(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedRole { input, limits }): Valid<NewRole>,
) -> ApiResult<(StatusCode, Json<RoleInfo>)> {
    let by = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let props = RoleProps {
        title: input.title.trim().to_owned(),
        description: input.description,
        icon: input.icon,
        active: input.active,
        position: input.position,
        limits,
    };
    let mut tx = state.db().rw().begin().await?;
    let sensitive = acl
        .create_role_in(&mut tx, &input.key, &props, input.copy_from.as_deref())
        .await?;
    let details = json!({
        "title": props.title, "copy_from": input.copy_from, "sensitive_copied": sensitive,
    });
    audit_in(&mut tx, &state, by, ip, "role.create", &input.key, details).await?;
    // A sensitive permission reaching a new role by a copy is a grant of
    // it: owners only, as setGrant's, and the owners hear of it.
    if !sensitive.is_empty() && !crate::is_owner(&viewer) {
        return Err(Error::forbidden("owners_only").into());
    }
    for permission in &sensitive {
        una_acl::tell_owners_sensitive_in(&mut tx, state.ids(), &input.key, permission).await?;
    }
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok((
        StatusCode::CREATED,
        Json(role_info(&state, &input.key).await?),
    ))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct RoleChanges {
    pub title: Option<String>,
    pub description: Option<String>,
    /// `null` removes the icon.
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub icon: Option<Option<String>>,
    pub active: Option<bool>,
    pub position: Option<i32>,
    /// Replaces all three limits.
    pub storage: Option<StorageInput>,
}

/// Changes a role's properties, `admin`'s storage limits too: they apply
/// to every holder, as any role's do.
#[utoipa::path(
    patch, path = "/admin/roles/{key}", tag = "admin", operation_id = "updateRole",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("key" = String, Path)), request_body = RoleChanges,
    responses(
        (status = 200, body = RoleInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_role(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(changes): Json<RoleChanges>,
) -> ApiResult<Json<RoleInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let current = role_info(&state, &key).await?;
    let mut errors = Vec::new();
    let title = changes.title.clone().unwrap_or(current.title);
    let description = changes.description.clone().unwrap_or(current.description);
    let icon = changes.icon.clone().unwrap_or(current.icon);
    check_text(&title, &description, icon.as_deref(), &mut errors);
    let limits = match changes.storage {
        Some(input) => input.limits(&mut errors),
        None => current.storage,
    };
    // Turning off a role the site needs would lock people out: one that
    // follows from an account's state, or `admin`, which nobody could be
    // given again, not even from the command line.
    if changes.active == Some(false)
        && (DERIVED.contains(&key.as_str()) || key == una_kernel::roles::ADMIN)
    {
        errors.push(FieldError::new(
            "active",
            "role_required",
            "This role can't be turned off.",
        ));
    }
    if !errors.is_empty() {
        return Err(Error::Invalid(errors).into());
    }
    let props = RoleProps {
        title: title.trim().to_owned(),
        description,
        icon,
        active: changes.active.unwrap_or(current.active),
        position: changes.position.unwrap_or(current.position),
        limits,
    };
    let mut tx = state.db().rw().begin().await?;
    acl.update_role_in(&mut tx, &key, &props).await?;
    let details = json!({
        "title": changes.title, "active": changes.active, "position": changes.position,
        "storage": changes.storage.map(|s| json!({ "bytes": s.bytes, "files": s.files, "max_file_bytes": s.max_file_bytes })),
    });
    audit_in(&mut tx, &state, by, ip, "role.update", &key, details).await?;
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok(Json(role_info(&state, &key).await?))
}

/// Deletes a role nobody holds. Built-in roles can't be deleted.
#[utoipa::path(
    delete, path = "/admin/roles/{key}", tag = "admin", operation_id = "deleteRole",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("key" = String, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`role_built_in`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`role_in_use`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_role(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    acl.delete_role_in(&mut tx, &key).await?;
    audit_in(&mut tx, &state, by, ip, "role.delete", &key, json!({})).await?;
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn role_info(state: &AppState, key: &str) -> una_core::Result<RoleInfo> {
    let row = sqlx::query_as!(
        RoleRow,
        r#"SELECT r.key, r.title, r.description, r.icon, r.active, r.position, r.is_system,
                  r.storage_bytes, r.storage_files, r.max_file_bytes,
                  (SELECT count(*) FROM (SELECT account_id FROM account_roles a
                                         WHERE a.role = r.key AND (a.expires_at IS NULL OR a.expires_at > now())
                                         UNION
                                         SELECT account_id FROM profile_roles p
                                         WHERE p.role = r.key AND (p.expires_at IS NULL OR p.expires_at > now())) h)
                      AS "holders!"
           FROM roles r WHERE r.key = $1"#,
        key,
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("role"))?;
    Ok(row.into())
}

/// Emails holders whose role ends within `expiry_notice_days`, once per
/// term (giving the role again starts a new term): an account for its own
/// roles, and for each of its profiles' naming the profile.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct RemindExpiring;

impl una_kernel::Job for RemindExpiring {
    const KIND: &'static str = "admin.remind_role_expiry";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let days = state
            .settings()
            .get::<crate::RoleSettings>()
            .expiry_notice_days;
        if days == 0 {
            return Ok(());
        }
        let mut tx = state.db().rw().begin().await?;
        let due = sqlx::query!(
            r#"UPDATE account_roles r SET reminded_at = now()
               FROM accounts a, roles x
               WHERE a.id = r.account_id AND x.key = r.role
                 AND (r.account_id, r.role) IN (
                     SELECT account_id, role FROM account_roles
                     WHERE expires_at IS NOT NULL AND reminded_at IS NULL
                       AND expires_at > now() AND expires_at <= now() + make_interval(days => $1)
                     ORDER BY expires_at LIMIT 500 FOR UPDATE SKIP LOCKED)
               RETURNING a.id AS "account: una_core::Id", a.email::text AS "email!", a.locale,
                         a.status = 'active' AND a.email_verified_at IS NOT NULL AS "reachable!",
                         x.title, r.expires_at AS "expires_at!""#,
            days as i32,
        )
        .fetch_all(&mut *tx)
        .await?;
        for row in due {
            una_mail::SendEmail {
                to: row.email,
                locale: row.locale,
                template: "admin.email.role_expiring".into(),
                args: std::collections::BTreeMap::from([
                    ("role".into(), row.title),
                    ("date".into(), row.expires_at.format("%Y-%m-%d").to_string()),
                ]),
                account: row.reachable.then_some(row.account),
                ..Default::default()
            }
            .queue(&mut tx, state.ids())
            .await?;
        }
        // A profile's roles: its account is told, naming the profile.
        let due = sqlx::query!(
            r#"UPDATE profile_roles r SET reminded_at = now()
               FROM accounts a, profiles p, roles x
               WHERE a.id = r.account_id AND p.id = r.profile_id AND x.key = r.role
                 AND (r.profile_id, r.role) IN (
                     SELECT profile_id, role FROM profile_roles
                     WHERE expires_at IS NOT NULL AND reminded_at IS NULL
                       AND expires_at > now() AND expires_at <= now() + make_interval(days => $1)
                     ORDER BY expires_at LIMIT 500 FOR UPDATE SKIP LOCKED)
               RETURNING a.id AS "account: una_core::Id", a.email::text AS "email!", a.locale,
                         a.status = 'active' AND a.email_verified_at IS NOT NULL AS "reachable!",
                         x.title, p.display_name,
                         r.expires_at AS "expires_at!""#,
            days as i32,
        )
        .fetch_all(&mut *tx)
        .await?;
        for row in due {
            una_mail::SendEmail {
                to: row.email,
                locale: row.locale,
                template: "admin.email.profile_role_expiring".into(),
                args: std::collections::BTreeMap::from([
                    ("role".into(), row.title),
                    ("profile".into(), row.display_name),
                    ("date".into(), row.expires_at.format("%Y-%m-%d").to_string()),
                ]),
                account: row.reachable.then_some(row.account),
                ..Default::default()
            }
            .queue(&mut tx, state.ids())
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
