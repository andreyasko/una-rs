//! Studio roles (docs/access-model.md, "Studio roles (per account)"): which
//! parts of Studio an account may use. They belong to accounts, not
//! profiles, and are apart from member roles: `admin` opens no part of
//! Studio, and no Studio role gives a member permission.
//!
//! `owner` holds every Studio permission by declaration, can't be narrowed
//! and is never scoped. A site that has an owner keeps one: the last owner
//! (of any kind, or the last without an end date) can't lose the role, be
//! given an end date or delete its account ([`keep_an_owner`]), and every
//! owner is emailed when the set of owners changes ([`tell_owners_in`]).
//! `operator` holds what the site gives it, UNA's seven categories to begin
//! with; sites add their own roles.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use sqlx::{PgConnection, Postgres, Transaction};
use una_core::{Error, Id, IdGenerator, Result};
use una_kernel::{PermissionSpec, is_studio, notify};

use crate::{Acl, CHANGE_TOPIC, Holder, last_admin, lock_guarded};

/// Every Studio permission, by declaration, and the other owners.
pub const OWNER: &str = "owner";
/// What the site gives it.
pub const OPERATOR: &str = "operator";
/// The Studio roles every site has; they can't be deleted.
pub const BUILT_IN_STUDIO_ROLES: [&str; 2] = [OWNER, OPERATOR];

impl Acl {
    /// Declared Studio permissions, sorted by key.
    pub fn studio_specs(&self) -> Vec<PermissionSpec> {
        let mut specs: Vec<PermissionSpec> = self
            .specs
            .values()
            .filter(|s| is_studio(s.key))
            .copied()
            .collect();
        specs.sort_by_key(|s| s.key);
        specs
    }

    /// Whether `permission` is a declared Studio permission.
    pub fn is_studio_permission(&self, permission: &str) -> bool {
        is_studio(permission) && self.specs.contains_key(permission)
    }

    /// The declared Studio permissions that `roles` (Studio roles, as a
    /// viewer holds them) hold: every one for `owner`, by declaration; for
    /// another role, those its rows name.
    pub fn studio_permissions<S: AsRef<str>>(&self, roles: &[S]) -> BTreeSet<&'static str> {
        if roles.iter().any(|r| r.as_ref() == OWNER) {
            return self.studio_specs().iter().map(|s| s.key).collect();
        }
        let held = self.studio.load();
        self.studio_specs()
            .iter()
            .map(|s| s.key)
            .filter(|p| {
                roles
                    .iter()
                    .any(|r| held.get(r.as_ref()).is_some_and(|set| set.contains(*p)))
            })
            .collect()
    }

    /// What one Studio role holds, as [`Acl::studio_permissions`] reads it.
    pub fn studio_role_permissions(&self, role: &str) -> BTreeSet<&'static str> {
        self.studio_permissions(&[role])
    }
}

/// Whether `account` holds `owner` now, unexpired, whatever its state:
/// whether a change of it is a change of the owners.
pub async fn holds_owner(conn: &mut PgConnection, account: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM account_studio_roles
                          WHERE account_id = $1 AND role = $2
                            AND (expires_at IS NULL OR expires_at > now())) AS "holds!""#,
        account.get(),
        OWNER,
    )
    .fetch_one(conn)
    .await?)
}

/// The active accounts holding `owner` now, locked with the admins and
/// their grants ([`lock_guarded`]).
pub async fn lock_owners(tx: &mut Transaction<'_, Postgres>) -> Result<Vec<Holder>> {
    Ok(lock_guarded(tx).await?.owners)
}

/// Whether `losing` is the site's last owner: the only one, or the only
/// one with no end date.
pub fn last_owner(owners: &[Holder], losing: Id) -> bool {
    last_admin(owners, losing)
}

/// Refuses (`409 last_owner`) a change that would leave a site without an
/// owner, when it has one now: `losing` is the account that stops being
/// one, or gets an end date, or goes (deleted, suspended). The last owner
/// is the only one, or the only one with no end date while the others'
/// end. An account that holds no `owner` takes no locks, so ordinary
/// changes don't wait behind changes of the owners.
///
/// Call it in the change's transaction, before the change: it locks the
/// admins, the owners and their grants ([`lock_guarded`]), so of two such
/// changes at once the second sees what the first did.
pub async fn keep_an_owner(tx: &mut Transaction<'_, Postgres>, losing: Id) -> Result<()> {
    if !holds_owner(tx, losing).await? {
        return Ok(());
    }
    if last_owner(&lock_owners(tx).await?, losing) {
        return Err(Error::conflict("last_owner"));
    }
    Ok(())
}

/// Gives an account a Studio role, or changes when it ends; answers whether
/// the account didn't hold it before. Giving the site's last owner an end
/// date is refused (`409 last_owner`). Who may give which role is the
/// caller's to check: `owner` only by an owner.
pub async fn grant_studio_role_in(
    tx: &mut Transaction<'_, Postgres>,
    account: Id,
    role: &str,
    expires_in: Option<Duration>,
    by: Option<Id>,
) -> Result<bool> {
    let found = sqlx::query_scalar!(
        r#"SELECT 1 AS "one!" FROM studio_roles WHERE key = $1"#,
        role
    )
    .fetch_optional(&mut **tx)
    .await?;
    if found.is_none() {
        return Err(Error::not_found("studio role"));
    }
    if role == OWNER && expires_in.is_some() {
        keep_an_owner(tx, account).await?;
    }
    let held = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM account_studio_roles
                          WHERE account_id = $1 AND role = $2
                            AND (expires_at IS NULL OR expires_at > now())) AS "held!""#,
        account.get(),
        role,
    )
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT INTO account_studio_roles (account_id, role, expires_at, granted_by)
         VALUES ($1, $2, now() + make_interval(secs => $3), $4)
         ON CONFLICT (account_id, role) DO UPDATE
             SET expires_at = EXCLUDED.expires_at, granted_by = EXCLUDED.granted_by,
                 granted_at = now()",
        account.get(),
        role,
        expires_in.map(|d| d.as_secs_f64()),
        by.map(Id::get),
    )
    .execute(&mut **tx)
    .await?;
    Ok(!held)
}

/// Takes a Studio role away from an account; answers whether it held one
/// that hadn't ended. The site's last owner keeps theirs (`409
/// last_owner`, see [`keep_an_owner`]).
pub async fn revoke_studio_role_in(
    tx: &mut Transaction<'_, Postgres>,
    account: Id,
    role: &str,
) -> Result<bool> {
    if role == OWNER {
        keep_an_owner(tx, account).await?;
    }
    let held = sqlx::query_scalar!(
        r#"DELETE FROM account_studio_roles WHERE account_id = $1 AND role = $2
           RETURNING expires_at IS NULL OR expires_at > now() AS "held!""#,
        account.get(),
        role,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(held.unwrap_or(false))
}

/// How the set of owners changed, for [`tell_owners_in`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerChange {
    Added,
    Removed,
}

/// Emails every owner, and the account that changed, that `account` became
/// an owner or stopped being one, in the change's transaction: each email
/// is a job keyed once, so a job delivered twice sends it once. Call it
/// only when the set of owners changed, while `account`'s address is still
/// its own.
pub async fn tell_owners_in(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    account: Id,
    change: OwnerChange,
) -> Result<()> {
    let changed = sqlx::query_scalar!(
        r#"SELECT email::text AS "email!" FROM accounts WHERE id = $1"#,
        account.get()
    )
    .fetch_one(&mut *conn)
    .await?;
    let recipients = sqlx::query!(
        r#"SELECT a.email::text AS "email!", a.locale FROM accounts a
           WHERE a.status = 'active'
             AND (a.id = $1 OR a.id IN (SELECT account_id FROM account_studio_roles
                                        WHERE role = $2 AND (expires_at IS NULL OR expires_at > now())))
           ORDER BY a.id"#,
        account.get(),
        OWNER,
    )
    .fetch_all(&mut *conn)
    .await?;
    let template = match change {
        OwnerChange::Added => "acl.email.owner_added",
        OwnerChange::Removed => "acl.email.owner_removed",
    };
    for to in recipients {
        una_mail::SendEmail {
            to: to.email,
            locale: to.locale,
            template: template.into(),
            args: BTreeMap::from([("account".to_owned(), changed.clone())]),
            ..Default::default()
        }
        .queue(conn, ids)
        .await
        .map_err(Error::Internal)?;
    }
    Ok(())
}

/// A Studio role's editable properties.
#[derive(Debug, Clone, Default)]
pub struct StudioRoleProps {
    pub title: String,
    pub description: String,
    pub position: i32,
}

impl Acl {
    /// Checks that each of `permissions` is a declared Studio permission
    /// (`404 permission` otherwise).
    fn check_studio_permissions(&self, permissions: &BTreeSet<String>) -> Result<()> {
        if permissions.iter().all(|p| self.is_studio_permission(p)) {
            Ok(())
        } else {
            Err(Error::not_found("permission"))
        }
    }

    /// Adds a Studio role holding `permissions`, in the caller's
    /// transaction (`409 role_taken` for a key in use). Nodes reload what
    /// roles hold when it commits.
    pub async fn create_studio_role_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
        props: &StudioRoleProps,
        permissions: &BTreeSet<String>,
    ) -> Result<()> {
        self.check_studio_permissions(permissions)?;
        let inserted = sqlx::query!(
            "INSERT INTO studio_roles (key, title, description, position) VALUES ($1, $2, $3, $4)
             ON CONFLICT (key) DO NOTHING",
            key,
            props.title,
            props.description,
            props.position,
        )
        .execute(&mut **tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(Error::conflict("role_taken"));
        }
        self.write_studio_permissions(tx, key, permissions).await
    }

    /// Changes a Studio role's properties and, given `permissions`, replaces
    /// what it holds; `owner` holds every Studio permission and can't be
    /// narrowed (`403 owner_holds_everything`).
    pub async fn update_studio_role_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
        props: &StudioRoleProps,
        permissions: Option<&BTreeSet<String>>,
    ) -> Result<()> {
        if key == OWNER && permissions.is_some() {
            return Err(Error::forbidden("owner_holds_everything"));
        }
        let updated = sqlx::query!(
            "UPDATE studio_roles SET title = $2, description = $3, position = $4 WHERE key = $1",
            key,
            props.title,
            props.description,
            props.position,
        )
        .execute(&mut **tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(Error::not_found("studio role"));
        }
        match permissions {
            Some(permissions) => {
                self.set_studio_role_permissions_in(tx, key, permissions)
                    .await
            }
            None => Ok(()),
        }
    }

    /// Replaces what a Studio role holds (`owner`'s can't be changed:
    /// `403 owner_holds_everything`).
    pub async fn set_studio_role_permissions_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
        permissions: &BTreeSet<String>,
    ) -> Result<()> {
        if key == OWNER {
            return Err(Error::forbidden("owner_holds_everything"));
        }
        self.check_studio_permissions(permissions)?;
        sqlx::query!("DELETE FROM studio_role_permissions WHERE role = $1", key)
            .execute(&mut **tx)
            .await?;
        self.write_studio_permissions(tx, key, permissions).await
    }

    async fn write_studio_permissions(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
        permissions: &BTreeSet<String>,
    ) -> Result<()> {
        let permissions: Vec<String> = permissions.iter().cloned().collect();
        sqlx::query!(
            "INSERT INTO studio_role_permissions (role, permission) SELECT $1, unnest($2::text[])",
            key,
            &permissions,
        )
        .execute(&mut **tx)
        .await?;
        notify(tx, CHANGE_TOPIC).await?;
        Ok(())
    }

    /// Deletes a Studio role nobody holds (`409 role_in_use`); the built-in
    /// ones stay (`403 role_built_in`).
    pub async fn delete_studio_role_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: &str,
    ) -> Result<()> {
        if BUILT_IN_STUDIO_ROLES.contains(&key) {
            return Err(Error::forbidden("role_built_in"));
        }
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM account_studio_roles WHERE role = $1) AS "held!"
               FROM studio_roles WHERE key = $1 FOR UPDATE"#,
            key,
        )
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::not_found("studio role"))?;
        if row.held {
            return Err(Error::conflict("role_in_use"));
        }
        sqlx::query!("DELETE FROM studio_roles WHERE key = $1", key)
            .execute(&mut **tx)
            .await?;
        notify(tx, CHANGE_TOPIC).await?;
        Ok(())
    }
}
