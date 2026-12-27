//! What a deleted profile was notified of, and how it asked to be: only it
//! read them. Notifications it caused stay with those who got them.

use std::time::Duration;

use una_core::Id;
use una_kernel::AppState;

/// Notifications deleted per statement.
const BATCH: i64 = 1000;

pub(crate) async fn forget_profile(state: &AppState, profile: Id) -> anyhow::Result<()> {
    // Waits for the notifications and choices being written now, whose
    // reference to the profile locks it: those that began before it was
    // deleted would be left behind, and later ones aren't written.
    sqlx::query!(
        "SELECT 1 AS one FROM profiles WHERE id = $1 FOR UPDATE",
        profile.get(),
    )
    .fetch_optional(state.db().rw())
    .await?;
    sqlx::query!(
        "DELETE FROM notification_prefs WHERE profile_id = $1",
        profile.get(),
    )
    .execute(state.db().rw())
    .await?;
    una_kernel::jobs::in_batches(BATCH as u64, Duration::MAX, || async {
        let done = sqlx::query!(
            "DELETE FROM notifications WHERE id IN (
                 SELECT id FROM notifications WHERE recipient_id = $1 LIMIT $2)",
            profile.get(),
            BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    Ok(())
}
