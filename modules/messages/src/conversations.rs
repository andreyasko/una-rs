//! Conversations: starting, listing, renaming, hiding, leaving, members,
//! read markers and typing.

use std::collections::HashSet;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::Acl;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{Contact, FieldAudience, Looker, Place, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::messages;
use crate::view::{self, Conversation, ConversationKind, ConversationRole, Row};
use crate::{MessagesSettings, kinds, permissions};

const MAX_TITLE: usize = 100;
/// Typing is announced at most this often per member.
const TYPING_EVERY_SECS: f64 = 2.0;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_conversations, start_conversation))
        .routes(routes!(
            get_conversation,
            update_conversation,
            hide_conversation
        ))
        .routes(routes!(add_members))
        .routes(routes!(remove_member))
        .routes(routes!(read_conversation))
        .routes(routes!(clear_conversation))
        .routes(routes!(typing))
        .routes(routes!(unread_conversations))
}

/// The viewer's place in a conversation they're a current member of.
pub(crate) struct Membership {
    pub(crate) kind: ConversationKind,
    pub(crate) role: ConversationRole,
    /// May delete others' messages (`messages_moderator`): a group
    /// conversation's owner, or the moderators of a talk's group or event.
    pub(crate) moderates: bool,
    /// May write, as far as a talk's group says (`messages_context_writer`).
    pub(crate) writes: bool,
    /// The member's history starts after this message; 0 when they never
    /// cleared it.
    pub(crate) cleared: i64,
    /// A group's or an event's talk, whose members follow it.
    pub(crate) context: bool,
}

impl Membership {
    /// 409 for a talk of a group or an event, whose members, owner and
    /// title nobody changes here.
    pub(crate) fn own_members(&self) -> Result<()> {
        if self.context {
            return Err(Error::conflict("context_conversation"));
        }
        Ok(())
    }
}

/// Refuses someone suspended, unconfirmed or waiting for approval what the
/// owner or a moderator of a conversation does there while that lasts,
/// unless they could start one now.
pub(crate) fn check_runs(state: &AppState, viewer: &Viewer) -> Result<()> {
    state
        .ext::<Acl>()
        .check_change_own(&viewer.roles, permissions::START)
}

/// The profile's membership, or 404: a current member, and, in a talk of a
/// group or an event, one of the group's or event's now
/// (`messages_context_member`), so leaving or being removed counts before
/// the talk's own row follows. With `lock`, the conversation is locked
/// until the transaction ends, so membership changes are serial.
pub(crate) async fn membership(
    conn: &mut PgConnection,
    conversation: Id,
    profile: Id,
    lock: bool,
) -> Result<Membership> {
    let row = if lock {
        sqlx::query!(
            r#"SELECT c.kind AS "kind: ConversationKind", m.role AS "role: ConversationRole",
                      coalesce(m.cleared_message_id, 0) AS "cleared!",
                      (c.group_id IS NOT NULL OR c.event_id IS NOT NULL) AS "context!",
                      coalesce(messages_moderator(c.id, m.profile_id), false) AS "moderates!",
                      coalesce(messages_context_writer(c.id, m.profile_id), false) AS "writes!"
               FROM conversations c JOIN conversation_members m ON m.conversation_id = c.id
               WHERE c.id = $1 AND m.profile_id = $2 AND m.left_at IS NULL
                 AND ((c.group_id IS NULL AND c.event_id IS NULL) OR coalesce(messages_context_member(c.id, m.profile_id), false))
               FOR UPDATE OF c"#,
            conversation.get(),
            profile.get(),
        )
        .fetch_optional(&mut *conn)
        .await?
        .map(|r| Membership {
            kind: r.kind,
            role: r.role,
            moderates: r.moderates,
            writes: r.writes,
            cleared: r.cleared,
            context: r.context,
        })
    } else {
        sqlx::query!(
            r#"SELECT c.kind AS "kind: ConversationKind", m.role AS "role: ConversationRole",
                      coalesce(m.cleared_message_id, 0) AS "cleared!",
                      (c.group_id IS NOT NULL OR c.event_id IS NOT NULL) AS "context!",
                      coalesce(messages_moderator(c.id, m.profile_id), false) AS "moderates!",
                      coalesce(messages_context_writer(c.id, m.profile_id), false) AS "writes!"
               FROM conversations c JOIN conversation_members m ON m.conversation_id = c.id
               WHERE c.id = $1 AND m.profile_id = $2 AND m.left_at IS NULL
                 AND ((c.group_id IS NULL AND c.event_id IS NULL) OR coalesce(messages_context_member(c.id, m.profile_id), false))"#,
            conversation.get(),
            profile.get(),
        )
        .fetch_optional(&mut *conn)
        .await?
        .map(|r| Membership {
            kind: r.kind,
            role: r.role,
            moderates: r.moderates,
            writes: r.writes,
            cleared: r.cleared,
            context: r.context,
        })
    };
    row.ok_or(Error::not_found("conversation"))
}

/// The current members.
pub(crate) async fn members(conn: &mut PgConnection, conversation: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT profile_id AS "id: Id" FROM conversation_members
           WHERE conversation_id = $1 AND left_at IS NULL"#,
        conversation.get(),
    )
    .fetch_all(conn)
    .await?)
}

/// Marks the conversation changed for every current member (their
/// change stream, and connections holding it), returning them.
pub(crate) async fn touch(conn: &mut PgConnection, conversation: Id) -> Result<Vec<Id>> {
    sqlx::query!(
        "UPDATE conversations SET updated_at = now() WHERE id = $1",
        conversation.get()
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        r#"UPDATE conversation_members SET xact = pg_current_xact_id()
           WHERE conversation_id = $1 AND left_at IS NULL
           RETURNING profile_id AS "id: Id""#,
        conversation.get(),
    )
    .fetch_all(conn)
    .await?)
}

/// Tells `profiles` the conversation changed.
pub(crate) async fn announce(
    conn: &mut PgConnection,
    profiles: &[Id],
    conversation: Id,
) -> Result<()> {
    una_realtime::publish_many(
        conn,
        profiles,
        kinds::CONVERSATION,
        json!({ "conversation_id": conversation }),
    )
    .await
}

/// What a block changes in the conversations of the one blocking: their
/// direct conversation with the one blocked is hidden from them (it
/// comes back when either writes, which a block stops, or when they start
/// it again), and the group conversations both are in look different to
/// them (their last message and unread count leave the blocked out). The
/// one blocked sees nothing change. Run again, it changes nothing more;
/// once the block is gone, it hides nothing.
pub(crate) async fn blocked(state: &AppState, blocker: Id, blocked: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let hidden = sqlx::query_scalar!(
        r#"UPDATE conversation_members m SET hidden_at = now()
           FROM conversations c
           WHERE c.id = m.conversation_id AND c.kind = 'direct'
             AND c.direct_low = LEAST($1::bigint, $2::bigint) AND c.direct_high = GREATEST($1::bigint, $2::bigint)
             AND m.profile_id = $1 AND m.left_at IS NULL AND m.hidden_at IS NULL
             AND EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $1 AND blocked_id = $2)
           RETURNING m.conversation_id AS "id: Id""#,
        blocker.get(),
        blocked.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    let shared = restamp_shared(&mut tx, blocker, blocked).await?;
    for conversation in hidden.into_iter().chain(shared) {
        announce(&mut tx, &[blocker], conversation).await?;
    }
    look_again_at_direct(&mut tx, blocker, blocked).await?;
    tx.commit().await?;
    Ok(())
}

/// Connections holding the direct conversation of the two look at it
/// again: who may write in it (`viewer.can_send`) changed with a block.
async fn look_again_at_direct(conn: &mut PgConnection, one: Id, other: Id) -> Result<()> {
    sqlx::query!(
        "SELECT una_notify_items(ARRAY(
             SELECT id FROM conversations
             WHERE kind = 'direct' AND direct_low = LEAST($1::bigint, $2::bigint)
               AND direct_high = GREATEST($1::bigint, $2::bigint)))",
        one.get(),
        other.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// What lifting a block changes: the group conversations both are in look
/// as they did to the one who blocked. The direct one stays hidden until
/// either writes or it is started again.
pub(crate) async fn unblocked(state: &AppState, blocker: Id, blocked: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    for conversation in restamp_shared(&mut tx, blocker, blocked).await? {
        announce(&mut tx, &[blocker], conversation).await?;
    }
    look_again_at_direct(&mut tx, blocker, blocked).await?;
    tx.commit().await?;
    Ok(())
}

/// Writes `profile`'s rows of the group conversations `other` is in too,
/// so the change stream sends them again. Answers which.
async fn restamp_shared(conn: &mut PgConnection, profile: Id, other: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"UPDATE conversation_members m SET hidden_at = m.hidden_at
           FROM conversations c
           WHERE c.id = m.conversation_id AND c.kind = 'group' AND m.profile_id = $1 AND m.left_at IS NULL
             AND EXISTS (SELECT 1 FROM conversation_members o
                         WHERE o.conversation_id = m.conversation_id AND o.profile_id = $2 AND o.left_at IS NULL)
           RETURNING m.conversation_id AS "id: Id""#,
        profile.get(),
        other.get(),
    )
    .fetch_all(conn)
    .await?)
}

/// The problem for writing to `others` across a block: `403 blocked` when
/// `profile` blocks one of them, and when one of them blocks `profile`,
/// `403 contact_restricted`, what a profile that doesn't take messages
/// from it answers, so the one blocked isn't told of the block. `None`
/// when there's no block either way. Under the pairs' locks
/// ([`una_graph::lock_pairs`]): called in the write's transaction, which
/// holds them until it commits.
pub(crate) async fn block_refusal(
    conn: &mut PgConnection,
    profile: Id,
    others: &[Id],
) -> Result<Option<Error>> {
    una_graph::lock_pairs(&mut *conn, profile, others).await?;
    let ids: Vec<i64> = others.iter().map(|id| id.get()).collect();
    let row = sqlx::query!(
        r#"SELECT EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $1 AND blocked_id = ANY($2)) AS "blocks!",
                  EXISTS (SELECT 1 FROM blocks WHERE blocked_id = $1 AND blocker_id = ANY($2)) AS "blocked_by!""#,
        profile.get(),
        &ids,
    )
    .fetch_one(conn)
    .await?;
    Ok(if row.blocks {
        Some(Error::forbidden("blocked"))
    } else if row.blocked_by {
        Some(Error::forbidden("contact_restricted"))
    } else {
        None
    })
}

/// 404 unless every one of `ids`, each named once, is an active person or
/// organization of `place`. Answers who each takes messages from, for
/// [`una_identity::require_contact`].
async fn require_active(conn: &mut PgConnection, place: Place, ids: &[Id]) -> Result<Vec<Contact>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let found = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.account_id AS "account_id: Id",
                  p.contactable_by AS "contactable_by: FieldAudience"
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = ANY($1) AND p.status = 'active' AND p.kind <> 'group' AND a.status = 'active'
             AND p.workspace_id = $2 AND ($3::bigint IS NULL OR workspace_guest_sees($3, p.id))"#,
        &raw,
        place.workspace.get(),
        place.guest.map(Id::get),
    )
    .fetch_all(conn)
    .await?;
    if found.len() == ids.len() {
        Ok(found
            .into_iter()
            .map(|row| Contact {
                profile: row.id,
                account: row.account_id,
                contactable_by: row.contactable_by,
            })
            .collect())
    } else {
        Err(Error::not_found("profile"))
    }
}

/// `ids` without repeats, in order.
fn distinct(ids: &[Id]) -> Vec<Id> {
    let mut seen = HashSet::new();
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

fn too_many(settings: &MessagesSettings, field: &'static str) -> Error {
    Error::invalid(
        field,
        "too_many",
        format!(
            "A conversation has at most {} members.",
            settings.max_members
        ),
    )
}

/// Trimmed, `None` when blank, at most 100 characters.
/// Trimmed, and `None` when blank.
fn title(text: Option<&str>) -> std::result::Result<Option<String>, Vec<FieldError>> {
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    let mut checks = Checks::default();
    checks.fail_if(
        text.is_some_and(|t| t.chars().count() > MAX_TITLE),
        "title",
        "too_long",
        "Use at most 100 characters.",
    );
    checks.finish(text.map(str::to_owned))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConversationFilter {
    #[default]
    All,
    /// With messages the viewer hasn't read.
    Unread,
    Starred,
    /// Holding messages the viewer saved and still sees.
    Saved,
    /// With messages the viewer hasn't read that mention them (`mentions`
    /// above 0).
    Mentions,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ConversationListQuery {
    #[serde(default)]
    #[param(inline)]
    pub filter: ConversationFilter,
    /// Only those whose title, or the name or handle of another current
    /// member, has these characters (1 to 100, any case, no control
    /// characters).
    pub q: Option<String>,
    pub cursor: Option<String>,
    /// 1 to 100; 20 when absent.
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

/// `q` as an `ILIKE` pattern finding it anywhere: `None` when blank, 422
/// when longer than 100 characters or with a control character.
fn name_pattern(q: Option<&str>) -> Result<Option<String>> {
    let Some(q) = q else {
        return Ok(None);
    };
    let q = crate::messages::search_text(q, "Search for a name, without control characters.")?;
    if q.is_empty() {
        return Ok(None);
    }
    if q.chars().count() > 100 {
        return Err(Error::invalid(
            "q",
            "invalid_length",
            "Search for 1 to 100 characters.",
        ));
    }
    let escaped = una_core::escape_like(q);
    Ok(Some(format!("%{escaped}%")))
}

/// The viewer's conversations, the one with the newest message first.
/// Groups the viewer left aren't listed, nor are hidden conversations but
/// with `filter=saved`, which lists every conversation holding messages
/// the viewer saved and sees in `listSavedMessages`. The last
/// message is looked for among the newest 200, as `view::rows_for`
/// explains.
#[utoipa::path(
    get, path = "/conversations", tag = "messages", operation_id = "listConversations",
    params(ConversationListQuery),
    responses(
        (status = 200, body = Page<Conversation>),
        (status = 422, description = "`invalid_length`: `q` is over 100 characters; `invalid`: it has a control character.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_conversations(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ConversationListQuery>,
) -> ApiResult<Json<Page<Conversation>>> {
    let me = viewer.require_profile()?;
    let pattern = name_pattern(query.q.as_deref())?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    if query.filter == ConversationFilter::Saved {
        return Ok(Json(
            list_saved(&state, me, &request, after, pattern.as_deref()).await?,
        ));
    }
    let rows = inbox_rows(&state, me, query.filter, &request, after, pattern).await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor(r.sort_at, r.id));
    let items = view::render(&state, page.items).await?;
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

/// A page of the inbox: the viewer's conversations, the one with the
/// newest message first, as `filter` and `pattern` narrow them.
async fn inbox_rows(
    state: &AppState,
    me: Id,
    filter: ConversationFilter,
    request: &PageRequest,
    after: Option<Cursor>,
    pattern: Option<String>,
) -> Result<Vec<Row>> {
    Ok(sqlx::query_as!(
        Row,
        r#"SELECT m.profile_id AS "profile_id!: Id", c.id AS "id!: Id", c.kind AS "kind!: ConversationKind",
                  c.title, c.created_at AS "created_at!", c.updated_at AS "updated_at!",
                  m.role AS "role!: ConversationRole", m.muted AS "muted!", m.starred AS "starred!",
                  m.last_read_message_id AS "last_read_message_id: Id",
                  m.cleared_message_id AS "cleared_message_id: Id", m.hidden_at IS NOT NULL AS "hidden!",
                  c.group_id AS "group_id: Id", c.event_id AS "event_id: Id",
                  m.last_message_at AS "sort_at!",
                  lm.id AS "lm_id?: Id", lm.author_id AS "lm_author_id?: Id", lm.body_text AS "lm_text?",
                  lm.created_at AS "lm_created_at?", lm.deleted_at IS NOT NULL AS "lm_deleted?",
                  u.n AS "unread!", mn.n AS "mentions!",
                  CASE WHEN c.kind = 'direct' AND EXISTS (SELECT 1 FROM blocks b
                                                         WHERE b.blocker_id = m.profile_id AND b.blocked_id = o.profile_id)
                         THEN 'blocked'
                       WHEN c.kind = 'direct' AND EXISTS (SELECT 1 FROM blocks b
                                                         WHERE b.blocker_id = o.profile_id AND b.blocked_id = m.profile_id)
                         THEN 'contact_restricted'
                       WHEN NOT coalesce(messages_context_writer(c.id, m.profile_id), false) THEN 'admins_only'
                  END AS "send_refusal?",
                  o.last_read_message_id AS "other_read_message_id?: Id"
           FROM conversation_members m
           JOIN conversations c ON c.id = m.conversation_id
           -- A direct conversation's other member.
           LEFT JOIN conversation_members o
             ON c.kind = 'direct' AND o.conversation_id = c.id
            AND o.profile_id = CASE WHEN c.direct_low = m.profile_id THEN c.direct_high ELSE c.direct_low END
           LEFT JOIN LATERAL (
               SELECT r.id, r.author_id, r.body_text, r.created_at, r.deleted_at FROM (
                   SELECT x.id, x.author_id, x.body_text, x.created_at, x.deleted_at FROM messages x
                   WHERE x.conversation_id = c.id AND x.id <= c.last_message_id
                     AND x.id > coalesce(m.cleared_message_id, 0)
                   ORDER BY x.id DESC LIMIT 200
               ) r
               WHERE c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                     WHERE b.blocker_id = m.profile_id AND b.blocked_id = r.author_id)
               ORDER BY r.id DESC LIMIT 1
           ) lm ON true
           CROSS JOIN LATERAL (
               SELECT count(*) AS n FROM (
                   SELECT 1 FROM messages x
                   WHERE m.last_other_message_id > coalesce(m.last_read_message_id, 0)
                     AND x.conversation_id = m.conversation_id AND x.id > coalesce(m.last_read_message_id, 0)
                     AND x.author_id IS DISTINCT FROM m.profile_id AND x.deleted_at IS NULL
                     AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                          WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id))
                   ORDER BY x.id LIMIT 99
               ) y
           ) u
           CROSS JOIN LATERAL (
               SELECT count(*) AS n FROM (
                   SELECT 1 FROM message_mentions mm JOIN messages x ON x.id = mm.message_id
                   WHERE mm.profile_id = m.profile_id AND mm.conversation_id = m.conversation_id
                     AND mm.message_id > coalesce(m.last_read_message_id, 0) AND x.deleted_at IS NULL
                     AND NOT EXISTS (SELECT 1 FROM blocks b
                                     WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id)
                   ORDER BY mm.message_id LIMIT 99
               ) y
           ) mn
           WHERE m.profile_id = $1 AND m.left_at IS NULL AND m.hidden_at IS NULL
             AND (NOT $2 OR m.starred) AND (NOT $3 OR u.n > 0) AND (NOT $8 OR mn.n > 0)
             AND ((c.group_id IS NULL AND c.event_id IS NULL) OR coalesce(messages_context_member(c.id, m.profile_id), false))
             AND ($7::text IS NULL OR c.title ILIKE $7 OR EXISTS (
                 SELECT 1 FROM conversation_members o JOIN profiles p ON p.id = o.profile_id
                 WHERE o.conversation_id = m.conversation_id AND o.left_at IS NULL AND o.profile_id <> m.profile_id
                   AND (p.display_name ILIKE $7 OR p.handle::text ILIKE $7)))
             AND (m.last_message_at, m.conversation_id) < (COALESCE($4::timestamptz, 'infinity'), $5)
           ORDER BY m.last_message_at DESC, m.conversation_id DESC LIMIT $6"#,
        me.get(),
        filter == ConversationFilter::Starred,
        filter == ConversationFilter::Unread,
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        request.fetch_limit(),
        pattern,
        filter == ConversationFilter::Mentions,
    )
    .fetch_all(state.db().ro())
    .await?)
}

/// The viewer's conversations holding messages they saved and still see
/// (`listSavedMessages`), hidden ones too, in the inbox's order. A page is
/// its conversations' ids, from the viewer's memberships, then their rows:
/// the inbox's index holds only conversations the viewer hasn't hidden, and
/// these are fewer than the inbox's.
async fn list_saved(
    state: &AppState,
    me: Id,
    request: &PageRequest,
    after: Option<Cursor>,
    pattern: Option<&str>,
) -> Result<Page<Conversation>> {
    let found = sqlx::query!(
        r#"SELECT m.conversation_id AS "id!: Id", m.last_message_at AS "sort_at!"
           FROM conversation_members m
           JOIN conversations c ON c.id = m.conversation_id
           WHERE m.profile_id = $1 AND m.left_at IS NULL
             AND (m.last_message_at, m.conversation_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
             AND ((c.group_id IS NULL AND c.event_id IS NULL) OR coalesce(messages_context_member(c.id, m.profile_id), false))
             AND EXISTS (
                 SELECT 1 FROM message_saves s JOIN messages x ON x.id = s.message_id
                 WHERE s.profile_id = m.profile_id AND s.conversation_id = m.conversation_id
                   AND s.message_id > coalesce(m.cleared_message_id, 0) AND x.deleted_at IS NULL
                   AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                        WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id)))
             AND ($4::text IS NULL OR c.title ILIKE $4 OR EXISTS (
                 SELECT 1 FROM conversation_members o JOIN profiles p ON p.id = o.profile_id
                 WHERE o.conversation_id = m.conversation_id AND o.left_at IS NULL AND o.profile_id <> m.profile_id
                   AND (p.display_name ILIKE $4 OR p.handle::text ILIKE $4)))
           ORDER BY m.last_message_at DESC, m.conversation_id DESC LIMIT $5"#,
        me.get(),
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        pattern,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let page = Page::from_overfetch(found, request.limit(), |r| Cursor(r.sort_at, r.id));
    let pairs: Vec<(Id, Id)> = page.items.iter().map(|r| (me, r.id)).collect();
    let mut rows = view::rows_for(state, &pairs).await?;
    let place: std::collections::HashMap<Id, usize> =
        pairs.iter().enumerate().map(|(n, p)| (p.1, n)).collect();
    rows.sort_by_key(|r| place.get(&r.id).copied().unwrap_or(usize::MAX));
    Ok(Page {
        items: view::render(state, rows).await?,
        next_cursor: page.next_cursor,
    })
}

/// A conversation to start.
///
/// Strict: a field this server doesn't know is refused with
/// `422 invalid_body`, so check the server's version before sending a
/// field added after 0.5.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewConversation {
    /// Everyone else in it: one profile for a direct conversation, two or
    /// more for a group.
    pub member_ids: Vec<Id>,
    /// A group's name, up to 100 characters. Direct conversations have none.
    pub title: Option<String>,
    /// A first message, as for `sendMessage`.
    pub text: Option<String>,
    /// Uploads for the first message.
    #[serde(default)]
    pub media_ids: Vec<Id>,
}

impl Validate for NewConversation {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.member_ids.is_empty(),
            "member_ids",
            "required",
            "Name someone to talk to.",
        );
        checks.extend(messages::media_errors(&self.media_ids));
        checks.finish(self)
    }
}

/// Starts a conversation, or returns the direct one the viewer already has
/// with that profile (200), shown again if they'd hidden it. A group makes
/// the viewer its owner. `text` or `media_ids` become the first message.
///
/// Each profile named chooses who may start a conversation with it
/// (`contactable_by`: anyone, followers, friends or no one); the viewer's
/// own profiles and staff who may edit any profile always may, and seeing
/// the profile isn't needed. A conversation that exists goes on whatever
/// it is set to.
#[utoipa::path(
    post, path = "/conversations", tag = "messages", operation_id = "startConversation",
    request_body = NewConversation,
    responses(
        (status = 200, description = "The direct conversation that already existed.", body = Conversation),
        (status = 201, body = Conversation),
        (status = 403, description = "`blocked`: the viewer blocks someone named; `permission_denied`; or `contact_restricted`: someone named doesn't take a new conversation from the viewer (their `contactable_by`), or blocks the viewer, which isn't said.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "A member isn't an active profile.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn start_conversation(
    State(state): State<AppState>,
    viewer: Viewer,
    Valid(input): Valid<NewConversation>,
) -> ApiResult<(StatusCode, Json<Conversation>)> {
    let me = viewer.require_profile()?;
    let (id, created) = start(&state, &viewer, input).await?;
    let conversation = view::one(&state, me, id).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(conversation)))
}

/// A checked request to start a conversation.
struct Start {
    me: Id,
    /// Everyone else, once each.
    others: Vec<Id>,
    kind: ConversationKind,
    title: Option<String>,
    first: Option<messages::Prepared>,
}

impl Start {
    fn check(settings: &MessagesSettings, me: Id, input: NewConversation) -> Result<Self> {
        if input.member_ids.len() > settings.max_members as usize {
            return Err(too_many(settings, "member_ids"));
        }
        let others = distinct(&input.member_ids);
        if others.contains(&me) {
            return Err(Error::invalid(
                "member_ids",
                "self",
                "You're in it already; name the others.",
            ));
        }
        if others.len() + 1 > settings.max_members as usize {
            return Err(too_many(settings, "member_ids"));
        }
        let kind = if others.len() == 1 {
            ConversationKind::Direct
        } else {
            ConversationKind::Group
        };
        let title = match kind {
            ConversationKind::Group => title(input.title.as_deref()).map_err(Error::Invalid)?,
            ConversationKind::Direct => None,
        };
        let first = messages::prepare(settings, input.text.as_deref(), &input.media_ids)?;
        Ok(Self {
            me,
            others,
            kind,
            title,
            first,
        })
    }

    /// The direct conversation's two members, lower id first.
    fn pair(&self) -> (Id, Id) {
        (self.me.min(self.others[0]), self.me.max(self.others[0]))
    }
}

/// Starts a conversation as the viewer, or finds the direct one they
/// already have. Answers its id and whether it's new.
pub(crate) async fn start(
    state: &AppState,
    viewer: &Viewer,
    input: NewConversation,
) -> Result<(Id, bool)> {
    let me = viewer.require_profile()?;
    let acl = state.ext::<Acl>();
    acl.check(&viewer.roles, permissions::START)?;
    let settings = state.settings().get::<MessagesSettings>();
    let start = Start::check(&settings, me, input)?;

    let mut conn = state.db().rw().acquire().await?;
    let others = require_active(&mut conn, viewer.place(), &start.others).await?;
    if let Some(refused) = block_refusal(&mut conn, me, &start.others).await? {
        return Err(refused);
    }
    let existing = match start.kind {
        ConversationKind::Direct => direct_between(&mut conn, start.pair()).await?,
        ConversationKind::Group => None,
    };
    // A new conversation needs each of the others to take messages from
    // the viewer (`contactable_by`). One they already have goes on.
    if existing.is_none() {
        una_identity::require_contact(&mut *conn, Looker::signed_in(state, viewer), &others)
            .await?;
    }
    drop(conn);
    if existing.is_none() {
        acl.consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::START,
        )
        .await?;
    }
    if start.first.is_some() {
        acl.consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::SEND,
        )
        .await?;
    }

    let mut tx = state.db().rw().begin().await?;
    // Again under the pairs' locks, now in the write's transaction: a block
    // made since the first check is seen, one being made waits for this.
    if let Some(refused) = block_refusal(&mut tx, me, &start.others).await? {
        return Err(refused);
    }
    let (id, created) = match start.kind {
        ConversationKind::Direct => find_or_create_direct(&mut tx, state, &start, existing).await?,
        ConversationKind::Group => (create_group(&mut tx, state, &start).await?, true),
    };
    if created {
        let everyone = members(&mut tx, id).await?;
        announce(&mut tx, &everyone, id).await?;
    } else {
        let shown = sqlx::query!(
            "UPDATE conversation_members SET hidden_at = NULL
             WHERE conversation_id = $1 AND profile_id = $2 AND hidden_at IS NOT NULL",
            id.get(),
            me.get(),
        )
        .execute(&mut *tx)
        .await?;
        if shown.rows_affected() > 0 {
            announce(&mut tx, &[me], id).await?;
        }
    }
    if let Some(first) = start.first {
        messages::insert(&mut tx, state, viewer, id, first, None).await?;
    }
    tx.commit().await?;
    Ok((id, created))
}

/// The direct conversation: the one found earlier, a new one, or the one a
/// request racing this one created. Answers whether this request made it.
async fn find_or_create_direct(
    conn: &mut PgConnection,
    state: &AppState,
    start: &Start,
    existing: Option<Id>,
) -> Result<(Id, bool)> {
    if let Some(id) = existing {
        return Ok((id, false));
    }
    let pair = start.pair();
    if let Some(id) = create_direct(&mut *conn, state, start.me, pair).await? {
        return Ok((id, true));
    }
    let id = direct_between(conn, pair)
        .await?
        .ok_or(Error::not_found("conversation"))?;
    Ok((id, false))
}

async fn create_group(conn: &mut PgConnection, state: &AppState, start: &Start) -> Result<Id> {
    let id = state.new_id()?;
    sqlx::query!(
        "INSERT INTO conversations (id, kind, title, created_by) VALUES ($1, 'group', $2, $3)",
        id.get(),
        start.title,
        start.me.get(),
    )
    .execute(&mut *conn)
    .await?;
    let ids: Vec<i64> = start.others.iter().map(|o| o.get()).collect();
    sqlx::query!(
        "INSERT INTO conversation_members (conversation_id, profile_id, role)
         SELECT $1::bigint, $2::bigint, 'owner'::conversation_role
         UNION ALL SELECT $1, p, 'member' FROM unnest($3::bigint[]) p",
        id.get(),
        start.me.get(),
        &ids,
    )
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

async fn direct_between(conn: &mut PgConnection, pair: (Id, Id)) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM conversations
           WHERE kind = 'direct' AND direct_low = $1 AND direct_high = $2"#,
        pair.0.get(),
        pair.1.get(),
    )
    .fetch_optional(conn)
    .await?)
}

/// The direct conversation of `pair`, unless one appeared meanwhile.
async fn create_direct(
    conn: &mut PgConnection,
    state: &AppState,
    me: Id,
    pair: (Id, Id),
) -> Result<Option<Id>> {
    let id = state.new_id()?;
    let created = sqlx::query_scalar!(
        r#"INSERT INTO conversations (id, kind, created_by, direct_low, direct_high)
           VALUES ($1, 'direct', $2, $3, $4)
           ON CONFLICT (direct_low, direct_high) WHERE kind = 'direct' DO NOTHING
           RETURNING id AS "id: Id""#,
        id.get(),
        me.get(),
        pair.0.get(),
        pair.1.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    if created.is_some() {
        sqlx::query!(
            "INSERT INTO conversation_members (conversation_id, profile_id) VALUES ($1, $2), ($1, $3)",
            id.get(),
            pair.0.get(),
            pair.1.get(),
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(created)
}

/// A conversation the viewer is in, hidden or not.
#[utoipa::path(
    get, path = "/conversations/{id}", tag = "messages", operation_id = "getConversation",
    params(("id" = Id, Path)),
    responses((status = 200, body = Conversation), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_conversation(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Conversation>> {
    let me = viewer.require_profile()?;
    Ok(Json(view::one(&state, me, id).await?))
}

/// What to change; a field left out stays as it is.
///
/// Strict: a field this server doesn't know is refused with
/// `422 invalid_body`, so check the server's version before sending a
/// field added after 0.5.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConversationChanges {
    /// The group's name; `null` or blank removes it. Its owner only.
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub title: Option<Option<String>>,
    /// The viewer's own: no notifications, still counted as unread.
    pub muted: Option<bool>,
    /// The viewer's own.
    pub starred: Option<bool>,
}

/// The changes, a new title trimmed (and `None` when blank).
impl Validate for ConversationChanges {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let title = match self.title {
            Some(new) => Some(title(new.as_deref())?),
            None => None,
        };
        Ok(Self { title, ..self })
    }
}

/// Renames a group (its owner), or mutes or stars the conversation for the
/// viewer.
#[utoipa::path(
    patch, path = "/conversations/{id}", tag = "messages", operation_id = "updateConversation",
    params(("id" = Id, Path)), request_body = ConversationChanges,
    responses(
        (status = 200, body = Conversation),
        (status = 403, description = "`not_conversation_owner`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`not_a_group`: direct conversations have no title.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_conversation(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(changes): Valid<ConversationChanges>,
) -> ApiResult<Json<Conversation>> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let member = membership(&mut tx, id, me, true).await?;
    if let Some(new_title) = &changes.title {
        member.own_members()?;
        if member.kind != ConversationKind::Group {
            return Err(Error::conflict("not_a_group").into());
        }
        if member.role != ConversationRole::Owner {
            return Err(Error::forbidden("not_conversation_owner").into());
        }
        check_runs(&state, &viewer)?;
        let renamed = sqlx::query!(
            "UPDATE conversations SET title = $2 WHERE id = $1 AND title IS DISTINCT FROM $2",
            id.get(),
            new_title.as_deref(),
        )
        .execute(&mut *tx)
        .await?;
        if renamed.rows_affected() > 0 {
            let everyone = touch(&mut tx, id).await?;
            announce(&mut tx, &everyone, id).await?;
        }
    }
    if changes.muted.is_some() || changes.starred.is_some() {
        let changed = sqlx::query!(
            "UPDATE conversation_members SET muted = coalesce($3, muted), starred = coalesce($4, starred)
             WHERE conversation_id = $1 AND profile_id = $2
               AND (muted IS DISTINCT FROM coalesce($3, muted) OR starred IS DISTINCT FROM coalesce($4, starred))",
            id.get(),
            me.get(),
            changes.muted,
            changes.starred,
        )
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() > 0 {
            announce(&mut tx, &[me], id).await?;
        }
    }
    tx.commit().await?;
    Ok(Json(view::one(&state, me, id).await?))
}

/// "Deletes" a conversation for the viewer: a direct one is hidden until
/// the next message; a group is left. Repeating it changes nothing.
#[utoipa::path(
    delete, path = "/conversations/{id}", tag = "messages", operation_id = "hideConversation",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn hide_conversation(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"SELECT c.kind AS "kind: ConversationKind", m.left_at IS NOT NULL AS "left!"
           FROM conversations c JOIN conversation_members m ON m.conversation_id = c.id
           WHERE c.id = $1 AND m.profile_id = $2
           FOR UPDATE OF c"#,
        id.get(),
        me.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("conversation"))?;
    if row.left {
        return Ok(StatusCode::NO_CONTENT);
    }
    match row.kind {
        ConversationKind::Direct => {
            let hidden = sqlx::query!(
                "UPDATE conversation_members SET hidden_at = now()
                 WHERE conversation_id = $1 AND profile_id = $2 AND hidden_at IS NULL",
                id.get(),
                me.get(),
            )
            .execute(&mut *tx)
            .await?;
            if hidden.rows_affected() > 0 {
                announce(&mut tx, &[me], id).await?;
            }
        }
        ConversationKind::Group => leave(&mut tx, id, me, true).await?,
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes `profile` out of the group, whose row the caller has locked;
/// `by_self` when they leave it themself. An owner who leaves hands the
/// group to the longest-standing member. Out of a talk of a group or an
/// event, which has no owner, only they are told, and whoever has it open.
pub(crate) async fn leave(
    conn: &mut PgConnection,
    conversation: Id,
    profile: Id,
    by_self: bool,
) -> Result<()> {
    let row = sqlx::query!(
        r#"SELECT m.role AS "role: ConversationRole",
                  (c.group_id IS NOT NULL OR c.event_id IS NOT NULL) AS "context!"
           FROM conversation_members m JOIN conversations c ON c.id = m.conversation_id
           WHERE m.conversation_id = $1 AND m.profile_id = $2 AND m.left_at IS NULL"#,
        conversation.get(),
        profile.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(());
    };
    sqlx::query!(
        "UPDATE conversation_members SET left_at = now(), left_by_self = $3, role = 'member'
         WHERE conversation_id = $1 AND profile_id = $2",
        conversation.get(),
        profile.get(),
        by_self,
    )
    .execute(&mut *conn)
    .await?;
    if row.context {
        sqlx::query!(
            "UPDATE conversations SET updated_at = now() WHERE id = $1",
            conversation.get()
        )
        .execute(&mut *conn)
        .await?;
        return announce(conn, &[profile], conversation).await;
    }
    if row.role == ConversationRole::Owner {
        sqlx::query!(
            "UPDATE conversation_members SET role = 'owner'
             WHERE (conversation_id, profile_id) = (
                 SELECT conversation_id, profile_id FROM conversation_members
                 WHERE conversation_id = $1 AND left_at IS NULL
                 ORDER BY joined_at, profile_id LIMIT 1)",
            conversation.get(),
        )
        .execute(&mut *conn)
        .await?;
    }
    let mut told = touch(conn, conversation).await?;
    told.push(profile);
    announce(conn, &told, conversation).await
}

/// Profiles to add to a group.
///
/// Strict: a field this server doesn't know is refused with
/// `422 invalid_body`, so check the server's version before sending a
/// field added after 0.5.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConversationMembersAdd {
    pub profile_ids: Vec<Id>,
}

impl Validate for ConversationMembersAdd {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.profile_ids.is_empty(),
            "profile_ids",
            "required",
            "Name someone to add.",
        );
        checks.finish(self)
    }
}

/// Adds members to a group: its owner only. They see its history from
/// here on as read.
#[utoipa::path(
    post, path = "/conversations/{id}/members", tag = "messages", operation_id = "addConversationMembers",
    params(("id" = Id, Path)), request_body = ConversationMembersAdd,
    responses(
        (status = 200, body = Conversation),
        (status = 403, description = "`not_conversation_owner`, `blocked`: the viewer blocks someone named, or `contact_restricted`: someone named doesn't take messages from the viewer (their `contactable_by`), or blocks the viewer, which isn't said.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`not_a_group`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "No one named, or `too_many` members.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn add_members(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(input): Valid<ConversationMembersAdd>,
) -> ApiResult<Json<Conversation>> {
    let me = viewer.require_profile()?;
    let settings = state.settings().get::<MessagesSettings>();
    if input.profile_ids.len() > settings.max_members as usize {
        return Err(too_many(&settings, "profile_ids").into());
    }
    let mut tx = state.db().rw().begin().await?;
    let member = membership(&mut tx, id, me, true).await?;
    member.own_members()?;
    if member.kind != ConversationKind::Group {
        return Err(Error::conflict("not_a_group").into());
    }
    if member.role != ConversationRole::Owner {
        return Err(Error::forbidden("not_conversation_owner").into());
    }
    check_runs(&state, &viewer)?;
    let current = members(&mut tx, id).await?;
    let new: Vec<Id> = distinct(&input.profile_ids)
        .into_iter()
        .filter(|p| !current.contains(p))
        .collect();
    if current.len() + new.len() > settings.max_members as usize {
        return Err(too_many(&settings, "profile_ids").into());
    }
    if !new.is_empty() {
        let added = require_active(&mut tx, viewer.place(), &new).await?;
        if let Some(refused) = block_refusal(&mut tx, me, &new).await? {
            return Err(refused.into());
        }
        // Being added is being contacted: each takes messages from the owner.
        una_identity::require_contact(&mut *tx, Looker::signed_in(&state, &viewer), &added).await?;
        let ids: Vec<i64> = new.iter().map(|p| p.get()).collect();
        sqlx::query!(
            "INSERT INTO conversation_members
                 (conversation_id, profile_id, last_read_message_id, last_other_message_id, last_message_at)
             SELECT c.id, p, c.last_message_id, c.last_message_id, c.last_message_at
             FROM conversations c, unnest($2::bigint[]) p WHERE c.id = $1
             ON CONFLICT (conversation_id, profile_id) DO UPDATE SET
                 left_at = NULL, left_by_self = false, hidden_at = NULL, role = 'member', joined_at = now(),
                 last_read_message_id = EXCLUDED.last_read_message_id,
                 last_other_message_id = EXCLUDED.last_other_message_id,
                 last_message_at = EXCLUDED.last_message_at",
            id.get(),
            &ids,
        )
        .execute(&mut *tx)
        .await?;
        let everyone = touch(&mut tx, id).await?;
        announce(&mut tx, &everyone, id).await?;
    }
    tx.commit().await?;
    Ok(Json(view::one(&state, me, id).await?))
}

/// Takes a member out of a group: the owner removes anyone, and anyone
/// removes themself (leaving).
#[utoipa::path(
    delete, path = "/conversations/{id}/members/{profile_id}", tag = "messages", operation_id = "removeConversationMember",
    params(("id" = Id, Path), ("profile_id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`not_conversation_owner`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`not_a_group`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn remove_member(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let member = membership(&mut tx, id, me, true).await?;
    if member.kind != ConversationKind::Group {
        return Err(Error::conflict("not_a_group").into());
    }
    if profile != me {
        member.own_members()?;
    }
    if profile != me {
        if member.role != ConversationRole::Owner {
            return Err(Error::forbidden("not_conversation_owner").into());
        }
        check_runs(&state, &viewer)?;
    }
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM conversation_members WHERE conversation_id = $1 AND profile_id = $2) AS "known!""#,
        id.get(),
        profile.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if !known {
        return Err(Error::not_found("member").into());
    }
    leave(&mut tx, id, profile, profile == me).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// How far the viewer has read.
///
/// Strict: a field this server doesn't know is refused with
/// `422 invalid_body`, so check the server's version before sending a
/// field added after 0.5.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConversationRead {
    /// The newest message read. Markers only move forward.
    pub message_id: Id,
}

/// Moves the viewer's read marker forward to `message_id`.
///
/// Read to the end, it cancels the email and push of the conversation's
/// new messages that were still waiting.
#[utoipa::path(
    post, path = "/conversations/{id}/read", tag = "messages", operation_id = "readConversation",
    params(("id" = Id, Path)), request_body = ConversationRead,
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "The message isn't in this conversation.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn read_conversation(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(input): Json<ConversationRead>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let member = membership(&mut tx, id, me, false).await?;
    // In a direct conversation it writes its own row and the other's: taken
    // in one order, as sending a message takes them all. A group's read
    // marker writes its own row alone.
    if member.kind == ConversationKind::Direct {
        lock_members(&mut tx, id).await?;
    }
    let here = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM messages WHERE id = $1 AND conversation_id = $2) AS "here!""#,
        input.message_id.get(),
        id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if !here {
        return Err(Error::invalid(
            "message_id",
            "unknown_message",
            "That message isn't in this conversation.",
        )
        .into());
    }
    let moved = sqlx::query!(
        "UPDATE conversation_members SET last_read_message_id = $3
         WHERE conversation_id = $1 AND profile_id = $2 AND left_at IS NULL
           AND (last_read_message_id IS NULL OR last_read_message_id < $3)",
        id.get(),
        me.get(),
        input.message_id.get(),
    )
    .execute(&mut *tx)
    .await?;
    if moved.rows_affected() > 0 {
        let everyone = members(&mut tx, id).await?;
        una_realtime::publish_many(
            &mut tx,
            &everyone,
            kinds::READ,
            json!({ "conversation_id": id, "profile_id": me, "message_id": input.message_id }),
        )
        .await?;
        // Read to the end: what waits to be emailed or pushed about it
        // doesn't go out.
        crate::notify::caught_up(&mut tx, id, me).await?;
        if member.kind == ConversationKind::Direct {
            // The other member's conversation says how far this one read
            // (`other_read_message_id`): their row is stamped for their
            // change stream, and connections holding it look again.
            sqlx::query!(
                "UPDATE conversation_members SET hidden_at = hidden_at
                 WHERE conversation_id = $1 AND profile_id <> $2 AND left_at IS NULL",
                id.get(),
                me.get(),
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!("SELECT una_notify_items(ARRAY[$1::bigint])", id.get())
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes the live members' rows of a conversation in one order, by profile:
/// what a write that changes more than one of them does first, so two such
/// writes (a message sent, a read marker in a direct conversation) wait for
/// each other rather than deadlock.
pub(crate) async fn lock_members(conn: &mut PgConnection, conversation: Id) -> Result<()> {
    sqlx::query!(
        "SELECT 1 AS one FROM conversation_members
         WHERE conversation_id = $1 AND left_at IS NULL
         ORDER BY profile_id FOR UPDATE",
        conversation.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(())
}

/// Clears the conversation's history for the viewer alone: what they see
/// of it starts after its newest message now, which they've then read. The
/// other members keep theirs. Their search, reactions, mentions and
/// notifications follow: nothing up to that message is found, listed,
/// reacted to or announced to them again, what they saved of it is taken
/// out of their saved messages, and what waited to be emailed or pushed
/// doesn't go out. Clearing again before anything new
/// changes nothing. The viewer's other devices learn of it from the change
/// stream (`viewer.cleared_message_id`) and `messages.cleared`.
#[utoipa::path(
    post, path = "/conversations/{id}/clear", tag = "messages", operation_id = "clearConversation",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Conversation),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn clear_conversation(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Conversation>> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    // Locked, so a message sent meanwhile is either cleared or after it.
    membership(&mut tx, id, me, true).await?;
    let cleared = sqlx::query_scalar!(
        r#"UPDATE conversation_members m
           SET cleared_message_id = c.last_message_id,
               last_read_message_id = GREATEST(coalesce(m.last_read_message_id, 0), c.last_message_id)
           FROM conversations c
           WHERE c.id = m.conversation_id AND m.conversation_id = $1 AND m.profile_id = $2
             AND c.last_message_id IS NOT NULL
             AND m.cleared_message_id IS DISTINCT FROM c.last_message_id
           RETURNING c.last_message_id AS "id!: Id""#,
        id.get(),
        me.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(message) = cleared {
        // What they saved of it goes with it: it isn't theirs to see, nor
        // to take out of their saved ones, any more.
        sqlx::query!(
            "DELETE FROM message_saves WHERE profile_id = $1 AND conversation_id = $2 AND message_id <= $3",
            me.get(),
            id.get(),
            message.get(),
        )
        .execute(&mut *tx)
        .await?;
        una_realtime::publish(
            &mut tx,
            me,
            kinds::CLEARED,
            json!({ "conversation_id": id, "message_id": message }),
        )
        .await?;
        // Everything is read now: what waited to go out about it doesn't.
        crate::notify::caught_up(&mut tx, id, me).await?;
    }
    tx.commit().await?;
    Ok(Json(view::one(&state, me, id).await?))
}

/// Tells the other members the viewer is typing, but those it blocks or is
/// blocked by. Sent at most every two seconds per member; more often is
/// accepted and not passed on.
#[utoipa::path(
    post, path = "/conversations/{id}/typing", tag = "messages", operation_id = "typingInConversation",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`account_suspended`: who may send nothing isn't said to be typing.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn typing(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    // Whoever is suspended sends nothing, and says nothing by typing either.
    viewer.roles.check_not_suspended()?;
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    membership(&mut tx, id, me, false).await?;
    let now = state.clock().now();
    let due = sqlx::query_scalar!(
        r#"INSERT INTO conversation_typing (conversation_id, profile_id, at) VALUES ($1, $2, $3)
           ON CONFLICT (conversation_id, profile_id) DO UPDATE SET at = EXCLUDED.at
           WHERE conversation_typing.at <= EXCLUDED.at - make_interval(secs => $4)
              OR conversation_typing.at > EXCLUDED.at
           RETURNING true AS "due!""#,
        id.get(),
        me.get(),
        now,
        TYPING_EVERY_SECS,
    )
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    if due {
        // Nobody across a block either way is told.
        let others: Vec<Id> = sqlx::query_scalar!(
            r#"SELECT m.profile_id AS "id: Id" FROM conversation_members m
               WHERE m.conversation_id = $1 AND m.left_at IS NULL AND m.profile_id <> $2
                 AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $2 AND b.blocked_id = m.profile_id)
                                                        OR (b.blocker_id = m.profile_id AND b.blocked_id = $2))"#,
            id.get(),
            me.get(),
        )
        .fetch_all(&mut *tx)
        .await?;
        una_realtime::publish_many(
            &mut tx,
            &others,
            kinds::TYPING,
            json!({ "conversation_id": id, "profile_id": me }),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationUnreadCount {
    /// Conversations with messages the viewer hasn't read; hidden ones
    /// aren't counted.
    pub unread: i64,
}

/// How many of the viewer's conversations have unread messages.
#[utoipa::path(
    get, path = "/me/messages/unread-count", tag = "messages", operation_id = "unreadConversations",
    responses((status = 200, body = ConversationUnreadCount)),
)]
async fn unread_conversations(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<ConversationUnreadCount>> {
    let me = viewer.require_profile()?;
    let mut conn = state.db().ro().acquire().await?;
    Ok(Json(ConversationUnreadCount {
        unread: unread_count(&mut conn, me).await?,
    }))
}

/// Conversations of `profile` with messages others wrote after its marker,
/// in a group conversation others it doesn't block; a talk of a group or
/// an event only while they belong to it.
pub(crate) async fn unread_count(conn: &mut PgConnection, profile: Id) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM conversation_members m JOIN conversations c ON c.id = m.conversation_id
           WHERE m.profile_id = $1 AND m.left_at IS NULL AND m.hidden_at IS NULL
             AND m.last_other_message_id > coalesce(m.last_read_message_id, 0)
             AND ((c.group_id IS NULL AND c.event_id IS NULL) OR coalesce(messages_context_member(c.id, m.profile_id), false))
             AND EXISTS (SELECT 1 FROM messages x
                         WHERE x.conversation_id = m.conversation_id AND x.id > coalesce(m.last_read_message_id, 0)
                           AND x.author_id IS DISTINCT FROM m.profile_id AND x.deleted_at IS NULL
                           AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                                WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id)))"#,
        profile.get(),
    )
    .fetch_one(conn)
    .await?)
}
