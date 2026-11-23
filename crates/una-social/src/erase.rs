//! Erasing what a profile wrote when its owner deletes it, or its account,
//! and asks for its content to go too (`delete_content` on
//! `identity.profile_deleted`).
//!
//! Its items go first: marked deleted at once, then deleted for good with
//! what hangs on them (the comments on them, their reactions, their
//! activities), as a group's content goes when the group is deleted, once
//! no module holds them ([`ErasureHold`]: an event's talk goes first, a
//! batch at a time). Then its comments on others' items: one no one answered is
//! deleted; one with replies under it stays as a placeholder with no words
//! and no author (`erased_at`), so the thread keeps its shape. Counters and
//! the item's module (a discussion's last reply) follow as when a comment
//! is deleted. Rows that leave tell clients through the triggers every
//! deletion fires. Each run does a batch at a time for a while and queues
//! the rest; run again, it finds nothing more to do.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::{AppState, Enqueue, Job};

use crate::{CommentChange, CommentRegistry};

/// Items deleted per statement.
const ITEM_BATCH: i64 = 200;
/// Comments read per query, each then erased in its own transaction.
const COMMENT_BATCH: i64 = 100;
/// How long a run goes on before it queues the rest.
const BUDGET: Duration = Duration::from_secs(60);

/// Queues the erasure of what `profile` wrote, once however many times it's
/// asked while one is queued or running.
pub(crate) async fn queue(state: &AppState, profile: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&EraseProfile {
        profile_id: profile,
        after: None,
        waited: 0,
    })?
    .unique_key(format!("{}:{profile}", EraseProfile::KIND))
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}

/// What another module keeps of an item, which it lets go of before the
/// item is deleted for good: an event's talk, which the messages module
/// deletes a batch at a time rather than in the item's one statement.
pub trait ErasureHold: Send + Sync + 'static {
    /// Those of `items` (all deleted already, `state` `deleted`) it still
    /// holds, having started to let go of them. They're deleted on a later
    /// run; the rest now.
    fn held<'a>(&'a self, state: &'a AppState, items: &'a [Id]) -> BoxFuture<'a, Result<Vec<Id>>>;
}

/// The holds modules install (in `Registrar::install`).
#[derive(Default)]
pub struct ErasureHolds(RwLock<Vec<Arc<dyn ErasureHold>>>);

impl ErasureHolds {
    pub fn install(&self, hold: Arc<dyn ErasureHold>) {
        self.0.write().unwrap_or_else(|e| e.into_inner()).push(hold);
    }

    async fn held(&self, state: &AppState, items: &[Id]) -> Result<HashSet<Id>> {
        let all = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        let mut held = HashSet::new();
        for hold in all {
            held.extend(hold.held(state, items).await?);
        }
        Ok(held)
    }
}

/// How long a run waits for what holds items before it looks again.
const HOLD_WAIT: chrono::Duration = chrono::Duration::minutes(1);

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct EraseProfile {
    pub(crate) profile_id: Id,
    /// The last comment handled, where the next run goes on from (they
    /// are handled newest first).
    #[serde(default)]
    pub(crate) after: Option<i64>,
    /// How many times it has waited for what holds its items: each wait
    /// queues the next under a key of its own, so a run delivered twice
    /// waits once.
    #[serde(default)]
    pub(crate) waited: u32,
}

impl Job for EraseProfile {
    const KIND: &'static str = "social.erase_profile";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let started = Instant::now();
        let author = self.profile_id.get();
        // Gone for everyone at once, as an item its author deletes.
        una_kernel::jobs::in_batches(ITEM_BATCH as u64, BUDGET, || async {
            let done = sqlx::query!(
                "UPDATE content SET state = 'deleted', updated_at = now() WHERE id IN (
                     SELECT id FROM content
                     WHERE author_id = $1 AND kind <> 'comment' AND state <> 'deleted' LIMIT $2)",
                author,
                ITEM_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        // Then deleted for good, but for what another module still holds.
        let holds = state.ext::<ErasureHolds>();
        let mut held = false;
        let mut after_item = 0_i64;
        loop {
            let items = sqlx::query_scalar!(
                r#"SELECT id AS "id: Id" FROM content
                   WHERE author_id = $1 AND kind <> 'comment' AND id > $2
                   ORDER BY id LIMIT $3"#,
                author,
                after_item,
                ITEM_BATCH,
            )
            .fetch_all(state.db().rw())
            .await?;
            let kept = holds.held(&state, &items).await?;
            held |= !kept.is_empty();
            let doomed: Vec<i64> = items
                .iter()
                .filter(|id| !kept.contains(id))
                .map(|id| id.get())
                .collect();
            sqlx::query!("DELETE FROM content WHERE id = ANY($1)", &doomed)
                .execute(state.db().rw())
                .await?;
            match items.last() {
                Some(last) if items.len() as i64 == ITEM_BATCH => after_item = last.get(),
                _ => break,
            }
            if started.elapsed() >= BUDGET {
                return Ok(again(&state, self).await?);
            }
        }
        // Newest first, so the profile's own replies go before the
        // comments they answer, which then have none left.
        let mut after = self.after.unwrap_or(i64::MAX);
        loop {
            let comments = sqlx::query_scalar!(
                r#"SELECT cm.id FROM comments cm JOIN content c ON c.id = cm.id
                   WHERE c.author_id = $1 AND c.kind = 'comment' AND cm.erased_at IS NULL AND cm.id < $2
                   ORDER BY cm.id DESC LIMIT $3"#,
                author,
                after,
                COMMENT_BATCH,
            )
            .fetch_all(state.db().rw())
            .await?;
            for id in &comments {
                erase_comment(&state, Id::from_raw(*id)).await?;
                after = *id;
            }
            if (comments.len() as i64) < COMMENT_BATCH {
                break;
            }
            if started.elapsed() >= BUDGET {
                return Ok(again(
                    &state,
                    Self {
                        after: Some(after),
                        ..self
                    },
                )
                .await?);
            }
        }
        if held {
            // What's held goes on a later run, once it's let go.
            let next = Self {
                after: None,
                waited: self.waited + 1,
                ..self
            };
            let mut tx = state.db().rw().begin().await?;
            Enqueue::new(&next)?
                .run_at(chrono::Utc::now() + HOLD_WAIT)
                .unique_key(format!(
                    "{}:{}:{}",
                    Self::KIND,
                    self.profile_id,
                    next.waited
                ))
                .send(&mut tx, state.ids())
                .await?;
            tx.commit().await?;
        }
        Ok(())
    }
}

/// Queues the rest of a run that ran out of time.
async fn again(state: &AppState, job: EraseProfile) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&job)?.send(&mut tx, state.ids()).await?;
    tx.commit().await?;
    Ok(())
}

/// Erases one comment: deleted when nothing answers it, a placeholder
/// otherwise. Under the comment's lock, which a reply being written takes
/// too, so a reply can't land under a comment being deleted.
async fn erase_comment(state: &AppState, id: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"SELECT cm.target_id AS "target_id: Id", cm.parent_id AS "parent_id: Id",
                  c.author_id AS "author_id: Id", c.state::text <> 'deleted' AS "counted!",
                  cm.erased_at IS NOT NULL AS "erased!", t.kind AS target_kind
           FROM comments cm JOIN content c ON c.id = cm.id JOIN content t ON t.id = cm.target_id
           WHERE cm.id = $1
           FOR UPDATE OF cm"#,
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row.filter(|r| !r.erased) else {
        return Ok(());
    };
    // Read after the lock: a reply that took it first is seen.
    let answered = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM comments WHERE parent_id = $1) AS "answered!""#,
        id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if answered {
        sqlx::query!(
            "UPDATE comments SET body = '', erased_at = now() WHERE id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
        // Whom, what and where its words named go with them.
        crate::tags::index_imported_text(&mut tx, state, id, "").await?;
        sqlx::query!("DELETE FROM content_links WHERE content_id = $1", id.get())
            .execute(&mut *tx)
            .await?;
    } else {
        if row.counted {
            // As a deleted comment leaves the counts: first marked
            // deleted, so the item's module finds what comes before it.
            una_content::set_state(&mut tx, id, una_content::ContentState::Deleted).await?;
            if let Some(parent) = row.parent_id {
                sqlx::query!(
                    "UPDATE comments SET replies = GREATEST(replies - 1, 0) WHERE id = $1",
                    parent.get()
                )
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query!(
                "UPDATE content_stats SET comments = GREATEST(comments - 1, 0) WHERE content_id = $1",
                row.target_id.get()
            )
            .execute(&mut *tx)
            .await?;
            if let Some(hooks) = state.ext::<CommentRegistry>().hooks(&row.target_kind) {
                let change = CommentChange {
                    comment_id: id,
                    target_id: row.target_id,
                    parent_id: row.parent_id,
                    author_id: row.author_id,
                };
                hooks.deleted(state, &mut tx, change).await?;
            }
        }
        sqlx::query!("DELETE FROM content WHERE id = $1", id.get())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
