//! Who may do what.
//!
//! Modules declare permissions with default grants (see
//! [`una_kernel::PermissionSpec`]); a site overrides grants per role in
//! `role_permissions`. Every check reads an in-memory snapshot that nodes
//! reload when an override changes. `admin` holds every permission without
//! quotas.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use arc_swap::ArcSwap;
use serde::Serialize;
use una_core::{Error, Id, Result};
use una_db::Db;
use una_kernel::{AppState, Manifest, Module, PermissionSpec, Quota, Registrar, notify, roles};
use utoipa::ToSchema;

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
            let acl = Acl::new(state.permissions());
            acl.reload(state.db()).await?;
            Ok(acl)
        });
        r.on_change(CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<Acl>().reload(state.db()).await
        });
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

    pub fn is_admin(&self) -> bool {
        self.contains(roles::ADMIN)
    }

    pub fn is_staff(&self) -> bool {
        self.is_admin() || self.contains(roles::MODERATOR)
    }
}

/// Facts about an account that decide its roles.
#[derive(Debug, Clone, Default)]
pub struct Standing {
    pub signed_in: bool,
    pub account_suspended: bool,
    pub email_verified: bool,
    pub require_verified_email: bool,
    pub profile_pending: bool,
    pub profile_suspended: bool,
    /// Unexpired rows of `account_roles`.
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
        let mut roles: Vec<String> = self.assigned.clone();
        roles.sort();
        roles.dedup();
        roles.retain(|r| r != roles::MEMBER && r != roles::GUEST);
        roles.push(roles::MEMBER.to_owned());
        RoleSet(roles)
    }
}

/// A role's grant of one permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    pub allowed: bool,
    pub quota: Option<Quota>,
}

pub struct Acl {
    specs: HashMap<&'static str, PermissionSpec>,
    overrides: ArcSwap<HashMap<(String, String), Grant>>,
}

impl Acl {
    pub fn new(specs: &[PermissionSpec]) -> Self {
        Self {
            specs: specs.iter().map(|s| (s.key, *s)).collect(),
            overrides: ArcSwap::default(),
        }
    }

    pub async fn reload(&self, db: &Db) -> anyhow::Result<()> {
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
        Ok(())
    }

    /// The most generous grant any of `roles` has: `None` if none allows
    /// it, `Some(None)` if unlimited, `Some(Some(quota))` if capped.
    pub fn grant(&self, roles: &RoleSet, permission: &str) -> Option<Option<Quota>> {
        if roles.contains(roles::SUSPENDED) {
            return None;
        }
        let Some(spec) = self.specs.get(permission) else {
            tracing::warn!(permission, "checked a permission no module declares");
            return None;
        };
        if roles.is_admin() {
            return Some(None);
        }
        let overrides = self.overrides.load();
        let mut best: Option<Option<Quota>> = None;
        for role in roles.iter() {
            let grant = overrides
                .get(&(role.to_owned(), permission.to_owned()))
                .copied()
                .unwrap_or(Grant {
                    allowed: spec.granted_to.contains(&role),
                    quota: spec.quota,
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

    pub fn allows(&self, roles: &RoleSet, permission: &str) -> bool {
        self.grant(roles, permission).is_some()
    }

    pub fn check(&self, roles: &RoleSet, permission: &str) -> Result<()> {
        if self.allows(roles, permission) {
            Ok(())
        } else {
            Err(Error::forbidden("permission_denied"))
        }
    }

    /// Checks the permission and, if it carries a quota, counts one use
    /// against the account. Call it as the action happens.
    pub async fn consume(
        &self,
        db: &Db,
        account_id: Id,
        roles: &RoleSet,
        permission: &str,
    ) -> Result<()> {
        let quota = match self.grant(roles, permission) {
            None => return Err(Error::forbidden("permission_denied")),
            Some(None) => return Ok(()),
            Some(Some(quota)) => quota,
        };
        let period = f64::from(quota.period_secs);
        let used = sqlx::query!(
            r#"INSERT INTO permission_usage (account_id, permission, window_start, used)
               VALUES ($1, $2, date_bin(make_interval(secs => $3), now(), 'epoch'), 1)
               ON CONFLICT (account_id, permission, window_start)
                   DO UPDATE SET used = permission_usage.used + 1
                   WHERE permission_usage.used < $4
               RETURNING used"#,
            account_id.get(),
            permission,
            period,
            quota.count as i32,
        )
        .fetch_optional(db.rw())
        .await?;
        match used {
            Some(_) => Ok(()),
            None => Err(Error::RateLimited {
                retry_after_secs: until_window_end(quota.period_secs),
            }),
        }
    }

    /// Declared permissions, sorted by key.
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

    /// Every declared permission `roles` hold, sorted.
    pub fn allowed(&self, roles: &RoleSet) -> BTreeSet<&'static str> {
        self.specs
            .keys()
            .copied()
            .filter(|p| self.allows(roles, p))
            .collect()
    }

    /// Overrides one role's grant; `None` restores the module default.
    pub async fn set_grant(
        &self,
        db: &Db,
        role: &str,
        permission: &str,
        grant: Option<Grant>,
    ) -> Result<()> {
        if !self.specs.contains_key(permission) {
            return Err(Error::not_found("permission"));
        }
        let mut tx = db.rw().begin().await?;
        match grant {
            None => {
                sqlx::query!(
                    "DELETE FROM role_permissions WHERE role = $1 AND permission = $2",
                    role,
                    permission
                )
                .execute(&mut *tx)
                .await?;
            }
            Some(grant) => {
                let found =
                    sqlx::query_scalar!("SELECT 1 AS \"one!\" FROM roles WHERE key = $1", role)
                        .fetch_optional(&mut *tx)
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
                .execute(&mut *tx)
                .await?;
            }
        }
        notify(&mut tx, CHANGE_TOPIC).await?;
        tx.commit().await?;
        self.reload(db).await?;
        Ok(())
    }
}

/// Grants or renews a role for an account.
pub async fn assign_role(
    db: &Db,
    account_id: Id,
    role: &str,
    expires_in: Option<Duration>,
    by: Option<Id>,
) -> Result<()> {
    let expires = expires_in.map(|d| d.as_secs_f64());
    let result = sqlx::query!(
        "INSERT INTO account_roles (account_id, role, expires_at, granted_by)
         SELECT $1, key, now() + make_interval(secs => $3), $4 FROM roles WHERE key = $2
         ON CONFLICT (account_id, role) DO UPDATE
             SET expires_at = EXCLUDED.expires_at, granted_by = EXCLUDED.granted_by, granted_at = now()",
        account_id.get(),
        role,
        expires,
        by.map(Id::get),
    )
    .execute(db.rw())
    .await?;
    if result.rows_affected() == 0 {
        Err(Error::not_found("role"))
    } else {
        Ok(())
    }
}

pub async fn revoke_role(db: &Db, account_id: Id, role: &str) -> Result<()> {
    sqlx::query!(
        "DELETE FROM account_roles WHERE account_id = $1 AND role = $2",
        account_id.get(),
        role
    )
    .execute(db.rw())
    .await?;
    Ok(())
}

/// Uses per second; compares quotas with different periods.
fn more_generous(a: Quota, b: Quota) -> Quota {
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
        },
        PermissionSpec {
            key: "posts.moderate",
            description: "",
            granted_to: roles::STAFF,
            quota: None,
        },
        PermissionSpec {
            key: "posts.view",
            description: "",
            granted_to: roles::EVERYONE,
            quota: None,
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
