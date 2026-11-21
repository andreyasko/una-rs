//! Indexing the words of messages that were there before message search.
//!
//! A trigger on `messages` keeps `message_search` current for every message
//! written since its migration (`migrations/*_messages_search.sql`), which
//! also noted the newest message there was then. This job indexes the ones
//! before it, oldest first, a batch at a time: a batch is one statement,
//! and a run stops after [`RUN_ROWS`] messages or [`RUN_BUDGET`], whichever
//! comes first, and queues the next run. Once every message up to that
//! point is indexed it removes its note and does nothing more.
//!
//! The cron entry starts it, and starts it again should a run die. Runs
//! take turns on two unique keys, so there is one chain of runs, whatever
//! the cron and a run delivered twice queue meanwhile. A batch locks the
//! note, so two runs at once take batches in turn, and a message already
//! indexed (by the trigger, or a run before) is left as it is: what the
//! trigger wrote is the message as it is now.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_kernel::{AppState, Enqueue, Job};

/// Messages indexed in one statement.
const BATCH: i64 = 1_000;
/// Messages one run indexes at most before it hands over to the next.
pub const RUN_ROWS: i64 = 10_000;
/// How long one run goes on at most.
const RUN_BUDGET: Duration = Duration::from_secs(20);

/// Indexes the messages written before search came, then stops.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct IndexSearch {
    /// Which of the two keys a run queued by a run holds: 1 or 2. The
    /// cron's runs have 0.
    #[serde(default)]
    leg: u8,
}

impl Job for IndexSearch {
    const KIND: &'static str = "messages.index_search";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let indexed = AtomicI64::new(0);
        una_kernel::jobs::in_batches(BATCH as u64, RUN_BUDGET, || {
            let state = &state;
            let indexed = &indexed;
            async move {
                // `RUN_ROWS` is a whole number of batches: a run that has
                // read them ends, as one that reads a short batch does.
                if indexed.load(Ordering::Relaxed) >= RUN_ROWS {
                    return Ok(0);
                }
                let read = sqlx::query_scalar!(
                    r#"WITH note AS (
                           SELECT after, until FROM message_search_backfill FOR UPDATE
                       ), batch AS (
                           SELECT m.id, m.conversation_id, m.body_text, m.deleted_at
                           FROM note JOIN messages m ON m.id > note.after AND m.id <= note.until
                           ORDER BY m.id LIMIT $1
                       ), written AS (
                           INSERT INTO message_search (message_id, conversation_id, document)
                           SELECT id, conversation_id, to_tsvector('simple', body_text) FROM batch
                           WHERE deleted_at IS NULL AND body_text <> ''
                           ON CONFLICT (message_id) DO NOTHING
                       ), moved AS (
                           UPDATE message_search_backfill SET after = (SELECT max(id) FROM batch)
                           WHERE EXISTS (SELECT 1 FROM batch)
                       )
                       SELECT count(*) AS "n!" FROM batch"#,
                    BATCH,
                )
                .fetch_one(state.db().rw())
                .await?;
                indexed.fetch_add(read, Ordering::Relaxed);
                Ok(read as u64)
            }
        })
        .await?;
        let mut tx = state.db().rw().begin().await?;
        // Done: nothing up to the note's message is left.
        let done = sqlx::query!(
            "DELETE FROM message_search_backfill b
             WHERE NOT EXISTS (SELECT 1 FROM messages m WHERE m.id > b.after AND m.id <= b.until)",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0;
        let still = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM message_search_backfill) AS "still!""#
        )
        .fetch_one(&mut *tx)
        .await?;
        if !done && still {
            let leg = if self.leg == 1 { 2 } else { 1 };
            Enqueue::new(&IndexSearch { leg })?
                .unique_key(format!("{}:{leg}", Self::KIND))
                .send(&mut tx, state.ids())
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
