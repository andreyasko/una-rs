//! What a deleted profile was tied to, dropped once it's gone, alone or
//! with its account (`identity.profile_deleted`): its follows both ways,
//! its friendships and friend requests either way, and the mutes and
//! blocks it made. The other side's counts (`profile_stats`) go down with
//! each, in the same statement's transaction, so followers, following and
//! friends stay true; they are read from the table, which no server keeps
//! a copy of. A batch at a time for a while, the rest queued; run again,
//! nothing is left to do. A deleted or suspended profile can't be followed
//! or befriended, so nothing new arrives meanwhile.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::{AppState, Enqueue, Job};

/// Rows dropped per statement.
const BATCH: i64 = 500;
/// How long a run goes on before it queues the rest.
const BUDGET: Duration = Duration::from_secs(60);

/// Queues dropping `profile`'s ties, once while one is queued or running.
pub(crate) async fn queue(state: &AppState, profile: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    Enqueue::new(&ForgetProfile {
        profile_id: profile,
    })?
    .unique_key(format!("{}:{profile}", ForgetProfile::KIND))
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct ForgetProfile {
    pub(crate) profile_id: Id,
}

/// Which counter of the other side a dropped row took one from.
#[derive(Debug, Clone, Copy)]
enum Counter {
    Followers,
    Following,
    Friends,
    None,
}

impl Job for ForgetProfile {
    const KIND: &'static str = "graph.forget_profile";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let started = Instant::now();
        let me = self.profile_id.get();
        let steps: [(&str, Counter); 7] = [
            ("follows_out", Counter::Followers),
            ("follows_in", Counter::Following),
            ("friendships", Counter::Friends),
            ("requests", Counter::None),
            ("mutes", Counter::None),
            ("blocks", Counter::None),
            ("stats", Counter::None),
        ];
        for (step, counter) in steps {
            let left = BUDGET.saturating_sub(started.elapsed());
            una_kernel::jobs::in_batches(BATCH as u64, left, || batch(&state, me, step, counter))
                .await?;
            if started.elapsed() >= BUDGET {
                // What's left goes on the next run, which skips what's done.
                let mut tx = state.db().rw().begin().await?;
                Enqueue::new(&self)?.send(&mut tx, state.ids()).await?;
                tx.commit().await?;
                return Ok(());
            }
        }
        Ok(())
    }
}

/// One batch of `step`, the other side's counts with it, in one
/// transaction: answers the rows it dropped.
async fn batch(state: &AppState, me: i64, step: &str, counter: Counter) -> sqlx::Result<u64> {
    let mut tx = state.db().rw().begin().await?;
    let others: Vec<i64> = match step {
                    "follows_out" => sqlx::query_scalar!(
                        "DELETE FROM follows WHERE follower_id = $1 AND followee_id IN (
                             SELECT followee_id FROM follows WHERE follower_id = $1 LIMIT $2)
                         RETURNING followee_id",
                        me,
                        BATCH,
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                    "follows_in" => sqlx::query_scalar!(
                        "DELETE FROM follows WHERE followee_id = $1 AND follower_id IN (
                             SELECT follower_id FROM follows WHERE followee_id = $1 LIMIT $2)
                         RETURNING follower_id",
                        me,
                        BATCH,
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                    "friendships" => sqlx::query_scalar!(
                        r#"DELETE FROM friendships WHERE (a_id, b_id) IN (
                               SELECT a_id, b_id FROM friendships WHERE a_id = $1 OR b_id = $1 LIMIT $2)
                           RETURNING CASE WHEN a_id = $1 THEN b_id ELSE a_id END AS "other!""#,
                        me,
                        BATCH,
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                    "requests" => sqlx::query_scalar!(
                        "DELETE FROM friend_requests WHERE (from_id, to_id) IN (
                             SELECT from_id, to_id FROM friend_requests WHERE from_id = $1 OR to_id = $1 LIMIT $2)
                         RETURNING from_id",
                        me,
                        BATCH,
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                    "mutes" => sqlx::query_scalar!(
                        "DELETE FROM mutes WHERE muter_id = $1 AND muted_id IN (
                             SELECT muted_id FROM mutes WHERE muter_id = $1 LIMIT $2)
                         RETURNING muted_id",
                        me,
                        BATCH,
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                    "blocks" => sqlx::query_scalar!(
                        "DELETE FROM blocks WHERE blocker_id = $1 AND blocked_id IN (
                             SELECT blocked_id FROM blocks WHERE blocker_id = $1 LIMIT $2)
                         RETURNING blocked_id",
                        me,
                        BATCH,
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                    _ => {
                        // Its own counts, once nothing is left to count.
                        sqlx::query!(
                            "UPDATE profile_stats SET followers = 0, following = 0, friends = 0
                             WHERE profile_id = $1",
                            me,
                        )
                        .execute(&mut *tx)
                        .await?;
                        Vec::new()
                    }
                };
    take_one(&mut tx, &others, counter).await?;
    tx.commit().await?;
    Ok(others.len() as u64)
}

/// Takes one from `counter` of each of `others`, locking their counts in
/// the order of their ids, as every change of two profiles' counts does.
async fn take_one(
    conn: &mut sqlx::PgConnection,
    others: &[i64],
    counter: Counter,
) -> sqlx::Result<()> {
    let (followers, following, friends) = match counter {
        Counter::Followers => (1, 0, 0),
        Counter::Following => (0, 1, 0),
        Counter::Friends => (0, 0, 1),
        Counter::None => return Ok(()),
    };
    if others.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "SELECT profile_id FROM profile_stats WHERE profile_id = ANY($1) ORDER BY profile_id FOR UPDATE",
        others,
    )
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE profile_stats SET followers = GREATEST(followers - $2, 0),
                                  following = GREATEST(following - $3, 0),
                                  friends = GREATEST(friends - $4, 0)
         WHERE profile_id = ANY($1)",
        others,
        followers,
        following,
        friends,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
