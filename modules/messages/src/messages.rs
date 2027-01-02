//! Messages: listing, sending, editing and deleting.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::sanitize;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::conversations::{Membership, block_refusal, check_runs, members, membership, touch};
use crate::events::{MessageMentioned, MessageSent};
use crate::view::{self, ConversationKind, Message, MessageMention, MessageReaction, MessageRow};
use crate::{MessagesSettings, kinds, permissions};

/// Uploads one message may carry.
pub const MAX_MEDIA: usize = 10;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_messages, send_message))
        .routes(routes!(search_messages))
        .routes(routes!(get_message, edit_message, delete_message))
        .routes(routes!(react, unreact))
        .routes(routes!(list_reactions))
        .routes(routes!(save, unsave))
        .routes(routes!(list_saved))
}

/// A message's content, checked.
pub(crate) struct Prepared {
    html: String,
    text: String,
    media: Vec<Id>,
}

/// Plain text (no `<`) becomes paragraphs; anything else is rich text.
fn to_html(text: &str) -> String {
    if text.contains('<') {
        return text.to_owned();
    }
    let escaped = text.replace('&', "&amp;").replace('>', "&gt;");
    escaped
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", p.replace("\r\n", "\n").replace('\n', "<br>")))
        .collect()
}

/// The text, sanitized: its HTML and words, both empty when blank.
fn body(settings: &MessagesSettings, text: Option<&str>) -> Result<(String, String)> {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok((String::new(), String::new()));
    };
    let max = settings.max_length as usize;
    let too_long = || Error::invalid("text", "too_long", format!("Use at most {max} characters."));
    // Markup aside, the words count; the whole stays bounded.
    if text.len() > max.saturating_mul(8) {
        return Err(too_long());
    }
    let rich = sanitize(&to_html(text));
    if rich.text.chars().count() > max {
        return Err(too_long());
    }
    if rich.text.trim().is_empty() {
        return Ok((String::new(), String::new()));
    }
    Ok((rich.html, rich.text))
}

/// A message another site's members sent, as `sendMessage` makes one:
/// plain text as paragraphs, rich text sanitized; its HTML and its words,
/// both empty when blank. Not held to `max_length`: what was sent there
/// stays whole.
pub fn imported_body(text: &str) -> (String, String) {
    let text = text.trim();
    if text.is_empty() {
        return (String::new(), String::new());
    }
    let rich = sanitize(&to_html(text));
    if rich.text.trim().is_empty() {
        return (String::new(), String::new());
    }
    (rich.html, rich.text)
}

/// The text and uploads, checked; `None` when there's neither.
/// The cap on a message's uploads, which its body checks.
pub(crate) fn media_errors(media_ids: &[Id]) -> Vec<FieldError> {
    let mut checks = Checks::default();
    checks.fail_if(
        media_ids.len() > MAX_MEDIA,
        "media_ids",
        "too_many",
        format!("Attach at most {MAX_MEDIA}."),
    );
    checks.into_errors()
}

pub(crate) fn prepare(
    settings: &MessagesSettings,
    text: Option<&str>,
    media_ids: &[Id],
) -> Result<Option<Prepared>> {
    let (html, text) = body(settings, text)?;
    let mut media = Vec::new();
    for id in media_ids {
        if !media.contains(id) {
            media.push(*id);
        }
    }
    if text.is_empty() && media.is_empty() {
        return Ok(None);
    }
    Ok(Some(Prepared { html, text, media }))
}

/// Writes a message by the viewer into a conversation they're in: the
/// conversation and every member's row move to it, it's read for the
/// author and shown again for whoever had hidden it, and every member is
/// told.
pub(crate) async fn insert(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    conversation: Id,
    message: Prepared,
    reply_to: Option<Id>,
) -> Result<Id> {
    let me = viewer.require_profile()?;
    check_reply(&mut *conn, conversation, reply_to).await?;
    let id = state.new_id()?;
    let created_at = sqlx::query_scalar!(
        "INSERT INTO messages (id, conversation_id, author_id, body_html, body_text, reply_to_id)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING created_at",
        id.get(),
        conversation.get(),
        me.get(),
        message.html,
        message.text,
        reply_to.map(Id::get),
    )
    .fetch_one(&mut *conn)
    .await?;
    attach_media(&mut *conn, viewer, id, &message.media).await?;
    sqlx::query!(
        "UPDATE conversations SET last_message_id = $2, last_message_at = $3, updated_at = now() WHERE id = $1",
        conversation.get(),
        id.get(),
        created_at,
    )
    .execute(&mut *conn)
    .await?;
    // The members' rows in one order, as every write that takes more than
    // one of them does (`lock_members`): a read marker written meanwhile
    // takes its own row and then the other's, and the two would deadlock.
    crate::conversations::lock_members(&mut *conn, conversation).await?;
    // A member who blocks the author (in a group; a direct conversation
    // takes nothing across a block) doesn't see the message: its row is
    // left as it was, so the conversation isn't moved up its list (nor
    // brought back, were it hidden), and it isn't told.
    let told = sqlx::query!(
        r#"UPDATE conversation_members SET
               last_message_at = $3, hidden_at = NULL,
               last_other_message_id = CASE WHEN profile_id = $4 THEN last_other_message_id ELSE $2 END,
               last_read_message_id = CASE WHEN profile_id = $4 THEN $2 ELSE last_read_message_id END
           WHERE conversation_id = $1 AND left_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM blocks b
                             WHERE b.blocker_id = conversation_members.profile_id AND b.blocked_id = $4)
           RETURNING profile_id AS "profile_id: Id", muted"#,
        conversation.get(),
        id.get(),
        created_at,
        me.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    let everyone: Vec<Id> = told.iter().map(|t| t.profile_id).collect();
    una_realtime::publish_many(
        &mut *conn,
        &everyone,
        kinds::CREATED,
        json!({ "conversation_id": conversation, "message_id": id, "author_id": me }),
    )
    .await?;
    let mentioned = mention(&mut *conn, state, id, conversation, me, &message.text, true).await?;
    // Who is mentioned hears of the message as a mention, not twice.
    let event = MessageSent {
        message_id: id,
        conversation_id: conversation,
        author_id: me,
        recipients: told
            .iter()
            .filter(|t| t.profile_id != me && !t.muted && !mentioned.contains(&t.profile_id))
            .map(|t| t.profile_id)
            .collect(),
    };
    una_kernel::publish(&mut *conn, state.ids(), &event).await?;
    // Writing here is having seen what came before.
    crate::notify::caught_up(&mut *conn, conversation, me).await?;
    Ok(id)
}

/// A reply answers a message in the same conversation.
async fn check_reply(
    conn: &mut PgConnection,
    conversation: Id,
    reply_to: Option<Id>,
) -> Result<()> {
    if let Some(reply) = reply_to {
        let here = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM messages WHERE id = $1 AND conversation_id = $2) AS "here!""#,
            reply.get(),
            conversation.get(),
        )
        .fetch_one(&mut *conn)
        .await?;
        if !here {
            return Err(Error::invalid(
                "reply_to_id",
                "unknown_message",
                "That message isn't in this conversation.",
            ));
        }
    }
    Ok(())
}

/// Claims a new message's uploads and lists them in its order.
async fn attach_media(
    conn: &mut PgConnection,
    viewer: &Viewer,
    id: Id,
    media: &[Id],
) -> Result<()> {
    if !media.is_empty() {
        una_media::claim(&mut *conn, viewer.account_id, media).await?;
        let media: Vec<i64> = media.iter().map(|m| m.get()).collect();
        sqlx::query!(
            "INSERT INTO message_media (message_id, media_id, position)
             SELECT $1, m, (n - 1)::smallint FROM unnest($2::bigint[]) WITH ORDINALITY AS u (m, n)",
            id.get(),
            &media,
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Mentions in a message: its text's `@handles`
/// ([`una_social::extract_mentions`]) that are the conversation's current
/// members the author may mention, the author not one of them and nobody
/// either blocks. Writes them as the message's mentions in place of any it
/// had (an edit), and announces those it didn't have yet
/// (`messages.mentioned`). Answers who was mentioned anew. A `fresh`
/// message, just written, has none to replace.
pub(crate) async fn mention(
    conn: &mut PgConnection,
    state: &AppState,
    message: Id,
    conversation: Id,
    author: Id,
    text: &str,
    fresh: bool,
) -> Result<Vec<Id>> {
    let handles = una_social::extract_mentions(text);
    if handles.is_empty() {
        if fresh {
            return Ok(Vec::new());
        }
        let had = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM message_mentions WHERE message_id = $1) AS "had!""#,
            message.get(),
        )
        .fetch_one(&mut *conn)
        .await?;
        if !had {
            return Ok(Vec::new());
        }
    }
    let new = sqlx::query_scalar!(
        r#"WITH wanted AS (
               SELECT p.id, h AS text FROM unnest($4::text[]) AS h
               JOIN profiles p ON p.handle = h::citext AND p.status = 'active' AND p.kind <> 'group'
               JOIN conversation_members cm
                 ON cm.conversation_id = $2 AND cm.profile_id = p.id AND cm.left_at IS NULL
               WHERE p.id <> $3
                 AND coalesce(messages_context_member($2, p.id), false)
                 AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $3 AND b.blocked_id = p.id)
                                                        OR (b.blocker_id = p.id AND b.blocked_id = $3))
           ), gone AS (
               DELETE FROM message_mentions
               WHERE message_id = $1 AND profile_id NOT IN (SELECT id FROM wanted)
           )
           INSERT INTO message_mentions (message_id, profile_id, conversation_id, text)
           SELECT $1, id, $2, text FROM wanted
           ON CONFLICT (message_id, profile_id) DO NOTHING
           RETURNING profile_id AS "id: Id""#,
        message.get(),
        conversation.get(),
        author.get(),
        &handles,
    )
    .fetch_all(&mut *conn)
    .await?;
    if !new.is_empty() {
        let event = MessageMentioned {
            message_id: message,
            conversation_id: conversation,
            author_id: author,
            mentioned: new.clone(),
        };
        una_kernel::publish(&mut *conn, state.ids(), &event).await?;
    }
    Ok(new)
}

/// When the conversation is direct and its two block each other: `403
/// blocked` to the one who blocks, `403 contact_restricted` to the one
/// blocked (see [`crate::conversations::block_refusal`]). A group
/// conversation takes messages across a block; the one blocking doesn't
/// see them.
async fn check_blocks(
    conn: &mut PgConnection,
    member: &Membership,
    conversation: Id,
    me: Id,
) -> Result<()> {
    if member.kind != ConversationKind::Direct {
        return Ok(());
    }
    let others: Vec<Id> = members(&mut *conn, conversation)
        .await?
        .into_iter()
        .filter(|p| *p != me)
        .collect();
    match block_refusal(conn, me, &others).await? {
        Some(refused) => Err(refused),
        None => Ok(()),
    }
}

/// `403 admins_only` in a talk of a group whose posts are its admins'.
fn check_writes(member: &Membership) -> Result<()> {
    if member.writes {
        Ok(())
    } else {
        Err(Error::forbidden("admins_only"))
    }
}

/// Where a page of messages continues: below an id (older, newest first)
/// or above one (newer, oldest first).
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Cursor {
    Older(Id),
    Newer { newer: Id },
}

/// Which way a page of messages runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MessageOrder {
    /// Newest first: `from` and the messages before it.
    #[default]
    Older,
    /// Oldest first: the messages after `from`.
    Newer,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MessageListQuery {
    /// Opaque cursor from a previous page's `next_cursor`, which goes on the
    /// way that page went; `from` and `order` are then ignored.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// A message to open the history at: with `order=older` the page
    /// starts with it (when the viewer sees it) and goes back; with
    /// `order=newer` it starts after it and goes forward, so the two pages
    /// meet without repeating it. Without it, `older` starts at the newest
    /// message and `newer` at the first.
    pub from: Option<Id>,
    #[serde(default)]
    #[param(inline)]
    pub order: MessageOrder,
}

/// What a reader sees of a conversation's history.
struct Reading {
    /// Whose messages are hidden from the viewer: in a group conversation,
    /// a member doesn't see what the profiles it blocks write, nor the
    /// words of what they replied to.
    hiding: Option<Id>,
    /// The viewer's history starts after this message (`clearConversation`);
    /// 0 for all of it.
    cleared: i64,
    /// The viewer moderates the conversation (`messages_moderator`), so
    /// each message asks whether they may delete it.
    moderates: bool,
    /// The open elevation staff read under when they aren't a member
    /// (`messages.moderate`); each page they are served is audited.
    elevation: Option<una_acl::Elevation>,
}

/// The viewer's place in a conversation's history, or 404 unless they are a
/// current member.
async fn reader(conn: &mut PgConnection, me: Id, id: Id) -> Result<Reading> {
    let member = membership(conn, id, me, false).await?;
    Ok(Reading {
        hiding: (member.kind == ConversationKind::Group).then_some(me),
        cleared: member.cleared,
        moderates: member.moderates,
        elevation: None,
    })
}

/// [`reader`] for staff who aren't a member, holding `messages.moderate`
/// under an open elevation; 404 without one. It asks the primary, so the
/// caller holds no connection meanwhile.
async fn staff_reader(state: &AppState, viewer: &Viewer, id: Id) -> Result<Reading> {
    let Some(elevation) = staff_elevation(state, viewer).await? else {
        return Err(Error::not_found("conversation"));
    };
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM conversations WHERE id = $1) AS "exists!""#,
        id.get()
    )
    .fetch_one(state.db().ro())
    .await?;
    if !exists {
        return Err(Error::not_found("conversation"));
    }
    Ok(Reading {
        hiding: None,
        cleared: 0,
        moderates: false,
        elevation: Some(elevation),
    })
}

/// The viewer's open elevation of the sensitive `messages.moderate`, when
/// they hold it: what lets staff read a conversation they aren't in.
/// Holding it alone opens nothing.
pub(crate) async fn staff_elevation(
    state: &AppState,
    viewer: &Viewer,
) -> Result<Option<una_acl::Elevation>> {
    if !state
        .ext::<Acl>()
        .allows(&viewer.roles, permissions::MODERATE)
    {
        return Ok(None);
    }
    una_acl::elevation::open_for(state.db(), viewer.session_id, permissions::MODERATE).await
}

/// Audits staff reading `messages` of a conversation under `elevation`
/// (`elevation.read`), before they are served: one row for each profile
/// that has been a member, so each finds the read among what is recorded
/// about them, naming the messages read.
async fn audit_staff_read(
    state: &AppState,
    viewer: &Viewer,
    elevation: &una_acl::Elevation,
    conversation: Id,
    messages: &[Id],
) -> Result<()> {
    let mut conn = state.db().rw().acquire().await?;
    let everyone = sqlx::query_scalar!(
        r#"SELECT profile_id AS "id: Id" FROM conversation_members WHERE conversation_id = $1 ORDER BY profile_id"#,
        conversation.get()
    )
    .fetch_all(&mut *conn)
    .await?;
    let reads: Vec<(String, una_acl::Subject)> = everyone
        .into_iter()
        .map(|member| {
            (
                conversation.to_string(),
                una_acl::Subject {
                    profile: Some(member),
                    item: Some(conversation),
                    ..una_acl::Subject::default()
                },
            )
        })
        .collect();
    una_acl::elevation::record_reads(
        &mut conn,
        state.ids(),
        una_acl::Reader {
            account: viewer.account_id,
            profile: viewer.profile_id,
            session: viewer.session_id,
        },
        elevation,
        &reads,
        json!({ "read": "messages", "conversation": conversation, "messages": messages }),
    )
    .await
}

/// A conversation's messages, newest first, or from a message either way
/// (`from`, `order`): for its members, or staff with `messages.moderate`.
/// In a group conversation a member isn't shown the messages of profiles
/// it blocks, and a reply to one shows no words of it; a direct
/// conversation keeps its history across a block.
#[utoipa::path(
    get, path = "/conversations/{id}/messages", tag = "messages", operation_id = "listMessages",
    params(("id" = Id, Path), MessageListQuery),
    responses((status = 200, body = Page<Message>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn list_messages(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(query): Query<MessageListQuery>,
) -> ApiResult<Json<Page<Message>>> {
    let me = viewer.require_profile()?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let (newer, bound) = page_bound(&request, query.order, query.from)?;
    let mut conn = state.db().ro().acquire().await?;
    let reading = match reader(&mut conn, me, id).await {
        Err(Error::NotFound { .. }) => {
            drop(conn);
            let reading = staff_reader(&state, &viewer, id).await?;
            conn = state.db().ro().acquire().await?;
            reading
        }
        reading => reading?,
    };
    let rows = page_rows(&mut conn, id, &request, &reading, me, newer, bound).await?;
    drop(conn);
    let page = Page::from_overfetch(rows, request.limit(), |r| {
        if newer {
            Cursor::Newer { newer: r.id }
        } else {
            Cursor::Older(r.id)
        }
    });
    if let Some(elevation) = &reading.elevation {
        let read: Vec<Id> = page.items.iter().map(|r| r.id).collect();
        audit_staff_read(&state, &viewer, elevation, id, &read).await?;
    }
    let items = view::render_messages(&state, &viewer, page.items).await?;
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

/// Which way the page runs (`true` for newer), and the id it starts past.
fn page_bound(
    request: &PageRequest,
    order: MessageOrder,
    from: Option<Id>,
) -> Result<(bool, Option<i64>)> {
    Ok(match request.after::<Cursor>()? {
        Some(Cursor::Older(id)) => (false, Some(id.get())),
        Some(Cursor::Newer { newer }) => (true, Some(newer.get())),
        None => match order {
            // `from` itself is on the older page.
            MessageOrder::Older => (false, from.map(|f| f.get().saturating_add(1))),
            MessageOrder::Newer => (true, from.map(Id::get)),
        },
    })
}

/// A page of the conversation's messages, as `reading` lets the viewer see them.
async fn page_rows(
    conn: &mut PgConnection,
    id: Id,
    request: &PageRequest,
    reading: &Reading,
    me: Id,
    newer: bool,
    bound: Option<i64>,
) -> Result<Vec<MessageRow>> {
    // The page's ids one way or the other (the branch not asked for reads
    // nothing), then the page itself in that order. A bound that isn't
    // there is the end it stands for rather than `$2 IS NULL OR`, so it is
    // the index's condition in a generic plan too, which a jump far back
    // (`from` at an old search hit) would otherwise read up to.
    Ok(sqlx::query_as!(
        MessageRow,
        r#"SELECT m.id AS "id!: Id", m.conversation_id AS "conversation_id!: Id", m.author_id AS "author_id?: Id",
                  m.body_html AS "body_html!", m.body_text AS "body_text!", m.created_at AS "created_at!",
                  m.edited_at AS "edited_at?", m.deleted_at IS NOT NULL AS "deleted!",
                  r.id AS "reply_id?: Id", r.author_id AS "reply_author_id?: Id", r.body_text AS "reply_text?",
                  r.deleted_at IS NOT NULL AS "reply_deleted?",
                  (EXISTS (SELECT 1 FROM blocks b WHERE b.blocker_id = $4 AND b.blocked_id = r.author_id)
                   OR coalesce(r.id <= $7, false)) AS "reply_hidden!",
                  ARRAY(SELECT media_id FROM message_media mm WHERE mm.message_id = m.id ORDER BY mm.position)
                      AS "media_ids!",
                  COALESCE((
                      SELECT jsonb_agg(jsonb_build_object('emoji', x.emoji, 'count', x.n, 'mine', x.mine)
                                       ORDER BY x.first, x.emoji)
                      FROM (SELECT min(mr.emoji) AS emoji, count(*) AS n, bool_or(mr.profile_id = $5) AS mine,
                                   min(mr.created_at) AS first
                            FROM message_reactions mr
                            WHERE mr.message_id = m.id
                              AND NOT EXISTS (SELECT 1 FROM blocks b
                                              WHERE b.blocker_id = $4 AND b.blocked_id = mr.profile_id)
                            GROUP BY replace(mr.emoji, E'\uFE0F', '')) x
                  ), '[]'::jsonb) AS "reactions!: sqlx::types::Json<Vec<MessageReaction>>",
                  COALESCE((
                      SELECT jsonb_agg(jsonb_build_object('profile_id', mm.profile_id::text, 'text', mm.text)
                                       ORDER BY mm.text, mm.profile_id)
                      FROM message_mentions mm WHERE mm.message_id = m.id
                  ), '[]'::jsonb) AS "mentions!: sqlx::types::Json<Vec<MessageMention>>",
                  CASE WHEN $8 THEN coalesce(messages_may_delete(m.conversation_id, $5, m.author_id), false)
                       ELSE false END AS "owner!",
                  EXISTS (SELECT 1 FROM message_saves s WHERE s.profile_id = $5 AND s.message_id = m.id)
                      AS "saved!"
           FROM (
               (SELECT x.id FROM messages x
                WHERE NOT $6 AND x.conversation_id = $1 AND x.id < COALESCE($2::bigint, 9223372036854775807)
                  AND x.id > $7
                  AND NOT EXISTS (SELECT 1 FROM blocks b WHERE b.blocker_id = $4 AND b.blocked_id = x.author_id)
                ORDER BY x.id DESC LIMIT $3)
               UNION ALL
               (SELECT x.id FROM messages x
                WHERE $6 AND x.conversation_id = $1 AND x.id > GREATEST(COALESCE($2::bigint, 0), $7)
                  AND NOT EXISTS (SELECT 1 FROM blocks b WHERE b.blocker_id = $4 AND b.blocked_id = x.author_id)
                ORDER BY x.id LIMIT $3)
           ) p
           JOIN messages m ON m.id = p.id
           LEFT JOIN messages r ON r.id = m.reply_to_id
           ORDER BY CASE WHEN $6 THEN m.id END, m.id DESC"#,
        id.get(),
        bound,
        request.fetch_limit(),
        reading.hiding.map(Id::get),
        me.get(),
        newer,
        reading.cleared,
        reading.moderates,
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A message to send.
///
/// Strict: a field this server doesn't know is refused with
/// `422 invalid_body`, so check the server's version before sending a
/// field added after 0.5.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewMessage {
    /// Plain text, or rich text sanitized to a small allowlist of
    /// formatting tags. Needed unless there are uploads.
    pub text: Option<String>,
    /// The viewer's own uploads not used anywhere yet, up to 10, in order.
    #[serde(default)]
    pub media_ids: Vec<Id>,
    /// A message in the same conversation.
    pub reply_to_id: Option<Id>,
}

impl Validate for NewMessage {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.extend(media_errors(&self.media_ids));
        checks.finish(self)
    }
}

/// Sends a message. It's read for its author, and brings the conversation
/// back for members who had hidden it.
#[utoipa::path(
    post, path = "/conversations/{id}/messages", tag = "messages", operation_id = "sendMessage",
    params(("id" = Id, Path)), request_body = NewMessage,
    responses(
        (status = 201, body = Message),
        (status = 403, description = "`blocked`: the conversation is direct and the viewer blocks the other; `contact_restricted`: it is direct and the other blocks the viewer, which isn't said; or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`empty`, `too_long`, `too_many` uploads, `unknown_media` or `unknown_message`.", body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn send_message(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(input): Valid<NewMessage>,
) -> ApiResult<(StatusCode, Json<Message>)> {
    let me = viewer.require_profile()?;
    acl.check(&viewer.roles, permissions::SEND)?;
    let settings = state.settings().get::<MessagesSettings>();
    let mut conn = state.db().rw().acquire().await?;
    let member = membership(&mut conn, id, me, false).await?;
    check_writes(&member)?;
    check_blocks(&mut conn, &member, id, me).await?;
    drop(conn);
    let message = prepare(&settings, input.text.as_deref(), &input.media_ids)?
        .ok_or_else(|| Error::invalid("text", "empty", "Write something or attach a file."))?;
    acl.consume(
        state.db(),
        viewer.account_id,
        &viewer.roles,
        permissions::SEND,
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    // Locked, so a member leaving meanwhile isn't written to.
    let member = membership(&mut tx, id, me, true).await?;
    check_writes(&member)?;
    check_blocks(&mut tx, &member, id, me).await?;
    let message_id = insert(&mut tx, &state, &viewer, id, message, input.reply_to_id).await?;
    tx.commit().await?;
    let message = view::load_message(&state, &viewer, message_id).await?;
    Ok((StatusCode::CREATED, Json(message)))
}

/// A message's new text.
///
/// Strict: a field this server doesn't know is refused with
/// `422 invalid_body`, so check the server's version before sending a
/// field added after 0.5.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MessageEdit {
    /// As for `sendMessage`.
    pub text: String,
}

/// The message, its conversation and the viewer's membership; 404 unless
/// the viewer is a current member. Locks the conversation until the
/// transaction ends, and reads the message under the lock, so a delete or
/// an edit that committed while this waited for it is seen.
async fn find(
    conn: &mut PgConnection,
    id: Id,
    me: Id,
) -> Result<(Option<Id>, bool, Id, Membership)> {
    // A message never moves to another conversation.
    let conversation = sqlx::query_scalar!(
        r#"SELECT conversation_id AS "id: Id" FROM messages WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("message"))?;
    let member = membership(&mut *conn, conversation, me, true)
        .await
        .map_err(|e| match e {
            Error::NotFound { .. } => Error::not_found("message"),
            e => e,
        })?;
    // Cleared from the member's history: not there for them.
    if id.get() <= member.cleared {
        return Err(Error::not_found("message"));
    }
    let row = sqlx::query!(
        r#"SELECT author_id AS "author_id: Id", deleted_at IS NOT NULL AS "deleted!"
           FROM messages WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("message"))?;
    Ok((row.author_id, row.deleted, conversation, member))
}

/// Those of `profiles` that don't block `author`: who is told of a change
/// to its message. One who blocks it doesn't see the message.
async fn not_blocking(
    conn: &mut PgConnection,
    profiles: &[Id],
    author: Option<Id>,
) -> Result<Vec<Id>> {
    let Some(author) = author else {
        return Ok(profiles.to_vec());
    };
    let ids: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
    Ok(sqlx::query_scalar!(
        r#"SELECT p AS "id!: Id" FROM unnest($1::bigint[]) AS p
           WHERE NOT EXISTS (SELECT 1 FROM blocks b WHERE b.blocker_id = p AND b.blocked_id = $2)"#,
        &ids,
        author.get(),
    )
    .fetch_all(conn)
    .await?)
}

/// Whether `me`, who moderates the conversation, may delete `author`'s
/// message there (`messages_may_delete`): in a group's talk, only of those
/// the group's roles put below them.
async fn may_delete(
    conn: &mut PgConnection,
    conversation: Id,
    me: Id,
    author: Option<Id>,
) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(messages_may_delete($1, $2, $3), false) AS "may!""#,
        conversation.get(),
        me.get(),
        author.map(Id::get),
    )
    .fetch_one(conn)
    .await?)
}

/// Whether the message is its conversation's newest.
async fn is_last(conn: &mut PgConnection, conversation: Id, message: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM conversations WHERE id = $1 AND last_message_id = $2) AS "last!""#,
        conversation.get(),
        message.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// Changes a message's text: its author only, while they may write in the
/// conversation.
#[utoipa::path(
    patch, path = "/messages/{id}", tag = "messages", operation_id = "editMessage",
    params(("id" = Id, Path)), request_body = MessageEdit,
    responses(
        (status = 200, body = Message),
        (status = 403, description = "`not_author`, or `admins_only`: a talk of a group whose posts are its admins', and the viewer isn't one.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn edit_message(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(input): Json<MessageEdit>,
) -> ApiResult<Json<Message>> {
    let me = viewer.require_profile()?;
    let settings = state.settings().get::<MessagesSettings>();
    let (html, text) = body(&settings, Some(&input.text))?;
    if text.is_empty() {
        return Err(Error::invalid("text", "empty", "Write something.").into());
    }
    let mut tx = state.db().rw().begin().await?;
    let (author, deleted, conversation, member) = find(&mut tx, id, me).await?;
    if deleted {
        return Err(Error::not_found("message").into());
    }
    if author != Some(me) {
        return Err(Error::forbidden("not_author").into());
    }
    state
        .ext::<Acl>()
        .check_change_own(&viewer.roles, permissions::SEND)?;
    // Who may no longer write (a talk whose group's posts became its
    // admins') doesn't change what they wrote, nor mention anyone in it.
    check_writes(&member)?;
    sqlx::query!(
        "UPDATE messages SET body_html = $2, body_text = $3, edited_at = now() WHERE id = $1",
        id.get(),
        html,
        text,
    )
    .execute(&mut *tx)
    .await?;
    mention(&mut tx, &state, id, conversation, me, &text, false).await?;
    let everyone = if is_last(&mut tx, conversation, id).await? {
        touch(&mut tx, conversation).await?
    } else {
        members(&mut tx, conversation).await?
    };
    let everyone = not_blocking(&mut tx, &everyone, author).await?;
    una_realtime::publish_many(
        &mut tx,
        &everyone,
        kinds::UPDATED,
        json!({ "conversation_id": conversation, "message_id": id }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(view::load_message(&state, &viewer, id).await?))
}

/// Deletes a message, leaving a tombstone: its author, a group
/// conversation's owner, or in a talk of a group its owner, admins and
/// moderators the messages of those below them, and in an event's its
/// organizer. Its uploads are let go.
#[utoipa::path(
    delete, path = "/messages/{id}", tag = "messages", operation_id = "deleteMessage",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`not_author`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_message(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let (author, deleted, conversation, member) = find(&mut tx, id, me).await?;
    if deleted {
        return Ok(StatusCode::NO_CONTENT);
    }
    if author != Some(me) {
        if !(member.moderates && may_delete(&mut tx, conversation, me, author).await?) {
            return Err(Error::forbidden("not_author").into());
        }
        check_runs(&state, &viewer)?;
    }
    remove(&mut tx, id, author, conversation).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes message `id` of `conversation`, written by `author`, leaving a
/// tombstone, and tells the members; in the caller's transaction, which
/// holds the conversation's lock and decided it may.
pub(crate) async fn remove(
    conn: &mut PgConnection,
    id: Id,
    author: Option<Id>,
    conversation: Id,
) -> Result<()> {
    sqlx::query!(
        "UPDATE messages SET body_html = '', body_text = '', deleted_at = now() WHERE id = $1",
        id.get(),
    )
    .execute(&mut *conn)
    .await?;
    let media = sqlx::query_scalar!(
        r#"DELETE FROM message_media WHERE message_id = $1 RETURNING media_id AS "id: Id""#,
        id.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    una_media::release_pictures(&mut *conn, &media).await?;
    sqlx::query!(
        "DELETE FROM message_reactions WHERE message_id = $1",
        id.get()
    )
    .execute(&mut *conn)
    .await?;
    // Its saves and mentions too; its words leave the search by trigger.
    sqlx::query!("DELETE FROM message_saves WHERE message_id = $1", id.get())
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "DELETE FROM message_mentions WHERE message_id = $1",
        id.get()
    )
    .execute(&mut *conn)
    .await?;
    // Unread counts and the last message may both have changed.
    let everyone = touch(&mut *conn, conversation).await?;
    let everyone = not_blocking(&mut *conn, &everyone, author).await?;
    una_realtime::publish_many(
        &mut *conn,
        &everyone,
        kinds::DELETED,
        json!({ "conversation_id": conversation, "message_id": id }),
    )
    .await?;
    Ok(())
}

/// `emoji` without its variation selectors (U+FE0F), which some keyboards
/// add and others leave out: two reactions are the same emoji when these
/// are equal. The database compares `replace(emoji, E'\uFE0F', '')`.
pub fn bare_reaction(emoji: &str) -> String {
    emoji.chars().filter(|c| *c != '\u{fe0f}').collect()
}

/// The site's reaction `emoji` is, as the site spells it: a variation
/// selector doesn't tell two apart ([`bare_reaction`]). `None` when the
/// site doesn't offer it.
pub fn reaction_of<'a>(reactions: &'a [String], emoji: &str) -> Option<&'a str> {
    let wanted = bare_reaction(emoji);
    reactions
        .iter()
        .find(|r| *r == emoji || bare_reaction(r) == wanted)
        .map(String::as_str)
}

/// The message a reaction is on, or is taken back from: 404 unless the
/// viewer is a current member, and for a deleted message. Locks the
/// conversation until the transaction ends. Answers the message's author,
/// its conversation and the viewer's membership.
async fn reacted_on(
    conn: &mut PgConnection,
    id: Id,
    me: Id,
) -> Result<(Option<Id>, Id, Membership)> {
    let (author, deleted, conversation, member) = find(&mut *conn, id, me).await?;
    if deleted {
        return Err(Error::not_found("message"));
    }
    Ok((author, conversation, member))
}

/// The message as a reaction to it is checked: as [`reacted_on`], and also
/// 404 in a group for a message by a profile the viewer blocks, which they
/// don't see; in a direct conversation, 403 across a block as for sending.
/// Answers the message's author and conversation.
async fn reactable(conn: &mut PgConnection, id: Id, me: Id) -> Result<(Option<Id>, Id)> {
    let (author, conversation, member) = reacted_on(&mut *conn, id, me).await?;
    check_blocks(&mut *conn, &member, conversation, me).await?;
    if member.kind == ConversationKind::Group
        && not_blocking(&mut *conn, &[me], author).await?.is_empty()
    {
        return Err(Error::not_found("message"));
    }
    Ok((author, conversation))
}

/// Whether `me` reacted to the message with `emoji`, however it is spelled.
async fn has_reacted(conn: &mut PgConnection, id: Id, me: Id, emoji: &str) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM message_reactions
                          WHERE message_id = $1 AND profile_id = $2
                            AND replace(emoji, E'\uFE0F', '') = $3) AS "exists!""#,
        id.get(),
        me.get(),
        bare_reaction(emoji),
    )
    .fetch_one(conn)
    .await?)
}

/// Tells the members who see the message, and the reactor's reactions,
/// that its reactions changed.
pub(crate) async fn tell_reacted(
    conn: &mut PgConnection,
    conversation: Id,
    message: Id,
    author: Option<Id>,
    me: Id,
) -> Result<()> {
    let everyone = members(&mut *conn, conversation).await?;
    let everyone = not_blocking(&mut *conn, &everyone, author).await?;
    let everyone = not_blocking(&mut *conn, &everyone, Some(me)).await?;
    una_realtime::publish_many(
        conn,
        &everyone,
        kinds::REACTED,
        json!({ "conversation_id": conversation, "message_id": message }),
    )
    .await
}

/// The emoji members may react to messages with, in the order to offer
/// them (`messages.reactions`).
#[utoipa::path(
    get, path = "/messages/reactions", tag = "messages", operation_id = "listMessageReactions",
    responses((status = 200, body = Vec<String>)),
)]
async fn list_reactions(State(state): State<AppState>, _viewer: Viewer) -> Json<Vec<String>> {
    Json(state.settings().get::<MessagesSettings>().reactions.clone())
}

/// Reacts to a message with one of the site's emoji, once per emoji:
/// doing it again changes nothing. Members who see the message are told
/// (`messages.reacted`).
#[utoipa::path(
    put, path = "/messages/{id}/reactions/{emoji}", tag = "messages", operation_id = "reactToMessage",
    params(
        ("id" = Id, Path),
        ("emoji" = String, Path, description = "One of `listMessageReactions`, percent-encoded."),
    ),
    responses(
        (status = 204),
        (status = 403, description = "`blocked`: the conversation is direct and the viewer blocks the other; `contact_restricted`: it is direct and the other blocks the viewer, which isn't said; or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such message for the viewer: not a member, deleted, or in a group by a profile the viewer blocks.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`not_allowed`: not one of the site's reactions.", body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn react(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path((id, emoji)): Path<(Id, String)>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    acl.check(&viewer.roles, permissions::REACT)?;
    let settings = state.settings().get::<MessagesSettings>();
    let emoji = reaction_of(&settings.reactions, &emoji)
        .ok_or_else(|| {
            Error::invalid(
                "emoji",
                "not_allowed",
                "React with one of the site's reactions.",
            )
        })?
        .to_owned();
    // Checked before the quota is spent, and again under the lock. One
    // already there spends nothing.
    let mut tx = state.db().rw().begin().await?;
    reactable(&mut tx, id, me).await?;
    let already = has_reacted(&mut tx, id, me, &emoji).await?;
    tx.rollback().await?;
    if already {
        return Ok(StatusCode::NO_CONTENT);
    }
    acl.consume(
        state.db(),
        viewer.account_id,
        &viewer.roles,
        permissions::REACT,
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    let (author, conversation) = reactable(&mut tx, id, me).await?;
    // Not beside the same emoji spelled otherwise (the site's list may
    // have changed its spelling since).
    let added = sqlx::query!(
        r#"INSERT INTO message_reactions (message_id, profile_id, emoji)
           SELECT $1, $2, $3
           WHERE NOT EXISTS (SELECT 1 FROM message_reactions
                             WHERE message_id = $1 AND profile_id = $2
                               AND replace(emoji, E'\uFE0F', '') = $4)
           ON CONFLICT DO NOTHING"#,
        id.get(),
        me.get(),
        emoji,
        bare_reaction(&emoji),
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if added > 0 {
        tell_reacted(&mut tx, conversation, id, author, me).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes the viewer's reaction back, also one the site no longer offers,
/// however its variation selectors are spelled; taking back one that isn't
/// there changes nothing. A block doesn't stop it: only who reacted is
/// asked to be a current member.
#[utoipa::path(
    delete, path = "/messages/{id}/reactions/{emoji}", tag = "messages", operation_id = "unreactToMessage",
    params(
        ("id" = Id, Path),
        ("emoji" = String, Path, description = "The emoji reacted with, percent-encoded."),
    ),
    responses(
        (status = 204),
        (status = 404, description = "No such message for the viewer: not a member, or deleted.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn unreact(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, emoji)): Path<(Id, String)>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let (author, conversation, _) = reacted_on(&mut tx, id, me).await?;
    let removed = sqlx::query!(
        r#"DELETE FROM message_reactions
           WHERE message_id = $1 AND profile_id = $2 AND replace(emoji, E'\uFE0F', '') = $3"#,
        id.get(),
        me.get(),
        bare_reaction(&emoji),
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if removed > 0 {
        tell_reacted(&mut tx, conversation, id, author, me).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One message, as `listMessages` shows it: for a current member who sees
/// it. A client refreshes a message with it after a hint (`messages.updated`,
/// `messages.reacted`).
#[utoipa::path(
    get, path = "/messages/{id}", tag = "messages", operation_id = "getMessage",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Message),
        (status = 404, description = "No such message for the viewer: not a member, deleted, or in a group by a profile the viewer blocks.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_message(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Message>> {
    let me = viewer.require_profile()?;
    let seen = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM messages m
               JOIN conversations c ON c.id = m.conversation_id
               JOIN conversation_members cm
                 ON cm.conversation_id = m.conversation_id AND cm.profile_id = $2 AND cm.left_at IS NULL
               WHERE m.id = $1 AND m.deleted_at IS NULL AND m.id > coalesce(cm.cleared_message_id, 0)
                 AND coalesce(messages_context_member(m.conversation_id, $2), false)
                 AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                      WHERE b.blocker_id = $2 AND b.blocked_id = m.author_id))
           ) AS "seen!""#,
        id.get(),
        me.get(),
    )
    .fetch_one(state.db().ro())
    .await?;
    if !seen {
        // Staff read a message of a conversation they aren't in only
        // under an open elevation of `messages.moderate`, audited before
        // it is served; holding the permission alone is a `404`.
        let Some(elevation) = staff_elevation(&state, &viewer).await? else {
            return Err(Error::not_found("message").into());
        };
        let conversation = sqlx::query_scalar!(
            r#"SELECT conversation_id AS "id: Id" FROM messages WHERE id = $1 AND deleted_at IS NULL"#,
            id.get()
        )
        .fetch_optional(state.db().ro())
        .await?
        .ok_or(Error::not_found("message"))?;
        audit_staff_read(&state, &viewer, &elevation, conversation, &[id]).await?;
    }
    Ok(Json(view::load_message(&state, &viewer, id).await?))
}

/// Characters a message search may be.
const SEARCH_CHARS: std::ops::RangeInclusive<usize> = 2..=100;
/// Hits of a conversation's above which a search walks its messages
/// newest first rather than reading every hit.
const SEARCH_HITS: i64 = 2_000;

/// `q` without the spaces around it, or 422 when it has a control
/// character (Postgres takes no NUL in text, and no search needs one).
pub(crate) fn search_text<'a>(q: &'a str, problem: &str) -> Result<&'a str> {
    if q.chars().any(char::is_control) {
        return Err(Error::invalid("q", "invalid", problem.to_owned()));
    }
    Ok(q.trim())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MessageSearchQuery {
    /// Words to find, 2 to 100 characters without control characters:
    /// messages with every word, each word's ending left open ("meet"
    /// finds "meeting") but for a word of one character, which finds only
    /// itself. Of more than ten words, the ten longest are looked for.
    pub q: String,
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Messages of a conversation with the words, newest first: for its
/// current members only (staff who aren't search nothing here). In a group
/// conversation a member doesn't find what profiles it blocks wrote.
/// Deleted messages have no words. Open a hit in its place with
/// `listMessages` and `from`.
#[utoipa::path(
    get, path = "/conversations/{id}/messages/search", tag = "messages", operation_id = "searchMessages",
    params(("id" = Id, Path), MessageSearchQuery),
    responses(
        (status = 200, body = Page<Message>),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_length`: `q` isn't 2 to 100 characters; `invalid`: it has a control character.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn search_messages(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(query): Query<MessageSearchQuery>,
) -> ApiResult<Json<Page<Message>>> {
    let me = viewer.require_profile()?;
    let q = search_text(&query.q, "Search for words, without control characters.")?;
    if !SEARCH_CHARS.contains(&q.chars().count()) {
        return Err(
            Error::invalid("q", "invalid_length", "Search for 2 to 100 characters.").into(),
        );
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Id> = request.after()?;
    let mut conn = state.db().ro().acquire().await?;
    let reading = reader(&mut conn, me, id).await?;
    // The conversation's messages with the words (`message_search_query`
    // in `migrations/*_messages_search.sql`): those the words' index finds,
    // which is planned for all of them and so goes through that index,
    // whatever Postgres guesses of the words, and costs what it finds. For a
    // word more than `SEARCH_HITS` of the conversation's messages have,
    // newest first along the conversation instead, which soon finds a page
    // of them; there the words are matched with the function `@@` stands
    // for, which no index serves. The walk names its conversation as a
    // range of one value, from a subquery, and orders by it: as an
    // equality to `$1`, a custom plan for a conversation the statistics
    // count as large took the equality as the order and walked the whole
    // table's primary key newest first; as an equality to a subquery, it
    // guessed the conversation an average one and read all of it to sort.
    // A range is no equality, so only the conversation's index gives the
    // order, and from a subquery it is guessed at a fixed share of the
    // table, large enough to walk it. Each hit's message is read on its own
    // (`OFFSET 0` keeps it so) rather than by a join that could walk all
    // messages to meet a few hits.
    let found = sqlx::query_scalar!(
        r#"WITH hits AS MATERIALIZED (
               SELECT s.message_id FROM message_search s
               WHERE s.document @@ (SELECT message_search_query($1, $2))
           ), few AS MATERIALIZED (
               SELECT count(*) <= $6::bigint AS few FROM (SELECT 1 FROM hits LIMIT $6::bigint + 1) h
           )
           SELECT p.message_id AS "id!: Id" FROM (
               (SELECT h.message_id FROM hits h
                CROSS JOIN LATERAL (
                    SELECT 1 FROM messages m
                    WHERE m.id = h.message_id AND m.conversation_id = $1 AND m.deleted_at IS NULL
                      AND NOT EXISTS (SELECT 1 FROM blocks b WHERE b.blocker_id = $4 AND b.blocked_id = m.author_id)
                    OFFSET 0) m
                WHERE (SELECT few FROM few) AND h.message_id < COALESCE($3::bigint, 9223372036854775807)
                  AND h.message_id > $7
                ORDER BY h.message_id DESC LIMIT $5)
               UNION ALL
               (SELECT s.message_id FROM message_search s
                CROSS JOIN LATERAL (
                    SELECT 1 FROM messages m
                    WHERE m.id = s.message_id AND m.deleted_at IS NULL
                      AND NOT EXISTS (SELECT 1 FROM blocks b WHERE b.blocker_id = $4 AND b.blocked_id = m.author_id)
                    OFFSET 0) m
                WHERE NOT (SELECT few FROM few) AND s.conversation_id >= (SELECT $1::bigint)
                  AND s.conversation_id <= (SELECT $1::bigint)
                  AND s.message_id < COALESCE($3::bigint, 9223372036854775807) AND s.message_id > $7
                  AND ts_match_vq(s.document, (SELECT message_search_query($1, $2)))
                ORDER BY s.conversation_id, s.message_id DESC LIMIT $5)
           ) p
           ORDER BY p.message_id DESC"#,
        id.get(),
        q,
        after.map(Id::get),
        reading.hiding.map(Id::get),
        request.fetch_limit(),
        SEARCH_HITS,
        reading.cleared,
    )
    .fetch_all(&mut *conn)
    .await?;
    drop(conn);
    let page = Page::from_overfetch(found, request.limit(), |id| *id);
    let rows = view::rows_by_ids(&state, me, &page.items).await?;
    let items = view::render_messages(&state, &viewer, rows).await?;
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

/// The message as one saves it: as for a reaction, 404 unless the viewer is
/// a current member and the message isn't deleted, and also in a group for
/// a message by a profile the viewer blocks, which they don't see. A
/// direct conversation's history is read across a block, and saved too.
/// Locks the conversation until the transaction ends. Answers the
/// message's conversation.
async fn savable(conn: &mut PgConnection, id: Id, me: Id) -> Result<Id> {
    let (author, conversation, member) = reacted_on(&mut *conn, id, me).await?;
    if member.kind == ConversationKind::Group
        && not_blocking(&mut *conn, &[me], author).await?.is_empty()
    {
        return Err(Error::not_found("message"));
    }
    Ok(conversation)
}

/// Tells the viewer's own devices a save changed (`messages.saved`): the
/// one that changed it knows, and ignores it. Nobody else is told.
async fn tell_saved(
    conn: &mut PgConnection,
    me: Id,
    conversation: Id,
    message: Id,
    saved: bool,
) -> Result<()> {
    una_realtime::publish(
        conn,
        me,
        kinds::SAVED,
        json!({ "conversation_id": conversation, "message_id": message, "saved": saved }),
    )
    .await
}

/// Saves a message for the viewer, to read again in `listSavedMessages`;
/// saving it again changes nothing. Only the viewer sees what they saved;
/// their other devices are told (`messages.saved`).
#[utoipa::path(
    put, path = "/messages/{id}/save", tag = "messages", operation_id = "saveMessage",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, description = "No such message for the viewer: not a member, deleted, or in a group by a profile the viewer blocks.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn save(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let conversation = savable(&mut tx, id, me).await?;
    let added = sqlx::query!(
        "INSERT INTO message_saves (profile_id, message_id, conversation_id) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
        me.get(),
        id.get(),
        conversation.get(),
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if added > 0 {
        tell_saved(&mut tx, me, conversation, id, true).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a message out of the viewer's saved ones; one that isn't there
/// changes nothing. A block doesn't stop it. Their other devices are told
/// (`messages.saved`).
#[utoipa::path(
    delete, path = "/messages/{id}/save", tag = "messages", operation_id = "unsaveMessage",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, description = "No such message for the viewer: not a member, or deleted.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn unsave(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    let (_, conversation, _) = reacted_on(&mut tx, id, me).await?;
    let removed = sqlx::query!(
        "DELETE FROM message_saves WHERE profile_id = $1 AND message_id = $2",
        me.get(),
        id.get(),
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if removed > 0 {
        tell_saved(&mut tx, me, conversation, id, false).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SavedMessagesQuery {
    /// Only those of this conversation.
    pub conversation_id: Option<Id>,
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SavedCursor(chrono::DateTime<chrono::Utc>, Id);

struct SavedRow {
    id: Id,
    saved_at: chrono::DateTime<chrono::Utc>,
}

/// The messages the viewer saved, the latest saved first, from the
/// conversations they're a current member of, hidden ones too, as
/// `listConversations` with `filter=saved` lists those: one they left
/// shows none until they're back (a group's or an event's talk from the
/// moment they leave the group or the event, are removed or banned), a
/// deleted message leaves the list, and in a group one by a profile the
/// viewer blocks isn't shown.
#[utoipa::path(
    get, path = "/me/saved-messages", tag = "messages", operation_id = "listSavedMessages",
    params(SavedMessagesQuery),
    responses((status = 200, body = Page<Message>)),
)]
async fn list_saved(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<SavedMessagesQuery>,
) -> ApiResult<Json<Page<Message>>> {
    let me = viewer.require_profile()?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<SavedCursor> = request.after()?;
    let (at, last) = (
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
    );
    // Two statements rather than `$2 IS NULL OR`, and a bound that isn't
    // there as the end it stands for, so that the viewer's saves are read
    // in their index's order and the page stops at its last, generic plans
    // too. Each save's message is checked on its own (`OFFSET 0` keeps it
    // so): a join could start from the viewer's conversations instead and
    // read every save to sort them.
    let found = match query.conversation_id {
        None => {
            sqlx::query_as!(
                SavedRow,
                r#"SELECT s.message_id AS "id!: Id", s.saved_at AS "saved_at!"
                   FROM message_saves s
                   CROSS JOIN LATERAL (
                       SELECT 1 FROM messages m
                       JOIN conversations c ON c.id = m.conversation_id
                       JOIN conversation_members cm
                         ON cm.conversation_id = m.conversation_id AND cm.profile_id = $1
                        AND cm.left_at IS NULL
                       WHERE m.id = s.message_id AND m.deleted_at IS NULL
                         AND m.id > coalesce(cm.cleared_message_id, 0)
                         AND ((c.group_id IS NULL AND c.event_id IS NULL)
                              OR coalesce(messages_context_member(c.id, $1), false))
                         AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                              WHERE b.blocker_id = $1 AND b.blocked_id = m.author_id))
                       OFFSET 0) ok
                   WHERE s.profile_id = $1
                     AND (s.saved_at, s.message_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
                   ORDER BY s.saved_at DESC, s.message_id DESC LIMIT $4"#,
                me.get(),
                at,
                last,
                request.fetch_limit(),
            )
            .fetch_all(state.db().ro())
            .await
        }
        Some(conversation) => {
            sqlx::query_as!(
                SavedRow,
                r#"SELECT s.message_id AS "id!: Id", s.saved_at AS "saved_at!"
                   FROM message_saves s
                   CROSS JOIN LATERAL (
                       SELECT 1 FROM messages m
                       JOIN conversations c ON c.id = m.conversation_id
                       JOIN conversation_members cm
                         ON cm.conversation_id = m.conversation_id AND cm.profile_id = $1
                        AND cm.left_at IS NULL
                       WHERE m.id = s.message_id AND m.deleted_at IS NULL
                         AND m.id > coalesce(cm.cleared_message_id, 0)
                         AND ((c.group_id IS NULL AND c.event_id IS NULL)
                              OR coalesce(messages_context_member(c.id, $1), false))
                         AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                              WHERE b.blocker_id = $1 AND b.blocked_id = m.author_id))
                       OFFSET 0) ok
                   WHERE s.profile_id = $1 AND s.conversation_id = $2
                     AND (s.saved_at, s.message_id) < (COALESCE($3::timestamptz, 'infinity'), $4)
                   ORDER BY s.saved_at DESC, s.message_id DESC LIMIT $5"#,
                me.get(),
                conversation.get(),
                at,
                last,
                request.fetch_limit(),
            )
            .fetch_all(state.db().ro())
            .await
        }
    }?;
    let page = Page::from_overfetch(found, request.limit(), |r| SavedCursor(r.saved_at, r.id));
    let ids: Vec<Id> = page.items.iter().map(|r| r.id).collect();
    let rows = view::rows_by_ids(&state, me, &ids).await?;
    let items = view::render_messages(&state, &viewer, rows).await?;
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}
