//! Who may do what.
//!
//! Modules declare permissions with default grants (see
//! [`una_kernel::PermissionSpec`]); a site overrides grants per role in
//! `role_permissions`. Every check reads an in-memory snapshot that nodes
//! reload when an override changes. `admin` holds every declared permission
//! without quotas by declaration ([`Acl::new`] adds it to each permission's
//! default holders), so an override for it counts as for any other role:
//! no role skips a check. Roles also carry storage limits, read from the
//! same snapshot; `admin`'s are none because its row in `roles` has none.
//!
//! Member roles are granted to person and organization profiles
//! (`profile_roles`), which hold them while they act, and to accounts
//! themselves (`account_roles`), which hold them whichever profile acts
//! ([`Grantee`]); a request's roles are both, with those its standing gives
//! ([`Standing`]).
//!
//! Studio permissions (`studio.*`) are apart: member roles never hold them,
//! `admin` included, and Studio roles of accounts do ([`Acl::studio_permissions`]).
//!
//! What a site switches off for everyone ([`FeatureSwitches`]) is refused
//! by the same checks, of the permissions under the switch.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Postgres, Transaction};
use una_core::{Error, Id, Result};
use una_db::Db;
use una_kernel::{
    AppState, Job, Manifest, Module, PermissionSpec, Quota, Registrar, is_studio, notify, roles,
};
use utoipa::ToSchema;

pub mod audit;
pub mod elevation;
mod studio;
mod switches;
pub mod terms;

pub use audit::{AuditSettings, PruneAudit, Record, Subject};
pub use elevation::{Elevation, ElevationSettings, Reader};
pub use studio::*;
pub use switches::{FeatureSwitches, Switch};
pub use terms::{
    PeriodUnit, Prolonged, Term, check_sellable, hold_profile_role_until_in,
    prolong_profile_role_in,
};

const CHANGE_TOPIC: &str = "acl";

pub struct AclModule;

impl Module for AclModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "acl",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|state: AppState| async move {
            let acl = Acl::new(state.permissions()).with_settings(state.settings().clone());
            acl.reload(state.db()).await?;
            Ok(acl)
        });
        r.on_change(CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<Acl>().reload(state.db()).await
        });
        r.job::<PruneUsage>();
        r.cron("acl.prune_usage", "0 23 4 * * *", PruneUsage);
        r.settings::<AuditSettings>();
        r.settings::<ElevationSettings>();
        r.settings::<FeatureSwitches>();
        r.job::<PruneAudit>();
        // The audit log's retention, daily.
        r.cron("acl.prune_audit", "0 41 4 * * *", PruneAudit);
        // The emails to owners when the set of owners changes.
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// Drops usage counts of windows that have ended, daily.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct PruneUsage;

impl Job for PruneUsage {
    const KIND: &'static str = "acl.prune_usage";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let longest = state.ext::<Acl>().longest_period_secs();
        prune_usage(state.db(), longest).await?;
        Ok(())
    }
}

/// The roles a request acts with, most specific first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(transparent)]
pub struct RoleSet(Vec<String>);

impl RoleSet {
    /// Roles already resolved for a request, such as `ViewerCtx::roles`.
    pub fn from_names(names: impl IntoIterator<Item = String>) -> Self {
        Self(names.into_iter().collect())
    }

    pub fn guest() -> Self {
        Self(vec![roles::GUEST.to_owned()])
    }

    pub fn contains(&self, role: &str) -> bool {
        self.0.iter().any(|r| r == role)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// The standing that limits these roles, if one does: a restricted
    /// standing is the only role in the set ([`Standing::roles`]).
    pub fn limited(&self) -> Option<Limited> {
        match self.0.as_slice() {
            [only] => Limited::of(only),
            _ => None,
        }
    }

    /// Whether these are a suspended account's or profile's roles.
    pub fn suspended(&self) -> bool {
        self.limited() == Some(Limited::Suspended)
    }

    /// `403 account_suspended` for someone suspended: asked where a change
    /// takes no permission and others see what it makes of them, such as
    /// their name or that they joined. What takes such a thing back, leaves
    /// or is their own to see doesn't ask.
    pub fn check_not_suspended(&self) -> Result<()> {
        if self.suspended() {
            return Err(denied(self));
        }
        Ok(())
    }
}

/// A standing that replaces an account's roles until it changes: what
/// `/me` says of it, and why a write it holds no permission for is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Limited {
    /// The account's email isn't confirmed, where the site asks for that.
    Unconfirmed,
    /// The acting profile waits for a moderator's approval.
    Pending,
    /// The account, or the profile it acts as, is suspended.
    Suspended,
}

impl Limited {
    fn of(role: &str) -> Option<Self> {
        match role {
            roles::UNCONFIRMED => Some(Self::Unconfirmed),
            roles::PENDING => Some(Self::Pending),
            roles::SUSPENDED => Some(Self::Suspended),
            _ => None,
        }
    }

    /// The problem code a refused permission answers with this standing, so
    /// a client can say why and what to do rather than "not allowed".
    pub fn refusal(self) -> &'static str {
        match self {
            Self::Unconfirmed => "email_unverified",
            Self::Pending => "profile_pending",
            Self::Suspended => "account_suspended",
        }
    }
}

/// `403 permission_denied`, or the standing's own code when one limits `roles`.
fn denied(roles: &RoleSet) -> Error {
    Error::forbidden(
        roles
            .limited()
            .map_or("permission_denied", Limited::refusal),
    )
}

/// Facts about an account, and the profile it acts as, that decide its
/// roles.
#[derive(Debug, Clone, Default)]
pub struct Standing {
    pub signed_in: bool,
    pub account_suspended: bool,
    pub email_verified: bool,
    pub require_verified_email: bool,
    /// The account acts as no profile: it holds `account` (UNA's level 2)
    /// in place of `member`.
    pub no_profile: bool,
    pub profile_pending: bool,
    pub profile_suspended: bool,
    /// A guest of the workspace the profile is in.
    pub workspace_guest: bool,
    /// An owner or an admin of it.
    pub workspace_admin: bool,
    /// Unexpired roles granted to the acting profile (`profile_roles`) and
    /// to the account itself (`account_roles`).
    pub assigned: Vec<String>,
}

impl Standing {
    /// A restricted standing replaces every other role, so a suspended or
    /// unverified admin has no admin powers.
    pub fn roles(&self) -> RoleSet {
        let only = |role: &str| RoleSet(vec![role.to_owned()]);
        if !self.signed_in {
            return only(roles::GUEST);
        }
        if self.account_suspended || self.profile_suspended {
            return only(roles::SUSPENDED);
        }
        if self.require_verified_email && !self.email_verified {
            return only(roles::UNCONFIRMED);
        }
        if self.profile_pending {
            return only(roles::PENDING);
        }
        let derived = if self.no_profile {
            roles::ACCOUNT
        } else if self.workspace_guest {
            roles::WORKSPACE_GUEST
        } else {
            roles::MEMBER
        };
        let mut roles: Vec<String> = self.assigned.clone();
        roles.sort();
        roles.dedup();
        roles.retain(|r| !roles::DERIVED.contains(&r.as_str()));
        if self.workspace_admin {
            roles.push(roles::WORKSPACE_ADMIN.to_owned());
        }
        roles.push(derived.to_owned());
        RoleSet(roles)
    }
}

/// A role's grant of one permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    pub allowed: bool,
    pub quota: Option<Quota>,
}

/// How much an account may store. `None` is no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct StorageLimits {
    pub bytes: Option<i64>,
    pub files: Option<i32>,
    pub max_file_bytes: Option<i64>,
}

impl StorageLimits {
    /// The larger of two limits, where no limit is the largest.
    fn most_generous(self, other: Self) -> Self {
        fn max<T: Ord>(a: Option<T>, b: Option<T>) -> Option<T> {
            Some(a?.max(b?))
        }
        Self {
            bytes: max(self.bytes, other.bytes),
            files: max(self.files, other.files),
            max_file_bytes: max(self.max_file_bytes, other.max_file_bytes),
        }
    }
}

/// One permission as an account stands with it now.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Usage {
    pub allowed: bool,
    /// Absent: unlimited (or not allowed).
    pub quota: Option<Quota>,
    pub used: u32,
    pub remaining: Option<u32>,
    /// When the window restarts; absent for lifetime caps and no quota.
    pub resets_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub struct Acl {
    specs: HashMap<&'static str, PermissionSpec>,
    /// Each member permission's default holders with their quotas: what
    /// modules declared, and `admin` with no quota. Studio permissions have
    /// none.
    defaults: HashMap<&'static str, Vec<(&'static str, Option<Quota>)>>,
    overrides: ArcSwap<HashMap<(String, String), Grant>>,
    limits: ArcSwap<HashMap<String, StorageLimits>>,
    /// What each Studio role other than `owner` holds.
    studio: ArcSwap<HashMap<String, BTreeSet<String>>>,
    switched: switches::Switched,
}

impl Acl {
    pub fn new(specs: &[PermissionSpec]) -> Self {
        Self {
            specs: specs.iter().map(|s| (s.key, *s)).collect(),
            defaults: specs
                .iter()
                .filter(|s| !is_studio(s.key))
                .map(|s| {
                    let mut holders: Vec<(&'static str, Option<Quota>)> = s
                        .granted_to
                        .iter()
                        .filter(|r| **r != roles::ADMIN)
                        .map(|r| (*r, s.quota))
                        .collect();
                    // A sensitive permission is a site's grant on purpose,
                    // to `admin` too.
                    if !s.sensitive {
                        holders.push((roles::ADMIN, None));
                    }
                    (s.key, holders)
                })
                .collect(),
            overrides: ArcSwap::default(),
            limits: ArcSwap::default(),
            studio: ArcSwap::default(),
            switched: switches::Switched::default(),
        }
    }

    pub async fn reload(&self, db: &Db) -> anyhow::Result<()> {
        let limits =
            sqlx::query!("SELECT key, storage_bytes, storage_files, max_file_bytes FROM roles")
                .fetch_all(db.rw())
                .await?
                .into_iter()
                .map(|r| {
                    (
                        r.key,
                        StorageLimits {
                            bytes: r.storage_bytes,
                            files: r.storage_files,
                            max_file_bytes: r.max_file_bytes,
                        },
                    )
                })
                .collect();
        self.limits.store(std::sync::Arc::new(limits));
        let rows = sqlx::query!(
            "SELECT role, permission, allowed, quota_count, quota_period_secs FROM role_permissions"
        )
        .fetch_all(db.rw())
        .await?;
        let overrides = rows
            .into_iter()
            .map(|r| {
                let quota = match (r.quota_count, r.quota_period_secs) {
                    (Some(count), Some(period)) => Some(Quota {
                        count: count as u32,
                        period_secs: period as u32,
                    }),
                    _ => None,
                };
                (
                    (r.role, r.permission),
                    Grant {
                        allowed: r.allowed,
                        quota,
                    },
                )
            })
            .collect();
        self.overrides.store(std::sync::Arc::new(overrides));
        let mut studio: HashMap<String, BTreeSet<String>> = HashMap::new();
        for r in sqlx::query!("SELECT role, permission FROM studio_role_permissions")
            .fetch_all(db.rw())
            .await?
        {
            studio.entry(r.role).or_default().insert(r.permission);
        }
        self.studio.store(std::sync::Arc::new(studio));
        Ok(())
    }

    /// The most generous grant any of `roles` has: `None` if none allows
    /// it, `Some(None)` if unlimited, `Some(Some(quota))` if capped. Member
    /// roles hold no Studio permission ([`Acl::studio_permissions`]). What
    /// is granted, whether or not the site has it switched off
    /// ([`Acl::allows`]).
    pub fn grant(&self, roles: &RoleSet, permission: &str) -> Option<Option<Quota>> {
        if is_studio(permission) {
            return None;
        }
        let Some(defaults) = self.defaults.get(permission) else {
            tracing::warn!(permission, "checked a permission no module declares");
            return None;
        };
        // Someone suspended holds only what its module says they do (the
        // contact form): a site can take that away, and never give more.
        if roles.contains(roles::SUSPENDED)
            && !defaults.iter().any(|(role, _)| *role == roles::SUSPENDED)
        {
            return None;
        }
        let overrides = self.overrides.load();
        let mut best: Option<Option<Quota>> = None;
        for role in roles.iter() {
            let grant = overrides
                .get(&(role.to_owned(), permission.to_owned()))
                .copied()
                .unwrap_or_else(|| {
                    let default = defaults.iter().find(|(r, _)| *r == role);
                    Grant {
                        allowed: default.is_some(),
                        quota: default.and_then(|(_, quota)| *quota),
                    }
                });
            if grant.allowed {
                best = Some(match (best, grant.quota) {
                    (None, quota) => quota,
                    (Some(None), _) | (_, None) => None,
                    (Some(Some(a)), Some(b)) => Some(more_generous(a, b)),
                });
            }
        }
        best
    }

    /// The most generous storage limits of `roles`, as their rows in
    /// `roles` set them (none for `admin`, whose row sets none).
    pub fn storage_limits(&self, roles: &RoleSet) -> StorageLimits {
        let limits = self.limits.load();
        roles
            .iter()
            .map(|role| limits.get(role).copied().unwrap_or_default())
            .reduce(StorageLimits::most_generous)
            .unwrap_or_default()
    }

    /// Whether `roles` may use `permission` now: they hold it, and the site
    /// hasn't switched off what it allows.
    pub fn allows(&self, roles: &RoleSet, permission: &str) -> bool {
        self.holds(roles, permission) && !self.is_off(permission)
    }

    /// [`Acl::allows`] as a check: `403 permission_denied` (or the
    /// standing's own code), else `403 feature_off` while it's switched off.
    pub fn check(&self, roles: &RoleSet, permission: &str) -> Result<()> {
        self.check_held(roles, permission)?;
        self.check_on(permission)
    }

    /// Whether `roles` may go on changing what they wrote under
    /// `permission`: someone suspended, unconfirmed or waiting for approval
    /// may only where they could write it now. Anyone else may, also once
    /// the site no longer lets them write more, or anyone.
    pub fn may_change_own(&self, roles: &RoleSet, permission: &str) -> bool {
        roles.limited().is_none() || self.allows(roles, permission)
    }

    /// [`Acl::may_change_own`] as a check, refused as writing it is.
    pub fn check_change_own(&self, roles: &RoleSet, permission: &str) -> Result<()> {
        if roles.limited().is_none() {
            return Ok(());
        }
        self.check(roles, permission)
    }

    /// Checks the permission and, if it carries a quota, counts one use
    /// against the account. Call it as the action happens. Uses are the
    /// account's whichever of its profiles acts (callers pass the viewer's
    /// account), so making profiles doesn't multiply a quota; the quota's
    /// size is what `roles`, the acting profile's and the account's, grant.
    ///
    /// The use stays counted whatever becomes of the action. Where the
    /// action is a transaction, [`Acl::consume_in`] counts only what was
    /// done.
    pub async fn consume(
        &self,
        db: &Db,
        account_id: Id,
        roles: &RoleSet,
        permission: &str,
    ) -> Result<()> {
        self.count_use(db.rw(), account_id, roles, permission).await
    }

    /// [`Acl::consume`] in the action's own transaction, so an action
    /// refused or failed after it gives the use back. The account's count
    /// stays locked until the transaction ends: check what can be checked
    /// before it, [`Acl::check`] first of all, and count against several
    /// permissions in one fixed order.
    pub async fn consume_in(
        &self,
        conn: &mut PgConnection,
        account_id: Id,
        roles: &RoleSet,
        permission: &str,
    ) -> Result<()> {
        self.count_use(conn, account_id, roles, permission).await
    }

    async fn count_use(
        &self,
        executor: impl sqlx::PgExecutor<'_>,
        account_id: Id,
        roles: &RoleSet,
        permission: &str,
    ) -> Result<()> {
        let Some(grant) = self.grant(roles, permission) else {
            return Err(denied(roles));
        };
        self.check_on(permission)?;
        let Some(quota) = grant else {
            return Ok(());
        };
        let period = f64::from(quota.period_secs);
        // A lifetime cap counts in one window that never ends.
        let used = sqlx::query!(
            r#"INSERT INTO permission_usage (account_id, permission, window_start, used)
               VALUES ($1, $2, CASE WHEN $3::float8 = 0 THEN 'epoch'::timestamptz
                                    ELSE date_bin(make_interval(secs => $3), now(), 'epoch') END, 1)
               ON CONFLICT (account_id, permission, window_start)
                   DO UPDATE SET used = permission_usage.used + 1
                   WHERE permission_usage.used < $4
               RETURNING used"#,
            account_id.get(),
            permission,
            period,
            quota.count as i32,
        )
        .fetch_optional(executor)
        .await?;
        match used {
            Some(_) => Ok(()),
            None if quota.period_secs == 0 => Err(Error::forbidden("quota_used_up")),
            None => Err(Error::RateLimited {
                retry_after_secs: until_window_end(quota.period_secs),
            }),
        }
    }

    /// How many uses of `permission` the account has left, without using one.
    pub async fn usage(
        &self,
        db: &Db,
        account_id: Id,
        roles: &RoleSet,
        permission: &str,
    ) -> Result<Usage> {
        let grant = self
            .grant(roles, permission)
            .filter(|_| !self.is_off(permission));
        let quota = match grant {
            None => {
                return Ok(Usage {
                    allowed: false,
                    quota: None,
                    used: 0,
                    remaining: Some(0),
                    resets_at: None,
                });
            }
            Some(quota) => quota,
        };
        let Some(quota) = quota else {
            return Ok(Usage {
                allowed: true,
                quota: None,
                used: 0,
                remaining: None,
                resets_at: None,
            });
        };
        let row = sqlx::query!(
            r#"SELECT coalesce((SELECT used FROM permission_usage
                                WHERE account_id = $1 AND permission = $2 AND window_start = w.start), 0) AS "used!",
                      w.start AS "start!"
               FROM (SELECT CASE WHEN $3::float8 = 0 THEN 'epoch'::timestamptz
                                 ELSE date_bin(make_interval(secs => $3), now(), 'epoch') END AS start) w"#,
            account_id.get(),
            permission,
            f64::from(quota.period_secs),
        )
        .fetch_one(db.ro())
        .await?;
        let used = u32::try_from(row.used).unwrap_or(0);
        Ok(Usage {
            allowed: true,
            quota: Some(quota),
            used,
            remaining: Some(quota.count.saturating_sub(used)),
            resets_at: (quota.period_secs > 0)
                .then(|| row.start + chrono::Duration::seconds(i64::from(quota.period_secs))),
        })
    }

    /// The longest quota period in use, for pruning old usage rows.
    pub fn longest_period_secs(&self) -> u32 {
        let defaults = self.specs.values().filter_map(|s| s.quota);
        let overrides = self.overrides.load();
        let site = overrides.values().filter_map(|g| g.quota);
        defaults
            .chain(site)
            .map(|q| q.period_secs)
            .max()
            .unwrap_or(0)
    }

    /// The roles holding `permission` unless a site overrides it: those its
    /// module declared, and `admin`; none for a Studio permission.
    pub fn default_holders(&self, permission: &str) -> Vec<&'static str> {
        self.defaults
            .get(permission)
            .map(|holders| holders.iter().map(|(role, _)| *role).collect())
            .unwrap_or_default()
    }

    /// Whether `permission` is declared sensitive: using it takes an
    /// elevation ([`elevation`]), and every read under one is audited.
    pub fn is_sensitive(&self, permission: &str) -> bool {
        self.specs.get(permission).is_some_and(|s| s.sensitive)
    }

    /// The declared sensitive permissions `roles` hold, sorted.
    pub fn sensitive_held(&self, roles: &RoleSet) -> Vec<&'static str> {
        let mut held: Vec<&'static str> = self
            .specs
            .values()
            .filter(|s| s.sensitive && self.allows(roles, s.key))
            .map(|s| s.key)
            .collect();
        held.sort_unstable();
        held
    }

    /// Declared permissions, Studio ones too, sorted by key.
    pub fn specs(&self) -> Vec<PermissionSpec> {
        let mut specs: Vec<PermissionSpec> = self.specs.values().copied().collect();
        specs.sort_by_key(|s| s.key);
        specs
    }

    /// Site overrides of one permission, by role.
    pub fn overrides(&self, permission: &str) -> Vec<(String, Grant)> {
        let mut overrides: Vec<(String, Grant)> = self
            .overrides
            .load()
            .iter()
            .filter(|((_, p), _)| p == permission)
            .map(|((role, _), grant)| (role.clone(), *grant))
            .collect();
        overrides.sort_by(|a, b| a.0.cmp(&b.0));
        overrides
    }

    /// Every declared member permission `roles` may use now, sorted.
    pub fn allowed(&self, roles: &RoleSet) -> BTreeSet<&'static str> {
        self.specs
            .keys()
            .copied()
            .filter(|p| self.allows(roles, p))
            .collect()
    }

    /// Overrides one member role's grant; `None` restores the module
    /// default. A Studio permission is refused (`403 studio_permission`):
    /// Studio roles hold those.
    pub async fn set_grant(
        &self,
        db: &Db,
        role: &str,
        permission: &str,
        grant: Option<Grant>,
    ) -> Result<()> {
        let mut tx = db.rw().begin().await?;
        self.set_grant_in(&mut tx, role, permission, grant).await?;
        tx.commit().await?;
        self.reload(db).await?;
        Ok(())
    }

    /// [`Acl::set_grant`] in the caller's transaction, so that the change
    /// and its audit row commit together; [`Acl::reload`] after the
    /// commit (every server reloads by the change's notification anyway).
    pub async fn set_grant_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        role: &str,
        permission: &str,
        grant: Option<Grant>,
    ) -> Result<()> {
        if !self.specs.contains_key(permission) {
            return Err(Error::not_found("permission"));
        }
        if is_studio(permission) {
            return Err(Error::forbidden("studio_permission"));
        }
        match grant {
            None => {
                sqlx::query!(
                    "DELETE FROM role_permissions WHERE role = $1 AND permission = $2",
                    role,
                    permission
                )
                .execute(&mut **tx)
                .await?;
            }
            Some(grant) => {
                let found =
                    sqlx::query_scalar!("SELECT 1 AS \"one!\" FROM roles WHERE key = $1", role)
                        .fetch_optional(&mut **tx)
                        .await?;
                if found.is_none() {
                    return Err(Error::not_found("role"));
                }
                sqlx::query!(
                    "INSERT INTO role_permissions (role, permission, allowed, quota_count, quota_period_secs)
                     VALUES ($1, $2, $3, $4, $5)
                     ON CONFLICT (role, permission) DO UPDATE
                         SET allowed = EXCLUDED.allowed, quota_count = EXCLUDED.quota_count,
                             quota_period_secs = EXCLUDED.quota_period_secs, updated_at = now()",
                    role,
                    permission,
                    grant.allowed,
                    grant.quota.map(|q| q.count as i32),
                    grant.quota.map(|q| q.period_secs as i32),
                )
                .execute(&mut **tx)
                .await?;
            }
        }
        notify(tx, CHANGE_TOPIC).await?;
        Ok(())
    }
}

/// A role's editable properties.
#[derive(Debug, Clone, Default)]
pub struct RoleProps {
    pub title: String,
    pub description: String,
    pub icon: Option<String>,
    pub active: bool,
    pub position: i32,
    pub limits: StorageLimits,
}

impl Acl {
    /// Adds a role, holding what `copy_from` holds (its defaults and this
    /// site's overrides) so a new tier starts from an existing one.
    /// Answers the sensitive permissions it copied, which the caller
    /// records and tells the owners of, as a grant of one
    /// ([`tell_owners_sensitive_in`]).
    pub async fn create_role_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
        props: &RoleProps,
        copy_from: Option<&str>,
    ) -> Result<Vec<String>> {
        let mut sensitive = Vec::new();
        let inserted = sqlx::query!(
            "INSERT INTO roles (key, title, description, icon, active, position, storage_bytes, storage_files, max_file_bytes)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT (key) DO NOTHING",
            key,
            props.title,
            props.description,
            props.icon,
            props.active,
            props.position,
            props.limits.bytes,
            props.limits.files,
            props.limits.max_file_bytes,
        )
        .execute(&mut **tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(Error::conflict("role_taken"));
        }
        if let Some(source) = copy_from {
            let exists =
                sqlx::query_scalar!("SELECT 1 AS \"one!\" FROM roles WHERE key = $1", source)
                    .fetch_optional(&mut **tx)
                    .await?;
            if exists.is_none() {
                return Err(Error::not_found("role"));
            }
            let source_set = RoleSet(vec![source.to_owned()]);
            for spec in self.specs.values() {
                if let Some(quota) = self.grant(&source_set, spec.key) {
                    sqlx::query!(
                        "INSERT INTO role_permissions (role, permission, allowed, quota_count, quota_period_secs)
                         VALUES ($1, $2, true, $3, $4)",
                        key,
                        spec.key,
                        quota.map(|q| q.count as i32),
                        quota.map(|q| q.period_secs as i32),
                    )
                    .execute(&mut **tx)
                    .await?;
                    if spec.sensitive {
                        sensitive.push(spec.key.to_owned());
                    }
                }
            }
        }
        sensitive.sort();
        notify(tx, CHANGE_TOPIC).await?;
        Ok(sensitive)
    }

    /// Changes a role's properties.
    pub async fn update_role_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
        props: &RoleProps,
    ) -> Result<()> {
        let updated = sqlx::query!(
            "UPDATE roles SET title = $2, description = $3, icon = $4, active = $5, position = $6,
                              storage_bytes = $7, storage_files = $8, max_file_bytes = $9
             WHERE key = $1",
            key,
            props.title,
            props.description,
            props.icon,
            props.active,
            props.position,
            props.limits.bytes,
            props.limits.files,
            props.limits.max_file_bytes,
        )
        .execute(&mut **tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(Error::not_found("role"));
        }
        notify(tx, CHANGE_TOPIC).await?;
        Ok(())
    }

    /// Deletes a role nobody holds; built-in roles stay.
    pub async fn delete_role_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
    ) -> Result<()> {
        let row = sqlx::query!(
            r#"SELECT is_system,
                      EXISTS (SELECT 1 FROM account_roles WHERE role = $1)
                          OR EXISTS (SELECT 1 FROM profile_roles WHERE role = $1) AS "held!"
               FROM roles WHERE key = $1 FOR UPDATE"#,
            key,
        )
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::not_found("role"))?;
        if row.is_system {
            return Err(Error::forbidden("role_built_in"));
        }
        if row.held {
            return Err(Error::conflict("role_in_use"));
        }
        sqlx::query!("DELETE FROM roles WHERE key = $1", key)
            .execute(&mut **tx)
            .await?;
        notify(tx, CHANGE_TOPIC).await?;
        Ok(())
    }
}

impl Acl {
    /// [`Acl::create_role_in`] in a transaction of its own.
    pub async fn create_role(
        &self,
        db: &Db,
        key: &str,
        props: &RoleProps,
        copy_from: Option<&str>,
    ) -> Result<Vec<String>> {
        let mut tx = db.rw().begin().await?;
        let sensitive = self.create_role_in(&mut tx, key, props, copy_from).await?;
        tx.commit().await?;
        self.reload(db).await?;
        Ok(sensitive)
    }

    /// [`Acl::update_role_in`] in a transaction of its own.
    pub async fn update_role(&self, db: &Db, key: &str, props: &RoleProps) -> Result<()> {
        let mut tx = db.rw().begin().await?;
        self.update_role_in(&mut tx, key, props).await?;
        tx.commit().await?;
        self.reload(db).await?;
        Ok(())
    }

    /// [`Acl::delete_role_in`] in a transaction of its own.
    pub async fn delete_role(&self, db: &Db, key: &str) -> Result<()> {
        let mut tx = db.rw().begin().await?;
        self.delete_role_in(&mut tx, key).await?;
        tx.commit().await?;
        self.reload(db).await?;
        Ok(())
    }
}

/// Who holds a granted member role: one of an account's person or
/// organization profiles, or the account itself. A profile's roles count
/// while it acts; the account's count whichever profile it acts as, and
/// while it acts as none (UNA's account profile, which una-rs keeps no row
/// for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grantee {
    Account(Id),
    Profile(Id),
}

/// Grants or renews a role for an account itself, which it holds whichever
/// profile it acts as. An end date for the site's last permanent admin is
/// refused (`409 last_admin`, see [`keep_a_permanent_admin_of`]).
pub async fn assign_role(
    db: &Db,
    account_id: Id,
    role: &str,
    expires_in: Option<Duration>,
    by: Option<Id>,
) -> Result<()> {
    assign(db, Grantee::Account(account_id), role, expires_in, by).await
}

/// Grants or renews a role for a person or organization profile, which it
/// holds while it acts. A group is no such profile (`404 profile`).
pub async fn assign_profile_role(
    db: &Db,
    profile: Id,
    role: &str,
    expires_in: Option<Duration>,
    by: Option<Id>,
) -> Result<()> {
    assign(db, Grantee::Profile(profile), role, expires_in, by).await
}

async fn assign(
    db: &Db,
    to: Grantee,
    role: &str,
    expires_in: Option<Duration>,
    by: Option<Id>,
) -> Result<()> {
    let mut tx = db.rw().begin().await?;
    grant_role_in(&mut tx, to, role, expires_in, by).await?;
    tx.commit().await?;
    Ok(())
}

/// Grants or renews a role for `to`, in the caller's transaction. A role
/// that follows from an account's state ([`roles::DERIVED`]) is never
/// granted (`422 role_not_assignable`), from Studio or the command line.
pub async fn grant_role_in(
    tx: &mut Transaction<'_, Postgres>,
    to: Grantee,
    role: &str,
    expires_in: Option<Duration>,
    by: Option<Id>,
) -> Result<()> {
    if roles::DERIVED.contains(&role) {
        return Err(Error::invalid(
            "role",
            "role_not_assignable",
            "This role follows from the account's state.",
        ));
    }
    let active = sqlx::query_scalar!("SELECT active FROM roles WHERE key = $1", role)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::not_found("role"))?;
    if !active {
        return Err(Error::invalid(
            "role",
            "role_inactive",
            "This role is turned off.",
        ));
    }
    if let Grantee::Profile(profile) = to {
        profile_account(tx, profile).await?;
    }
    if role == roles::ADMIN && expires_in.is_some() {
        keep_a_permanent_admin_of(tx, to).await?;
    }
    let expires = expires_in.map(|d| d.as_secs_f64());
    // A new end date is a new term: the holder is reminded again before it.
    // A new `granted_at` also says the row is no longer the importer's.
    match to {
        Grantee::Account(account) => {
            sqlx::query!(
                "INSERT INTO account_roles (account_id, role, expires_at, granted_by)
                 VALUES ($1, $2, now() + make_interval(secs => $3), $4)
                 ON CONFLICT (account_id, role) DO UPDATE
                     SET expires_at = EXCLUDED.expires_at, granted_by = EXCLUDED.granted_by,
                         granted_at = now(), reminded_at = NULL",
                account.get(),
                role,
                expires,
                by.map(Id::get),
            )
            .execute(&mut **tx)
            .await?;
        }
        Grantee::Profile(profile) => {
            sqlx::query!(
                "INSERT INTO profile_roles (profile_id, role, expires_at, granted_by)
                 VALUES ($1, $2, now() + make_interval(secs => $3), $4)
                 ON CONFLICT (profile_id, role) DO UPDATE
                     SET expires_at = EXCLUDED.expires_at, granted_by = EXCLUDED.granted_by,
                         granted_at = now(), reminded_at = NULL",
                profile.get(),
                role,
                expires,
                by.map(Id::get),
            )
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The account a person or organization profile belongs to; `404 profile`
/// for a group or no profile.
pub async fn profile_account(tx: &mut Transaction<'_, Postgres>, profile: Id) -> Result<Id> {
    sqlx::query_scalar!(
        r#"SELECT account_id AS "account: Id" FROM profiles
           WHERE id = $1 AND kind IN ('person', 'organization')"#,
        profile.get(),
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::not_found("profile"))
}

/// An active account holding `admin`, or Studio's `owner`, now: what
/// [`lock_admins`] and [`lock_owners`] answer. An account holds `admin`
/// through a grant to itself or to any of its active person and
/// organization profiles, and it counts once however many it has. A grant
/// on a pending or suspended profile doesn't count: that profile acts with
/// `pending` or `suspended` alone, so the grant can't be used anywhere
/// while it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    pub account: Id,
    /// The role has no end date: one of its grants has none.
    pub permanent: bool,
}

/// An active account holding `admin` now, locked by [`lock_admins`].
pub type AdminHolder = Holder;

/// One grant of `admin` to an active account or one of its profiles, as
/// [`lock_guarded`] locked it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminGrant {
    pub to: Grantee,
    /// The account it counts for.
    pub account: Id,
    pub permanent: bool,
}

/// The active accounts holding `admin` now (with no end date, or one still
/// ahead), locked with their grants until the transaction ends, and the
/// owners with them ([`lock_guarded`]).
pub async fn lock_admins(tx: &mut Transaction<'_, Postgres>) -> Result<Vec<AdminHolder>> {
    Ok(lock_guarded(tx).await?.admins)
}

/// Whom the site is reached through while it names nobody else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstAdmin {
    pub account: Id,
    /// The account's own language, as stored.
    pub locale: String,
}

/// The oldest of the accounts [`lock_admins`] would answer that has
/// confirmed its email address, read without locking anything.
pub async fn first_admin(db: &Db) -> Result<Option<FirstAdmin>> {
    Ok(sqlx::query_as!(
        FirstAdmin,
        r#"SELECT a.id AS "account: Id", a.locale FROM accounts a
           WHERE a.status = 'active' AND a.email_verified_at IS NOT NULL
             AND a.id IN (SELECT account_id FROM account_roles
                          WHERE role = $1 AND (expires_at IS NULL OR expires_at > now())
                          UNION
                          SELECT r.account_id FROM profile_roles r
                          JOIN profiles p ON p.id = r.profile_id AND p.status = 'active'
                          WHERE r.role = $1 AND (r.expires_at IS NULL OR r.expires_at > now()))
           ORDER BY a.created_at, a.id
           LIMIT 1"#,
        roles::ADMIN,
    )
    .fetch_optional(db.rw())
    .await?)
}

/// The admins and the owners, as [`lock_guarded`] finds them.
#[derive(Debug, Clone, Default)]
pub struct Guarded {
    /// By account, in the order of their ids.
    pub admins: Vec<Holder>,
    /// Every grant that makes one of `admins` an admin.
    pub admin_grants: Vec<AdminGrant>,
    pub owners: Vec<Holder>,
}

/// The active accounts holding `admin` (on the account or on one of its
/// active person and organization profiles) or Studio's `owner` now (with no end
/// date, or one still ahead), locked with their grants until the
/// transaction ends: the accounts `FOR NO KEY UPDATE` in the order of their
/// ids, then the accounts' own admin grants, their profiles' admin grants
/// and their owner grants `FOR UPDATE`, each in the order of its key, so
/// that two changes that both take them can't deadlock. Admins and owners
/// are taken together because some changes guard both (deleting an
/// account, the importer); whatever else a change of who is admin or owner
/// locks, it takes these first.
///
/// A second transaction waits here for the first, then reads the rows as
/// the first left them: a grant it deleted or gave an end date, or an
/// account it suspended or deleted, is no longer counted.
pub async fn lock_guarded(tx: &mut Transaction<'_, Postgres>) -> Result<Guarded> {
    let accounts: Vec<i64> = sqlx::query_scalar!(
        r#"SELECT a.id FROM accounts a
           WHERE a.status = 'active'
             AND a.id IN (SELECT account_id FROM account_roles
                          WHERE role = $1 AND (expires_at IS NULL OR expires_at > now())
                          UNION
                          SELECT r.account_id FROM profile_roles r
                          JOIN profiles p ON p.id = r.profile_id AND p.status = 'active'
                          WHERE r.role = $1 AND (r.expires_at IS NULL OR r.expires_at > now())
                          UNION
                          SELECT account_id FROM account_studio_roles
                          WHERE role = $2 AND (expires_at IS NULL OR expires_at > now()))
           ORDER BY a.id
           FOR NO KEY UPDATE"#,
        roles::ADMIN,
        OWNER,
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut admin_grants: Vec<AdminGrant> = sqlx::query!(
        r#"SELECT account_id AS "account: Id", expires_at IS NULL AS "permanent!"
           FROM account_roles
           WHERE role = $1 AND account_id = ANY($2) AND (expires_at IS NULL OR expires_at > now())
           ORDER BY account_id
           FOR UPDATE"#,
        roles::ADMIN,
        &accounts,
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| AdminGrant {
        to: Grantee::Account(r.account),
        account: r.account,
        permanent: r.permanent,
    })
    .collect();
    admin_grants.extend(
        sqlx::query!(
            r#"SELECT r.profile_id AS "profile: Id", r.account_id AS "account: Id",
                      r.expires_at IS NULL AS "permanent!"
               FROM profile_roles r
               JOIN profiles p ON p.id = r.profile_id AND p.status = 'active'
               WHERE r.role = $1 AND r.account_id = ANY($2)
                 AND (r.expires_at IS NULL OR r.expires_at > now())
               ORDER BY r.profile_id
               FOR UPDATE OF r"#,
            roles::ADMIN,
            &accounts,
        )
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .map(|r| AdminGrant {
            to: Grantee::Profile(r.profile),
            account: r.account,
            permanent: r.permanent,
        }),
    );
    let owners = sqlx::query!(
        r#"SELECT account_id AS "account: Id", expires_at IS NULL AS "permanent!"
           FROM account_studio_roles
           WHERE role = $1 AND account_id = ANY($2) AND (expires_at IS NULL OR expires_at > now())
           ORDER BY account_id
           FOR UPDATE"#,
        OWNER,
        &accounts,
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| Holder {
        account: r.account,
        permanent: r.permanent,
    })
    .collect();
    Ok(Guarded {
        admins: admin_holders(&admin_grants),
        admin_grants,
        owners,
    })
}

/// The accounts `grants` make admins, each once, permanent when any of its
/// grants is, in the order of their ids.
pub fn admin_holders(grants: &[AdminGrant]) -> Vec<Holder> {
    let mut by_account: std::collections::BTreeMap<Id, bool> = std::collections::BTreeMap::new();
    for grant in grants {
        *by_account.entry(grant.account).or_default() |= grant.permanent;
    }
    by_account
        .into_iter()
        .map(|(account, permanent)| Holder { account, permanent })
        .collect()
}

/// Whether `losing` is the only one of `admins` that is permanent: a site
/// that has a permanent admin must keep one.
pub fn last_permanent_admin(admins: &[Holder], losing: Id) -> bool {
    let mut permanent = admins.iter().filter(|a| a.permanent);
    permanent.next().is_some_and(|a| a.account == losing) && permanent.next().is_none()
}

/// Refuses (`409 last_admin`) taking away the admin grant of `losing` (an
/// account or a profile), or giving it an end date, when that leaves the
/// site without an active account holding `admin` with no end date and it
/// has one now. The account the grant counts for stays a permanent admin
/// while another of its grants (to itself or to another of its profiles)
/// has no end date. A site with no permanent admin isn't held to it, and a
/// temporary admin can always go.
///
/// Call it in the change's transaction, before the change: it locks the
/// admins and their grants ([`lock_guarded`]), so of two such changes at
/// once the second sees what the first did.
pub async fn keep_a_permanent_admin_of(
    tx: &mut Transaction<'_, Postgres>,
    losing: Grantee,
) -> Result<()> {
    let guarded = lock_guarded(tx).await?;
    let account = match losing {
        Grantee::Account(account) => account,
        Grantee::Profile(profile) => profile_account(tx, profile).await?,
    };
    let stays = guarded
        .admin_grants
        .iter()
        .any(|g| g.account == account && g.to != losing && g.permanent);
    if !stays && last_permanent_admin(&guarded.admins, account) {
        return Err(Error::conflict("last_admin"));
    }
    Ok(())
}

/// Whether an account that goes altogether (deleted, suspended) must stay
/// for the site to keep an admin: it is the only one of `admins`, or the
/// only permanent one.
pub fn last_admin(admins: &[Holder], losing: Id) -> bool {
    let only = admins.len() == 1 && admins[0].account == losing;
    only || last_permanent_admin(admins, losing)
}

/// [`keep_a_permanent_admin_of`] for an account that goes altogether
/// (deleted), with its profiles: refused when it is the site's last admin
/// of any kind, with or without an end date, or its last permanent one
/// ([`last_admin`]). An account that holds no admin role, itself or
/// through a profile, takes no locks, so ordinary deletions don't wait
/// behind changes of the admins.
pub async fn keep_an_admin(tx: &mut Transaction<'_, Postgres>, losing: Id) -> Result<()> {
    let holds = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM account_roles WHERE account_id = $1 AND role = $2)
               OR EXISTS (SELECT 1 FROM profile_roles r
                          JOIN profiles p ON p.id = r.profile_id AND p.status = 'active'
                          WHERE r.account_id = $1 AND r.role = $2) AS "holds!""#,
        losing.get(),
        roles::ADMIN,
    )
    .fetch_one(&mut **tx)
    .await?;
    if !holds {
        return Ok(());
    }
    if last_admin(&lock_admins(tx).await?, losing) {
        return Err(Error::conflict("last_admin"));
    }
    Ok(())
}

/// Removes usage counts whose windows ended more than a day ago.
pub async fn prune_usage(db: &Db, longest_period_secs: u32) -> Result<u64> {
    let done = sqlx::query!(
        "DELETE FROM permission_usage
         WHERE window_start <> 'epoch'::timestamptz
           AND window_start < now() - make_interval(secs => $1) - interval '1 day'",
        f64::from(longest_period_secs),
    )
    .execute(db.rw())
    .await?;
    Ok(done.rows_affected())
}

/// Takes a role away from an account itself; its profiles keep theirs
/// ([`take_role_everywhere_in`] takes those too). The site's last permanent
/// admin keeps theirs (`409 last_admin`, see [`keep_a_permanent_admin_of`]).
pub async fn revoke_role(db: &Db, account_id: Id, role: &str) -> Result<()> {
    let mut tx = db.rw().begin().await?;
    revoke_role_in(&mut tx, account_id, role).await?;
    tx.commit().await?;
    Ok(())
}

/// [`revoke_role`] in the caller's transaction.
pub async fn revoke_role_in(
    tx: &mut Transaction<'_, Postgres>,
    account_id: Id,
    role: &str,
) -> Result<()> {
    take_role_in(tx, Grantee::Account(account_id), role).await?;
    Ok(())
}

/// Takes a role away from `from` alone, in the caller's transaction:
/// from an account, its own grant (its profiles keep theirs); from a
/// profile, that profile's. Answers how many grants it took, 0 or 1.
pub async fn take_role_in(
    tx: &mut Transaction<'_, Postgres>,
    from: Grantee,
    role: &str,
) -> Result<u64> {
    if role == roles::ADMIN {
        keep_a_permanent_admin_of(tx, from).await?;
    }
    let done = match from {
        Grantee::Account(account) => {
            sqlx::query!(
                "DELETE FROM account_roles WHERE account_id = $1 AND role = $2",
                account.get(),
                role
            )
            .execute(&mut **tx)
            .await?
        }
        Grantee::Profile(profile) => {
            sqlx::query!(
                "DELETE FROM profile_roles WHERE profile_id = $1 AND role = $2",
                profile.get(),
                role
            )
            .execute(&mut **tx)
            .await?
        }
    };
    Ok(done.rows_affected())
}

/// Drops what a deleted account may do, in the caller's transaction: the
/// roles it and its profiles held, those in Studio, and its quotas. It can't
/// sign in any more, so nothing here is a change of who may do what, and the
/// audit log says when each role was given.
pub async fn forget_account_in(conn: &mut PgConnection, account: Id) -> Result<()> {
    sqlx::query!(
        "DELETE FROM profile_roles WHERE account_id = $1",
        account.get()
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM account_roles WHERE account_id = $1",
        account.get()
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM account_studio_roles WHERE account_id = $1",
        account.get()
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM permission_usage WHERE account_id = $1",
        account.get()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Drops the roles a deleted profile held, in the caller's transaction.
pub async fn forget_profile_in(conn: &mut PgConnection, profile: Id) -> Result<()> {
    sqlx::query!(
        "DELETE FROM profile_roles WHERE profile_id = $1",
        profile.get()
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Takes a role away from an account and from every profile of it, in the
/// caller's transaction: what taking a role from an account meant before
/// roles were held by profiles, so that the person no longer holds it
/// whichever profile acts. Answers how many grants it took. Refused (`409
/// last_admin`) for `admin` when the account is the site's last permanent
/// admin, however many grants make it one.
pub async fn take_role_everywhere_in(
    tx: &mut Transaction<'_, Postgres>,
    account: Id,
    role: &str,
) -> Result<u64> {
    if role == roles::ADMIN {
        let guarded = lock_guarded(tx).await?;
        if last_permanent_admin(&guarded.admins, account) {
            return Err(Error::conflict("last_admin"));
        }
    }
    let own = sqlx::query!(
        "DELETE FROM account_roles WHERE account_id = $1 AND role = $2",
        account.get(),
        role
    )
    .execute(&mut **tx)
    .await?;
    let profiles = sqlx::query!(
        "DELETE FROM profile_roles WHERE account_id = $1 AND role = $2",
        account.get(),
        role
    )
    .execute(&mut **tx)
    .await?;
    Ok(own.rows_affected() + profiles.rows_affected())
}

/// Uses per second; compares quotas with different periods. A recurring
/// quota beats a lifetime cap, and of two caps the larger wins.
fn more_generous(a: Quota, b: Quota) -> Quota {
    match (a.period_secs, b.period_secs) {
        (0, 0) => return if b.count > a.count { b } else { a },
        (0, _) => return b,
        (_, 0) => return a,
        _ => {}
    }
    let rate = |q: Quota| f64::from(q.count) / f64::from(q.period_secs);
    if rate(b) > rate(a) { b } else { a }
}

/// Seconds until the current `date_bin` window (aligned to the epoch) ends.
fn until_window_end(period_secs: u32) -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let period = u64::from(period_secs);
    period - now % period
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPECS: &[PermissionSpec] = &[
        PermissionSpec {
            key: "posts.create",
            description: "",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 10,
                period_secs: 3600,
            }),
            sensitive: false,
        },
        PermissionSpec {
            key: "posts.moderate",
            description: "",
            granted_to: roles::STAFF,
            quota: None,
            sensitive: false,
        },
        PermissionSpec {
            key: "posts.view",
            description: "",
            granted_to: roles::EVERYONE,
            quota: None,
            sensitive: false,
        },
    ];

    fn set(roles: &[&str]) -> RoleSet {
        RoleSet(roles.iter().map(|r| (*r).to_owned()).collect())
    }

    #[test]
    fn standing_decides_roles() {
        let member = Standing {
            signed_in: true,
            email_verified: true,
            require_verified_email: true,
            ..Default::default()
        };
        assert_eq!(member.roles(), set(&["member"]));
        // Acting as no profile, the account holds `account` in place of
        // `member`, with the roles granted to it.
        assert_eq!(
            Standing {
                no_profile: true,
                assigned: vec!["premium".into(), "member".into()],
                ..member.clone()
            }
            .roles(),
            set(&["premium", "account"])
        );
        assert_eq!(Standing::default().roles(), set(&["guest"]));
        let admin = Standing {
            assigned: vec!["admin".into(), "member".into()],
            ..member.clone()
        };
        assert_eq!(admin.roles(), set(&["admin", "member"]));
        assert_eq!(
            Standing {
                email_verified: false,
                ..admin.clone()
            }
            .roles(),
            set(&["unconfirmed"])
        );
        assert_eq!(
            Standing {
                account_suspended: true,
                ..admin.clone()
            }
            .roles(),
            set(&["suspended"])
        );
        assert_eq!(
            Standing {
                profile_pending: true,
                ..admin
            }
            .roles(),
            set(&["pending"])
        );
    }

    #[test]
    fn defaults_apply_and_admin_holds_everything() {
        let acl = Acl::new(SPECS);
        assert_eq!(
            acl.grant(&set(&["member"]), "posts.create"),
            Some(Some(Quota {
                count: 10,
                period_secs: 3600
            }))
        );
        assert!(!acl.allows(&set(&["member"]), "posts.moderate"));
        assert!(acl.allows(&set(&["guest"]), "posts.view"));
        assert_eq!(
            acl.grant(&set(&["admin", "member"]), "posts.create"),
            Some(None)
        );
        assert!(!acl.allows(&set(&["admin"]), "undeclared.permission"));
        assert!(!acl.allows(&set(&["suspended"]), "posts.view"));
        // Held by declaration: listed among the defaults of every permission.
        for spec in SPECS {
            assert!(acl.default_holders(spec.key).contains(&"admin"));
        }
        assert_eq!(
            acl.default_holders("posts.moderate"),
            ["moderator", "admin"]
        );
    }

    #[test]
    fn an_override_on_admin_counts_as_on_any_role() {
        let acl = Acl::new(SPECS);
        acl.overrides.store(std::sync::Arc::new(HashMap::from([
            (
                ("admin".into(), "posts.moderate".into()),
                Grant {
                    allowed: false,
                    quota: None,
                },
            ),
            (
                ("admin".into(), "posts.create".into()),
                Grant {
                    allowed: true,
                    quota: Some(Quota {
                        count: 3,
                        period_secs: 60,
                    }),
                },
            ),
        ])));
        assert!(!acl.allows(&set(&["admin"]), "posts.moderate"));
        assert_eq!(
            acl.grant(&set(&["admin"]), "posts.create"),
            Some(Some(Quota {
                count: 3,
                period_secs: 60
            }))
        );
        // Another role the account holds still counts.
        assert!(acl.allows(&set(&["admin", "moderator"]), "posts.moderate"));
        assert!(!acl.allowed(&set(&["admin"])).contains("posts.moderate"));
    }

    #[test]
    fn storage_limits_come_from_the_roles_rows() {
        let acl = Acl::new(SPECS);
        let limited = StorageLimits {
            bytes: Some(1_000),
            files: Some(10),
            max_file_bytes: Some(100),
        };
        acl.limits.store(std::sync::Arc::new(HashMap::from([
            ("member".to_owned(), limited),
            ("admin".to_owned(), StorageLimits::default()),
        ])));
        assert_eq!(acl.storage_limits(&set(&["member"])), limited);
        assert_eq!(
            acl.storage_limits(&set(&["admin", "member"])),
            StorageLimits::default()
        );
        // A limit a site gives admins applies to them as to anyone.
        acl.limits.store(std::sync::Arc::new(HashMap::from([
            ("member".to_owned(), limited),
            ("admin".to_owned(), limited),
        ])));
        assert_eq!(acl.storage_limits(&set(&["admin", "member"])), limited);
    }

    #[test]
    fn overrides_win_and_the_most_generous_role_counts() {
        let acl = Acl::new(SPECS);
        acl.overrides.store(std::sync::Arc::new(HashMap::from([
            (
                ("member".into(), "posts.view".into()),
                Grant {
                    allowed: false,
                    quota: None,
                },
            ),
            (
                ("premium".into(), "posts.create".into()),
                Grant {
                    allowed: true,
                    quota: Some(Quota {
                        count: 100,
                        period_secs: 3600,
                    }),
                },
            ),
            (
                ("moderator".into(), "posts.create".into()),
                Grant {
                    allowed: true,
                    quota: None,
                },
            ),
        ])));
        assert!(!acl.allows(&set(&["member"]), "posts.view"));
        assert_eq!(
            acl.grant(&set(&["premium", "member"]), "posts.create"),
            Some(Some(Quota {
                count: 100,
                period_secs: 3600
            }))
        );
        assert_eq!(
            acl.grant(&set(&["moderator", "member"]), "posts.create"),
            Some(None)
        );
        assert_eq!(
            acl.allowed(&set(&["moderator", "member"])),
            BTreeSet::from(["posts.create", "posts.moderate", "posts.view"])
        );
    }
}
