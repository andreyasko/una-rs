//! The admin API Studio is built on: settings with their JSON Schemas,
//! module toggles, role permissions, the roles of accounts, the site's
//! wording (message overrides) and an audit log of every change.
//!
//! Every endpoint needs the `admin.manage` permission and, unless the site
//! turns it off, an account with two-factor authentication on.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use una_acl::{Acl, Grant};
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query};
use una_kernel::{
    AppState, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, SettingsGroupInfo,
    roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

mod accounts;
mod i18n;
mod role_admin;
mod sign_in;
mod studio;

pub use role_admin::RemindExpiring;

pub const MANAGE: &str = "admin.manage";
/// Give and take roles other than the staff roles; admins hold it anyway.
pub const ASSIGN_ROLES: &str = "admin.assign_roles";

pub struct AdminModule;

impl Module for AdminModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "admin",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<AdminSettings>();
        // Studio's live topics. Social registers before realtime, so its
        // moderation queue is declared here, by the key of social's
        // `social.moderate` (social's crate depends on this one).
        r.install(|state: AppState| async move {
            if let Some(topics) = state.try_ext::<una_realtime::Topics>() {
                let admins: una_realtime::Authorize =
                    std::sync::Arc::new(|state: AppState, viewer: Viewer| {
                        Box::pin(async move { require_admin(&state, &viewer).await.map(|_| ()) })
                    });
                topics.install(studio::DASHBOARD_TOPIC, admins);
                topics.install_for("queue.moderation", "social.moderate");
            }
            Ok(())
        });
        r.background("admin.live_dashboard", studio::live_dashboard);
        r.settings::<RoleSettings>();
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.job::<role_admin::RemindExpiring>();
        r.cron(
            "admin.remind_role_expiry",
            "0 7 * * * *",
            role_admin::RemindExpiring,
        );
        r.permission(PermissionSpec {
            key: MANAGE,
            description: "Change site settings, modules and permissions.",
            granted_to: &[roles::ADMIN],
            quota: None,
        });
        r.permission(PermissionSpec {
            key: ASSIGN_ROLES,
            description: "Find accounts and give or take roles other than moderator and admin.",
            granted_to: &[roles::ADMIN],
            quota: None,
        });
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(list_settings))
                .routes(routes!(update_settings))
                .routes(routes!(list_modules))
                .routes(routes!(set_module))
                .routes(routes!(list_permissions))
                .routes(routes!(set_grant, reset_grant))
                .routes(routes!(audit_log))
                .merge(accounts::routes())
                .merge(i18n::routes())
                .merge(role_admin::routes())
                .merge(sign_in::routes())
                .merge(studio::routes()),
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct AdminSettings {
    /// Admins must have two-factor authentication on to use the admin API.
    pub require_two_factor: bool,
}

impl Default for AdminSettings {
    fn default() -> Self {
        Self {
            require_two_factor: true,
        }
    }
}

impl SettingsGroup for AdminSettings {
    const KEY: &'static str = "admin";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct RoleSettings {
    /// Days before a role ends that its holder is emailed; 0 sends nothing.
    pub expiry_notice_days: u32,
    /// Email people when they're given a role.
    pub email_on_grant: bool,
}

impl Default for RoleSettings {
    fn default() -> Self {
        Self {
            expiry_notice_days: 3,
            email_on_grant: true,
        }
    }
}

impl SettingsGroup for RoleSettings {
    const KEY: &'static str = "roles";

    fn validate(&self) -> std::result::Result<(), Vec<una_core::FieldError>> {
        if self.expiry_notice_days > 60 {
            return Err(vec![una_core::FieldError::new(
                "expiry_notice_days",
                "out_of_range",
                "Must be 0 to 60.",
            )]);
        }
        Ok(())
    }
}

/// The viewer's account, if it may use the admin API. Other modules'
/// admin endpoints call this too.
pub async fn require_admin(state: &AppState, viewer: &Viewer) -> Result<Id> {
    state.ext::<Acl>().check(&viewer.roles, MANAGE)?;
    require_two_factor(state, viewer).await?;
    Ok(viewer.account_id)
}

async fn require_two_factor(state: &AppState, viewer: &Viewer) -> Result<()> {
    if state.settings().get::<AdminSettings>().require_two_factor {
        let two_factor = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM totp_credentials WHERE account_id = $1 AND enabled_at IS NOT NULL) AS "on!""#,
            viewer.account_id.get(),
        )
        .fetch_one(state.db().rw())
        .await?;
        if !two_factor {
            return Err(Error::forbidden("two_factor_required"));
        }
    }
    Ok(())
}

/// The viewer's account, if it may make admin changes: an admin who
/// confirmed it's them (`POST /me/confirm`) in the last ten minutes.
pub async fn require_admin_change(state: &AppState, viewer: &Viewer) -> Result<Id> {
    let account = require_admin(state, viewer).await?;
    if !una_identity::recently_confirmed(state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required"));
    }
    Ok(account)
}

/// The viewer's account, if it may make the change `permission` allows: a
/// holder of it, with two-factor where admins need it, who confirmed it's
/// them in the last ten minutes. For admin endpoints a site may hand to
/// roles other than `admin`, such as a module's categories.
pub async fn require_change(state: &AppState, viewer: &Viewer, permission: &str) -> Result<Id> {
    state.ext::<Acl>().check(&viewer.roles, permission)?;
    require_two_factor(state, viewer).await?;
    if !una_identity::recently_confirmed(state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required"));
    }
    Ok(viewer.account_id)
}

/// Who may give roles: admins (`full`), or accounts a site grants
/// `admin.assign_roles`, who can't touch the staff roles. Both need
/// two-factor where admins do, and changes need a recent confirmation.
pub(crate) async fn require_role_assigner(
    state: &AppState,
    viewer: &Viewer,
    change: bool,
) -> Result<(Id, bool)> {
    let acl = state.ext::<Acl>();
    if acl.allows(&viewer.roles, MANAGE) {
        let account = if change {
            require_admin_change(state, viewer).await?
        } else {
            require_admin(state, viewer).await?
        };
        return Ok((account, true));
    }
    if change {
        return Ok((require_change(state, viewer, ASSIGN_ROLES).await?, false));
    }
    acl.check(&viewer.roles, ASSIGN_ROLES)?;
    require_two_factor(state, viewer).await?;
    Ok((viewer.account_id, false))
}

/// Records an admin change in the audit log.
pub async fn audit(
    state: &AppState,
    account: Id,
    ip: ClientIp,
    action: &str,
    target: &str,
    details: Value,
) -> Result<()> {
    let mut conn = state.db().rw().acquire().await?;
    audit_in(&mut conn, state, account, ip, action, target, details).await
}

/// Records an admin change in the audit log in the caller's transaction,
/// so the change and its record are committed together or not at all.
pub async fn audit_in(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    ip: ClientIp,
    action: &str,
    target: &str,
    details: Value,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO admin_audit (id, account_id, action, target, details, ip) VALUES ($1, $2, $3, $4, $5, $6)",
        state.new_id()?.get(),
        account.get(),
        action,
        target,
        details,
        ip.0.map(|ip| ip.to_string()),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records a change made on the command line (`una admin`), which no
/// account makes, in the caller's transaction: `account_id` is empty and
/// `details` say `"by": "cli"`. `ids` are the command's own (a tool
/// kernel's), as no request is behind it.
pub async fn audit_cli_in(
    conn: &mut sqlx::PgConnection,
    ids: &una_core::IdGenerator,
    action: &str,
    target: &str,
    mut details: Value,
) -> Result<()> {
    if let Value::Object(fields) = &mut details {
        fields.insert("by".to_owned(), json!("cli"));
    } else {
        details = json!({ "by": "cli", "details": details });
    }
    sqlx::query!(
        "INSERT INTO admin_audit (id, account_id, action, target, details) VALUES ($1, NULL, $2, $3, $4)",
        ids.next_id()?.get(),
        action,
        target,
        details,
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub const NEEDS_ADMIN: &str = "`permission_denied` or `two_factor_required`.";

/// Every settings group, with the JSON Schema of its value.
#[utoipa::path(
    get, path = "/admin/settings", tag = "admin", operation_id = "listSettings",
    responses((status = 200, body = Vec<SettingsGroupInfo>), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn list_settings(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<SettingsGroupInfo>>> {
    require_admin(&state, &viewer).await?;
    Ok(Json(state.settings().groups()))
}

/// Replaces a settings group. Omitted fields take their defaults; the
/// stored value is returned. `site`'s `default_locale` is the exception:
/// left out, it stays as it is stored. Given, it is a language the site
/// serves by its own row, English, or a built-in language the site
/// hasn't taken yet (`GET /admin/i18n/languages` lists it with `enabled:
/// false` and no row behind it), which this takes: the language is
/// switched on with the setting, and stays on when the default moves
/// elsewhere. A language that is switched off is refused, English too
/// (`locale_not_served` under `errors`). It is stored in lower case.
/// `sign_in` with `password: false` is refused (`no_other_way_in` under
/// `errors`) while no sign-in provider is offered: nobody could sign in.
#[utoipa::path(
    put, path = "/admin/settings/{key}", tag = "admin", operation_id = "updateSettings",
    params(("key" = String, Path)), request_body = Object,
    responses(
        (status = 200, body = SettingsGroupInfo),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_settings(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(value): Json<Value>,
) -> ApiResult<Json<SettingsGroupInfo>> {
    let account = require_admin_change(&state, &viewer).await?;
    let (value, taken) = i18n::check_site_settings(&state, &key, value)?;
    sign_in::check_settings(&state, &key, &value)?;
    // One transaction: a default language is never stored without the
    // row that makes the site serve it.
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let written = state.settings().write_json(&mut tx, &key, value).await?;
    if let Some(language) = &taken {
        i18n::take_language(&mut tx, &state, account, ip, language).await?;
    }
    tx.commit().await.map_err(Error::from)?;
    let stored = written.committed();
    if taken.is_some() {
        i18n::reread_languages(&state).await;
    }
    audit(
        &state,
        account,
        ip,
        "settings.update",
        &key,
        json!({ "value": stored }),
    )
    .await?;
    let info = state
        .settings()
        .groups()
        .into_iter()
        .find(|g| g.key == key)
        .ok_or(Error::not_found("settings group"))?;
    Ok(Json(info))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ModuleState {
    pub name: &'static str,
    pub version: &'static str,
    pub core: bool,
    pub enabled: bool,
    pub depends_on: Vec<&'static str>,
}

/// Installed modules, their dependencies and whether they're enabled.
#[utoipa::path(get, path = "/admin/modules", tag = "admin", operation_id = "listModules", responses((status = 200, body = Vec<ModuleState>)))]
async fn list_modules(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ModuleState>>> {
    require_admin(&state, &viewer).await?;
    let modules = state.modules();
    Ok(Json(
        modules
            .manifests()
            .iter()
            .map(|m| ModuleState {
                name: m.name,
                version: m.version,
                core: m.core,
                enabled: modules.is_enabled(m.name),
                depends_on: m.depends_on.to_vec(),
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ModuleToggle {
    pub enabled: bool,
}

/// Enables or disables an optional module on every node. A module that
/// enabled modules depend on can't be disabled, and a module can't be
/// enabled while one of its dependencies is off.
#[utoipa::path(
    put, path = "/admin/modules/{name}", tag = "admin", operation_id = "setModule",
    params(("name" = String, Path)), request_body = ModuleToggle,
    responses((status = 204), (status = 409, description = "`core_module`, `required_by` or `missing_dependency`.", body = Problem, content_type = "application/problem+json")),
)]
async fn set_module(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(name): Path<String>,
    Json(toggle): Json<ModuleToggle>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer).await?;
    let modules = state.modules();
    let manifest = modules
        .manifests()
        .iter()
        .find(|m| m.name == name)
        .ok_or(Error::not_found("module"))?;
    if toggle.enabled {
        if manifest
            .depends_on
            .iter()
            .any(|dep| !modules.is_enabled(dep))
        {
            return Err(Error::conflict("missing_dependency").into());
        }
    } else if modules
        .manifests()
        .iter()
        .any(|m| m.depends_on.contains(&manifest.name) && modules.is_enabled(m.name))
    {
        return Err(Error::conflict("required_by").into());
    }
    modules
        .set_enabled(state.db(), &name, toggle.enabled)
        .await?;
    audit(
        &state,
        account,
        ip,
        "module.set",
        &name,
        json!({ "enabled": toggle.enabled }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GrantInfo {
    pub allowed: bool,
    pub quota: Option<Quota>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionInfo {
    pub key: &'static str,
    /// The module that declares it: the part of `key` before the first dot.
    pub module: &'static str,
    pub description: &'static str,
    /// Roles granted it unless overridden.
    pub default_roles: Vec<&'static str>,
    pub default_quota: Option<Quota>,
    /// This site's overrides, by role.
    pub overrides: BTreeMap<String, GrantInfo>,
}

/// Every permission with its defaults and this site's overrides.
#[utoipa::path(get, path = "/admin/permissions", tag = "admin", operation_id = "listPermissions", responses((status = 200, body = Vec<PermissionInfo>)))]
async fn list_permissions(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<PermissionInfo>>> {
    require_admin(&state, &viewer).await?;
    let acl = state.ext::<Acl>();
    Ok(Json(
        acl.specs()
            .into_iter()
            .map(|spec| PermissionInfo {
                key: spec.key,
                module: spec
                    .key
                    .split_once('.')
                    .map_or(spec.key, |(module, _)| module),
                description: spec.description,
                default_roles: spec.granted_to.to_vec(),
                default_quota: spec.quota,
                overrides: acl
                    .overrides(spec.key)
                    .into_iter()
                    .map(|(role, g)| {
                        (
                            role,
                            GrantInfo {
                                allowed: g.allowed,
                                quota: g.quota,
                            },
                        )
                    })
                    .collect(),
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GrantRequest {
    pub allowed: bool,
    pub quota: Option<Quota>,
}

/// Overrides one role's grant of one permission.
#[utoipa::path(
    put, path = "/admin/roles/{role}/permissions/{permission}", tag = "admin", operation_id = "setGrant",
    params(("role" = String, Path), ("permission" = String, Path)), request_body = GrantRequest,
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn set_grant(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((role, permission)): Path<(String, String)>,
    Json(request): Json<GrantRequest>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer).await?;
    // Admins hold every permission; a grant for them would change nothing.
    if role == roles::ADMIN {
        return Err(Error::forbidden("admin_holds_everything").into());
    }
    if request.quota.is_some_and(|q| q.count == 0) {
        return Err(Error::invalid(
            "quota",
            "invalid_quota",
            "Allow at least one use; a period of 0 is a lifetime cap.",
        )
        .into());
    }
    let grant = Grant {
        allowed: request.allowed,
        quota: request.quota,
    };
    state
        .ext::<Acl>()
        .set_grant(state.db(), &role, &permission, Some(grant))
        .await?;
    let details = json!({ "role": role, "allowed": request.allowed, "quota": request.quota });
    audit(&state, account, ip, "permission.set", &permission, details).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Restores a role's default grant of a permission.
#[utoipa::path(
    delete, path = "/admin/roles/{role}/permissions/{permission}", tag = "admin", operation_id = "resetGrant",
    params(("role" = String, Path), ("permission" = String, Path)),
    responses((status = 204)),
)]
async fn reset_grant(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((role, permission)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer).await?;
    state
        .ext::<Acl>()
        .set_grant(state.db(), &role, &permission, None)
        .await?;
    audit(
        &state,
        account,
        ip,
        "permission.reset",
        &permission,
        json!({ "role": role }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuditEntry {
    pub id: Id,
    pub account_id: Option<Id>,
    pub action: String,
    pub target: String,
    pub details: Value,
    pub ip: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Admin changes, newest first.
#[utoipa::path(get, path = "/admin/audit", tag = "admin", operation_id = "listAudit", params(PageRequest), responses((status = 200, body = Page<AuditEntry>)))]
async fn audit_log(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<AuditEntry>>> {
    require_admin(&state, &viewer).await?;
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query_as!(
        AuditEntry,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", action, target, details, ip, created_at
           FROM admin_audit WHERE id < $1 ORDER BY id DESC LIMIT $2"#,
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |e: &AuditEntry| Cursor(e.id),
    )))
}
