//! What invitations keep of someone who is gone: no address and no request.
//! The rows stay, so links already sent go on letting people in and an
//! inviter still sees that theirs was used. What names a deleted account's
//! own address goes with it (`invites_forget_address`, a trigger), while the
//! address is still known.

use std::time::Duration;

use una_core::Id;
use una_kernel::AppState;

/// Invitations changed per statement.
const BATCH: i64 = 500;

/// Takes the addresses off the invitations a profile that is gone sent:
/// they were kept to show it whom it asked.
pub(crate) async fn forget_sent(state: &AppState, inviter: Id) -> anyhow::Result<()> {
    una_kernel::jobs::in_batches(BATCH as u64, Duration::MAX, || async {
        let done = sqlx::query!(
            "UPDATE invites SET email = NULL WHERE id IN (
                 SELECT id FROM invites WHERE inviter_id = $1 AND email IS NOT NULL LIMIT $2)",
            inviter.get(),
            BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    Ok(())
}

/// The invitation a deleted account joined by, and the request that asked
/// for it: under another address than the account's, perhaps.
pub(crate) async fn forget_joined(state: &AppState, account: Id) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "DELETE FROM invite_requests
         WHERE invite_id IN (SELECT id FROM invites WHERE joined_account_id = $1)",
        account.get(),
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE invites SET email = NULL WHERE joined_account_id = $1 AND email IS NOT NULL",
        account.get(),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
