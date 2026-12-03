//! Erasing what a profile did in conversations once it's gone
//! (`identity.profile_deleted`): its reactions to messages and the
//! messages it saved, with its account always and alone with what it
//! wrote, the members told of each reaction taken back; and with what it
//! wrote (`delete_content`) its messages, each a deleted message as when
//! its author deletes it, so the conversation keeps its shape and its
//! members are told. Each under its conversation's lock, as a member's
//! delete is.
//! A run does a batch at a time for a while and queues the rest; run
//! again, it finds nothing more to do.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::{AppState, Enqueue, Job};

/// An event being erased with its author's content keeps its talk until
/// the talk is deleted, a batch at a time ([`crate::talks::DeleteTalk`]),
/// rather than in the event's one statement: each event that still has
/// one is held, its talk closed (its deletion queued once).
pub(crate) struct EventTalks;

impl una_social::erase::ErasureHold for EventTalks {
    fn held<'a>(
        &'a self,
        state: &'a AppState,
        items: &'a [Id],
    ) -> futures::future::BoxFuture<'a, Result<Vec<Id>>> {
        Box::pin(async move {
            let raw: Vec<i64> = items.iter().map(|id| id.get()).collect();
            let events = sqlx::query_scalar!(
                r#"SELECT event_id AS "id!: Id" FROM conversations WHERE event_id = ANY($1)"#,
                &raw,
            )
            .fetch_all(state.db().rw())
            .await?;
            for event in &events {
                crate::talks::close(state, crate::talks::Context::Event(*event)).await?;
            }
            Ok(events)
        })
    }
}

/// Messages read per query, each then deleted in its own transaction.
const BATCH: i64 = 100;
/// How long a run goes on before it queues the rest.
const BUDGET: Duration = Duration::from_mins(1);

/// Queues the erasure of what `profile` marked (its reactions to messages
/// and the messages it saved), and with `content` of the messages it
/// wrote, once however many times it's asked while one is queued or
/// running.
pub(crate) async fn queue(state: &AppState, profile: Id, content: bool) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&EraseMessages {
        profile_id: profile,
        content,
        after: 0,
    })?
    .unique_key(format!("{}:{profile}:{content}", EraseMessages::KIND))
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct EraseMessages {
    pub(crate) profile_id: Id,
    /// The messages it wrote go too, not only its reactions and saves.
    #[serde(default = "yes")]
    pub(crate) content: bool,
    /// The last message handled, where the next run goes on from.
    #[serde(default)]
    pub(crate) after: i64,
}

fn yes() -> bool {
    true
}

impl Job for EraseMessages {
    const KIND: &'static str = "messages.erase_profile";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let started = Instant::now();
        let me = self.profile_id;
        // Its reactions, a batch at a time, the members told as when one
        // is taken back; then its saves, which only it saw.
        if !drop_reactions(&state, me, started).await? {
            return Ok(again(&state, self).await?);
        }
        drop_saves(&state, me).await?;
        if !self.content {
            return Ok(());
        }
        if let Some(after) = remove_messages(&state, me, self.after, started).await? {
            return Ok(again(&state, Self { after, ..self }).await?);
        }
        Ok(())
    }
}

/// Takes back the profile's reactions, the members told as when one is
/// taken back. Answers whether all went before the run's time ran out.
async fn drop_reactions(state: &AppState, me: Id, started: Instant) -> anyhow::Result<bool> {
    loop {
        let mut tx = state.db().rw().begin().await?;
        let gone = sqlx::query!(
            r#"DELETE FROM message_reactions WHERE (message_id, profile_id, emoji) IN (
                       SELECT message_id, profile_id, emoji FROM message_reactions
                       WHERE profile_id = $1 LIMIT $2)
                   RETURNING message_id AS "message_id: Id""#,
            me.get(),
            BATCH,
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut told = std::collections::HashSet::new();
        for r in &gone {
            if !told.insert(r.message_id) {
                continue;
            }
            let message = sqlx::query!(
                r#"SELECT conversation_id AS "conversation_id: Id", author_id AS "author_id: Id"
                       FROM messages WHERE id = $1"#,
                r.message_id.get(),
            )
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(m) = message {
                crate::messages::tell_reacted(
                    &mut tx,
                    m.conversation_id,
                    r.message_id,
                    m.author_id,
                    me,
                )
                .await?;
            }
        }
        tx.commit().await?;
        if (gone.len() as i64) < BATCH {
            break;
        }
        if started.elapsed() >= BUDGET {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Drops the profile's saves, which only it saw.
async fn drop_saves(state: &AppState, me: Id) -> anyhow::Result<()> {
    una_kernel::jobs::in_batches(BATCH as u64, BUDGET, || async {
        let done = sqlx::query!(
            "DELETE FROM message_saves WHERE (profile_id, message_id) IN (
                     SELECT profile_id, message_id FROM message_saves WHERE profile_id = $1 LIMIT $2)",
            me.get(),
            BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    Ok(())
}

/// Removes the messages the profile wrote after `after`. Answers the last
/// one handled when the run's time ran out first.
async fn remove_messages(
    state: &AppState,
    me: Id,
    mut after: i64,
    started: Instant,
) -> anyhow::Result<Option<i64>> {
    loop {
        let found = sqlx::query!(
            r#"SELECT id AS "id: Id", conversation_id AS "conversation_id: Id" FROM messages
                   WHERE author_id = $1 AND deleted_at IS NULL AND id > $2
                   ORDER BY id LIMIT $3"#,
            me.get(),
            after,
            BATCH,
        )
        .fetch_all(state.db().rw())
        .await?;
        for message in &found {
            let mut tx = state.db().rw().begin().await?;
            sqlx::query!(
                "SELECT id FROM conversations WHERE id = $1 FOR UPDATE",
                message.conversation_id.get()
            )
            .fetch_optional(&mut *tx)
            .await?;
            let live = sqlx::query_scalar!(
                r#"SELECT deleted_at IS NULL AS "live!" FROM messages WHERE id = $1"#,
                message.id.get()
            )
            .fetch_optional(&mut *tx)
            .await?;
            if live == Some(true) {
                crate::messages::remove(&mut tx, message.id, Some(me), message.conversation_id)
                    .await?;
            }
            tx.commit().await?;
            after = message.id.get();
        }
        if (found.len() as i64) < BATCH {
            return Ok(None);
        }
        if started.elapsed() >= BUDGET {
            return Ok(Some(after));
        }
    }
}

/// Queues the rest of a run that ran out of time.
async fn again(state: &AppState, job: EraseMessages) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&job)?.send(&mut tx, state.ids()).await?;
    tx.commit().await?;
    Ok(())
}
