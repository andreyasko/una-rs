//! What is done for workspaces in the background: adding up what they used,
//! and deleting invitations that are long over.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_kernel::jobs::in_batches;
use una_kernel::{AppState, Job};

const BUDGET: Duration = Duration::from_mins(1);

/// Adds what was counted since (`workspace_usage_pending`) to the days'
/// totals. A row is added in the statement that deletes it, so each counts
/// once however often this runs.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CountUsage;

impl Job for CountUsage {
    const KIND: &'static str = "workspaces.count_usage";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        const BATCH: i64 = 10_000;
        in_batches(BATCH as u64, BUDGET, || async {
            sqlx::query_scalar!(
                r#"WITH taken AS (
                       DELETE FROM workspace_usage_pending WHERE id IN (
                           SELECT id FROM workspace_usage_pending ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED)
                       RETURNING workspace_id, (at AT TIME ZONE 'UTC')::date AS day, metric, amount
                   ), added AS (
                       INSERT INTO workspace_usage (workspace_id, day, metric, amount)
                       SELECT workspace_id, day, metric, sum(amount) FROM taken
                       GROUP BY workspace_id, day, metric ORDER BY workspace_id, day, metric
                       ON CONFLICT (workspace_id, day, metric)
                           DO UPDATE SET amount = workspace_usage.amount + EXCLUDED.amount
                   )
                   SELECT count(*) AS "n!" FROM taken"#,
                BATCH,
            )
            .fetch_one(state.db().rw())
            .await
            .map(|n| n as u64)
        })
        .await?;
        Ok(())
    }
}

/// Deletes invitations, with the addresses in them, 90 days after they ran
/// out, taken or not.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PruneInvitations;

impl Job for PruneInvitations {
    const KIND: &'static str = "workspaces.prune_invitations";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        const BATCH: i64 = 1_000;
        in_batches(BATCH as u64, BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM workspace_invitations WHERE id IN (
                     SELECT id FROM workspace_invitations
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
