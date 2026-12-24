//! Which discussions a deleted profile followed and had read: only it was
//! shown them.

use std::time::Duration;

use una_core::Id;
use una_kernel::AppState;

/// Rows deleted per statement.
const BATCH: i64 = 1000;

pub(crate) async fn forget_profile(state: &AppState, profile: Id) -> anyhow::Result<()> {
    una_kernel::jobs::in_batches(BATCH as u64, Duration::MAX, || async {
        let done = sqlx::query!(
            "DELETE FROM discussion_subscriptions WHERE profile_id = $1 AND discussion_id IN (
                 SELECT discussion_id FROM discussion_subscriptions WHERE profile_id = $1 LIMIT $2)",
            profile.get(),
            BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    una_kernel::jobs::in_batches(BATCH as u64, Duration::MAX, || async {
        let done = sqlx::query!(
            "DELETE FROM discussion_reads WHERE profile_id = $1 AND discussion_id IN (
                 SELECT discussion_id FROM discussion_reads WHERE profile_id = $1 LIMIT $2)",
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
