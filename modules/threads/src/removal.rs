//! What a deleted group leaves here: its channels and everything in them,
//! removed a batch at a time while the group's own removal waits
//! (`una_groups::Dependent`). The keys would otherwise take the places in
//! one statement and leave the messages, which nothing in the group names,
//! behind with no way to them.

use std::time::Duration;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::{AppState, Enqueue, Job};

use crate::follows;

/// Messages removed per statement.
const BATCH: i64 = 1_000;
/// How long each part of one run goes on. What is left goes with the next
/// run, which the group's removal queues while it waits.
const BUDGET: Duration = Duration::from_mins(1);

/// Queues the removal of what `context` has here, unless it is queued.
pub(crate) async fn queue(state: &AppState, context: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&DeleteContext {
        context_id: context,
    })?
    .unique_key(format!("{}:{context}", DeleteContext::KIND))
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) struct ChannelsOfGroups;

impl una_groups::Dependent for ChannelsOfGroups {
    fn release<'a>(&'a self, state: &'a AppState, group: Id) -> BoxFuture<'a, Result<()>> {
        Box::pin(queue(state, group))
    }

    fn holds<'a>(&'a self, state: &'a AppState, group: Id) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM thread_channels WHERE context_id = $1) AS "holds!""#,
                group.get(),
            )
            .fetch_one(state.db().rw())
            .await?)
        })
    }
}

/// Removes the channels of a deleted group: the messages, who followed
/// them, then their places, then the channels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct DeleteContext {
    pub(crate) context_id: Id,
}

impl Job for DeleteContext {
    const KIND: &'static str = "threads.delete_context";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let context = self.context_id.get();
        let doomed = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM profiles WHERE id = $1 AND status = 'deleted') AS "doomed!""#,
            context,
        )
        .fetch_one(state.db().rw())
        .await?;
        if !doomed {
            return Ok(());
        }
        una_kernel::jobs::in_batches(BATCH as u64, BUDGET, || delete_messages(&state, context))
            .await?;
        // Before what they follow, which would take all of them at once.
        una_kernel::jobs::in_batches(BATCH as u64, BUDGET, || {
            follows::delete_in(&state, context, BATCH)
        })
        .await?;
        // Newest first, so that what a place takes with it (`parent_id`) has
        // gone before.
        una_kernel::jobs::in_batches(BATCH as u64, BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM thread_messages WHERE id IN (
                     SELECT m.id FROM thread_messages m JOIN thread_channels ch ON ch.id = m.channel_id
                     WHERE ch.context_id = $1 AND m.content_id IS NULL ORDER BY m.id DESC LIMIT $2)",
                context,
                BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        delete_channels(&state, context).await
    }
}

/// One batch of messages, locked in the order everything else locks items.
async fn delete_messages(state: &AppState, context: i64) -> sqlx::Result<u64> {
    let picked = sqlx::query_scalar!(
        r#"WITH picked AS MATERIALIZED (
               SELECT m.content_id AS id FROM thread_messages m JOIN thread_channels ch ON ch.id = m.channel_id
               WHERE ch.context_id = $1 AND m.content_id IS NOT NULL ORDER BY m.id DESC LIMIT $2
           ), held AS MATERIALIZED (
               SELECT id FROM content WHERE id IN (SELECT id FROM picked) ORDER BY id FOR UPDATE
           ), gone AS (
               DELETE FROM content WHERE id IN (SELECT id FROM held)
           )
           SELECT count(*) AS "n!" FROM picked"#,
        context,
        BATCH,
    )
    .fetch_one(state.db().rw())
    .await?;
    Ok(picked as u64)
}

/// The channels, once nothing is left in them. Posting holds its channel's
/// row until it commits, so a message written a moment ago is found here,
/// and the channel waits for the next run.
async fn delete_channels(state: &AppState, context: i64) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "SELECT id FROM thread_channels WHERE context_id = $1 ORDER BY id FOR UPDATE",
        context,
    )
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM thread_channels ch WHERE ch.context_id = $1
           AND NOT EXISTS (SELECT 1 FROM thread_messages m WHERE m.channel_id = ch.id)",
        context,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
