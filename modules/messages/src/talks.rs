//! Talks of groups and events: a group conversation tied to a group or an
//! event, one each (UNA's lots of type *groups* and *events*).
//!
//! - **Who is in it** is the group's active members, or the event's
//!   organizer and everyone who answered it (going or maybe). The talk's
//!   own rows follow through subscribers to the group's and the event's
//!   events, which read who belongs now rather than trusting the event.
//!   They put back only a member they took out themselves: one who left the
//!   talk (`DELETE /conversations/{id}`) while staying in the group or the
//!   event stays out however often, late or out of order a joining event is
//!   delivered (`conversation_members.left_by_self`), until they open the
//!   talk again or leave the group or event and join it again. Every read
//!   and write asks the group or the event as well
//!   (`messages_context_member`), so one who left or was removed or banned
//!   loses the talk at once, before the rows follow.
//! - **How many**: at most `messages.max_talk_members` members. A group or
//!   event with more has no talk (`409 talk_too_large`), and one who joins
//!   a full talk's group isn't added to it: opening it says so. Each
//!   message writes every member's row, which is what this bounds.
//! - **Who may write**: every member, but in a group whose posts are its
//!   admins' (`post_policy = 'admins'`) only its owner and admins
//!   (`403 admins_only`), as for the group's posts; editing a message asks
//!   the same. The group's owner, admins and moderators may delete the
//!   messages of those the group's roles put below them, as they may ban
//!   them (`messages_may_delete`); the event's organizer deletes anyone's.
//!   Nobody owns the talk: members aren't added, removed or renamed here
//!   (`409 context_conversation`).
//! - **Opening it** (`PUT /groups/{id}/conversation`, `PUT
//!   /events/{id}/conversation`) starts it with everyone who belongs, the
//!   first time any of them asks, and brings back a member who had left it
//!   while staying in the group or event.
//! - **Joining and leaving** tell only who joins or leaves, and whoever has
//!   the talk open (its `updated_at`): the others' lists of conversations
//!   learn the new member count with the next message.
//! - **Deleting the group or the event deletes its talk**: everyone is out
//!   of it at once, and its messages are removed a batch at a time
//!   ([`DeleteTalk`]), then the conversation. A group's deletion closes
//!   the talks of the events posted in it as well, as its removal takes
//!   those events, and the removal (`groups.delete`) waits until every one
//!   of these talks is gone ([`TalksOfGroups`]): the conversation's keys
//!   would otherwise take a talk and all its messages in the one statement
//!   that removes the group or an event. Whatever deletes the group or the
//!   event (its owner, a report resolved by deleting the event, the
//!   importer), a sweep every ten minutes ([`CloseTalks`]) closes the
//!   talks whose group or event is deleted, or whose event's group is; a
//!   suspended group's talk is only hidden, as the group may come back.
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

use crate::MessagesSettings;
use crate::conversations::{announce, check_runs, leave, members};
use crate::view::{self, Conversation};

/// Messages a talk being deleted loses per statement.
const DELETE_BATCH: i64 = 1_000;
/// How long one run of [`DeleteTalk`] goes on before it queues the next.
const DELETE_BUDGET: std::time::Duration = std::time::Duration::from_mins(1);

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

/// Puts `profile` in the talk, its history read up to now as when a member
/// is added, if there's room for them. A row its member took out themself
/// comes back only with `self_left_too`: opening the talk does, following
/// the group or the event doesn't. Only they are told, and whoever holds
/// the talk (its `updated_at`).
async fn join(
    conn: &mut PgConnection,
    state: &AppState,
    talk: Id,
    profile: Id,
    self_left_too: bool,
) -> Result<Joined> {
    let current = sqlx::query_scalar!(
        r#"SELECT left_at IS NULL AS "current!" FROM conversation_members
           WHERE conversation_id = $1 AND profile_id = $2"#,
        talk.get(),
        profile.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    if current == Some(true) {
        return Ok(Joined::Already);
    }
    if !room(conn, state, talk).await? {
        return Ok(Joined::Full);
    }
    let joined = sqlx::query!(
        "INSERT INTO conversation_members
             (conversation_id, profile_id, last_read_message_id, last_other_message_id, last_message_at)
         SELECT c.id, $2, c.last_message_id, c.last_message_id, c.last_message_at
         FROM conversations c WHERE c.id = $1
         ON CONFLICT (conversation_id, profile_id) DO UPDATE SET
             left_at = NULL, left_by_self = false, hidden_at = NULL, role = 'member', joined_at = now(),
             last_read_message_id = GREATEST(conversation_members.last_read_message_id,
                                             EXCLUDED.last_read_message_id),
             last_other_message_id = EXCLUDED.last_other_message_id,
             last_message_at = EXCLUDED.last_message_at
         WHERE conversation_members.left_at IS NOT NULL
           AND ($3 OR NOT conversation_members.left_by_self)",
        talk.get(),
        profile.get(),
        self_left_too,
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if joined == 0 {
        return Ok(Joined::Stayed);
    }
    // Who joins is told; whoever has the talk open sees the new count.
    sqlx::query!(
        "UPDATE conversations SET updated_at = now() WHERE id = $1",
        talk.get()
    )
    .execute(&mut *conn)
    .await?;
    announce(conn, &[profile], talk).await?;
    Ok(Joined::Now)
}

/// What [`join`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Joined {
    /// A current member before.
    Already,
    /// In it now.
    Now,
    /// Left it themself, and stays out.
    Stayed,
    /// The talk has `max_talk_members` members.
    Full,
}

/// Whether the talk has room for one more member.
async fn room(conn: &mut PgConnection, state: &AppState, talk: Id) -> Result<bool> {
    let max = i64::from(state.settings().get::<MessagesSettings>().max_talk_members);
    let current = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM (SELECT 1 FROM conversation_members
                                         WHERE conversation_id = $1 AND left_at IS NULL LIMIT $2) m"#,
        talk.get(),
        max,
    )
    .fetch_one(conn)
    .await?;
    Ok(current < max)
}

/// `409 talk_too_large`: a talk has at most `max_talk_members` members.
fn too_large() -> Error {
    Error::conflict("talk_too_large")
}

/// Brings `profile`'s row of the context's talk in line with whether it
/// belongs to the group or the event now: in when it does (unless they
/// left the talk themself, or it's full), out when it doesn't. Nothing when
/// there's no talk. Run again, late or out of order, it changes nothing
/// more.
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
        // A full talk takes nobody more: opening it says so.
        join(&mut tx, state, talk, profile, false).await?;
    } else {
        // `leave` changes nothing for one who isn't a current member.
        leave(&mut tx, talk, profile, false).await?;
        // Out of the group or the event: who left the talk themself before
        // is back in it on joining again, as anyone joining is.
        sqlx::query!(
            "UPDATE conversation_members SET left_by_self = false
             WHERE conversation_id = $1 AND profile_id = $2 AND left_at IS NOT NULL AND left_by_self",
            talk.get(),
            profile.get(),
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Takes everyone out of the context's talk at once and queues its
/// deletion: the group or the event is gone. A group's takes the talks of
/// the events posted in it too, which its removal takes with it. Run
/// again, it queues only the deletions that aren't under way
/// ([`close_one`]).
pub(crate) async fn close(state: &AppState, context: Context) -> Result<()> {
    close_one(state, context).await?;
    let Context::Group(group) = context else {
        return Ok(());
    };
    let mut after = 0_i64;
    loop {
        let events = sqlx::query_scalar!(
            r#"SELECT c.event_id AS "id!: Id" FROM conversations c JOIN content e ON e.id = c.event_id
               WHERE e.context_id = $1 AND c.event_id > $2
               ORDER BY c.event_id LIMIT $3"#,
            group.get(),
            after,
            CLOSE_BATCH,
        )
        .fetch_all(state.db().rw())
        .await?;
        for event in &events {
            close_one(state, Context::Event(*event)).await?;
        }
        match events.last() {
            Some(last) if events.len() as i64 == CLOSE_BATCH => after = last.get(),
            _ => return Ok(()),
        }
    }
}

/// [`close`] for the one talk of `context`. Answers whether it changed
/// anything: took someone out, or queued the talk's deletion when none
/// was under way (none ever was, or the one that was died or ran while
/// someone was still in it, and did nothing). One is under way while a
/// job that isn't dead holds either of the talk's keys
/// ([`DeleteTalk::key`]): its first run, or any run after it.
async fn close_one(state: &AppState, context: Context) -> Result<bool> {
    let mut tx = state.db().rw().begin().await?;
    lock(&mut tx, context).await?;
    let Some(talk) = talk_of(&mut tx, context).await? else {
        return Ok(false);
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
    let keys = [DeleteTalk::key(talk, false), DeleteTalk::key(talk, true)];
    // Read in one statement: a run queues the next before it is taken off
    // the queue, so whenever this looks a deletion under way holds one.
    let deleting = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM jobs WHERE unique_key = ANY($1) AND status <> 'dead') AS "deleting!""#,
        &keys[..],
    )
    .fetch_one(&mut *tx)
    .await?;
    let queued = if deleting {
        None
    } else {
        let [first, _] = keys;
        Enqueue::new(&DeleteTalk {
            conversation_id: talk,
            next: false,
        })?
        .unique_key(first)
        .send(&mut tx, state.ids())
        .await?
    };
    tx.commit().await?;
    Ok(!gone.is_empty() || queued.is_some())
}

/// Removes a talk whose group or event is gone: its messages a batch at a
/// time (their uploads are let go by trigger, their reactions, saves,
/// mentions and words by cascade), then the conversation. A talk with a
/// current member isn't touched: only [`close`] queues this, after taking
/// everyone out, and the sweep ([`close_gone`]) and a waiting group's
/// removal ([`TalksOfGroups`]'s release) queue it again for as long as the
/// talk is there, should it die or find someone still in it. One that runs
/// out of time queues the next run, so a talk's deletion is a chain of
/// runs, one at a time, each holding one of the talk's two keys
/// ([`DeleteTalk::key`]) until the next holds the other: [`close_one`]
/// queues a deletion only when neither is held.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct DeleteTalk {
    pub(crate) conversation_id: Id,
    /// Which of the talk's two keys this run was queued under: the first
    /// run under the first, and each run after it under the one the run
    /// before it didn't have.
    #[serde(default)]
    pub(crate) next: bool,
}

impl DeleteTalk {
    /// The unique key of a run of `talk`'s deletion. There are two because
    /// a run can't queue the next under its own key, which it holds until
    /// it is done and off the queue: the runs take them in turn.
    fn key(talk: Id, next: bool) -> String {
        if next {
            format!("{}:{talk}:next", Self::KIND)
        } else {
            format!("{}:{talk}", Self::KIND)
        }
    }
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
            let mut tx = state.db().rw().begin().await?;
            // The conversation first, as whoever deletes one message takes
            // them (a moderator may still): it names its last message, and
            // forgets it as that goes.
            sqlx::query_scalar!(
                "SELECT id FROM conversations WHERE id = $1 FOR UPDATE",
                talk
            )
            .fetch_optional(&mut *tx)
            .await?;
            let done = sqlx::query!(
                "DELETE FROM messages WHERE id IN (
                     SELECT id FROM messages WHERE conversation_id = $1 ORDER BY id DESC LIMIT $2)",
                talk,
                DELETE_BATCH,
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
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
            let next = Self {
                next: !self.next,
                ..self
            };
            let key = Self::key(self.conversation_id, next.next);
            let queued = Enqueue::new(&next)?
                .unique_key(key.clone())
                .send(&mut tx, state.ids())
                .await?;
            // A key that is taken is the next run's, queued already (this
            // one was delivered twice): it goes on, and this run is done.
            // Or it is held by a run not queued: the next, already started,
            // or the run before this one, done and not yet off the queue.
            // Then this run fails, and its retry, a moment later, queues
            // the next or finds it queued: what it deleted stays deleted,
            // and the deletion never stops with messages left and nothing
            // queued.
            if queued.is_none()
                && !sqlx::query_scalar!(
                    r#"SELECT EXISTS (SELECT 1 FROM jobs WHERE unique_key = $1 AND status = 'queued') AS "queued!""#,
                    key,
                )
                .fetch_one(&mut *tx)
                .await?
            {
                anyhow::bail!("the next run's key {key} is held by a run not done yet; retrying");
            }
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

/// Talks closed by one run of [`CloseTalks`], or of the events of a
/// group by [`close`], before it looks again.
const CLOSE_BATCH: i64 = 100;

/// What a deleted group's removal waits for: its talk, and the talks of
/// the events posted in it, until [`DeleteTalk`] has removed them a batch
/// at a time. The keys of a talk's conversation would otherwise take it
/// and all its messages in the one statement that removes the group or the
/// event.
pub(crate) struct TalksOfGroups;

impl una_groups::Dependent for TalksOfGroups {
    /// Closes the talks again, which queues each one's deletion unless it
    /// is under way: queued or running, its first run or a later one (a
    /// dead one doesn't count).
    fn release<'a>(
        &'a self,
        state: &'a AppState,
        group: Id,
    ) -> futures::future::BoxFuture<'a, Result<()>> {
        Box::pin(close(state, Context::Group(group)))
    }

    fn holds<'a>(
        &'a self,
        state: &'a AppState,
        group: Id,
    ) -> futures::future::BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM conversations WHERE group_id = $1)
                       OR EXISTS (SELECT 1 FROM content e JOIN conversations c ON c.event_id = e.id
                                  WHERE e.context_id = $1) AS "holds!""#,
                group.get(),
            )
            .fetch_one(state.db().rw())
            .await?)
        })
    }
}

/// Closes the talks whose group or event is deleted however it went: by
/// its owner (whose `groups.deleted` or `events.deleted` already closed
/// it, so there's nothing to do), by a report resolved with its deletion,
/// or by the importer, neither of which says so. It also queues again the
/// deletion of a closed talk that is still there with none under way (it
/// died), so a talk never outlives its group or event. A run reads only
/// talks, through their indexes, and is done at once when none is left.
/// Run again while the deletions are under way, however many runs each
/// has had, it changes nothing more.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct CloseTalks;

impl Job for CloseTalks {
    const KIND: &'static str = "messages.close_talks";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        close_gone(&state).await?;
        Ok(())
    }
}

/// What a run of [`CloseTalks`] does; answers how many talks it changed:
/// took someone out of, or queued the deletion of when none was under way.
pub async fn close_gone(state: &AppState) -> Result<u64> {
    let started = std::time::Instant::now();
    let mut closed = 0;
    let mut after = 0_i64;
    loop {
        // Every talk still there whose group or event is deleted, with
        // members or not: one whose members are all out may have lost its
        // deletion (it died, or ran while someone was still in it), and
        // closing it again queues it unless it's under way.
        let found = sqlx::query!(
            r#"SELECT c.id AS "id!: Id", c.group_id AS "group_id: Id", c.event_id AS "event_id: Id"
               FROM conversations c JOIN profiles p ON p.id = c.group_id
               WHERE c.group_id IS NOT NULL AND p.status = 'deleted' AND c.id > $2
               UNION ALL
               SELECT c.id, c.group_id, c.event_id
               FROM conversations c JOIN content e ON e.id = c.event_id
               WHERE c.event_id IS NOT NULL AND c.id > $2
                 AND (e.state = 'deleted'
                      OR EXISTS (SELECT 1 FROM profiles g
                                 WHERE g.id = e.context_id AND g.status = 'deleted'))
               ORDER BY 1
               LIMIT $1"#,
            CLOSE_BATCH,
            after,
        )
        .fetch_all(state.db().rw())
        .await?;
        let n = found.len();
        for row in found {
            after = row.id.get();
            let context = match (row.group_id, row.event_id) {
                (Some(group), _) => Context::Group(group),
                (None, Some(event)) => Context::Event(event),
                (None, None) => continue,
            };
            if close_one(state, context).await? {
                closed += 1;
            }
        }
        if (n as i64) < CLOSE_BATCH || started.elapsed() >= DELETE_BUDGET {
            return Ok(closed);
        }
    }
}

/// Opens the talk of `context` for `me`: starts it if there's none, with
/// everyone who belongs, or puts `me` back in it. Answers its id and
/// whether it's new. 404 unless `me` belongs; 409 `talk_too_large` when
/// more belong than a talk may have, or it's full.
async fn open(state: &AppState, viewer: &Viewer, context: Context) -> Result<(Id, bool)> {
    let me = viewer.require_profile()?;
    let max = i64::from(state.settings().get::<MessagesSettings>().max_talk_members);
    let mut tx = state.db().rw().begin().await?;
    lock(&mut tx, context).await?;
    let title = context_title(&mut tx, context, me)
        .await?
        .ok_or(Error::not_found("conversation"))?;
    if let Some(talk) = talk_of(&mut tx, context).await? {
        match join(&mut tx, state, talk, me, true).await? {
            Joined::Full => return Err(too_large()),
            // Back in it they'd be shown to the others: a suspended viewer
            // opens only a talk they are in.
            Joined::Now => viewer.roles.check_not_suspended()?,
            Joined::Already | Joined::Stayed => {}
        }
        tx.commit().await?;
        return Ok((talk, false));
    }
    // Starting it brings everyone in, which a limited standing refuses as it
    // does starting any conversation.
    check_runs(state, viewer)?;
    // Everyone who belongs is in it from the start: no more than a talk
    // may have. Counted up to one past it.
    let belong = belonging(&mut tx, context, max).await?;
    if belong > max {
        return Err(too_large());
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
    add_members(&mut tx, talk, context).await?;
    let everyone = members(&mut tx, talk).await?;
    announce(&mut tx, &everyone, talk).await?;
    tx.commit().await?;
    Ok((talk, true))
}

/// The title a talk starts with: the group's name or the event's title,
/// when `me` belongs to it.
async fn context_title(tx: &mut PgConnection, context: Context, me: Id) -> Result<Option<String>> {
    Ok(match context {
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
                 AND NOT EXISTS (SELECT 1 FROM profiles g WHERE g.id = c.context_id AND g.status = 'deleted')
                 AND (c.author_id = $2
                      OR EXISTS (SELECT 1 FROM event_attendees a WHERE a.event_id = e.id AND a.profile_id = $2))"#,
            event.get(),
            me.get(),
        )
        .fetch_optional(&mut *tx)
        .await?,
    })
}

/// How many belong to `context`, counted up to one past `max`.
async fn belonging(tx: &mut PgConnection, context: Context, max: i64) -> Result<i64> {
    Ok(match context {
        Context::Group(group) => sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM (SELECT 1 FROM group_members
                                             WHERE group_id = $1 AND status = 'active' LIMIT $2::bigint + 1) g"#,
            group.get(),
            max,
        )
        .fetch_one(&mut *tx)
        .await?,
        Context::Event(event) => sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM (SELECT author_id FROM content WHERE id = $1
                                             UNION SELECT profile_id FROM (
                                                 SELECT profile_id FROM event_attendees WHERE event_id = $1
                                                 LIMIT $2::bigint + 1) a) e"#,
            event.get(),
            max,
        )
        .fetch_one(&mut *tx)
        .await?,
    })
}

/// Puts everyone who belongs to `context` in its new talk.
async fn add_members(tx: &mut PgConnection, talk: Id, context: Context) -> Result<()> {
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
    Ok(())
}

async fn opened(
    state: &AppState,
    viewer: &Viewer,
    context: Context,
) -> ApiResult<(StatusCode, Json<Conversation>)> {
    let me = viewer.require_profile()?;
    let (talk, created) = open(state, viewer, context).await?;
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
/// leaves, is removed or banned is out, and who may write follows the
/// group's post policy; its owner, admins and moderators delete the
/// messages of those below them. A talk has at most
/// `messages.max_talk_members` members. Deleting the group deletes it.
#[utoipa::path(
    put, path = "/groups/{id}/conversation", tag = "messages", operation_id = "openGroupConversation",
    params(("id" = Id, Path, description = "The group's profile id.")),
    responses(
        (status = 200, description = "The talk there was.", body = Conversation),
        (status = 201, body = Conversation),
        (status = 403, description = "A limited standing starts no talk, and `account_suspended` doesn't get back in one.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such group, or the viewer isn't an active member of it.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`talk_too_large`: the group has more active members than a talk may have (`messages.max_talk_members`), or its talk is full.", body = Problem, content_type = "application/problem+json"),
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
        (status = 403, description = "As for `openGroupConversation`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such event, or the viewer neither organizes nor answered it.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`talk_too_large`: more answered it than a talk may have members, or its talk is full.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn open_event_talk(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<(StatusCode, Json<Conversation>)> {
    opened(&state, &viewer, Context::Event(id)).await
}
