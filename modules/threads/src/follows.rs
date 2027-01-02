//! Who is told of what is written. Following a channel tells of each thread
//! started in it. Following a message tells of every reply under it, however
//! deep, until a choice further down says otherwise. Writing follows: the
//! thread one starts, or the message one answers. Being told marks the
//! thread unread ([`marks`]), and only whoever hasn't read it by then is
//! notified.

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_core::{Id, Result};
use una_identity::Viewer;
use una_identity::events::ProfileDeleted;
use una_kernel::http::{ApiResult, Path, Problem};
use una_kernel::{
    AppState, Enqueue, Envelope, Job, NotificationGroup, NotificationSpec, Registrar,
};
use una_notify::Note;
use una_social::kind;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::MessagePosted;
use crate::{channels, marks, messages};

pub(crate) const REPLY: &str = "threads.reply";
pub(crate) const STARTED: &str = "threads.started";

/// Followers one job tells ([`TellFollowers`]).
const FAN_OUT_BATCH: usize = 500;
/// Rows a deleted profile's choices are removed by.
const BATCH: i64 = 1_000;

pub(crate) fn register(r: &mut Registrar<'_>) {
    // In the app alone: no email or push is worded for them.
    r.notification(
        NotificationSpec::new::<ThreadReplyNote>(
            REPLY,
            "Someone replied in a thread the recipient follows.",
        )
        .group(NotificationGroup::Following),
    );
    r.notification(
        NotificationSpec::new::<ThreadStartedNote>(
            STARTED,
            "Someone started a thread in a channel the recipient follows.",
        )
        .group(NotificationGroup::Context),
    );
    r.on(
        "tell_followers",
        |state: AppState, e: Envelope<MessagePosted>| async move { queue(&state, e).await },
    );
    r.job::<TellFollowers>();
    r.on(
        "forget_profile",
        |state: AppState, e: Envelope<ProfileDeleted>| async move {
            forget_profile(&state, e.event.profile_id).await
        },
    );
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(follow_channel, unfollow_channel))
        .routes(routes!(follow_thread, unfollow_thread))
}

/// What a `threads.reply` notification carries. It is about the message the
/// recipient follows or, where that was deleted, about the reply.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadReplyNote {
    pub channel_id: Id,
    /// The message the recipient follows.
    pub thread_id: Id,
    /// The reply.
    pub message_id: Id,
}

/// What a `threads.started` notification carries. It is about the message
/// that starts the thread.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadStartedNote {
    pub channel_id: Id,
    /// The channel's name when the thread was started.
    pub channel: String,
    pub message_id: Id,
}

/// Follows a channel: its new threads are told of.
#[utoipa::path(
    put, path = "/threads/channels/{id}/follow", tag = "threads", operation_id = "followThreadChannel",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn follow_channel(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    channels::readable(&state, &ctx, id).await?;
    sqlx::query!(
        "INSERT INTO thread_channel_follows (channel_id, profile_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        id.get(),
        profile.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Stops following a channel, also one the viewer may no longer read.
#[utoipa::path(
    delete, path = "/threads/channels/{id}/follow", tag = "threads", operation_id = "unfollowThreadChannel",
    params(("id" = Id, Path)),
    responses((status = 204)),
)]
async fn unfollow_channel(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "DELETE FROM thread_channel_follows WHERE channel_id = $1 AND profile_id = $2",
        id.get(),
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    marks::left_channel(&mut tx, profile, id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Follows the thread a message heads: every reply under it is told of,
/// however deep.
#[utoipa::path(
    put, path = "/threads/messages/{id}/follow", tag = "threads", operation_id = "followThread",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn follow_thread(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    choose(&state, &viewer, id, true).await
}

/// Stops telling of replies under a message, also while a message above it
/// is followed. Writing there again doesn't undo it; following does.
#[utoipa::path(
    delete, path = "/threads/messages/{id}/follow", tag = "threads", operation_id = "unfollowThread",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn unfollow_thread(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    choose(&state, &viewer, id, false).await
}

async fn choose(
    state: &AppState,
    viewer: &Viewer,
    message: Id,
    following: bool,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let (_, ctx) = kind::viewer_ctx(state, viewer).await?;
    messages::heads(state, &ctx, message).await?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO thread_follows (message_id, profile_id, following) VALUES ($1, $2, $3)
         ON CONFLICT (message_id, profile_id) DO UPDATE SET following = EXCLUDED.following",
        message.get(),
        profile.get(),
        following,
    )
    .execute(&mut *tx)
    .await?;
    marks::chose(&mut tx, profile, message, following).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Has whoever writes under `message` follow it, unless they chose already.
/// Answers whether they are told of what is written there.
pub(crate) async fn join(conn: &mut PgConnection, profile: Id, message: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO thread_follows (message_id, profile_id, following) VALUES ($1, $2, true)
         ON CONFLICT (message_id, profile_id) DO UPDATE SET following = thread_follows.following
         RETURNING following",
        message.get(),
        profile.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// The group keys of the notifications `profile` gets of replies in
/// `thread`: one for each message in it that it follows.
pub(crate) async fn groups_in(
    conn: &mut PgConnection,
    profile: Id,
    thread: Id,
) -> Result<Vec<String>> {
    // What is in a thread was written after its first message.
    let followed = sqlx::query_scalar!(
        r#"SELECT f.message_id AS "id: Id" FROM thread_follows f JOIN thread_messages m ON m.id = f.message_id
           WHERE f.profile_id = $1 AND f.message_id >= $2 AND m.root_id = $2"#,
        profile.get(),
        thread.get(),
    )
    .fetch_all(conn)
    .await?;
    Ok(followed.into_iter().map(replies_to).collect())
}

fn replies_to(followed: Id) -> String {
    format!("{REPLY}:{followed}")
}

/// The group key of the notification of new threads in `channel`.
pub(crate) fn started_in(channel: Id) -> String {
    format!("{STARTED}:{channel}")
}

/// The channels of `context` that `profile` follows.
pub(crate) async fn channels_of(state: &AppState, profile: Id, context: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT ch.id AS "id: Id" FROM thread_channels ch
           JOIN thread_channel_follows f ON f.channel_id = ch.id AND f.profile_id = $1
           WHERE ch.context_id = $2"#,
        profile.get(),
        context.get(),
    )
    .fetch_all(state.db().ro())
    .await?)
}

/// Has the followers of what a message is in told of it, a page of them a
/// job, so that the last of many doesn't wait for all the others and one
/// that fails is tried again by itself.
async fn queue(state: &AppState, e: Envelope<MessagePosted>) -> anyhow::Result<()> {
    let posted = e.event;
    let followers: Vec<Id> = if posted.parent_id.is_some() {
        // The last choice each made on the way down to it.
        sqlx::query_scalar!(
            r#"SELECT f.profile_id AS "id: Id" FROM (
                   SELECT DISTINCT ON (f.profile_id) f.profile_id, f.following
                   FROM thread_messages m JOIN thread_follows f ON f.message_id = ANY(m.ancestors)
                   WHERE m.id = $1 ORDER BY f.profile_id, array_position(m.ancestors, f.message_id) DESC
               ) f WHERE f.following AND f.profile_id <> $2 ORDER BY f.profile_id"#,
            posted.message_id.get(),
            posted.author_id.get(),
        )
        .fetch_all(state.db().ro())
        .await?
    } else {
        sqlx::query_scalar!(
            r#"SELECT profile_id AS "id: Id" FROM thread_channel_follows
               WHERE channel_id = $1 AND profile_id <> $2 ORDER BY profile_id"#,
            posted.channel_id.get(),
            posted.author_id.get(),
        )
        .fetch_all(state.db().ro())
        .await?
    };
    let jobs = followers
        .chunks(FAN_OUT_BATCH)
        .map(|page| {
            let job = TellFollowers {
                event: e.id,
                message_id: posted.message_id,
                followers: page.to_vec(),
            };
            let key = format!("{}:{}:{}", TellFollowers::KIND, e.id, page[0]);
            Ok(Enqueue::new(&job)?.unique_key(key))
        })
        .collect::<Result<Vec<_>>>()?;
    // All the pages in one statement: run again after some, this could find
    // others, and leave out who moved up a page.
    let mut conn = state.db().rw().acquire().await?;
    Enqueue::send_all(jobs, &mut conn, state.ids()).await?;
    Ok(())
}

/// Tells one page of followers of a message: their marks first, then a
/// notification to whoever it is news to. Run again, it passes over those it
/// reached: notifications record who heard of the event.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TellFollowers {
    event: Id,
    message_id: Id,
    followers: Vec<Id>,
}

impl Job for TellFollowers {
    const KIND: &'static str = "threads.tell_followers";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        // One deleted or hidden while this waited is told of to nobody.
        let Some(message) = sqlx::query_as!(
            Told,
            r#"SELECT m.id AS "id: Id", m.parent_id AS "parent_id: Id", m.channel_id AS "channel_id: Id",
                      ch.name AS channel, c.author_id AS "author_id: Id"
               FROM thread_messages m
               JOIN thread_channels ch ON ch.id = m.channel_id
               JOIN content c ON c.id = m.content_id
               WHERE m.id = $1 AND m.shown"#,
            self.message_id.get(),
        )
        .fetch_optional(state.db().ro())
        .await?
        else {
            return Ok(());
        };
        let followers: Vec<i64> = self.followers.iter().map(|id| id.get()).collect();
        let mut notes = if message.parent_id.is_some() {
            message.replied(&state, &followers).await?
        } else {
            message.started(&state, &followers).await?
        };
        let told: Vec<Id> = notes.iter().map(|note| note.recipient).collect();
        let news = marks::tell(&state, message.id, &told, message.parent_id.is_some()).await?;
        notes.retain(|note| news.contains(&note.recipient));
        una_notify::deliver_all(&state, self.event, notes).await
    }
}

/// A message its followers are told of.
struct Told {
    id: Id,
    parent_id: Option<Id>,
    channel_id: Id,
    channel: String,
    author_id: Id,
}

impl Told {
    /// Whoever of `followers` follows the channel still.
    async fn started(&self, state: &AppState, followers: &[i64]) -> Result<Vec<Note>> {
        let followers = sqlx::query_scalar!(
            r#"SELECT profile_id AS "id: Id" FROM thread_channel_follows
               WHERE channel_id = $1 AND profile_id = ANY($2) ORDER BY profile_id"#,
            self.channel_id.get(),
            followers,
        )
        .fetch_all(state.db().ro())
        .await?;
        let data = json!({ "channel_id": self.channel_id, "channel": self.channel, "message_id": self.id });
        let group = started_in(self.channel_id);
        Ok(followers
            .into_iter()
            .map(|recipient| Note {
                object_id: Some(self.id),
                data: data.clone(),
                ..Note::new(recipient, STARTED, self.author_id, group.clone())
            })
            .collect())
    }

    /// Whoever of `followers` still follows a message above it, each told in
    /// the name of the nearest one.
    async fn replied(&self, state: &AppState, followers: &[i64]) -> Result<Vec<Note>> {
        let followed = sqlx::query!(
            r#"SELECT f.profile_id AS "recipient: Id", f.message_id AS "thread_id: Id", t.shown AS "shown!"
               FROM (
                   SELECT DISTINCT ON (f.profile_id) f.profile_id, f.message_id, f.following
                   FROM thread_messages m
                   JOIN thread_follows f ON f.message_id = ANY(m.ancestors) AND f.profile_id = ANY($2)
                   WHERE m.id = $1 ORDER BY f.profile_id, array_position(m.ancestors, f.message_id) DESC
               ) f JOIN thread_messages t ON t.id = f.message_id
               WHERE f.following ORDER BY f.profile_id"#,
            self.id.get(),
            followers,
        )
        .fetch_all(state.db().ro())
        .await?;
        Ok(followed
            .into_iter()
            .map(|f| Note {
                object_id: Some(if f.shown { f.thread_id } else { self.id }),
                data: json!({ "channel_id": self.channel_id, "thread_id": f.thread_id, "message_id": self.id }),
                ..Note::new(
                    f.recipient,
                    REPLY,
                    self.author_id,
                    replies_to(f.thread_id),
                )
            })
            .collect())
    }
}

/// Removes a batch of the choices made in the channels of `context`, and of
/// the marks there, and answers how many.
pub(crate) async fn delete_in(state: &AppState, context: i64, batch: i64) -> sqlx::Result<u64> {
    let gone = sqlx::query_scalar!(
        r#"WITH threads AS (
               DELETE FROM thread_follows WHERE (message_id, profile_id) IN (
                   SELECT f.message_id, f.profile_id FROM thread_channels ch
                   JOIN thread_messages m ON m.channel_id = ch.id
                   JOIN thread_follows f ON f.message_id = m.id
                   WHERE ch.context_id = $1 LIMIT $2)
               RETURNING 1
           ), channels AS (
               DELETE FROM thread_channel_follows WHERE (channel_id, profile_id) IN (
                   SELECT f.channel_id, f.profile_id FROM thread_channels ch
                   JOIN thread_channel_follows f ON f.channel_id = ch.id
                   WHERE ch.context_id = $1 LIMIT $2)
               RETURNING 1
           ), marks AS (
               DELETE FROM thread_marks WHERE (thread_id, profile_id) IN (
                   SELECT k.thread_id, k.profile_id FROM thread_channels ch
                   JOIN thread_messages m ON m.channel_id = ch.id AND m.parent_id IS NULL
                   JOIN thread_marks k ON k.thread_id = m.id
                   WHERE ch.context_id = $1 LIMIT $2)
               RETURNING 1
           )
           SELECT (SELECT count(*) FROM threads) + (SELECT count(*) FROM channels)
                + (SELECT count(*) FROM marks) AS "n!""#,
        context,
        batch,
    )
    .fetch_one(state.db().rw())
    .await?;
    Ok(gone as u64)
}

/// Removes what a deleted profile followed, and how far it read.
async fn forget_profile(state: &AppState, profile: Id) -> anyhow::Result<()> {
    una_kernel::jobs::in_batches(BATCH as u64, Duration::MAX, || async {
        let gone = sqlx::query_scalar!(
            r#"WITH threads AS (
                   DELETE FROM thread_follows WHERE profile_id = $1 AND message_id IN (
                       SELECT message_id FROM thread_follows WHERE profile_id = $1 LIMIT $2)
                   RETURNING 1
               ), channels AS (
                   DELETE FROM thread_channel_follows WHERE profile_id = $1 AND channel_id IN (
                       SELECT channel_id FROM thread_channel_follows WHERE profile_id = $1 LIMIT $2)
                   RETURNING 1
               ), marks AS (
                   DELETE FROM thread_marks WHERE profile_id = $1 AND thread_id IN (
                       SELECT thread_id FROM thread_marks WHERE profile_id = $1 LIMIT $2)
                   RETURNING 1
               )
               SELECT (SELECT count(*) FROM threads) + (SELECT count(*) FROM channels)
                    + (SELECT count(*) FROM marks) AS "n!""#,
            profile.get(),
            BATCH,
        )
        .fetch_one(state.db().rw())
        .await?;
        sqlx::Result::Ok(gone as u64)
    })
    .await?;
    Ok(())
}
