//! Messages: starting a thread, answering a message at any depth, editing
//! with every revision kept, and deleting.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, sanitize_within};
use una_content::{ContentMeta, ContentState, Moderation, NewGated, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, publish};
use una_media::Media;
use una_social::kind::{self, StaffChange};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::channels::{self, Channel, ThreadChannel};
use crate::events::{MessageDeleted, MessageEdited, MessagePosted};
use crate::gate::GATE;
use crate::view::{self, ThreadMessage};
use crate::{KIND, SPEC, ThreadsSettings, follows, marks, permissions};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_messages, create_message))
        .routes(routes!(get_message, update_message, delete_message))
        .routes(routes!(list_replies, create_reply))
        .routes(routes!(list_revisions))
}

/// A message says something, or shows something, or both.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewThreadMessage {
    /// Rich text, up to 40,000 characters; sanitized to an allowlist of
    /// formatting tags. May be empty when there are uploads.
    #[serde(default)]
    pub body_html: String,
    /// Uploads of the author's, in order.
    #[serde(default)]
    pub media_ids: Vec<Id>,
}

/// A new message that has passed its own rules, its text sanitized.
pub struct CheckedMessage {
    text: RichText,
    media: Vec<Id>,
}

/// Characters of HTML, as sent and as kept.
const MAX_BODY: usize = 40_000;

/// The text, sanitized; `None` when it is too long, which `checks` keeps.
fn check_body(checks: &mut Checks, body_html: &str) -> Option<RichText> {
    let body = sanitize_within(body_html, MAX_BODY);
    checks.fail_if(
        body.is_none(),
        "body_html",
        "too_long",
        "The message is too long.",
    );
    body
}

fn check_says_something(checks: &mut Checks, text: &RichText, media: &[Id]) {
    checks.fail_if(
        text.text.is_empty() && media.is_empty(),
        "body_html",
        "empty",
        "Write something first.",
    );
}

impl Validate for NewThreadMessage {
    type Checked = CheckedMessage;

    fn validate(self) -> std::result::Result<CheckedMessage, Vec<FieldError>> {
        let mut checks = Checks::default();
        let text = check_body(&mut checks, &self.body_html);
        let media = una_media::with_cover(None, &self.media_ids);
        if let Some(text) = &text {
            check_says_something(&mut checks, text, &media);
        }
        checks.finish_taken(text.map(|text| CheckedMessage { text, media }))
    }
}

/// How a channel's threads are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThreadSort {
    /// By when they were started, the last one first.
    #[default]
    Newest,
    /// By when they were last replied to, however deep.
    Active,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ThreadsQuery {
    #[serde(default)]
    #[param(inline)]
    pub sort: ThreadSort,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ThreadsCursor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<DateTime<Utc>>,
    id: Id,
}

/// The messages that start a channel's threads. One that was deleted stays
/// listed, without what it said, while it has replies.
#[utoipa::path(
    get, path = "/threads/channels/{id}/messages", tag = "threads", operation_id = "listThreadMessages", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), ThreadsQuery),
    responses((status = 200, body = Page<ThreadMessage>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn list_messages(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<ThreadsQuery>,
) -> ApiResult<Json<Page<ThreadMessage>>> {
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<ThreadsCursor> = request.after()?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let channel = channels::readable(&state, &ctx, id).await?;
    let mut sql = view::select(&state, &ctx, true);
    sql.push(" AND m.parent_id IS NULL");
    let by_activity = query.sort == ThreadSort::Active;
    let mismatched = after
        .as_ref()
        .is_some_and(|c| c.active.is_some() != by_activity);
    if mismatched {
        let detail = "The cursor doesn't match the sort.";
        return Err(Error::invalid("cursor", "invalid_cursor", detail).into());
    }
    if by_activity {
        sql.push(" AND m.channel_id = ").push_bind(channel.id.get());
        if let Some(ThreadsCursor {
            active: Some(at),
            id,
        }) = after
        {
            sql.push(" AND (m.active_at, m.id) < (")
                .push_bind(at)
                .push(", ")
                .push_bind(id.get())
                .push(")");
        }
        sql.push(" ORDER BY m.active_at DESC, m.id DESC LIMIT ");
    } else {
        // The channel is a range of its index, and not `=`, so that no plan
        // goes through every message by id looking for the channel's.
        sql.push(" AND m.channel_id >= ")
            .push_bind(channel.id.get())
            .push(" AND (m.channel_id, m.id) < (")
            .push_bind(channel.id.get())
            .push(", ")
            .push_bind(after.map_or(i64::MAX, |c| c.id.get()))
            .push(") ORDER BY m.channel_id DESC, m.id DESC LIMIT ");
    }
    sql.push_bind(request.fetch_limit());
    let rows: Vec<view::Row> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| ThreadsCursor {
        active: by_activity.then_some(r.active_at),
        id: r.id,
    });
    Ok(Json(Page {
        items: view::hydrate(&state, &ctx, page.items).await?,
        next_cursor: page.next_cursor,
    }))
}

/// Starts a thread in a channel.
#[utoipa::path(
    post, path = "/threads/channels/{id}/messages", tag = "threads", operation_id = "createThreadMessage",
    params(("id" = Id, Path)), request_body = NewThreadMessage,
    responses(
        (status = 201, body = ThreadMessage),
        (status = 403, description = "`not_a_member`, `admins_only`, `channel_archived` or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_message(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(new): Valid<NewThreadMessage>,
) -> ApiResult<(StatusCode, Json<ThreadMessage>)> {
    let author = viewer.require_profile()?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let channel = channels::readable(&state, &ctx, id).await?;
    channels::check_writes(&state, author, &channel).await?;
    channels::check_starts(&state, author, &channel).await?;
    let id = post(&state, &viewer, ip, &channel, None, new).await?;
    Ok((StatusCode::CREATED, Json(load(&state, &ctx, id).await?)))
}

/// Direct replies to a message, in the order they were written. Each that
/// has replies heads a thread of its own, listed the same way.
#[utoipa::path(
    get, path = "/threads/messages/{id}/replies", tag = "threads", operation_id = "listThreadReplies", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses((status = 200, body = Page<ThreadMessage>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn list_replies(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<ThreadMessage>>> {
    let after: Option<Id> = request.after()?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    heads(&state, &ctx, id).await?;
    let mut sql = view::select(&state, &ctx, true);
    // A range of the index, as in `list_messages`.
    sql.push(" AND m.parent_id <= ")
        .push_bind(id.get())
        .push(" AND (m.parent_id, m.id) > (")
        .push_bind(id.get())
        .push(", ")
        .push_bind(after.map_or(0, Id::get))
        .push(") ORDER BY m.parent_id, m.id LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<view::Row> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| r.id);
    Ok(Json(Page {
        items: view::hydrate(&state, &ctx, page.items).await?,
        next_cursor: page.next_cursor,
    }))
}

/// Replies to a message, which may be a reply itself.
#[utoipa::path(
    post, path = "/threads/messages/{id}/replies", tag = "threads", operation_id = "createThreadReply",
    params(("id" = Id, Path)), request_body = NewThreadMessage,
    responses(
        (status = 201, body = ThreadMessage),
        (status = 403, description = "`not_a_member`, `admins_only`, `channel_archived` or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`thread_too_deep`, or `message_under_review`: a moderator hasn't approved it yet.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_reply(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(new): Valid<NewThreadMessage>,
) -> ApiResult<(StatusCode, Json<ThreadMessage>)> {
    let author = viewer.require_profile()?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let parent = kind::visible_to_take_part(&state, &ctx, &SPEC, id).await?;
    let channel = channel_of(&state, id).await?;
    channels::check_writes(&state, author, &channel).await?;
    // Its author alone sees it for now, and everyone would see the reply.
    if parent.state != ContentState::Published || parent.moderation != Moderation::Approved {
        return Err(Error::conflict("message_under_review").into());
    }
    let id = post(&state, &viewer, ip, &channel, Some(id), new).await?;
    Ok((StatusCode::CREATED, Json(load(&state, &ctx, id).await?)))
}

/// Writes a message, whose author has been checked for the channel, and
/// answers its id.
async fn post(
    state: &AppState,
    viewer: &Viewer,
    ip: ClientIp,
    channel: &Channel,
    parent: Option<Id>,
    new: CheckedMessage,
) -> Result<Id> {
    let author = viewer.require_profile()?;
    let acl = state.ext::<Acl>();
    acl.check(&viewer.roles, permissions::POST)?;
    let settings = state.settings().get::<ThreadsSettings>();
    una_media::check_count(new.media.len(), settings.max_media)?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    // The channel stays until this commits: its removal, with its group,
    // waits and then finds the message.
    sqlx::query_scalar!(
        "SELECT id FROM thread_channels WHERE id = $1 FOR KEY SHARE",
        channel.id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("channel"))?;
    let ancestors = match parent {
        Some(parent) => way_to(&mut tx, parent).await?,
        None => Vec::new(),
    };
    if ancestors.len() > settings.max_depth as usize {
        return Err(Error::conflict("thread_too_deep"));
    }
    acl.consume_in(&mut tx, viewer.account_id, &viewer.roles, permissions::POST)
        .await?;
    let item = kind::NewItem {
        spec: &SPEC,
        id,
        text: &new.text.text,
        review_new: settings.review_new,
    };
    let moderation = kind::check_new(&mut tx, state, viewer, ip.0, item).await?;
    let gated = NewGated {
        kind: KIND,
        author_id: author,
        gate: GATE,
        moderation,
    };
    una_content::insert_gated(&mut tx, id, &gated).await?;
    sqlx::query!(
        "INSERT INTO thread_messages (id, content_id, channel_id, parent_id, ancestors, root_id)
         VALUES ($1, $1, $2, $3, $4, COALESCE(($4::bigint[])[1], $1))",
        id.get(),
        channel.id.get(),
        parent.map(Id::get),
        &ancestors,
    )
    .execute(&mut *tx)
    .await?;
    let follows = follows::join(&mut tx, author, parent.unwrap_or(id)).await?;
    una_media::attach(&mut tx, viewer.account_id, id, &new.media).await?;
    let revision = Revision {
        number: 1,
        text: &new.text,
        media: &new.media,
        by: Some(author),
    };
    keep(&mut tx, id, revision).await?;
    una_social::index_text(&mut tx, state, id, author, &new.text.text).await?;
    // A held message is posted when a moderator approves it.
    if moderation == Moderation::Approved {
        sqlx::query!("SELECT thread_message_shown($1, true)", id.get())
            .execute(&mut *tx)
            .await?;
        let posted = MessagePosted {
            message_id: id,
            channel_id: channel.id,
            parent_id: parent,
            author_id: author,
        };
        publish(&mut tx, state.ids(), &posted).await?;
    }
    // Once it is posted, for the thread's time with it in.
    let thread = ancestors.first().map_or(id, |root| Id::from_raw(*root));
    marks::wrote(&mut tx, author, thread, follows).await?;
    tx.commit().await?;
    Ok(id)
}

/// The way from the message that started the thread down to `parent`, which
/// is what a reply to it has above it.
async fn way_to(conn: &mut PgConnection, parent: Id) -> Result<Vec<i64>> {
    sqlx::query_scalar!(
        r#"SELECT ancestors || id AS "way!" FROM thread_messages WHERE id = $1"#,
        parent.get(),
    )
    .fetch_optional(conn)
    .await?
    .ok_or(Error::not_found("message"))
}

/// What a message says from an edit on.
struct Revision<'a> {
    number: i32,
    text: &'a RichText,
    media: &'a [Id],
    by: Option<Id>,
}

async fn keep(conn: &mut PgConnection, message: Id, revision: Revision<'_>) -> Result<()> {
    let media: Vec<i64> = revision.media.iter().map(|id| id.get()).collect();
    sqlx::query!(
        "INSERT INTO thread_revisions (message_id, revision, body_html, body_text, media_ids, edited_by)
         VALUES ($1, $2, $3, $4, $5, $6)",
        message.get(),
        revision.number,
        revision.text.html,
        revision.text.text,
        &media,
        revision.by.map(Id::get),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The channel the message is in, whoever asks.
async fn channel_of(state: &AppState, message: Id) -> Result<Channel> {
    channels::of_message(state, message)
        .await?
        .ok_or(Error::not_found("message"))
}

/// Refuses a viewer who may not read the thread the message `id` heads. It
/// is asked of the channel, not of the message: one that was deleted still
/// heads its replies.
pub(crate) async fn heads(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<()> {
    channels::readable_of(state, ctx, id)
        .await?
        .ok_or(Error::not_found("message"))?;
    place(state, ctx, id).await?;
    Ok(())
}

/// The place `id`, if there is something to list there for the viewer.
async fn place(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<view::Row> {
    let mut sql = view::select(state, ctx, true);
    sql.push(" AND m.id = ").push_bind(id.get());
    sql.build_query_as()
        .fetch_optional(state.db().ro())
        .await?
        .ok_or(Error::not_found("message"))
}

/// The message as its writer is answered it.
async fn load(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<ThreadMessage> {
    let mut row = place(state, ctx, id).await?;
    row.seen = true;
    view::hydrate(state, ctx, vec![row])
        .await?
        .pop()
        .ok_or(Error::not_found("message"))
}

/// A message, where it is.
#[derive(Debug, Serialize, ToSchema)]
pub struct ThreadMessageInPlace {
    #[serde(flatten)]
    pub at: ThreadMessage,
    /// The way down to it: the message that started the thread first, the
    /// one it replies to last.
    pub ancestors: Vec<ThreadMessage>,
    /// `null` for someone who may read the message and not its channel: its
    /// author after leaving the group, a moderator it was reported to.
    pub channel: Option<ThreadChannel>,
}

/// A message, with what it answers all the way up and the channel it is in.
/// One that was deleted is still there while it has replies.
#[utoipa::path(
    get, path = "/threads/messages/{id}", tag = "threads", operation_id = "getThreadMessage", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = ThreadMessageInPlace), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_message(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<ThreadMessageInPlace>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let opened = match kind::opened(&state, &ctx, &SPEC, id).await {
        Ok(_) => true,
        Err(Error::NotFound { .. }) => false,
        Err(e) => return Err(e.into()),
    };
    let channel = channels::readable_of(&state, &ctx, id).await?;
    if !opened && channel.is_none() {
        return Err(Error::not_found("message").into());
    }
    let mut sql = view::select(&state, &ctx, false);
    sql.push(" AND m.id = ANY((SELECT ancestors || id FROM thread_messages WHERE id = ")
        .push_bind(id.get())
        .push(")::bigint[]) ORDER BY m.depth");
    let mut rows: Vec<view::Row> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let at = rows
        .last_mut()
        .filter(|r| r.id == id && (opened || r.replies > 0))
        .ok_or(Error::not_found("message"))?;
    at.seen = opened;
    let mut ancestors = view::hydrate(&state, &ctx, rows).await?;
    let at = ancestors.pop().ok_or(Error::not_found("message"))?;
    Ok(Json(ThreadMessageInPlace {
        at,
        ancestors,
        channel: match channel {
            Some(channel) => Some(channels::show(&state, &viewer, channel).await?),
            None => None,
        },
    }))
}

/// An edit. Fields left out stay.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ThreadMessageChanges {
    /// The revision the edit was made from. When the message has been
    /// edited since, nothing changes and the answer is `409
    /// revision_conflict`.
    pub expected_revision: i32,
    /// Rich text, up to 40,000 characters.
    pub body_html: Option<String>,
    /// All its uploads from now on, in order: those it keeps and new ones.
    pub media_ids: Option<Vec<Id>>,
}

/// An edit that has passed its own rules, its text sanitized.
pub struct CheckedChanges {
    expected: i32,
    text: Option<RichText>,
    media: Option<Vec<Id>>,
}

impl Validate for ThreadMessageChanges {
    type Checked = CheckedChanges;

    fn validate(self) -> std::result::Result<CheckedChanges, Vec<FieldError>> {
        let mut checks = Checks::default();
        let text = self
            .body_html
            .and_then(|body| check_body(&mut checks, &body));
        let media = self.media_ids.map(|ids| una_media::with_cover(None, &ids));
        checks.finish(CheckedChanges {
            expected: self.expected_revision,
            text,
            media,
        })
    }
}

/// Edits a message: its author, while they may post in the group and the
/// channel isn't archived, or staff. What it said before is kept
/// (`listThreadRevisions`).
#[utoipa::path(
    patch, path = "/threads/messages/{id}", tag = "threads", operation_id = "updateThreadMessage",
    params(("id" = Id, Path)), request_body = ThreadMessageChanges,
    responses(
        (status = 200, body = ThreadMessage),
        (status = 403, description = "`permission_denied`, `not_a_member`, `admins_only` or `channel_archived`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`revision_conflict`: someone edited it meanwhile.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_message(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(changes): Valid<ThreadMessageChanges>,
) -> ApiResult<Json<ThreadMessage>> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_edit(&state, &viewer, &ctx, &SPEC, &item).await?;
    edit(&state, &viewer, ip, &ctx, &item, changes).await?;
    Ok(Json(load(&state, &ctx, id).await?))
}

/// Saves an edit as a revision. One that changes nothing makes none.
async fn edit(
    state: &AppState,
    viewer: &Viewer,
    ip: ClientIp,
    ctx: &ViewerCtx,
    item: &ContentMeta,
    changes: CheckedChanges,
) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    // Every edit takes the item first, so the revision read next is the last
    // one until this commits.
    una_content::hold(&mut tx, item.id).await?;
    let now = sqlx::query!(
        r#"SELECT r.revision, r.body_html, r.body_text, r.media_ids AS "media_ids: Vec<Id>"
           FROM thread_messages m JOIN thread_revisions r ON r.message_id = m.id AND r.revision = m.revision
           WHERE m.id = $1"#,
        item.id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("message"))?;
    if now.revision != changes.expected {
        return Err(Error::conflict("revision_conflict"));
    }
    let text = changes.text.filter(|text| text.html != now.body_html);
    let media = changes.media.filter(|media| *media != now.media_ids);
    if text.is_none() && media.is_none() {
        return Ok(());
    }
    let reworded = text.is_some();
    let text = text.unwrap_or(RichText {
        html: now.body_html,
        text: now.body_text,
    });
    let mut checks = Checks::default();
    check_says_something(&mut checks, &text, media.as_ref().unwrap_or(&now.media_ids));
    checks.finish(()).map_err(Error::Invalid)?;
    count_edit(&mut tx, state, viewer, ctx, item).await?;
    if let Some(media) = &media {
        attach_new(&mut tx, state, viewer, item.id, media).await?;
    }
    let revision = Revision {
        number: now.revision + 1,
        text: &text,
        media: media.as_ref().unwrap_or(&now.media_ids),
        by: viewer.profile_id,
    };
    keep(&mut tx, item.id, revision).await?;
    if reworded {
        kind::check_edit(&mut tx, state, viewer, ip.0, &SPEC, item.id, &text.text).await?;
        una_social::index_text(&mut tx, state, item.id, item.author_id, &text.text).await?;
    }
    let change = StaffChange::Edit;
    kind::audit_staff_change_in(&mut tx, state, viewer, ip.0, ctx, item, change).await?;
    // Last: whoever counts a reply takes the thread's first message before
    // the ones below it, which holding the item back may just have done.
    sqlx::query!(
        "UPDATE thread_messages SET revision = $2 WHERE id = $1",
        item.id.get(),
        now.revision + 1,
    )
    .execute(&mut *tx)
    .await?;
    let edited = MessageEdited {
        message_id: item.id,
        revision: now.revision + 1,
    };
    publish(&mut tx, state.ids(), &edited).await?;
    tx.commit().await?;
    Ok(())
}

/// An author's edits count against what they may post: each is kept.
async fn count_edit(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    item: &ContentMeta,
) -> Result<()> {
    let acl = state.ext::<Acl>();
    // One the site lets change what they wrote and no longer post
    // (`Acl::check_change_own`) has no quota to count against.
    if !ctx.owns(item.author_id) || !acl.allows(&viewer.roles, permissions::POST) {
        return Ok(());
    }
    acl.consume_in(conn, viewer.account_id, &viewer.roles, permissions::POST)
        .await
}

/// Attaches the uploads of `media` the message doesn't have yet. Those it
/// has and `media` leaves out stay with it for the revisions showing them.
async fn attach_new(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    message: Id,
    media: &[Id],
) -> Result<()> {
    una_media::check_count(
        media.len(),
        state.settings().get::<ThreadsSettings>().max_media,
    )?;
    let has: Vec<Id> = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM media WHERE content_id = $1"#,
        message.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    let new: Vec<Id> = media.iter().filter(|m| !has.contains(m)).copied().collect();
    una_media::attach(conn, viewer.account_id, message, &new).await
}

/// Deletes a message: its author, a moderator of its group, or staff. The
/// replies under it stay, and its place with them.
#[utoipa::path(
    delete, path = "/threads/messages/{id}", tag = "threads", operation_id = "deleteThreadMessage",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_message(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_delete(&state, &viewer, &ctx, &SPEC, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    let change = StaffChange::Delete;
    kind::audit_staff_change_in(&mut tx, &state, &viewer, ip.0, &ctx, &item, change).await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    publish(&mut tx, state.ids(), &MessageDeleted { message_id: id }).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What a message said at one time.
#[derive(Debug, Serialize, ToSchema)]
pub struct ThreadRevision {
    pub revision: i32,
    /// Sanitized HTML.
    pub body_html: String,
    pub media: Vec<Media>,
    /// Who wrote it: the author, or staff.
    pub edited_by: Option<Profile>,
    pub created_at: DateTime<Utc>,
}

/// What a message says and said, the last revision first, for whoever may
/// read it.
#[utoipa::path(
    get, path = "/threads/messages/{id}/revisions", tag = "threads", operation_id = "listThreadRevisions", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses((status = 200, body = Page<ThreadRevision>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn list_revisions(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<ThreadRevision>>> {
    let before: Option<i32> = request.after()?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    kind::visible(&state, &ctx, &SPEC, id).await?;
    let rows = sqlx::query!(
        r#"SELECT revision, body_html, media_ids, edited_by AS "edited_by: Id", created_at
           FROM thread_revisions WHERE message_id = $1 AND revision < COALESCE($2::int, 2147483647)
           ORDER BY revision DESC LIMIT $3"#,
        id.get(),
        before,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| r.revision);
    let editors: Vec<Id> = page.items.iter().filter_map(|r| r.edited_by).collect();
    let editors = una_identity::load_profiles_by_ids(&state, &editors).await?;
    let media = una_media::for_content(&state, &[id])
        .await?
        .remove(&id)
        .unwrap_or_default();
    Ok(Json(page.map(|r| ThreadRevision {
        revision: r.revision,
        body_html: r.body_html,
        media: view::pick(media.clone(), Some(&r.media_ids)),
        edited_by: editors.iter().find(|p| Some(p.id) == r.edited_by).cloned(),
        created_at: r.created_at,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let message = NewThreadMessage {
            body_html: body.to_owned(),
            media_ids: Vec::new(),
        };
        let errors = message.validate().err().unwrap_or_default();
        errors.into_iter().map(|e| e.code).collect()
    }

    /// What is kept is held to the limit too: escapes and links' `rel` are
    /// written by the sanitizer.
    #[test]
    fn a_body_its_column_cannot_hold_is_too_long() {
        for body in [
            "a".repeat(MAX_BODY + 1),
            "&".repeat(MAX_BODY / 5 + 1),
            "<a href=/x>a</a>".repeat(MAX_BODY / 50),
            // Not read at all, so not found empty either.
            "<p></p>".repeat(MAX_BODY / 7 + 1),
        ] {
            assert_eq!(codes(&body), ["too_long"]);
        }
        assert!(codes(&"a".repeat(MAX_BODY)).is_empty());
        assert_eq!(codes("<p></p>"), ["empty"]);
    }
}
