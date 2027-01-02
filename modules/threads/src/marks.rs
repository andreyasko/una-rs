//! What each profile is told of and hasn't read yet (`thread_marks`). A
//! thread has a mark for whoever takes part in it, follows it or a part of
//! it, or follows its channel; for anyone else it is neither read nor
//! unread, and nothing says they opened it.
//!
//! A mark holds two times of the thread's `active_at`, which moves on with
//! every message: when the profile was last told of it, and how far it read.
//! Being told comes first in [`tell`], so whoever has read the message by
//! then isn't notified of it, and reading the rest takes its notifications
//! with it ([`read`]).

use std::collections::HashSet;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, QueryBuilder};
use una_content::{ViewerCtx, ViewerValues};
use una_core::{Id, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, Json, Path, Problem};
use una_kernel::{AppState, Job, Registrar};
use una_social::kind;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{follows, list, messages};

/// Sent to a profile's connections when its unread threads changed.
const HINT: &str = "threads.unread";
/// The name of the count of them in the change stream.
pub(crate) const BADGE: &str = "threads";
/// The count goes no further.
const COUNTED: i64 = 100;
/// Marks removed per statement.
const BATCH: i64 = 1_000;

pub(crate) fn register(r: &mut Registrar<'_>) {
    r.job::<PruneMarks>();
    r.cron("threads.prune_marks", "0 50 3 * * *", PruneMarks);
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(read_thread))
        .routes(routes!(read_threads))
}

/// How far a thread was read.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
pub struct ThreadRead {
    /// `active_at` of the message that started the thread (`root_id`), word
    /// for word as the API answered it with what is shown: cut to
    /// milliseconds it is a time before the last message.
    pub active_at: DateTime<Utc>,
}

/// Says the viewer has read the thread the message is in, as far as it went
/// at `active_at`. What was written since stays unread. Read to its end, its
/// notifications are read too, and the one of new threads in its channel once
/// each of those is. Of a thread the viewer isn't told of, nothing is kept.
#[utoipa::path(
    put, path = "/threads/messages/{id}/read", tag = "threads", operation_id = "readThread",
    params(("id" = Id, Path)), request_body = ThreadRead,
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn read_thread(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(to): Json<ThreadRead>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    messages::heads(&state, &ctx, id).await?;
    let mut tx = state.db().rw().begin().await?;
    let read = sqlx::query!(
        r#"UPDATE thread_marks k SET read_at = least($3, m.active_at)
           FROM thread_messages m
           WHERE m.id = (SELECT root_id FROM thread_messages WHERE id = $1)
             AND k.thread_id = m.id AND k.profile_id = $2
             AND (k.read_at IS NULL OR k.read_at < least($3, m.active_at))
           RETURNING k.thread_id AS "thread: Id", k.unread AS "unread!""#,
        id.get(),
        profile.get(),
        to.active_at,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(read) = read
        && !read.unread
    {
        settle(&mut tx, profile, read.thread).await?;
        hint(&mut tx, &[profile]).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Marks read what the app told `profile` of `thread`, which it has read:
/// its replies, and with the last of the new threads in the channel, those.
async fn settle(conn: &mut PgConnection, profile: Id, thread: Id) -> Result<()> {
    let told = follows::groups_in(conn, profile, thread).await?;
    una_notify::seen(conn, profile, follows::REPLY, Some(&told)).await?;
    let channel = sqlx::query_scalar!(
        r#"SELECT t.channel_id AS "id: Id" FROM thread_messages t
           WHERE t.id = $2 AND NOT EXISTS (
               SELECT 1 FROM thread_marks k JOIN thread_messages m ON m.id = k.thread_id
               WHERE k.profile_id = $1 AND k.unread AND NOT k.following AND m.channel_id = t.channel_id)"#,
        profile.get(),
        thread.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(channel) = channel {
        let told = [follows::started_in(channel)];
        una_notify::seen(conn, profile, follows::STARTED, Some(&told)).await?;
    }
    Ok(())
}

/// Says the viewer has read all they were told of, in every thread.
#[utoipa::path(
    post, path = "/threads/read", tag = "threads", operation_id = "readAllThreads",
    responses((status = 204)),
)]
async fn read_threads(State(state): State<AppState>, viewer: Viewer) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE thread_marks SET read_at = last_at WHERE profile_id = $1 AND unread",
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    for kind in [follows::REPLY, follows::STARTED] {
        una_notify::seen(&mut tx, profile, kind, None).await?;
    }
    hint(&mut tx, &[profile]).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn hint(conn: &mut PgConnection, profiles: &[Id]) -> Result<()> {
    una_realtime::publish_many(conn, profiles, HINT, json!({})).await
}

/// `profile` wrote in `thread`, and has read it so far. `follows` is whether
/// it is told of what comes after; one that asked not to be gets no mark.
pub(crate) async fn wrote(
    conn: &mut PgConnection,
    profile: Id,
    thread: Id,
    follows: bool,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO thread_marks (thread_id, profile_id, following, last_at, read_at)
         SELECT id, $2, true, active_at, active_at FROM thread_messages WHERE id = $1 AND $3
         ON CONFLICT (thread_id, profile_id) DO UPDATE
             SET following = true, last_at = EXCLUDED.last_at, read_at = EXCLUDED.read_at",
        thread.get(),
        profile.get(),
        follows,
    )
    .execute(&mut *conn)
    .await?;
    if !follows {
        sqlx::query!(
            "UPDATE thread_marks k SET read_at = m.active_at FROM thread_messages m
             WHERE m.id = $1 AND k.thread_id = m.id AND k.profile_id = $2",
            thread.get(),
            profile.get(),
        )
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// Keeps the mark of the thread `message` is in, after `profile` chose
/// whether to be told of what is written under the message: there is one
/// while any part of the thread is followed. A thread followed from now on
/// is read so far.
pub(crate) async fn chose(
    conn: &mut PgConnection,
    profile: Id,
    message: Id,
    following: bool,
) -> Result<()> {
    if following {
        sqlx::query!(
            "INSERT INTO thread_marks (thread_id, profile_id, following, last_at, read_at)
             SELECT r.id, $2, true, r.active_at, r.active_at
             FROM thread_messages m JOIN thread_messages r ON r.id = m.root_id WHERE m.id = $1
             ON CONFLICT (thread_id, profile_id) DO UPDATE SET following = true",
            message.get(),
            profile.get(),
        )
        .execute(conn)
        .await?;
        return Ok(());
    }
    sqlx::query!(
        "DELETE FROM thread_marks k USING thread_messages m
         WHERE m.id = $1 AND k.thread_id = m.root_id AND k.profile_id = $2
           AND NOT EXISTS (
               SELECT 1 FROM thread_follows f JOIN thread_messages x ON x.id = f.message_id
               WHERE f.profile_id = $2 AND f.message_id >= m.root_id AND f.following AND x.root_id = m.root_id)",
        message.get(),
        profile.get(),
    )
    .execute(&mut *conn)
    .await?;
    hint(conn, &[profile]).await
}

/// Forgets the threads `profile` was only told the start of in a channel it
/// no longer follows.
pub(crate) async fn left_channel(conn: &mut PgConnection, profile: Id, channel: Id) -> Result<()> {
    sqlx::query!(
        "DELETE FROM thread_marks k USING thread_messages m
         WHERE k.profile_id = $2 AND NOT k.following AND m.id = k.thread_id AND m.channel_id = $1",
        channel.get(),
        profile.get(),
    )
    .execute(&mut *conn)
    .await?;
    hint(conn, &[profile]).await
}

/// Marks the thread of `message` as told of to those of `profiles` who may
/// see the message, and answers whom of them it is news to: whoever has read
/// it by now isn't among them. `following` is whether they follow the
/// thread, or were only told of its start. Run again, it changes nothing.
pub(crate) async fn tell(
    state: &AppState,
    message: Id,
    profiles: &[Id],
    following: bool,
) -> Result<HashSet<Id>> {
    let ctxs = una_notify::recipients(state, profiles).await?;
    let ctxs: Vec<&ViewerCtx> = ctxs.iter().collect();
    let seen = una_content::seen_by(state, message, &ctxs).await?;
    // One order for everyone who marks many.
    let mut seen: Vec<i64> = seen.into_iter().map(Id::get).collect();
    seen.sort_unstable();
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO thread_marks (thread_id, profile_id, following, last_at)
         SELECT r.id, p.id, $3, r.active_at
         FROM thread_messages m JOIN thread_messages r ON r.id = m.root_id
         JOIN profiles p ON p.id = ANY($2) AND p.status <> 'deleted'
         WHERE m.id = $1 ORDER BY p.id
         ON CONFLICT (thread_id, profile_id) DO UPDATE SET last_at = EXCLUDED.last_at
             WHERE thread_marks.last_at < EXCLUDED.last_at",
        message.get(),
        &seen,
        following,
    )
    .execute(&mut *tx)
    .await?;
    let news = sqlx::query_scalar!(
        r#"SELECT k.profile_id AS "id: Id" FROM thread_messages m JOIN thread_marks k ON k.thread_id = m.root_id
           WHERE m.id = $1 AND k.profile_id = ANY($2) AND k.unread"#,
        message.get(),
        &seen,
    )
    .fetch_all(&mut *tx)
    .await?;
    hint(&mut tx, &news).await?;
    tx.commit().await?;
    Ok(news.into_iter().collect())
}

/// How many threads of their groups the viewer has unread, as
/// `GET /threads?filter=unread` lists them, up to [`COUNTED`].
pub(crate) async fn count(state: &AppState, ctx: &ViewerCtx) -> Result<i64> {
    let mut query = QueryBuilder::new(
        "SELECT count(*) FROM (
             SELECT 1 FROM thread_marks k
             JOIN thread_messages m ON m.id = k.thread_id JOIN thread_channels ch ON ch.id = m.channel_id
             WHERE k.unread AND k.profile_id = ",
    );
    query.push_bind(ctx.acting.map(Id::get)).push(" AND ");
    list::push_marked(&mut query, state, ViewerValues::Bound(ctx));
    query.push(" LIMIT ").push_bind(COUNTED).push(") n");
    Ok(query
        .build_query_scalar()
        .fetch_one(state.db().ro())
        .await?)
}

/// Removes the marks of threads somebody was only told the start of, some
/// months after: there is one for each follower of a channel and each thread
/// started in it, and nobody comes back to them.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct PruneMarks;

impl Job for PruneMarks {
    const KIND: &'static str = "threads.prune_marks";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        una_kernel::jobs::in_batches(BATCH as u64, Duration::from_mins(5), || async {
            let done = sqlx::query!(
                "DELETE FROM thread_marks WHERE (thread_id, profile_id) IN (
                     SELECT thread_id, profile_id FROM thread_marks
                     WHERE NOT following AND last_at < now() - interval '90 days' LIMIT $1)",
                BATCH,
            )
            .execute(state.db().rw())
            .await?;
            sqlx::Result::Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}
