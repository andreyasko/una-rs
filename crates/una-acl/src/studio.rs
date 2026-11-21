//! Studio roles (docs/access-model.md, "Studio roles (per account)"): which
//! parts of Studio an account may use. They belong to accounts, not
//! profiles, and are apart from member roles: `admin` opens no part of
//! Studio, and no Studio role gives a member permission.
//!
//! `owner` holds every Studio permission by declaration, can't be narrowed
//! and is never scoped. A site that has an owner keeps one with no end
//! date: an owner who isn't joined by another permanent one can't lose the
//! role, be given an end date or delete its account ([`keep_an_owner`]),
//! and every owner is emailed when the set of owners changes or an owner is
//! given an end date ([`tell_owners_in`]).
//! `operator` holds what the site gives it, UNA's seven categories to begin
//! with; sites add their own roles.

use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};

use sqlx::{PgConnection, Postgres, Transaction};
use una_core::{Error, Id, IdGenerator, Result};
use una_kernel::{PermissionSpec, is_studio, notify};

use crate::{Acl, CHANGE_TOPIC, Holder, lock_guarded};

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

/// Whether `losing` is the site's last owner: one of `owners` that no
/// other permanent owner would be left beside. A site keeps an owner with
/// no end date, as one whose role ends would leave it without any: an
/// owner may go, or be given an end date, only while another active owner
/// holds the role with none.
pub fn last_owner(owners: &[Holder], losing: Id) -> bool {
    owners.iter().any(|o| o.account == losing)
        && !owners.iter().any(|o| o.account != losing && o.permanent)
}

/// Refuses (`409 last_owner`) a change that would leave a site without an
/// owner with no end date: `losing` is the account that stops being one,
/// or gets an end date, or goes (deleted, suspended), and it is the last
/// owner ([`last_owner`]). An account that holds no `owner` takes no
/// locks, so ordinary changes don't wait behind changes of the owners.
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

/// What giving a Studio role changed ([`grant_studio_role_in`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granted {
    /// The account didn't hold it.
    Added,
    /// It held it, and the role now ends then: an end where there was none,
    /// or an earlier one.
    Ends(DateTime<Utc>),
    /// It held it, and the role lasts at least as long as before.
    Kept,
}

/// Gives an account a Studio role, or changes when it ends (`expires_at`,
/// which the caller checks is ahead). An end date for
/// `owner` is refused (`409 last_owner`) unless another active owner holds
/// the role with none: a site's last permanent owner can't be given one,
/// nor can a first owner come with one. Changes of `owner` take the owners'
/// locks first ([`lock_guarded`]), so two at once for one account are one
/// change of the owners and the second finds it [`Granted::Kept`]. Studio
/// roles go to active accounts only (`409 account_not_active`), from
/// Studio and the command line alike. Who may give which role is the
/// caller's to check: `owner` only by an owner.
pub async fn grant_studio_role_in(
    tx: &mut Transaction<'_, Postgres>,
    account: Id,
    role: &str,
    expires_at: Option<DateTime<Utc>>,
    by: Option<Id>,
) -> Result<Granted> {
    let found = sqlx::query_scalar!(
        r#"SELECT 1 AS "one!" FROM studio_roles WHERE key = $1"#,
        role
    )
    .fetch_optional(&mut **tx)
    .await?;
    if found.is_none() {
        return Err(Error::not_found("studio role"));
    }
    if role == OWNER {
        let owners = lock_owners(tx).await?;
        if expires_at.is_some() && !owners.iter().any(|o| o.account != account && o.permanent) {
            return Err(Error::conflict("last_owner"));
        }
    }
    // A suspended or deleted account can't sign in, and the owners' guard
    // doesn't count it: given a role, it would look like a recovered owner
    // that isn't one. Locked against a suspension or deletion meanwhile.
    let active = sqlx::query_scalar!(
        r#"SELECT status = 'active' AS "active!" FROM accounts WHERE id = $1 FOR SHARE"#,
        account.get()
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::not_found("account"))?;
    if !active {
        return Err(Error::conflict("account_not_active"));
    }
    let before = sqlx::query_scalar!(
        "SELECT expires_at FROM account_studio_roles
         WHERE account_id = $1 AND role = $2 AND (expires_at IS NULL OR expires_at > now())",
        account.get(),
        role,
    )
    .fetch_optional(&mut **tx)
    .await?;
    let after = sqlx::query_scalar!(
        "INSERT INTO account_studio_roles (account_id, role, expires_at, granted_by)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (account_id, role) DO UPDATE
             SET expires_at = EXCLUDED.expires_at, granted_by = EXCLUDED.granted_by,
                 granted_at = now()
         RETURNING expires_at",
        account.get(),
        role,
        expires_at,
        by.map(Id::get),
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(match (before, after) {
        (None, _) => Granted::Added,
        (Some(old), Some(new)) if old.is_none_or(|old| new < old) => Granted::Ends(new),
        (Some(_), _) => Granted::Kept,
    })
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
    /// The account stays an owner until then, and then is one no longer.
    Ends(DateTime<Utc>),
}

/// Emails every owner, and the account that changed, that `account` became
/// an owner, stopped being one or will stop then, in the change's
/// transaction: each email is a job keyed once, so a job delivered twice
/// sends it once. Call it only when the set of owners changed, or an
/// owner's role was given an end ([`Granted::Ends`]), while `account`'s
/// address is still its own.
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
    let mut args = BTreeMap::from([("account".to_owned(), changed)]);
    let template = match change {
        OwnerChange::Added => "acl.email.owner_added",
        OwnerChange::Removed => "acl.email.owner_removed",
        OwnerChange::Ends(at) => {
            args.insert(
                "date".to_owned(),
                at.format("%Y-%m-%d %H:%M UTC").to_string(),
            );
            "acl.email.owner_ending"
        }
    };
    for to in recipients {
        una_mail::SendEmail {
            to: to.email,
            locale: to.locale,
            template: template.into(),
            args: args.clone(),
            ..Default::default()
        }
        .queue(conn, ids)
        .await
        .map_err(Error::Internal)?;
    }
    Ok(())
}

/// Emails every active owner that a sensitive permission was given to a
/// member role (docs/access-model.md: such a grant is made on purpose,
/// and the owners hear of it), in the change's transaction as keyed mail
/// jobs.
pub async fn tell_owners_sensitive_in(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    role: &str,
    permission: &str,
) -> Result<()> {
    let owners = sqlx::query!(
        r#"SELECT a.email::text AS "email!", a.locale FROM accounts a
           WHERE a.status = 'active'
             AND a.id IN (SELECT account_id FROM account_studio_roles
                          WHERE role = $1 AND (expires_at IS NULL OR expires_at > now()))
           ORDER BY a.id"#,
        OWNER,
    )
    .fetch_all(&mut *conn)
    .await?;
    let args = BTreeMap::from([
        ("role".to_owned(), role.to_owned()),
        ("permission".to_owned(), permission.to_owned()),
    ]);
    for to in owners {
        una_mail::SendEmail {
            to: to.email,
            locale: to.locale,
            template: "acl.email.sensitive_granted".into(),
            args: args.clone(),
            ..Default::default()
        }
        .queue(conn, ids)
        .await
        .map_err(Error::Internal)?;
    }
    Ok(())
}

/// Emails every active owner that a member role holding sensitive
/// permissions was given to someone (`account`, named by its person
/// profile's display name, never its address), in the change's
/// transaction as keyed mail jobs: a new holder of such a role reaches
/// members' private data as a new grant would.
pub async fn tell_owners_sensitive_holder_in(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    account: Id,
    role: &str,
    permissions: &[&str],
) -> Result<()> {
    let name = sqlx::query_scalar!(
        r#"SELECT display_name FROM profiles
           WHERE account_id = $1 AND kind = 'person' ORDER BY id LIMIT 1"#,
        account.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or_else(|| account.to_string());
    let owners = sqlx::query!(
        r#"SELECT a.email::text AS "email!", a.locale FROM accounts a
           WHERE a.status = 'active'
             AND a.id IN (SELECT account_id FROM account_studio_roles
                          WHERE role = $1 AND (expires_at IS NULL OR expires_at > now()))
           ORDER BY a.id"#,
        OWNER,
    )
    .fetch_all(&mut *conn)
    .await?;
    let args = BTreeMap::from([
        ("role".to_owned(), role.to_owned()),
        ("permissions".to_owned(), permissions.join(", ")),
        ("name".to_owned(), name),
    ]);
    for to in owners {
        una_mail::SendEmail {
            to: to.email,
            locale: to.locale,
            template: "acl.email.sensitive_holder".into(),
            args: args.clone(),
            ..Default::default()
        }
        .queue(conn, ids)
        .await
        .map_err(Error::Internal)?;
    }
    Ok(())
}

/// Records a change of the owners made outside the admin API, which
/// audits its own, in Studio's audit log (`admin_audit`) in the change's
/// transaction: an owner deleting their account (`by` is the account), or
/// an import (`by` empty, `details` saying `"by": "import"`). `action` is
/// the admin API's (`studio_role.grant`, `studio_role.revoke`), `details`
/// say why.
pub async fn audit_owner_change_in(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    by: Option<Id>,
    account: Id,
    action: &str,
    details: serde_json::Value,
) -> Result<()> {
    crate::audit::Record {
        action,
        target: account.to_string(),
        details,
        account: by,
        subject: crate::audit::Subject::account(account),
        ..crate::audit::Record::default()
    }
    .write_in(conn, ids)
    .await?;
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
