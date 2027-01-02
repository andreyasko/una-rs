//! Messages as clients see them: a page of places in a channel's tree, each
//! with its message where the viewer may read it, in a fixed number of
//! queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{Postgres, QueryBuilder};
use una_content::{Audience, Gates, Moderation, ViewerCtx, ViewerValues, push_visible_by_id};
use una_core::{Id, Result};
use una_identity::Profile;
use una_kernel::AppState;
use una_media::Media;
use una_social::kind::{self, Needs, Subject};
use una_social::{ItemViewer, LinkPreview};
use utoipa::ToSchema;

use crate::SPEC;

/// A message in its place: what it answers, and what answers it. The first
/// one heads a thread, and so does every reply that has replies.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadMessage {
    pub id: Id,
    pub channel_id: Id,
    /// The message it replies to; `null` for one that starts a thread.
    pub parent_id: Option<Id>,
    /// The message that started the thread: itself when it did.
    pub root_id: Id,
    /// 0 for one that starts a thread, 1 for a reply to it, and so on.
    pub depth: i32,
    /// What it says; `null` once it was deleted, or where the viewer may not
    /// read it. Its place stays for the replies under it.
    pub message: Option<ThreadMessageContent>,
    /// Direct replies.
    pub replies: i32,
    /// Whether the viewer is told of what is written under it, for following
    /// it or a thread it is in; `null` for guests.
    pub following: Option<bool>,
    /// When it was written or, of one that starts a thread, when the last
    /// reply was, however deep.
    pub active_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadMessageContent {
    pub author: Option<Profile>,
    /// Sanitized HTML; empty when it is only its uploads.
    pub body_html: String,
    /// Its uploads, in order.
    pub media: Vec<Media>,
    /// Previews of links in the text.
    pub links: Vec<LinkPreview>,
    /// 1, and one more with each edit. An edit names the one it was made
    /// from.
    pub revision: i32,
    pub edited_at: Option<DateTime<Utc>>,
    /// `pending` while it waits for a moderator, which only its author is
    /// shown.
    pub moderation: Moderation,
    pub reactions: i32,
    /// `null` for guests.
    pub viewer: Option<ItemViewer>,
}

/// A place in the tree, with its message's row where it has one.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct Row {
    pub(crate) id: Id,
    channel_id: Id,
    context_id: Id,
    archived: bool,
    parent_id: Option<Id>,
    root_id: Id,
    depth: i32,
    pub(crate) replies: i32,
    pub(crate) active_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    revision: i32,
    author_id: Option<Id>,
    moderation: Option<Moderation>,
    body_html: Option<String>,
    media_ids: Option<Vec<i64>>,
    edited_at: Option<DateTime<Utc>>,
    reactions: Option<i32>,
    following: Option<bool>,
    /// Whether the viewer may read the message.
    pub(crate) seen: bool,
}

/// Starts a query for the places the caller's conditions choose, each
/// pushed with ` AND ` on `m`: [`Row`]'s columns. With `listed` only those
/// there are to list: with a message the viewer may read, or with replies.
pub(crate) fn select(state: &AppState, ctx: &ViewerCtx, listed: bool) -> QueryBuilder<Postgres> {
    let mut query = QueryBuilder::new(
        "SELECT * FROM (
             SELECT m.id, m.channel_id, ch.context_id, ch.archived_at IS NOT NULL AS archived, m.parent_id,
                    m.root_id, cardinality(m.ancestors) AS depth, m.replies, m.active_at, m.created_at,
                    m.revision, c.author_id, c.moderation, r.body_html, r.media_ids,
                    CASE WHEN m.revision > 1 THEN r.created_at END AS edited_at, s.reactions, v.seen,
                    (SELECT f.following FROM thread_follows f
                     WHERE f.message_id = ANY(m.ancestors || m.id) AND f.profile_id = ",
    );
    // The last choice on the way down to it.
    query.push_bind(ctx.acting.map(Id::get)).push(
        " ORDER BY array_position(m.ancestors || m.id, f.message_id) DESC LIMIT 1) AS following
             FROM thread_messages m
             JOIN thread_channels ch ON ch.id = m.channel_id
             LEFT JOIN content c ON c.id = m.content_id
             LEFT JOIN content_stats s ON s.content_id = m.content_id
             LEFT JOIN thread_revisions r ON r.message_id = m.content_id AND r.revision = m.revision
             CROSS JOIN LATERAL (SELECT COALESCE((",
    );
    // Asked by id: the message is behind the gate, which lists leave out.
    push_visible_by_id(
        &mut query,
        "c",
        ViewerValues::Bound(ctx),
        &state.ext::<Gates>(),
    );
    query.push(
        // `OFFSET 0` has it worked out once a row, not once for each use.
        "), FALSE) AS seen OFFSET 0) v
         ) m WHERE ",
    );
    query.push(if listed {
        "(m.seen OR m.replies > 0)"
    } else {
        "TRUE"
    });
    query
}

/// Turns places into messages with authors, uploads, links and the viewer's
/// marks, in a fixed number of queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
) -> Result<Vec<ThreadMessage>> {
    let subjects: Vec<Subject> = rows.iter().filter_map(subject).collect();
    let needs = Needs {
        media: true,
        polls: false,
        links: true,
    };
    let mut loaded = kind::load(state, ctx, &subjects, &[], needs).await?;
    let any = loaded.allows(SPEC.edit_any);
    Ok(rows
        .into_iter()
        .map(|row| {
            let message = subject(&row).map(|subject| {
                let viewer = loaded.viewer(&SPEC, &subject, false).map(|mut v| {
                    // What an author wrote in an archived channel stays as
                    // it is, as `PATCH` decides.
                    v.can_edit &= any || !row.archived;
                    v
                });
                ThreadMessageContent {
                    author: loaded.profile(subject.author_id),
                    media: pick(loaded.media(row.id), row.media_ids.as_deref()),
                    links: loaded.links(row.id),
                    body_html: row.body_html.unwrap_or_default(),
                    revision: row.revision,
                    edited_at: row.edited_at,
                    moderation: row.moderation.unwrap_or(Moderation::Approved),
                    reactions: row.reactions.unwrap_or(0),
                    viewer,
                }
            });
            ThreadMessage {
                id: row.id,
                channel_id: row.channel_id,
                parent_id: row.parent_id,
                root_id: row.root_id,
                depth: row.depth,
                message,
                replies: row.replies,
                following: ctx.acting.map(|_| row.following.unwrap_or(false)),
                active_at: row.active_at,
                created_at: row.created_at,
            }
        })
        .collect())
}

/// The message the viewer may read in the place.
fn subject(row: &Row) -> Option<Subject> {
    row.author_id.filter(|_| row.seen).map(|author_id| Subject {
        id: row.id,
        author_id,
        context_id: Some(row.context_id),
        audience: Audience::Private,
    })
}

/// The uploads a revision shows, in its order: the message keeps those of
/// every revision.
pub(crate) fn pick(media: Vec<Media>, ids: Option<&[i64]>) -> Vec<Media> {
    let mut all: HashMap<i64, Media> = media.into_iter().map(|m| (m.id.get(), m)).collect();
    ids.unwrap_or_default()
        .iter()
        .filter_map(|id| all.remove(id))
        .collect()
}
