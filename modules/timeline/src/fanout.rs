//! Writing activities into home inboxes, and taking them out again when a
//! follow, block or membership ends.
//!
//! Inboxes may hold activities a recipient can't see (a friends-only post
//! reaches every follower's inbox); feeds apply the visibility rule when
//! they're read, so an inbox row never grants access.

use serde_json::json;
use una_content::{Audience, Contexts};
use una_core::Id;
use una_identity::IdentitySettings;
use una_kernel::AppState;

use crate::TimelineSettings;

/// The `[timeline]` configuration section.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct TimelineConfig {
    /// Inbox rows written per transaction when fanning out.
    fan_out_batch: u32,
}

impl Default for TimelineConfig {
    fn default() -> Self {
        Self {
            fan_out_batch: 1_000,
        }
    }
}

pub(crate) async fn fan_out(state: &AppState, activity: Id) -> anyhow::Result<()> {
    let Some(a) = sqlx::query!(
        r#"SELECT a.actor_id AS "actor_id: Id", a.actor_hidden, a.context_id AS "context_id: Id",
                  a.object_id AS "object_id: Id", c.audience AS "audience: Audience",
                  c.selected_roles <> '{}' AS "picked_roles!"
           FROM activities a JOIN content c ON c.id = a.object_id WHERE a.id = $1"#,
        activity.get()
    )
    .fetch_optional(state.db().rw())
    .await?
    else {
        return Ok(());
    };
    let limit = i64::from(state.settings().get::<TimelineSettings>().fan_out_limit);
    let config: TimelineConfig = state.config().section("timeline")?;
    let batch = i64::from(config.fan_out_batch.clamp(1, 10_000));
    // Accounts away longer than this get no copies; their inboxes are
    // rebuilt when they return (`rebuild`).
    let dormant = i32::try_from(state.settings().get::<IdentitySettings>().dormant_days)?;
    // Read the group's members before the transaction: holding a
    // connection while waiting for another can stall a busy pool.
    // An item for picked people goes to them, not to the group.
    let members = match a
        .context_id
        .filter(|_| !matches!(a.audience, Audience::Private | Audience::Selected))
    {
        Some(context) => Some(group_members(state, context, limit, batch).await?),
        None => None,
    };

    let fan = Fan {
        activity,
        actor: a.actor_id,
        context: a.context_id,
        object: a.object_id,
        batch,
        dormant,
    };
    // Private items stay with their author; members-only items go to the
    // group, not to followers outside it. Items for picked people go to
    // them (below), and to followers only when roles were picked: a
    // follower without one sees nothing of it, as with friends-only items.
    let selected = a.audience == Audience::Selected;
    let to_followers = !a.actor_hidden
        && !matches!(a.audience, Audience::Private | Audience::Context)
        && (!selected || a.picked_roles);
    let (to_followers, members) = start(state, &fan, to_followers, members, limit).await?;
    if selected && !a.actor_hidden {
        give_selected(state, &fan).await?;
    }
    if to_followers {
        give_followers(state, &fan).await?;
    }
    if let Some((context, members)) = members {
        give_members(state, &fan, context, &members).await?;
    }
    record_lag(state.db().rw(), activity).await;
    Ok(())
}

/// The activity a fan-out copies, and how many rows and how far back.
struct Fan {
    activity: Id,
    actor: Id,
    context: Option<Id>,
    object: Id,
    batch: i64,
    dormant: i32,
}

/// The author's own row and the choice between writing and reading on
/// demand go first, in one short transaction. Answers whether to write
/// followers' rows, and the members to write the group's to.
async fn start(
    state: &AppState,
    fan: &Fan,
    mut to_followers: bool,
    members: Option<Option<Vec<Id>>>,
    limit: i64,
) -> anyhow::Result<(bool, Option<(Id, Vec<Id>)>)> {
    let activity = fan.activity;
    let mut tx = state.db().rw().begin().await?;
    let reached: Vec<Id> = sqlx::query_scalar!(
        r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
           VALUES ($1, $2, $1, $3, 'self') ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
        fan.actor.get(),
        activity.get(),
        fan.context.map(Id::get),
    )
    .fetch_all(&mut *tx)
    .await?;
    if to_followers {
        let followers = sqlx::query_scalar!(
            r#"SELECT COALESCE((SELECT followers FROM profile_stats WHERE profile_id = $1), 0) AS "n!""#,
            fan.actor.get()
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
            to_followers = false;
        }
    }
    let members = match (fan.context, members) {
        (Some(_), Some(None)) => {
            sqlx::query!(
                "UPDATE activities SET pull_context = true WHERE id = $1",
                activity.get()
            )
            .execute(&mut *tx)
            .await?;
            None
        }
        (Some(context), Some(Some(members))) => Some((context, members)),
        _ => None,
    };
    hint(&mut tx, &reached).await?;
    tx.commit().await?;
    wrote("self", reached.len());
    Ok((to_followers, members))
}

/// The picked profiles that are still the author's friends: no more
/// than `social.max_selected`, so one statement.
async fn give_selected(state: &AppState, fan: &Fan) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let reached = sqlx::query_scalar!(
        r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
               SELECT k.profile_id, $1, $2, $3, 'followed' FROM content_picks k
               JOIN friendships f ON f.a_id = LEAST(k.profile_id, $2) AND f.b_id = GREATEST(k.profile_id, $2)
               JOIN profiles p ON p.id = k.profile_id
               JOIN accounts ac ON ac.id = p.account_id
               WHERE k.content_id = $4 AND ac.active_at > now() - make_interval(days => $5)
               ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
        fan.activity.get(),
        fan.actor.get(),
        fan.context.map(Id::get),
        fan.object.get(),
        fan.dormant,
    )
    .fetch_all(&mut *tx)
    .await?;
    hint(&mut tx, &reached).await?;
    tx.commit().await?;
    wrote("picked", reached.len());
    Ok(())
}

/// Then the inboxes, a batch per transaction: no statement writes more
/// than a batch of rows, and a retry writes only what is still missing.
async fn give_followers(state: &AppState, fan: &Fan) -> anyhow::Result<()> {
    let mut after: Option<(chrono::DateTime<chrono::Utc>, i64)> = None;
    loop {
        let mut tx = state.db().rw().begin().await?;
        let page = sqlx::query!(
            r#"WITH batch AS (
                       SELECT follower_id, created_at FROM follows
                       WHERE followee_id = $2
                         AND (created_at, follower_id) < (COALESCE($4::timestamptz, 'infinity'), $5)
                       ORDER BY created_at DESC, follower_id DESC LIMIT $6
                   ), added AS (
                       INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
                       SELECT b.follower_id, $1, $2, $3, 'followed' FROM batch b
                       JOIN profiles p ON p.id = b.follower_id
                       JOIN accounts ac ON ac.id = p.account_id
                       WHERE ac.active_at > now() - make_interval(days => $7)
                       ON CONFLICT DO NOTHING RETURNING profile_id
                   )
                   SELECT (SELECT count(*) FROM batch) AS "seen!",
                          (SELECT created_at FROM batch ORDER BY created_at, follower_id LIMIT 1) AS last_at,
                          (SELECT follower_id FROM batch ORDER BY created_at, follower_id LIMIT 1) AS last_id,
                          ARRAY(SELECT profile_id FROM added) AS "reached!""#,
            fan.activity.get(),
            fan.actor.get(),
            fan.context.map(Id::get),
            after.map(|(at, _)| at),
            after.map(|(_, id)| id),
            fan.batch,
            fan.dormant,
        )
        .fetch_one(&mut *tx)
        .await?;
        let reached: Vec<Id> = page.reached.into_iter().map(Id::from_raw).collect();
        hint(&mut tx, &reached).await?;
        tx.commit().await?;
        wrote("followed", reached.len());
        after = page.last_at.zip(page.last_id);
        if page.seen < fan.batch || after.is_none() {
            break;
        }
    }
    Ok(())
}

async fn give_members(
    state: &AppState,
    fan: &Fan,
    context: Id,
    members: &[Id],
) -> anyhow::Result<()> {
    for chunk in members.chunks(fan.batch as usize) {
        let raw: Vec<i64> = chunk.iter().map(|m| m.get()).collect();
        let mut tx = state.db().rw().begin().await?;
        let reached = sqlx::query_scalar!(
            r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
                   SELECT m, $2, $3, $4, 'context' FROM unnest($1::bigint[]) m
                   JOIN profiles p ON p.id = m
                   JOIN accounts ac ON ac.id = p.account_id
                   WHERE ac.active_at > now() - make_interval(days => $5)
                   ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
            &raw,
            fan.activity.get(),
            fan.actor.get(),
            context.get(),
            fan.dormant,
        )
        .fetch_all(&mut *tx)
        .await?;
        hint(&mut tx, &reached).await?;
        tx.commit().await?;
        wrote("context", reached.len());
    }
    Ok(())
}

/// Gives profiles picked in an edit of a `selected` item what fan-out gave
/// those picked when it was published: the item's own activity in their
/// home inbox, if they are still picked and the author's friends. Quiet:
/// no hint, as for a row that would have been there. Run again, it adds
/// nothing. Picks number no more than `social.max_selected`, so one
/// statement.
pub(crate) async fn give_picked(state: &AppState, item: Id, profiles: &[Id]) -> anyhow::Result<()> {
    let dormant = i32::try_from(state.settings().get::<IdentitySettings>().dormant_days)?;
    let profiles: Vec<i64> = profiles.iter().map(|p| p.get()).collect();
    let reached = sqlx::query_scalar!(
        r#"INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
           SELECT k.profile_id, a.id, a.actor_id, a.context_id, 'followed' FROM activities a
           JOIN content c ON c.id = a.object_id
           JOIN content_picks k ON k.content_id = a.object_id AND k.profile_id = ANY($2)
           JOIN friendships f ON f.a_id = LEAST(k.profile_id, a.actor_id) AND f.b_id = GREATEST(k.profile_id, a.actor_id)
           JOIN profiles p ON p.id = k.profile_id
           JOIN accounts ac ON ac.id = p.account_id
           WHERE a.object_id = $1 AND a.verb = 'posted' AND NOT a.actor_hidden AND c.audience = 'selected'
             AND ac.active_at > now() - make_interval(days => $3)
           ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
        item.get(),
        &profiles,
        dormant,
    )
    .fetch_all(state.db().rw())
    .await?;
    wrote("picked", reached.len());
    Ok(())
}

/// Records how long after the activity its last inbox row was committed.
/// The rows are in by now, so a failure here isn't the job's: failing it
/// would run every batch again for a number, and the retry would report a
/// lag with its own backoff in it.
async fn record_lag(db: &sqlx::PgPool, activity: Id) {
    // The database's clock for both ends, as the queue's ages use: a
    // worker whose clock is off reports the same lag as the others.
    let lag = sqlx::query_scalar!(
        r#"SELECT GREATEST(EXTRACT(EPOCH FROM clock_timestamp() - created_at), 0)::float8 AS "lag!"
           FROM activities WHERE id = $1"#,
        activity.get()
    )
    .fetch_optional(db)
    .await;
    match lag {
        Ok(Some(lag)) => metrics::histogram!("una_timeline_fan_out_lag_seconds").record(lag),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "fan-out lag not recorded"),
    }
}

/// Counts inbox rows a committed batch added; rows that were already
/// there aren't returned, so a second run adds nothing.
fn wrote(reason: &'static str, rows: usize) {
    if rows > 0 {
        metrics::counter!("una_timeline_inbox_rows_total", "reason" => reason)
            .increment(rows as u64);
    }
}

/// Tells the reached profiles their home feed has something new. A hint
/// without the activity: an inbox row doesn't mean the recipient may see
/// it, so clients refetch the feed.
async fn hint(tx: &mut sqlx::PgConnection, reached: &[Id]) -> anyhow::Result<()> {
    if !reached.is_empty() {
        una_realtime::publish_many(tx, reached, "feed.new", json!({ "feed": "home" })).await?;
    }
    Ok(())
}

/// A group's active members, or `None` when there are more than `limit`
/// and its activity is read on demand instead.
async fn group_members(
    state: &AppState,
    context: Id,
    limit: i64,
    batch: i64,
) -> anyhow::Result<Option<Vec<Id>>> {
    let contexts = state.ext::<Contexts>();
    if contexts.member_count(state, context).await? > limit {
        return Ok(None);
    }
    let mut all = Vec::new();
    let mut after = Id::from_raw(0);
    loop {
        let page = contexts.members(state, context, after, batch).await?;
        let Some(last) = page.last().copied() else {
            break;
        };
        let full = page.len() as i64 == batch;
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

/// Activities a returning account missed while away, newest first per
/// source: what fan-out would have copied into each of its profiles'
/// inboxes since `since` (or the inbox horizon, if later).
pub(crate) async fn rebuild(
    state: &AppState,
    account: Id,
    since: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<()> {
    let days = state.settings().get::<TimelineSettings>().inbox_days;
    let horizon = state.clock().database_now() - chrono::Duration::days(i64::from(days));
    let since = since.max(horizon);
    let profiles = una_identity::account_profile_ids(state.db().rw(), account).await?;
    let contexts = state.ext::<Contexts>();
    for profile in profiles {
        let groups: Vec<i64> = contexts
            .memberships(state, profile)
            .await?
            .iter()
            .map(|m| m.context.get())
            .collect();
        let mut tx = state.db().rw().begin().await?;
        let reached = sqlx::query_scalar!(
            r#"WITH followed AS (
                   SELECT a.id, a.actor_id, a.context_id FROM activities a
                   JOIN content c ON c.id = a.object_id
                   WHERE a.actor_id IN (SELECT followee_id FROM follows WHERE follower_id = $1)
                     AND a.created_at > $2 AND NOT a.pull_actor AND NOT a.actor_hidden
                     AND (c.audience NOT IN ('private', 'context', 'selected')
                          OR (c.audience = 'selected' AND c.selected_roles <> '{}'))
                   ORDER BY a.id DESC LIMIT $4
               ), grouped AS (
                   SELECT a.id, a.actor_id, a.context_id FROM activities a
                   JOIN content c ON c.id = a.object_id
                   WHERE a.context_id = ANY($3) AND a.created_at > $2 AND NOT a.pull_context
                     AND c.audience NOT IN ('private', 'selected')
                   ORDER BY a.id DESC LIMIT $4
               ), picked AS (
                   SELECT a.id, a.actor_id, a.context_id FROM content_picks k
                   JOIN activities a ON a.object_id = k.content_id
                   JOIN content c ON c.id = k.content_id
                   WHERE k.profile_id = $1 AND c.audience = 'selected' AND a.created_at > $2
                     AND NOT a.actor_hidden
                   ORDER BY a.id DESC LIMIT $4
               ), added AS (
                   INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
                   SELECT $1, id, actor_id, context_id, 'followed'::feed_reason FROM followed
                   UNION ALL
                   SELECT $1, id, actor_id, context_id, 'followed'::feed_reason FROM picked
                   UNION ALL
                   SELECT $1, id, actor_id, context_id, 'context'::feed_reason FROM grouped
                   ON CONFLICT DO NOTHING RETURNING profile_id
               )
               SELECT count(*) AS "n!" FROM added"#,
            profile.get(),
            since,
            &groups,
            REBUILD_LIMIT,
        )
        .fetch_one(&mut *tx)
        .await?;
        if reached > 0 {
            hint(&mut tx, &[profile]).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Activities a rebuild copies from each source: a home feed's worth.
const REBUILD_LIMIT: i64 = 1_000;
