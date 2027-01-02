//! Invitations and requests that are over, with the addresses and words in
//! them, are deleted after a while. A request that waits for staff stays.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_kernel::jobs::in_batches;
use una_kernel::{AppState, Job};

/// Rows deleted per statement.
const BATCH: i64 = 1_000;
const BUDGET: Duration = Duration::from_mins(1);

/// Deletes requests 90 days after staff decided them, and invitations 90
/// days after their links ran out, used or not. The request that led to an
/// invitation is decided before that, so it never outlives it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PruneInvites;

impl Job for PruneInvites {
    const KIND: &'static str = "invites.prune";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        in_batches(BATCH as u64, BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM invite_requests WHERE id IN (
                     SELECT id FROM invite_requests
                     WHERE status <> 'pending'
                       AND COALESCE(handled_at, created_at) < now() - interval '90 days' LIMIT $1)",
                BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        in_batches(BATCH as u64, BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM invites WHERE id IN (
                     SELECT id FROM invites
                     WHERE expires_at < now() - interval '90 days' LIMIT $1)",
                BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}
