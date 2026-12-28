//! Erasing what a profile marked and wrote once it's gone
//! (`identity.profile_deleted`).
//!
//! What it marked goes first, with its account always and alone with
//! what it wrote: its reactions, votes, poll votes and favorites, each
//! counter they added to taken down in the same transaction, as taking one
//! back does. With what it wrote (`delete_content`), its items go next: marked deleted at once, then deleted for good with
//! what hangs on them (the comments on them, their reactions, their
//! activities), as a group's content goes when the group is deleted, once
//! no module holds them ([`ErasureHold`]: an event's talk goes first, a
//! batch at a time, and so do the comments on them). Then its comments on others' items: one no one answered is
//! deleted; one with replies under it stays as a placeholder with no words
//! and no author (`erased_at`), so the thread keeps its shape, until its
//! last reply goes too ([`comments::lock_up`]). An
//! erased item's uploads expire (a trigger on `media`) and
//! `media.prune_uploads` deletes them with their files. Counters and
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

use crate::comments;
use crate::interactions::lock_counters;

/// Items deleted per statement.
pub(crate) const ITEM_BATCH: i64 = 200;
/// Comments on those items deleted per statement, before the items.
const ITEM_COMMENT_BATCH: i64 = 1_000;
/// Comments read per query, each then erased in its own transaction.
const COMMENT_BATCH: i64 = 100;
/// How long a run goes on before it queues the rest.
pub(crate) const BUDGET: Duration = Duration::from_mins(1);

/// Queues the erasure of what `profile` marked, and of what it wrote too
/// with `content`, once however many times it's asked while one is queued
/// or running.
pub(crate) async fn queue(state: &AppState, profile: Id, content: bool) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&EraseProfile {
        profile_id: profile,
        content,
        after: None,
        waited: 0,
    })?
    .unique_key(format!("{}:{profile}:{content}", EraseProfile::KIND))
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

    /// Those of `items`, their time as deleted items over
    /// ([`crate::erase_deleted`]), that stay for something inside them that
    /// would go along: an album for a photo that isn't deleted, or that is
    /// among `reported`, the items with an open report.
    fn stays_for_parts<'a>(
        &'a self,
        _state: &'a AppState,
        _items: &'a [Id],
        _reported: &'a [Id],
    ) -> BoxFuture<'a, Result<Vec<Id>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// The holds modules install (in `Registrar::install`).
#[derive(Default)]
pub struct ErasureHolds(RwLock<Vec<Arc<dyn ErasureHold>>>);

impl ErasureHolds {
    pub fn install(&self, hold: Arc<dyn ErasureHold>) {
        self.0.write().unwrap_or_else(|e| e.into_inner()).push(hold);
    }

    fn all(&self) -> Vec<Arc<dyn ErasureHold>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) async fn held(&self, state: &AppState, items: &[Id]) -> Result<HashSet<Id>> {
        let mut held = HashSet::new();
        for hold in self.all() {
            held.extend(hold.held(state, items).await?);
        }
        Ok(held)
    }

    pub(crate) async fn stay_for_parts(
        &self,
        state: &AppState,
        items: &[Id],
        reported: &[Id],
    ) -> Result<HashSet<Id>> {
        let mut stay = HashSet::new();
        for hold in self.all() {
            stay.extend(hold.stays_for_parts(state, items, reported).await?);
        }
        Ok(stay)
    }
}

/// How long a run waits for what holds items before it looks again.
const HOLD_WAIT: chrono::Duration = chrono::Duration::minutes(1);

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct EraseProfile {
    pub(crate) profile_id: Id,
    /// What it wrote goes too, not only what it marked.
    #[serde(default = "yes")]
    pub(crate) content: bool,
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
        if !erase_marks(&state, author, started).await? {
            return Ok(again(&state, self).await?);
        }
        if !self.content {
            return Ok(());
        }
        hide_items(&state, author).await?;
        let Some(held) = delete_items(&state, author, started).await? else {
            return Ok(again(&state, self).await?);
        };
        if let Some(after) = erase_comments(&state, author, self.after, started).await? {
            return Ok(again(
                &state,
                Self {
                    after: Some(after),
                    ..self
                },
            )
            .await?);
        }
        if held {
            self.wait_for_holds(&state).await?;
        }
        Ok(())
    }
}

/// Gone for everyone at once, as an item its author deletes. Albums in
/// statements of their own before the rest: whatever changes a photo locks
/// its album first (`una_files`' `hold_album`), and what changes a whole
/// album writes its document before its photos, which a photo's change
/// writes after the photo.
async fn hide_items(state: &AppState, author: i64) -> anyhow::Result<()> {
    for albums in [true, false] {
        una_kernel::jobs::in_batches(ITEM_BATCH as u64, BUDGET, || async {
            sqlx::query_scalar!(
                r#"WITH picked AS MATERIALIZED (
                       SELECT id FROM content
                       WHERE author_id = $1 AND kind <> 'comment' AND (kind = 'album') = $3
                         AND state <> 'deleted'
                       LIMIT $2
                   ), held AS MATERIALIZED (
                       SELECT id FROM content WHERE id IN (SELECT id FROM picked)
                       ORDER BY id FOR NO KEY UPDATE
                   ), hidden AS (
                       UPDATE content SET state = 'deleted', updated_at = now()
                       WHERE id IN (SELECT id FROM held)
                   )
                   SELECT count(*) AS "n!" FROM picked"#,
                author,
                ITEM_BATCH,
                albums,
            )
            .fetch_one(state.db().rw())
            .await
            .map(|n| n as u64)
        })
        .await?;
    }
    Ok(())
}

/// Deletes the profile's items for good, but for what another module still
/// holds. Answers whether any is held, or `None` when the run's time ran out.
async fn delete_items(
    state: &AppState,
    author: i64,
    started: Instant,
) -> anyhow::Result<Option<bool>> {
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
        let kept = holds.held(state, &items).await?;
        held |= !kept.is_empty();
        let doomed: Vec<i64> = items
            .iter()
            .filter(|id| !kept.contains(id))
            .map(|id| id.get())
            .collect();
        if !delete_for_good(state, &doomed, started).await? {
            return Ok(None);
        }
        match items.last() {
            Some(last) if items.len() as i64 == ITEM_BATCH => after_item = last.get(),
            _ => break,
        }
        if started.elapsed() >= BUDGET {
            return Ok(None);
        }
    }
    Ok(Some(held))
}

/// Deletes `items` for good, the comments on them first. Answers whether it
/// did, which it doesn't when the run's time ran out on the comments.
pub(crate) async fn delete_for_good(
    state: &AppState,
    items: &[i64],
    started: Instant,
) -> anyhow::Result<bool> {
    delete_comments_on(state, items, BUDGET.saturating_sub(started.elapsed())).await?;
    if started.elapsed() >= BUDGET {
        return Ok(false);
    }
    // An album before the photos in it, as `hide_items`.
    sqlx::query!(
        "WITH held AS MATERIALIZED (
             SELECT id FROM content WHERE id = ANY($1) ORDER BY kind <> 'album', id FOR UPDATE
         )
         DELETE FROM content WHERE id IN (SELECT id FROM held)",
        items
    )
    .execute(state.db().rw())
    .await?;
    Ok(true)
}

/// Deletes the comments on `items`, whoever wrote them: they go with the
/// items by themselves, but each with all that hangs on it, and an item may
/// have more of them than one statement has time for. Counts those it
/// picked: one that someone else deletes meanwhile doesn't make the batch
/// the last.
async fn delete_comments_on(
    state: &AppState,
    items: &[i64],
    budget: Duration,
) -> anyhow::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    una_kernel::jobs::in_batches(ITEM_COMMENT_BATCH as u64, budget, || async {
        let picked = sqlx::query_scalar!(
            r#"SELECT cm.id AS "id!" FROM UNNEST($1::bigint[]) AS item (id)
               CROSS JOIN LATERAL (SELECT id FROM comments WHERE target_id = item.id
                                   ORDER BY id DESC LIMIT $2) cm
               LIMIT $2"#,
            items,
            ITEM_COMMENT_BATCH,
        )
        .fetch_all(state.db().rw())
        .await?;
        comments::delete_comments(state, &picked).await?;
        Ok(picked.len() as u64)
    })
    .await?;
    Ok(())
}

/// Erases the profile's comments from before `after`. Answers the last one
/// erased when the run's time ran out first.
async fn erase_comments(
    state: &AppState,
    author: i64,
    after: Option<i64>,
    started: Instant,
) -> anyhow::Result<Option<i64>> {
    // Newest first, so the profile's own replies go before the
    // comments they answer, which then have none left.
    let mut after = after.unwrap_or(i64::MAX);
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
            erase_comment(state, Id::from_raw(*id), &[]).await?;
            after = *id;
        }
        if (comments.len() as i64) < COMMENT_BATCH {
            break;
        }
        if started.elapsed() >= BUDGET {
            return Ok(Some(after));
        }
    }
    Ok(None)
}

impl EraseProfile {
    /// What's held goes on a later run, once it's let go.
    async fn wait_for_holds(self, state: &AppState) -> anyhow::Result<()> {
        let next = Self {
            after: None,
            waited: self.waited + 1,
            ..self
        };
        let mut tx = state.db().rw().begin().await?;
        Enqueue::new(&next)?
            .run_at(state.clock().database_now() + HOLD_WAIT)
            .unique_key(format!(
                "{}:{}:{}",
                Self::KIND,
                self.profile_id,
                next.waited
            ))
            .send(&mut tx, state.ids())
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

fn yes() -> bool {
    true
}

/// Marks dropped per transaction.
const MARK_BATCH: i64 = 200;

/// Erases what profile `author` marked: its reactions, votes, poll votes
/// and favorites, each counter they added to taken down with them in the
/// same transaction, as taking one back does. Answers whether all went
/// before the run's time ran out.
async fn erase_marks(state: &AppState, author: i64, started: Instant) -> anyhow::Result<bool> {
    for mark in ["reactions", "votes", "poll_votes", "favorites"] {
        let left = BUDGET.saturating_sub(started.elapsed());
        una_kernel::jobs::in_batches(MARK_BATCH as u64, left, || async {
            let mut tx = state.db().rw().begin().await?;
            let n = match mark {
                "reactions" => drop_reactions(&mut tx, author).await?,
                "votes" => drop_votes(&mut tx, author).await?,
                "poll_votes" => drop_poll_votes(&mut tx, author).await?,
                _ => drop_favorites(&mut tx, author).await?,
            };
            tx.commit().await?;
            Ok(n as u64)
        })
        .await?;
        if started.elapsed() >= BUDGET {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Drops a batch of the profile's reactions, with the counts they added to.
async fn drop_reactions(tx: &mut sqlx::PgConnection, author: i64) -> sqlx::Result<usize> {
    let items = sqlx::query_scalar!(
        "SELECT target_id FROM reactions WHERE profile_id = $1 LIMIT $2",
        author,
        MARK_BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    lock_counters(&mut *tx, &items).await?;
    let gone = sqlx::query!(
        r#"DELETE FROM reactions WHERE profile_id = $1 AND target_id = ANY($2)
           RETURNING target_id AS "target: Id", kind"#,
        author,
        &items,
    )
    .fetch_all(&mut *tx)
    .await?;
    for r in &gone {
        sqlx::query!(
            "UPDATE reaction_counts SET count = GREATEST(count - 1, 0)
                             WHERE target_id = $1 AND kind = $2",
            r.target.get(),
            r.kind,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE content_stats SET reactions = GREATEST(reactions - 1, 0) WHERE content_id = $1",
            r.target.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(items.len())
}

/// Drops a batch of the profile's votes, with the scores they added to.
async fn drop_votes(tx: &mut sqlx::PgConnection, author: i64) -> sqlx::Result<usize> {
    let items = sqlx::query_scalar!(
        "SELECT target_id FROM votes WHERE profile_id = $1 LIMIT $2",
        author,
        MARK_BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    lock_counters(&mut *tx, &items).await?;
    let gone = sqlx::query!(
        r#"DELETE FROM votes WHERE profile_id = $1 AND target_id = ANY($2)
           RETURNING target_id AS "target: Id", value"#,
        author,
        &items,
    )
    .fetch_all(&mut *tx)
    .await?;
    for v in &gone {
        sqlx::query!(
            "UPDATE content_stats SET score_up = GREATEST(score_up - $2, 0),
                                                      score_down = GREATEST(score_down - $3, 0)
                             WHERE content_id = $1",
            v.target.get(),
            i32::from(v.value == 1),
            i32::from(v.value == -1),
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(items.len())
}

/// Drops a batch of the profile's poll votes, with the counts they added to.
async fn drop_poll_votes(tx: &mut sqlx::PgConnection, author: i64) -> sqlx::Result<usize> {
    let mut gone = sqlx::query!(
        r#"DELETE FROM poll_votes WHERE (poll_id, profile_id) IN (
                               SELECT poll_id, profile_id FROM poll_votes WHERE profile_id = $1 LIMIT $2)
                           RETURNING poll_id, option_id"#,
        author,
        MARK_BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    // Poll by poll in one order, or two people's erasures would wait for each
    // other; the choice before its poll, as a vote takes them.
    gone.sort_unstable_by_key(|v| v.poll_id);
    for v in &gone {
        sqlx::query!(
            "UPDATE poll_options SET votes = GREATEST(votes - 1, 0) WHERE id = $1",
            v.option_id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE polls SET voters = GREATEST(voters - 1, 0) WHERE id = $1",
            v.poll_id
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(gone.len())
}

/// Drops a batch of the profile's favorites, with the counts they added to.
async fn drop_favorites(tx: &mut sqlx::PgConnection, author: i64) -> sqlx::Result<usize> {
    let items = sqlx::query_scalar!(
        "SELECT content_id FROM favorites WHERE profile_id = $1 LIMIT $2",
        author,
        MARK_BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    lock_counters(&mut *tx, &items).await?;
    let gone = sqlx::query_scalar!(
        "DELETE FROM favorites WHERE profile_id = $1 AND content_id = ANY($2) RETURNING content_id",
        author,
        &items,
    )
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE content_stats SET favorites = GREATEST(favorites - 1, 0) WHERE content_id = ANY($1)",
        &gone,
    )
    .execute(&mut *tx)
    .await?;
    Ok(items.len())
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
/// too, so a reply can't land under a comment being deleted, and those of the
/// placeholders above it, in the order a delete by hand takes them. One
/// deleted before stays if it, or a deleted reply that would go along, is
/// among `reported`.
pub(crate) async fn erase_comment(state: &AppState, id: Id, reported: &[Id]) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    match comments::lock_up(&mut tx, id).await? {
        comments::Held::Gone => {}
        comments::Held::Deleted(going)
            if going.iter().any(|id| reported.contains(&Id::from_raw(*id))) => {}
        // Out of the counts already, and what it answered doesn't stay for
        // it, so it goes alone, the deleted replies to it with it.
        comments::Held::Deleted(going) => {
            comments::delete_for_good(&mut tx, state, &[], &going).await?;
        }
        comments::Held::Answered => {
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
        }
        comments::Held::Last { above, going } => {
            comments::uncount(&mut tx, state, id).await?;
            comments::delete_for_good(&mut tx, state, &above, &going).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
