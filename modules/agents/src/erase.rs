//! What agents keep of an account once it is deleted
//! (`identity.account_deleted`): nothing it said. Its chats go, with their
//! messages and the logs of their runs, and what no one has decided of what
//! an agent asked in them.
//!
//! A decision stays: who approved or refused which tool, with what input, is
//! staff's record, as the audit log's (docs/access-model.md). Its run stays
//! with it, emptied of what the person said and what they were answered.

use chrono::Duration;
use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::{AppState, Enqueue, Job};

/// Chats erased per transaction, each of at most `max_turns` turns.
const BATCH: i64 = 50;
/// How long to wait for an approved tool that is still running, which writes
/// its answer on the run when it ends. `agents.settle_approvals` ends one
/// that never does.
const TOOL_WAIT: Duration = Duration::minutes(5);

pub(crate) async fn queue(state: &AppState, account: Id) -> Result<()> {
    EraseAccount {
        account_id: account,
        waited: 0,
    }
    .queue(state, None)
    .await
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct EraseAccount {
    account_id: Id,
    /// How many times it has waited for a tool: each wait is queued under a
    /// key of its own, so a run delivered twice waits once.
    #[serde(default)]
    waited: u32,
}

impl EraseAccount {
    async fn queue(self, state: &AppState, wait: Option<Duration>) -> Result<()> {
        let mut job = Enqueue::new(&self)?.unique_key(format!(
            "{}:{}:{}",
            Self::KIND,
            self.account_id,
            self.waited
        ));
        if let Some(wait) = wait {
            job = job.run_at(state.clock().database_now() + wait);
        }
        let mut tx = state.db().rw().begin().await?;
        job.send(&mut tx, state.ids()).await?;
        tx.commit().await?;
        Ok(())
    }
}

impl Job for EraseAccount {
    const KIND: &'static str = "agents.erase_account";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let mut after = 0;
        while let Some(last) = erase_threads(&state, self.account_id, after).await? {
            after = last;
        }
        // The chats that are left wait for a tool that is running.
        let waiting = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM agents a JOIN agent_threads t ON t.agent_id = a.id
                              WHERE t.account_id = $1) AS "waiting!""#,
            self.account_id.get(),
        )
        .fetch_one(state.db().rw())
        .await?;
        if waiting {
            let next = Self {
                waited: self.waited + 1,
                ..self
            };
            next.queue(&state, Some(TOOL_WAIT)).await?;
        }
        Ok(())
    }
}

/// Erases a batch of the account's chats past `after`; the last it handled,
/// or `None` when there were none.
async fn erase_threads(state: &AppState, account: Id, after: i64) -> sqlx::Result<Option<i64>> {
    let mut tx = state.db().rw().begin().await?;
    let threads = sqlx::query_scalar!(
        "SELECT t.id FROM agents a JOIN agent_threads t ON t.agent_id = a.id
         WHERE t.account_id = $1 AND t.id > $2 ORDER BY t.id LIMIT $3 FOR UPDATE OF t",
        account.get(),
        after,
        BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    let Some(last) = threads.last().copied() else {
        return Ok(None);
    };
    sqlx::query!(
        "DELETE FROM agent_messages WHERE thread_id = ANY($1)",
        &threads
    )
    .execute(&mut *tx)
    .await?;
    // One being decided right now is waited for, and seen as decided below.
    sqlx::query!(
        "DELETE FROM agent_approvals WHERE status = 'pending'
         AND run_id IN (SELECT id FROM agent_runs WHERE thread_id = ANY($1))",
        &threads,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM agent_runs r WHERE thread_id = ANY($1)
         AND NOT EXISTS (SELECT 1 FROM agent_approvals WHERE run_id = r.id)",
        &threads,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE agent_runs r SET input = '', output = '', tool_calls = '[]', error = NULL
         WHERE thread_id = ANY($1)
         AND NOT EXISTS (SELECT 1 FROM agent_approvals WHERE run_id = r.id AND status = 'running')",
        &threads,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM agent_threads t WHERE id = ANY($1)
         AND NOT EXISTS (SELECT 1 FROM agent_runs r JOIN agent_approvals ap ON ap.run_id = r.id
                         WHERE r.thread_id = t.id AND ap.status = 'running')",
        &threads,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(last))
}
