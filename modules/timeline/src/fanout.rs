//! Writing activities into home inboxes, and taking them out again when a
//! follow, block or membership ends.
//!
//! Inboxes may hold activities a recipient can't see (a friends-only post
//! reaches every follower's inbox); feeds apply the visibility rule when
//! they're read, so an inbox row never grants access.

use serde_json::json;
use una_content::{Audience, Contexts};
use una_core::Id;
use una_kernel::AppState;

use crate::TimelineSettings;

/// Members inserted per query when fanning out to a group.
const BATCH: i64 = 1_000;

pub(crate) async fn fan_out(state: &AppState, activity: Id) -> anyhow::Result<()> {
    let Some(a) = sqlx::query!(
        r#"SELECT a.actor_id AS "actor_id: Id", a.actor_hidden, a.context_id AS "context_id: Id",
                  c.audience AS "audience: Audience"
           FROM activities a JOIN content c ON c.id = a.object_id WHERE a.id = $1"#,
        activity.get()
    )
    .fetch_optional(state.db().rw())
    .await?
    else {
        return Ok(());
    };
    let limit = i64::from(state.settings().get::<TimelineSettings>().fan_out_limit);
    // Read the group's members before the transaction: holding a
    // connection while waiting for another can stall a busy pool.
    let members = match a.context_id.filter(|_| a.audience != Audience::Private) {
        Some(context) => Some(group_members(state, context, limit).await?),
        None => None,
    };

    let mut tx = state.db().rw().begin().await?;
    let mut reached: Vec<Id> = sqlx::query_scalar!(
        r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
           VALUES ($1, $2, $1, $3, 'self') ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
        a.actor_id.get(),
        activity.get(),
        a.context_id.map(Id::get),
    )
    .fetch_all(&mut *tx)
    .await?;

    // Private items stay with their author; members-only items go to the
    // group, not to followers outside it.
    let to_followers =
        !a.actor_hidden && !matches!(a.audience, Audience::Private | Audience::Context);
    if to_followers {
        let followers = sqlx::query_scalar!(
            r#"SELECT COALESCE((SELECT followers FROM profile_stats WHERE profile_id = $1), 0) AS "n!""#,
            a.actor_id.get()
        )
        .fetch_one(&mut *tx)
        .await?;
        if i64::from(followers) > limit {
            sqlx::query!(
                "UPDATE activities SET pull_actor = true WHERE id = $1",
                activity.get()
            )
            .execute(&mut *tx)
            .await?;
        } else {
            reached.extend(
                sqlx::query_scalar!(
                    r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
                       SELECT f.follower_id, $1, $2, $3, 'followed' FROM follows f WHERE f.followee_id = $2
                       ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
                    activity.get(),
                    a.actor_id.get(),
                    a.context_id.map(Id::get),
                )
                .fetch_all(&mut *tx)
                .await?,
            );
        }
    }

    match (a.context_id, members) {
        (Some(_), Some(None)) => {
            sqlx::query!(
                "UPDATE activities SET pull_context = true WHERE id = $1",
                activity.get()
            )
            .execute(&mut *tx)
            .await?;
        }
        (Some(context), Some(Some(members))) => {
            for chunk in members.chunks(BATCH as usize) {
                let raw: Vec<i64> = chunk.iter().map(|m| m.get()).collect();
                reached.extend(
                    sqlx::query_scalar!(
                        r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
                           SELECT m, $2, $3, $4, 'context' FROM unnest($1::bigint[]) m
                           ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
                        &raw,
                        activity.get(),
                        a.actor_id.get(),
                        context.get(),
                    )
                    .fetch_all(&mut *tx)
                    .await?,
                );
            }
        }
        _ => {}
    }

    // A hint without the activity: an inbox row doesn't mean the
    // recipient may see it, so clients refetch the feed.
    una_realtime::publish_many(&mut tx, &reached, "feed.new", json!({ "feed": "home" })).await?;
    tx.commit().await?;
    Ok(())
}

/// A group's active members, or `None` when there are more than `limit`
/// and its activity is read on demand instead.
async fn group_members(
    state: &AppState,
    context: Id,
    limit: i64,
) -> anyhow::Result<Option<Vec<Id>>> {
    let contexts = state.ext::<Contexts>();
    if contexts.member_count(state, context).await? > limit {
        return Ok(None);
    }
    let mut all = Vec::new();
    let mut after = Id::from_raw(0);
    loop {
        let page = contexts.members(state, context, after, BATCH).await?;
        let Some(last) = page.last().copied() else {
            break;
        };
        let full = page.len() as i64 == BATCH;
        all.extend(page);
        if !full || all.len() as i64 > limit {
            break;
        }
        after = last;
    }
    Ok(Some(all))
}

/// Takes `actor`'s activities out of `profile`'s inbox: only those that
/// came from following when `followed_only`, else all but the group ones.
pub(crate) async fn forget_actor(
    state: &AppState,
    profile: Id,
    actor: Id,
    followed_only: bool,
) -> anyhow::Result<()> {
    sqlx::query!(
        "DELETE FROM feed_inbox WHERE profile_id = $1 AND actor_id = $2 AND (reason = 'followed' OR NOT $3)",
        profile.get(),
        actor.get(),
        followed_only,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// Takes a group's activities out of a former member's inbox.
pub(crate) async fn forget_context(
    state: &AppState,
    profile: Id,
    context: Id,
) -> anyhow::Result<()> {
    sqlx::query!(
        "DELETE FROM feed_inbox WHERE profile_id = $1 AND context_id = $2 AND reason = 'context'",
        profile.get(),
        context.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}
