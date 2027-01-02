//! Deleting accounts and profiles: what an account loses, however it goes
//! ([`erase_accounts_in`]), and what other modules say before a profile is
//! deleted (`DELETE /profiles/{id}`): the groups module refuses while the
//! profile owns groups, which would be left with no owner. Identity asks
//! each in the order they were installed, in the deletion's transaction,
//! after its own checks.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_core::{Id, Result};
use una_kernel::AppState;

use crate::events::ProfileDeleted;
use crate::fields::ProfileFields;

/// Deletes accounts for good, in the caller's transaction: `POST
/// /me/delete`'s one, and those a full import no longer finds in UNA. Each
/// loses its email, password, second factor and sessions; its profiles but
/// groups are hidden, lose what they said about the person and are
/// published as gone ([`ProfileDeleted`]), so the other modules erase the
/// rest, and what they wrote too with `delete_content`.
///
/// Who may go is the caller's to decide first: the site's last admin and
/// last owner stay. One deleted before is left as it is. After the commit
/// the caller calls [`crate::forget_sessions`] for each.
pub async fn erase_accounts_in(
    conn: &mut PgConnection,
    state: &AppState,
    accounts: &[Id],
    delete_content: bool,
) -> Result<()> {
    let accounts: Vec<i64> = accounts.iter().map(|id| id.get()).collect();
    // Marking one deleted also drops its links to sign-in providers and the
    // answers kept under its writes' `Idempotency-Key`s (triggers, so every
    // path that deletes an account does).
    let ids = sqlx::query_scalar!(
        "UPDATE accounts SET status = 'deleted', password_hash = NULL, email_verified_at = NULL,
             email = ('deleted-' || id || '@deleted.invalid')::citext,
             pending_email = NULL, pending_email_until = NULL, updated_at = now()
         WHERE id = ANY($1) AND status <> 'deleted'
         RETURNING id",
        &accounts,
    )
    .fetch_all(&mut *conn)
    .await?;
    // After the accounts' rows, as a reset or a confirmation locks its
    // token (`service::lock_account`).
    sqlx::query!(
        "UPDATE auth_tokens SET used_at = now() WHERE account_id = ANY($1) AND used_at IS NULL",
        &accounts,
    )
    .execute(&mut *conn)
    .await?;
    // A group outlives the account that created it; its owner is a member.
    let suspended = sqlx::query_scalar!(
        r#"UPDATE profiles SET status = 'suspended', updated_at = now()
           WHERE account_id = ANY($1) AND kind <> 'group' AND status <> 'deleted'
           RETURNING id AS "id: Id""#,
        &ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    // What the profiles said about the person goes with the account, and
    // the unique values they held are free for others.
    state
        .ext::<ProfileFields>()
        .forget(&mut *conn, &suspended)
        .await?;
    // Other modules hear of each profile that goes: its ties go, what it
    // marked goes, and what it wrote when asked to; also for profiles
    // deleted before, which were the account's too.
    let profiles = sqlx::query!(
        r#"SELECT id AS "id: Id", account_id AS "account: Id" FROM profiles
           WHERE account_id = ANY($1) AND kind <> 'group' ORDER BY id"#,
        &ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    for profile in profiles {
        una_kernel::publish(
            &mut *conn,
            state.ids(),
            &ProfileDeleted {
                profile_id: profile.id,
                account_id: profile.account,
                delete_content,
                account_deleted: true,
            },
        )
        .await?;
    }
    sqlx::query!(
        "DELETE FROM totp_credentials WHERE account_id = ANY($1)",
        &ids
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM recovery_codes WHERE account_id = ANY($1)",
        &ids
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE account_id = ANY($1) AND revoked_at IS NULL",
        &ids,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Something a profile holds that keeps it from being deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holding {
    /// The problem's `code` (`owns_groups`), a `409`: declared in the
    /// problem codes as any other.
    pub code: &'static str,
    /// How many it holds, which the problem's `detail` says.
    pub count: i64,
}

pub trait ProfileDeletionCheck: Send + Sync + 'static {
    /// What `profile` holds that must be handed over first; `None` when
    /// nothing. Runs in the deletion's transaction, which holds the
    /// account's row.
    fn holds<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        profile: Id,
    ) -> BoxFuture<'a, Result<Option<Holding>>>;
}

/// The checks modules install (in `Registrar::install`).
#[derive(Default)]
pub struct ProfileDeletionChecks(RwLock<Vec<Arc<dyn ProfileDeletionCheck>>>);

impl ProfileDeletionChecks {
    pub fn install(&self, check: Arc<dyn ProfileDeletionCheck>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(check);
    }

    /// The first holding a check finds.
    pub(crate) async fn holding(
        &self,
        state: &AppState,
        conn: &mut PgConnection,
        profile: Id,
    ) -> Result<Option<Holding>> {
        let all = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        for check in all {
            if let Some(held) = check.holds(state, conn, profile).await? {
                return Ok(Some(held));
            }
        }
        Ok(None)
    }
}
