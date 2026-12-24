//! The admin API Studio is built on: settings with their JSON Schemas,
//! module toggles, role permissions, the roles of accounts, Studio roles,
//! the site's wording (message overrides) and an audit log of every change.
//!
//! Every endpoint names the permission it needs in its document, as
//! `x-una-permission` ([`PERMISSION_EXTENSION`]): a Studio permission
//! (`studio.*`, held through the account's Studio roles), `studio` for any
//! of them, or a member permission (a module's categories). Unless the site
//! turns it off, the account also needs two-factor authentication on, and
//! changes a recent confirmation (`POST /me/confirm`).

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use una_acl::{Acl, Grant, Record, Subject};
use una_core::validate::Checks;
use una_core::{Error, Id, Result, Validate};
use una_identity::Viewer;
use una_identity::events::AccountDeleted;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use una_kernel::{
    AppState, Envelope, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup,
    SettingsGroupInfo, is_studio, roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

mod accounts;
mod audit_log;
mod i18n;
mod jobs;
pub mod revisions;
mod role_admin;
mod settings_checks;
mod sign_in;
mod studio;
mod studio_roles;
mod workflows;

pub use audit_log::{AuditEntry, AuditQuery};
pub use role_admin::RemindExpiring;
pub use settings_checks::{SettingsCheck, SettingsChecks};
pub use una_acl::{OPERATOR, OWNER};

/// Give and take roles other than the staff roles; admins hold it anyway.
pub const ASSIGN_ROLES: &str = "admin.assign_roles";

/// What an admin route names, in its document's `x-una-permission`, for a
/// route any part of Studio may use (the launcher, the dashboard): any
/// Studio permission.
pub const ANY_STUDIO: &str = "studio";

/// The extension of an admin route's `#[utoipa::path]` naming the
/// permissions that open it, any one of them: `extensions(("x-una-permission"
/// = json!(["studio.configuration"])))`. `permission_extensions_name_permissions`
/// in the guardrails fails for an admin route without one, and
/// `admin_routes_need_what_they_name` for one that lets in an account
/// without them or keeps out one with them.
pub const PERMISSION_EXTENSION: &str = "x-una-permission";

/// The Studio permissions: UNA's seven categories of Studio apps (its
/// `use <category>` actions), and its `manage roles` and `manage apps`.
/// Studio roles hold them; `owner` holds all of them by declaration.
pub mod permissions {
    /// Designer (its settings groups among them), languages, the site's
    /// default language and wording.
    pub const APPEARANCE: &str = "studio.appearance";
    /// Pages, menus and forms (profile fields).
    pub const STRUCTURE: &str = "studio.structure";
    /// Content modules' apps: their settings and categories.
    pub const CONTENT: &str = "studio.content";
    /// Accounts and the member roles they hold.
    pub const USERS: &str = "studio.users";
    /// Settings, member roles and their permissions, agents.
    pub const CONFIGURATION: &str = "studio.configuration";
    /// Notifications' defaults, the audit log, and the extensions' apps
    /// (timeline, invitations).
    pub const EXTENSIONS: &str = "studio.extensions";
    /// Integrations with other services.
    pub const INTEGRATIONS: &str = "studio.integrations";
    /// UNA's `manage roles`: Studio roles and who holds them.
    pub const ROLES: &str = "studio.roles";
    /// UNA's `manage apps`: modules on and off, and the launcher's order
    /// and featured apps for everyone.
    pub const APPS: &str = "studio.apps";

    /// Each with what it opens, as declared.
    pub const ALL: [(&str, &str); 9] = [
        (
            APPEARANCE,
            "Use Studio's appearance apps: designer, languages and wording.",
        ),
        (
            STRUCTURE,
            "Use Studio's structure apps: pages, menus and forms.",
        ),
        (
            CONTENT,
            "Use Studio's content apps: content modules' settings and categories.",
        ),
        (
            USERS,
            "Use Studio's users apps: accounts and the member roles they hold.",
        ),
        (
            CONFIGURATION,
            "Use Studio's configuration apps: settings, member roles and their permissions, agents.",
        ),
        (
            EXTENSIONS,
            "Use Studio's extensions apps: notifications, the audit log, timeline and invitations.",
        ),
        (INTEGRATIONS, "Use Studio's integrations apps."),
        (ROLES, "Manage Studio roles and give them to accounts."),
        (
            APPS,
            "Turn modules on and off, and arrange Studio's launcher for everyone.",
        ),
    ];
}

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
        r.requires::<una_acl::Acl>();
        r.settings::<StudioSettings>();
        r.settings::<FeatureSwitches>();
        r.extension(|_state: AppState| async { Ok(SettingsChecks::default()) });
        r.extension(|state: AppState| async move {
            let rev = revisions::current_revision(&state).await?;
            Ok(una_kernel::ClientConfigInfo::new(rev, |s: &AppState| {
                let sw = s.settings().get::<FeatureSwitches>();
                una_kernel::ClientFeatures {
                    comments_enabled: sw.comments_enabled,
                    reactions_enabled: sw.reactions_enabled,
                    uploads_enabled: sw.uploads_enabled,
                    reports_enabled: sw.reports_enabled,
                    member_agents_enabled: sw.member_agents_enabled,
                    invite_only_signup: sw.invite_only_signup,
                }
            }))
        });
        r.on_change(revisions::CHANGE_TOPIC, |state: AppState| async move {
            let rev = revisions::current_revision(&state).await?;
            if let Some(cfg) = state.try_ext::<una_kernel::ClientConfigInfo>() {
                cfg.set_revision(rev);
            }
            Ok(())
        });
        // Studio's live topics. Social registers before realtime, so its
        // moderation queue is declared here, by the key of social's
        // `social.moderate` (social's crate depends on this one).
        r.install(|state: AppState| async move {
            if let Some(topics) = state.try_ext::<una_realtime::Topics>() {
                let studio: una_realtime::Authorize =
                    std::sync::Arc::new(|state: AppState, viewer: Viewer| {
                        Box::pin(async move {
                            require_admin(&state, &viewer, ANY_STUDIO).await.map(|_| ())
                        })
                    });
                topics.install(studio::DASHBOARD_TOPIC, studio);
                topics.install_for("queue.moderation", "social.moderate");
            }
            Ok(())
        });
        r.background("admin.live_dashboard", studio::live_dashboard);
        r.settings::<RoleSettings>();
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.on(
            "forget_bookmarks",
            |state: AppState, e: Envelope<AccountDeleted>| async move {
                studio::forget_bookmarks(&state, e.event.account_id).await
            },
        );
        r.job::<role_admin::RemindExpiring>();
        r.cron(
            "admin.remind_role_expiry",
            "0 7 * * * *",
            role_admin::RemindExpiring,
        );
        for (key, description) in permissions::ALL {
            r.permission(PermissionSpec {
                key,
                description,
                granted_to: &[],
                quota: None,
                sensitive: false,
            });
        }
        r.permission(PermissionSpec {
            key: ASSIGN_ROLES,
            description: "Find accounts and give or take roles other than moderator and admin.",
            granted_to: roles::ADMIN_ONLY,
            quota: None,
            sensitive: false,
        });
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(list_settings))
                .routes(routes!(update_settings))
                .routes(routes!(list_modules))
                .routes(routes!(set_module))
                .routes(routes!(list_permissions))
                .routes(routes!(set_grant, reset_grant))
                .routes(routes!(audit_log::list_audit))
                .merge(accounts::routes())
                .merge(i18n::routes())
                .merge(jobs::routes())
                .merge(revisions::routes())
                .merge(role_admin::routes())
                .merge(sign_in::routes())
                .merge(studio::routes())
                .merge(studio_roles::routes())
                .merge(workflows::routes()),
        );
    }
}

/// How Studio is guarded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct StudioSettings {
    /// Studio's users must have two-factor authentication on: an account
    /// without it is refused every Studio permission (`two_factor_required`),
    /// and every admin route.
    pub require_two_factor: bool,
    /// Giving or taking the owner role needs a recent confirmation with a
    /// passkey. una-rs has no passkeys yet, so while this is on owners are
    /// changed from the command line only (`passkey_required`).
    pub owner_changes_need_passkey: bool,
}

impl Default for StudioSettings {
    fn default() -> Self {
        Self {
            require_two_factor: true,
            owner_changes_need_passkey: false,
        }
    }
}

impl SettingsGroup for StudioSettings {
    const KEY: &'static str = "studio";
}

/// Site-wide feature switches that take effect across clients without a deploy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct FeatureSwitches {
    /// Allow members to post new comments across content.
    pub comments_enabled: bool,
    /// Allow members to react and vote on content.
    pub reactions_enabled: bool,
    /// Allow members to upload new images, files and media.
    pub uploads_enabled: bool,
    /// Allow members to flag content for moderation.
    pub reports_enabled: bool,
    /// Allow members to interact with configured site agents.
    pub member_agents_enabled: bool,
    /// Require a valid invitation to create a new account.
    pub invite_only_signup: bool,
}

impl Default for FeatureSwitches {
    fn default() -> Self {
        Self {
            comments_enabled: true,
            reactions_enabled: true,
            uploads_enabled: true,
            reports_enabled: true,
            member_agents_enabled: false,
            invite_only_signup: false,
        }
    }
}

impl SettingsGroup for FeatureSwitches {
    const KEY: &'static str = "feature_switches";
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

/// Which of the permissions an admin route asked for the viewer holds.
#[derive(Debug, Clone)]
pub struct Allowed {
    pub account: Id,
    /// The asked permissions held, [`ANY_STUDIO`] among them when any
    /// Studio permission is.
    pub held: BTreeSet<&'static str>,
}

impl Allowed {
    pub fn holds(&self, permission: &str) -> bool {
        self.held.contains(permission)
    }
}

/// The viewer's account, if it holds one of `permissions` for an admin
/// route: a Studio permission (`studio.*`) through its account's Studio
/// roles, [`ANY_STUDIO`] for any of those, or a member permission through
/// its member roles; and, where the site asks for it, with two-factor
/// authentication on. `403 permission_denied` or `two_factor_required`
/// otherwise; guests never get this far (`401`).
pub async fn require_admin_any(
    state: &AppState,
    viewer: &Viewer,
    permissions: &[&'static str],
) -> Result<Allowed> {
    let allowed = holds_any(state, viewer, permissions)?;
    require_two_factor(state, viewer).await?;
    Ok(allowed)
}

/// Which of `permissions` the viewer holds, as [`require_admin_any`] reads
/// them, without asking for two-factor: for Studio's frame, which shows
/// nothing of the site.
pub(crate) fn holds_any(
    state: &AppState,
    viewer: &Viewer,
    permissions: &[&'static str],
) -> Result<Allowed> {
    let acl = state.ext::<Acl>();
    let studio = if permissions.iter().any(|p| *p == ANY_STUDIO || is_studio(p)) {
        viewer.studio_permissions(state)
    } else {
        BTreeSet::new()
    };
    let held: BTreeSet<&'static str> = permissions
        .iter()
        .copied()
        .filter(|p| match *p {
            ANY_STUDIO => !studio.is_empty(),
            p if is_studio(p) => studio.contains(p),
            p => acl.allows(&viewer.roles, p),
        })
        .collect();
    if held.is_empty() {
        return Err(Error::forbidden("permission_denied"));
    }
    Ok(Allowed {
        account: viewer.account_id,
        held,
    })
}

/// [`require_admin_any`] for one permission, answering the account.
pub async fn require_admin(
    state: &AppState,
    viewer: &Viewer,
    permission: &'static str,
) -> Result<Id> {
    Ok(require_admin_any(state, viewer, &[permission])
        .await?
        .account)
}

/// [`require_admin_any`] for a change: the viewer also confirmed it's them
/// (`POST /me/confirm`) in the last ten minutes (`403
/// confirmation_required`).
pub async fn require_admin_change_any(
    state: &AppState,
    viewer: &Viewer,
    permissions: &[&'static str],
) -> Result<Allowed> {
    let allowed = require_admin_any(state, viewer, permissions).await?;
    if !una_identity::recently_confirmed(state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required"));
    }
    Ok(allowed)
}

/// The viewer's account, if it may make an admin change that `permission`
/// allows ([`require_admin_change_any`]).
pub async fn require_admin_change(
    state: &AppState,
    viewer: &Viewer,
    permission: &'static str,
) -> Result<Id> {
    Ok(require_admin_change_any(state, viewer, &[permission])
        .await?
        .account)
}

/// [`require_admin_change`] for admin endpoints whose permission a site may
/// hand to any role, such as a module's categories: a member permission
/// (its member roles) or a Studio one (its Studio roles), as the module
/// names it.
pub async fn require_change(
    state: &AppState,
    viewer: &Viewer,
    permission: &'static str,
) -> Result<Id> {
    require_admin_change(state, viewer, permission).await
}

async fn require_two_factor(state: &AppState, viewer: &Viewer) -> Result<()> {
    if state.settings().get::<StudioSettings>().require_two_factor
        && !una_identity::two_factor(state.db().rw(), viewer.account_id).await?
    {
        return Err(Error::forbidden("two_factor_required"));
    }
    Ok(())
}

/// Who may give member roles: holders of `studio.users` (`full`), or of
/// `admin.assign_roles`, who can't touch the staff roles. Both need
/// two-factor where Studio does, and changes need a recent confirmation.
pub(crate) const ROLE_ASSIGNERS: [&str; 2] = [permissions::USERS, ASSIGN_ROLES];

pub(crate) async fn require_role_assigner(
    state: &AppState,
    viewer: &Viewer,
    change: bool,
) -> Result<(Id, bool)> {
    let allowed = if change {
        require_admin_change_any(state, viewer, &ROLE_ASSIGNERS).await?
    } else {
        require_admin_any(state, viewer, &ROLE_ASSIGNERS).await?
    };
    Ok((allowed.account, allowed.holds(permissions::USERS)))
}

/// Whom a change is about when its action says no more: a role change
/// (`role.*`, `studio_role.*`) names the account as its target, and is
/// about it, as the migration that added subjects read the older rows;
/// so does a link to a sign-in provider removed (`external_identity.*`).
fn subject_of(action: &str, target: &str) -> Subject {
    let family = action.split('.').next().unwrap_or_default();
    match (family, target.parse::<i64>()) {
        ("role" | "studio_role" | "external_identity", Ok(account)) => {
            Subject::account(Id::from_raw(account))
        }
        _ => Subject::default(),
    }
}

/// Records an admin change in the audit log in the caller's transaction,
/// so the change and its record are committed together or not at all.
/// There is no other way to write one: a change with no record can't
/// commit, and a record of a change that didn't commit doesn't either.
pub async fn audit_in(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    ip: ClientIp,
    action: &str,
    target: &str,
    details: Value,
) -> Result<()> {
    let subject = subject_of(action, target);
    audit_about_in(conn, state, (account, ip), action, target, details, subject).await
}

/// [`audit_in`] for a change about someone or something: `subject` is
/// what `listAudit`'s `subject_account` and `subject_item` find it by.
pub async fn audit_about_in(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    (account, ip): (Id, ClientIp),
    action: &str,
    target: &str,
    details: Value,
    subject: Subject,
) -> Result<()> {
    Record {
        action,
        target: target.to_owned(),
        details,
        account: Some(account),
        profile: None,
        ip: ip.0,
        subject,
        elevation: None,
    }
    .write_in(conn, state.ids())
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
    details: Value,
) -> Result<()> {
    let details = match details {
        Value::Object(mut fields) => {
            fields.insert("by".to_owned(), json!("cli"));
            Value::Object(fields)
        }
        details => json!({ "by": "cli", "details": details }),
    };
    Record {
        action,
        target: target.to_owned(),
        details,
        subject: subject_of(action, target),
        ..Record::default()
    }
    .write_in(conn, ids)
    .await?;
    Ok(())
}

pub const NEEDS_ADMIN: &str = "`permission_denied` or `two_factor_required`.";

/// The parts of Studio that open settings groups: `studio.configuration`
/// (the settings app) every group, and each other part the groups that
/// name it ([`una_kernel::SettingsGroup::STUDIO`]): the designer's to
/// `studio.appearance`, which also sets `site`'s `default_locale` (the
/// languages app), content modules' to `studio.content`, the
/// extensions' to `studio.extensions`, and the navigation's, which names
/// the menus Navigation edits, to `studio.structure`.
const SETTINGS_PARTS: [&str; 5] = [
    permissions::CONFIGURATION,
    permissions::APPEARANCE,
    permissions::CONTENT,
    permissions::EXTENSIONS,
    permissions::STRUCTURE,
];

pub(crate) fn is_owner(viewer: &Viewer) -> bool {
    viewer.studio_roles.iter().any(|r| r == OWNER)
}

/// Built-in roles every visitor or every member of some standing holds,
/// which a sensitive permission is never given to (`422 sensitive_role`).
const BROAD_ROLES: [&str; 6] = [
    una_kernel::roles::GUEST,
    una_kernel::roles::ACCOUNT,
    una_kernel::roles::UNCONFIRMED,
    una_kernel::roles::PENDING,
    una_kernel::roles::SUSPENDED,
    una_kernel::roles::MEMBER,
];

/// Settings groups only owners list and change: how Studio is guarded,
/// how long the audit log keeps its rows and how staff open private
/// data. An operator with the settings app could otherwise switch off
/// what watches them.
const OWNERS_ONLY: [&str; 3] = [
    StudioSettings::KEY,
    una_acl::AuditSettings::KEY,
    una_acl::ElevationSettings::KEY,
];

/// Whether `allowed` (of [`SETTINGS_PARTS`]) reads the group `key`, whose
/// part is `part`.
fn reads_group(allowed: &Allowed, key: &str, part: Option<&str>) -> bool {
    allowed.holds(permissions::CONFIGURATION)
        || part.is_some_and(|p| allowed.holds(p))
        || (key == una_kernel::SiteSettings::KEY && allowed.holds(permissions::APPEARANCE))
}

/// Every settings group the viewer's parts of Studio open
/// ([`SETTINGS_PARTS`]), with the JSON Schema of its value. `studio`, how
/// Studio itself is guarded, is listed to owners only.
#[utoipa::path(
    get, path = "/admin/settings", tag = "admin", operation_id = "listSettings",
    extensions(("x-una-permission" = json!(["studio.configuration", "studio.appearance", "studio.content", "studio.extensions", "studio.structure"]))),
    responses((status = 200, body = Vec<SettingsGroupInfo>), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn list_settings(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<SettingsGroupInfo>>> {
    let allowed = require_admin_any(&state, &viewer, &SETTINGS_PARTS).await?;
    let settings = state.settings();
    let owner = is_owner(&viewer);
    Ok(Json(
        settings
            .groups()
            .into_iter()
            .filter(|g| !OWNERS_ONLY.contains(&g.key) || owner)
            .filter(|g| reads_group(&allowed, g.key, settings.studio_part(g.key).flatten()))
            .collect(),
    ))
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
///
/// `studio.configuration` changes every group; another part of Studio the
/// groups that name it ([`SETTINGS_PARTS`]), and `studio.appearance` also
/// `site` when nothing but its `default_locale` changes (`403
/// permission_denied` otherwise). `studio`, how Studio itself is guarded,
/// is changed by owners only (`403 owners_only`).
///
/// `sign_in` with `password: false` is refused (`no_other_way_in` under
/// `errors`) unless a sign-in provider is offered and the admin's own
/// account is linked to one of those offered: otherwise nobody, the admin
/// included, might be able to sign in.
/// Modules check their own groups further ([`SettingsChecks`]): a
/// `navigation` menu name that no menu has is refused (`unknown_menu`).
#[utoipa::path(
    put, path = "/admin/settings/{key}", tag = "admin", operation_id = "updateSettings",
    extensions(("x-una-permission" = json!(["studio.configuration", "studio.appearance", "studio.content", "studio.extensions", "studio.structure"]))),
    params(("key" = String, Path)), request_body = Object,
    responses(
        (status = 200, body = SettingsGroupInfo),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such settings group.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_settings(
    State(state): State<AppState>,
    Ext(settings_checks): Ext<SettingsChecks>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(value): Json<Value>,
) -> ApiResult<Json<SettingsGroupInfo>> {
    let allowed = require_admin_change_any(&state, &viewer, &SETTINGS_PARTS).await?;
    let account = allowed.account;
    let part = state
        .settings()
        .studio_part(&key)
        .ok_or(Error::not_found("settings group"))?;
    // How Studio itself is guarded (two-factor, the owners' passkey) is the
    // owners' to change.
    if OWNERS_ONLY.contains(&key.as_str()) && !is_owner(&viewer) {
        return Err(Error::forbidden("owners_only").into());
    }
    let (value, taken) = i18n::check_site_settings(&state, &key, value)?;
    let own = allowed.holds(permissions::CONFIGURATION) || part.is_some_and(|p| allowed.holds(p));
    if !own
        && !(key == una_kernel::SiteSettings::KEY
            && allowed.holds(permissions::APPEARANCE)
            && only_the_default_locale(&state, &value)?)
    {
        return Err(Error::forbidden("permission_denied").into());
    }
    sign_in::check_settings(&state, account, &key, &value).await?;
    settings_checks.check(&state, &key, &value).await?;
    // One transaction: a default language is never stored without the
    // row that makes the site serve it.
    let mut tx = state.db().rw().begin().await?;
    let written = state.settings().write_json(&mut tx, &key, value).await?;
    if let Some(language) = &taken {
        i18n::take_language(&mut tx, &state, account, ip, language).await?;
    }
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "settings.update",
        &key,
        json!({ "value": written.value() }),
    )
    .await?;
    tx.commit().await?;
    written.committed();
    if taken.is_some() {
        i18n::reread_languages(&state).await;
    }
    let info = state
        .settings()
        .groups()
        .into_iter()
        .find(|g| g.key == key)
        .ok_or(Error::not_found("settings group"))?;
    Ok(Json(info))
}

/// Whether `value`, for `site`, changes nothing of what is stored but its
/// `default_locale`: the languages app's change.
fn only_the_default_locale(state: &AppState, value: &Value) -> Result<bool> {
    let key = una_kernel::SiteSettings::KEY;
    let mut given = state.settings().normalize(key, value.clone())?;
    let mut stored = state
        .settings()
        .groups()
        .into_iter()
        .find(|g| g.key == key)
        .map(|g| g.value)
        .ok_or(Error::not_found("settings group"))?;
    for v in [&mut given, &mut stored] {
        if let Value::Object(fields) = v {
            fields.remove("default_locale");
        }
    }
    Ok(given == stored)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ModuleState {
    pub name: &'static str,
    pub version: &'static str,
    pub core: bool,
    pub enabled: bool,
    pub depends_on: Vec<&'static str>,
}

/// Installed modules, their dependencies and whether they're enabled: any
/// part of Studio may read them, as the launcher shows the modules' apps.
#[utoipa::path(
    get, path = "/admin/modules", tag = "admin", operation_id = "listModules",
    extensions(("x-una-permission" = json!(["studio"]))),
    responses((status = 200, body = Vec<ModuleState>)),
)]
async fn list_modules(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ModuleState>>> {
    require_admin(&state, &viewer, ANY_STUDIO).await?;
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
    extensions(("x-una-permission" = json!(["studio.apps"]))),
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
    let account = require_admin_change(&state, &viewer, permissions::APPS).await?;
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
    let mut tx = state.db().rw().begin().await?;
    modules
        .set_enabled_in(&mut tx, &name, toggle.enabled)
        .await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "module.set",
        &name,
        json!({ "enabled": toggle.enabled }),
    )
    .await?;
    tx.commit().await?;
    modules.reloaded(state.db()).await?;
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
    /// Roles granted it unless overridden: those its module names, and
    /// `admin`, which holds every member permission by default.
    pub default_roles: Vec<&'static str>,
    pub default_quota: Option<Quota>,
    /// Reaches data its owner didn't share with the holder: no role holds
    /// it by default, `admin` included, and a holder uses it through an
    /// elevation (`POST /me/elevations`), each read audited. Giving it to
    /// a role emails the owners.
    pub sensitive: bool,
    /// This site's overrides, by role.
    pub overrides: BTreeMap<String, GrantInfo>,
}

/// Every member permission with its defaults and this site's overrides.
/// Studio permissions are Studio roles' (`GET /admin/studio/permissions`).
#[utoipa::path(
    get, path = "/admin/permissions", tag = "admin", operation_id = "listPermissions",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses((status = 200, body = Vec<PermissionInfo>)),
)]
async fn list_permissions(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<PermissionInfo>>> {
    require_admin(&state, &viewer, permissions::CONFIGURATION).await?;
    Ok(Json(
        acl.specs()
            .into_iter()
            .filter(|spec| !is_studio(spec.key))
            .map(|spec| PermissionInfo {
                key: spec.key,
                module: spec
                    .key
                    .split_once('.')
                    .map_or(spec.key, |(module, _)| module),
                description: spec.description,
                default_roles: acl.default_holders(spec.key),
                default_quota: spec.quota,
                sensitive: spec.sensitive,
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

impl Validate for GrantRequest {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<una_core::FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.quota.is_some_and(|q| q.count == 0),
            "quota",
            "invalid_quota",
            "Allow at least one use; a period of 0 is a lifetime cap.",
        );
        checks.finish(self)
    }
}

/// Overrides one member role's grant of one member permission, `admin`'s
/// too: it holds every member permission by default, and an override
/// counts for it as for any role. Studio permissions are Studio roles'
/// (`403 studio_permission`).
#[utoipa::path(
    put, path = "/admin/roles/{role}/permissions/{permission}", tag = "admin", operation_id = "setGrant",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("role" = String, Path), ("permission" = String, Path)), request_body = GrantRequest,
    responses(
        (status = 204),
        (status = 403, description = "`studio_permission`: Studio roles hold it; `owners_only`: only an owner gives a sensitive permission.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`sensitive_role` (`role`): a sensitive permission isn't given to a role everyone or every member holds.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_grant(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path((role, permission)): Path<(String, String)>,
    Valid(request): Valid<GrantRequest>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let grant = Grant {
        allowed: request.allowed,
        quota: request.quota,
    };
    let sensitive = acl.is_sensitive(&permission);
    if sensitive && request.allowed {
        // Not to everyone: a role every visitor or member holds would let
        // anyone open an elevation and read others' private data.
        if BROAD_ROLES.contains(&role.as_str()) {
            return Err(Error::invalid(
                "role",
                "sensitive_role",
                "Give a sensitive permission to a staff role, not to everyone.",
            )
            .into());
        }
        // Who reaches members' private data is the owners' choice, as how
        // it is recorded and opened is.
        if !is_owner(&viewer) {
            return Err(Error::forbidden("owners_only").into());
        }
    }
    let mut tx = state.db().rw().begin().await?;
    acl.set_grant_in(&mut tx, &role, &permission, Some(grant))
        .await?;
    let details = json!({
        "role": role, "allowed": request.allowed, "quota": request.quota, "sensitive": sensitive,
    });
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "permission.set",
        &permission,
        details,
    )
    .await?;
    // A sensitive permission given to a role is a choice the owners hear
    // of (docs/access-model.md).
    if sensitive && request.allowed {
        una_acl::tell_owners_sensitive_in(&mut tx, state.ids(), &role, &permission).await?;
    }
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Restores a role's default grant of a permission.
#[utoipa::path(
    delete, path = "/admin/roles/{role}/permissions/{permission}", tag = "admin", operation_id = "resetGrant",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("role" = String, Path), ("permission" = String, Path)),
    responses((status = 204)),
)]
async fn reset_grant(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path((role, permission)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, permissions::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    acl.set_grant_in(&mut tx, &role, &permission, None).await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "permission.reset",
        &permission,
        json!({ "role": role }),
    )
    .await?;
    tx.commit().await?;
    acl.reload(state.db()).await.map_err(Error::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}
