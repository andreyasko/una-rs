//! Talks of groups and events: a group conversation tied to a group or an
//! event, one each (UNA's lots of type *groups* and *events*).
//!
//! - **Who is in it** is the group's active members, or the event's
//!   organizer and everyone who answered it (going or maybe). The talk's
//!   own rows follow through subscribers to the group's and the event's
//!   events, which read who belongs now rather than trusting the event, so
//!   a delivery twice, or late, or out of order, changes nothing more; and
//!   every read and write asks the group or the event as well
//!   (`messages_context_member`), so one who left or was removed or banned
//!   loses the talk at once, before the rows follow.
//! - **Who may write**: every member, but in a group whose posts are its
//!   admins' (`post_policy = 'admins'`) only its owner and admins
//!   (`403 admins_only`), as for the group's posts. The group's owner,
//!   admins and moderators, or the event's organizer, may delete others'
//!   messages. Nobody owns the talk: members aren't added, removed or
//!   renamed here (`409 context_conversation`).
//! - **Opening it** (`PUT /groups/{id}/conversation`, `PUT
//!   /events/{id}/conversation`) starts it with everyone who belongs, the
//!   first time any of them asks, and brings back a member who had left it
//!   (`DELETE /conversations/{id}`) while staying in the group or event.
//! - **Deleting the group or the event deletes its talk**: everyone is out
//!   of it at once, and its messages are removed a batch at a time
//!   ([`DeleteTalk`]), then the conversation; the context's own removal
//!   takes what is left by cascade.
//!
//! Creating a talk and following a member take the same lock, so a member
//! who joins while the talk is being started is either in the rows it
//! starts with or added after.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, Json, Path, Problem};
use una_kernel::{AppState, Enqueue, Job};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::conversations::{announce, leave, members, touch};
use crate::view::{self, Conversation};

/// Messages a talk being deleted loses per statement.
const DELETE_BATCH: i64 = 1_000;
/// How long one run of [`DeleteTalk`] goes on before it queues the next.
const DELETE_BUDGET: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(open_group_talk))
        .routes(routes!(open_event_talk))
}

/// What a talk belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Group(Id),
    Event(Id),
}

impl Context {
    /// The advisory lock key under which a talk of it is started and its
    /// members follow it.
    fn lock_key(self) -> String {
        match self {
            Self::Group(id) => format!("messages.talk:group:{id}"),
            Self::Event(id) => format!("messages.talk:event:{id}"),
        }
    }
}

async fn lock(conn: &mut PgConnection, context: Context) -> Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        context.lock_key()
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The context's talk, locked until the transaction ends.
async fn talk_of(conn: &mut PgConnection, context: Context) -> Result<Option<Id>> {
    Ok(match context {
        Context::Group(group) => {
            sqlx::query_scalar!(
                r#"SELECT id AS "id: Id" FROM conversations WHERE group_id = $1 FOR UPDATE"#,
                group.get()
            )
            .fetch_optional(conn)
            .await?
        }
        Context::Event(event) => {
            sqlx::query_scalar!(
                r#"SELECT id AS "id: Id" FROM conversations WHERE event_id = $1 FOR UPDATE"#,
                event.get()
            )
            .fetch_optional(conn)
            .await?
        }
    })
}

/// Puts `profile` back in the talk, its history read up to now as when a
/// member is added. Answers whether it wasn't a current member before.
async fn join(conn: &mut PgConnection, talk: Id, profile: Id) -> Result<bool> {
    let joined = sqlx::query!(
        "INSERT INTO conversation_members
             (conversation_id, profile_id, last_read_message_id, last_other_message_id, last_message_at)
         SELECT c.id, $2, c.last_message_id, c.last_message_id, c.last_message_at
         FROM conversations c WHERE c.id = $1
         ON CONFLICT (conversation_id, profile_id) DO UPDATE SET
             left_at = NULL, hidden_at = NULL, role = 'member', joined_at = now(),
             last_read_message_id = GREATEST(conversation_members.last_read_message_id,
                                             EXCLUDED.last_read_message_id),
             last_other_message_id = EXCLUDED.last_other_message_id,
             last_message_at = EXCLUDED.last_message_at
         WHERE conversation_members.left_at IS NOT NULL",
        talk.get(),
        profile.get(),
    )
    .execute(conn)
    .await?
    .rows_affected();
    Ok(joined > 0)
}

/// Brings `profile`'s row of the context's talk in line with whether it
/// belongs to the group or the event now: in when it does, out when it
/// doesn't. Nothing when there's no talk. Run again, it changes nothing.
pub async fn follow(state: &AppState, context: Context, profile: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    lock(&mut tx, context).await?;
    let Some(talk) = talk_of(&mut tx, context).await? else {
        return Ok(());
    };
    let belongs = sqlx::query_scalar!(
        r#"SELECT coalesce(messages_context_member($1, $2), false) AS "belongs!""#,
        talk.get(),
        profile.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if belongs {
        // Who has a row and left it themself stays out: answering an event
        // again, or joining a group again, brings them back.
        if join(&mut tx, talk, profile).await? {
            let everyone = touch(&mut tx, talk).await?;
            announce(&mut tx, &everyone, talk).await?;
        }
    } else {
        // `leave` changes nothing for one who isn't a current member.
        leave(&mut tx, talk, profile).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Takes everyone out of the context's talk at once and queues its
/// deletion: the group or the event is gone. Run again, it only queues the
/// deletion again, which the unique key makes one.
pub(crate) async fn close(state: &AppState, context: Context) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    lock(&mut tx, context).await?;
    let Some(talk) = talk_of(&mut tx, context).await? else {
        return Ok(());
    };
    let gone = sqlx::query_scalar!(
        r#"UPDATE conversation_members SET left_at = now()
           WHERE conversation_id = $1 AND left_at IS NULL
           RETURNING profile_id AS "id: Id""#,
        talk.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    announce(&mut tx, &gone, talk).await?;
    Enqueue::new(&DeleteTalk {
        conversation_id: talk,
    })?
    .unique_key(format!("{}:{talk}", DeleteTalk::KIND))
    .send(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Removes a talk whose group or event is gone: its messages a batch at a
/// time (their uploads are let go by trigger, their reactions, saves,
/// mentions and words by cascade), then the conversation. A talk with a
/// current member isn't touched: only [`close`] queues this, after taking
/// everyone out. One that runs out of time queues itself again.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct DeleteTalk {
    pub(crate) conversation_id: Id,
}

impl Job for DeleteTalk {
    const KIND: &'static str = "messages.delete_talk";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let talk = self.conversation_id.get();
        let doomed = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM conversations c
                              WHERE c.id = $1 AND (c.group_id IS NOT NULL OR c.event_id IS NOT NULL)
                                AND NOT EXISTS (SELECT 1 FROM conversation_members m
                                                WHERE m.conversation_id = c.id AND m.left_at IS NULL)) AS "doomed!""#,
            talk,
        )
        .fetch_one(state.db().rw())
        .await?;
        if !doomed {
            return Ok(());
        }
        una_kernel::jobs::in_batches(DELETE_BATCH as u64, DELETE_BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM messages WHERE id IN (
                     SELECT id FROM messages WHERE conversation_id = $1 ORDER BY id DESC LIMIT $2)",
                talk,
                DELETE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        let mut tx = state.db().rw().begin().await?;
        let left = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM messages WHERE conversation_id = $1) AS "left!""#,
            talk,
        )
        .fetch_one(&mut *tx)
        .await?;
        if left {
            Enqueue::new(&self)?.send(&mut tx, state.ids()).await?;
        } else {
            sqlx::query!(
                "DELETE FROM conversations c WHERE c.id = $1
                   AND NOT EXISTS (SELECT 1 FROM conversation_members m
                                   WHERE m.conversation_id = c.id AND m.left_at IS NULL)",
                talk,
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Opens the talk of `context` for `me`: starts it if there's none, with
/// everyone who belongs, or puts `me` back in it. Answers its id and
/// whether it's new. 404 unless `me` belongs.
async fn open(state: &AppState, me: Id, context: Context) -> Result<(Id, bool)> {
    let mut tx = state.db().rw().begin().await?;
    lock(&mut tx, context).await?;
    // The title it starts with: the group's name or the event's title.
    let title = match context {
        Context::Group(group) => sqlx::query_scalar!(
            r#"SELECT p.display_name AS "name!" FROM profiles p
               JOIN group_members g ON g.group_id = p.id AND g.profile_id = $2 AND g.status = 'active'
               WHERE p.id = $1 AND p.kind = 'group' AND p.status = 'active'"#,
            group.get(),
            me.get(),
        )
        .fetch_optional(&mut *tx)
        .await?,
        Context::Event(event) => sqlx::query_scalar!(
            r#"SELECT e.title AS "name!" FROM events e JOIN content c ON c.id = e.id
               WHERE e.id = $1 AND c.kind = 'event' AND c.state <> 'deleted'
                 AND (c.author_id = $2
                      OR EXISTS (SELECT 1 FROM event_attendees a WHERE a.event_id = e.id AND a.profile_id = $2))"#,
            event.get(),
            me.get(),
        )
        .fetch_optional(&mut *tx)
        .await?,
    }
    .ok_or(Error::not_found("conversation"))?;
    if let Some(talk) = talk_of(&mut tx, context).await? {
        if join(&mut tx, talk, me).await? {
            let everyone = touch(&mut tx, talk).await?;
            announce(&mut tx, &everyone, talk).await?;
        }
        tx.commit().await?;
        return Ok((talk, false));
    }
    let talk = state.new_id()?;
    let title: String = title.trim().chars().take(100).collect();
    let title = Some(title).filter(|t| !t.trim().is_empty());
    let (group, event) = match context {
        Context::Group(id) => (Some(id.get()), None),
        Context::Event(id) => (None, Some(id.get())),
    };
    sqlx::query!(
        "INSERT INTO conversations (id, kind, title, created_by, group_id, event_id)
         VALUES ($1, 'group', $2, $3, $4, $5)",
        talk.get(),
        title,
        me.get(),
        group,
        event,
    )
    .execute(&mut *tx)
    .await?;
    match context {
        Context::Group(group) => {
            sqlx::query!(
                "INSERT INTO conversation_members (conversation_id, profile_id)
                 SELECT $1, profile_id FROM group_members WHERE group_id = $2 AND status = 'active'",
                talk.get(),
                group.get(),
            )
            .execute(&mut *tx)
            .await?;
        }
        Context::Event(event) => {
            sqlx::query!(
                "INSERT INTO conversation_members (conversation_id, profile_id)
                 SELECT $1::bigint, author_id FROM content WHERE id = $2
                 UNION SELECT $1::bigint, profile_id FROM event_attendees WHERE event_id = $2",
                talk.get(),
                event.get(),
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    let everyone = members(&mut tx, talk).await?;
    announce(&mut tx, &everyone, talk).await?;
    tx.commit().await?;
    Ok((talk, true))
}

async fn opened(
    state: &AppState,
    viewer: &Viewer,
    context: Context,
) -> ApiResult<(StatusCode, Json<Conversation>)> {
    let me = viewer.require_profile()?;
    let (talk, created) = open(state, me, context).await?;
    let conversation = view::one(state, me, talk).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(conversation)))
}

/// Opens a group's talk for the viewer, an active member of it: starts it
/// with all the group's active members the first time anyone asks (201),
/// or answers it (200), putting the viewer back in it if they had left it.
/// Its members follow the group's from then on: who joins is in it, who
/// leaves, is removed or banned is out, and who may write and delete
/// others' messages follows the group's roles and post policy. Deleting the
/// group deletes it.
#[utoipa::path(
    put, path = "/groups/{id}/conversation", tag = "messages", operation_id = "openGroupConversation",
    params(("id" = Id, Path, description = "The group's profile id.")),
    responses(
        (status = 200, description = "The talk there was.", body = Conversation),
        (status = 201, body = Conversation),
        (status = 404, description = "No such group, or the viewer isn't an active member of it.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn open_group_talk(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<(StatusCode, Json<Conversation>)> {
    opened(&state, &viewer, Context::Group(id)).await
}

/// Opens an event's talk for the viewer, its organizer or someone who
/// answered it (going or maybe), as `openGroupConversation` opens a
/// group's: its members are the event's organizer and those who answered
/// it, the organizer deletes others' messages, and deleting the event
/// deletes it.
#[utoipa::path(
    put, path = "/events/{id}/conversation", tag = "messages", operation_id = "openEventConversation",
    params(("id" = Id, Path)),
    responses(
        (status = 200, description = "The talk there was.", body = Conversation),
        (status = 201, body = Conversation),
        (status = 404, description = "No such event, or the viewer neither organizes nor answered it.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn open_event_talk(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<(StatusCode, Json<Conversation>)> {
    opened(&state, &viewer, Context::Event(id)).await
}
