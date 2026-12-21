//! Items as clients see them, loaded for many items in a fixed number of
//! queries whatever families they mix.

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_identity::row_actions::{MEDIA_ROW, RowAction};
use una_kernel::AppState;
use una_media::Media;
use una_social::ItemViewer;
use una_social::kind::{self, Needs, Subject};
use utoipa::ToSchema;

use crate::Family;

const EXCERPT_LENGTH: usize = 280;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FileStats {
    pub comments: i32,
    pub reactions: i32,
    pub views: i64,
}

/// A photo, a video or a file.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FileItem {
    pub id: Id,
    /// `photo`, `video` or `file`.
    pub kind: String,
    pub title: String,
    /// The start of the description, as plain text.
    pub excerpt: String,
    /// Sanitized HTML. Only on single-item responses.
    pub text_html: Option<String>,
    /// The upload; absent for a video that's a link.
    pub media: Option<Media>,
    /// A video on another site; its preview is in `links`.
    pub embed_url: Option<String>,
    /// The album it's in.
    pub album_id: Option<Id>,
    pub author: Option<Profile>,
    pub audience: Audience,
    /// With the audience `selected`, who it is shown to: for its author
    /// and staff alone, `null` for everyone else.
    pub selected: Option<una_social::kind::Selected>,
    pub context_id: Option<Id>,
    /// `processing` while a video is transcoded.
    pub state: ContentState,
    pub moderation: Moderation,
    /// Previews of links in the description, and of a video's link.
    pub links: Vec<una_social::LinkPreview>,
    pub comments_enabled: bool,
    pub featured: bool,
    pub stats: FileStats,
    /// What the viewer did with it and may do; absent for guests.
    pub viewer: Option<ItemViewer>,
    /// What the row's menu (`media_row`, which Studio edits) offers the
    /// viewer, in its order: none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) struct Row {
    pub(crate) id: Id,
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) text_html: String,
    pub(crate) text: String,
    pub(crate) media_id: Option<Id>,
    pub(crate) embed_url: Option<String>,
    pub(crate) album_id: Option<Id>,
    pub(crate) author_id: Id,
    pub(crate) audience: Audience,
    pub(crate) context_id: Option<Id>,
    pub(crate) state: ContentState,
    pub(crate) moderation: Moderation,
    pub(crate) comments_enabled: bool,
    pub(crate) featured: bool,
    pub(crate) published_at: Option<DateTime<Utc>>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
    pub(crate) comments: i32,
    pub(crate) reactions: i32,
    pub(crate) views: i64,
}

impl Row {
    fn subject(&self) -> Subject {
        Subject {
            id: self.id,
            author_id: self.author_id,
            context_id: self.context_id,
            audience: self.audience,
        }
    }
}

pub(crate) fn excerpt(text: &str) -> String {
    kind::excerpt(text, EXCERPT_LENGTH)
}

/// Rows for `ids`, in the order given; ids that don't exist are skipped.
/// Callers have already checked visibility.
pub(crate) async fn rows(state: &AppState, ids: &[Id]) -> Result<Vec<Row>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        Row,
        r#"SELECT f.id AS "id: Id", c.kind, f.title, f.text_html, f.text, f.media_id AS "media_id: Id",
                  f.embed_url, f.album_id AS "album_id: Id",
                  c.author_id AS "author_id: Id", c.audience AS "audience: Audience",
                  c.context_id AS "context_id: Id", c.state AS "state: ContentState",
                  c.moderation AS "moderation: Moderation", c.comments_enabled,
                  c.featured_at IS NOT NULL AS "featured!", c.published_at, c.created_at, c.updated_at,
                  s.comments, s.reactions, s.views
           FROM file_items f JOIN content c ON c.id = f.id JOIN content_stats s ON s.content_id = f.id
           WHERE f.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?;
    kind::in_order(&mut rows, ids, |r| r.id);
    Ok(rows)
}

/// Turns rows into items with authors, media, links and the viewer's
/// marks, in a fixed number of queries. `list` is the list they are rows
/// of (`row_actions::lists`), which decides what their menu offers.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_text: bool,
    list: &str,
) -> Result<Vec<FileItem>> {
    let subjects: Vec<Subject> = rows.iter().map(Row::subject).collect();
    let needs = Needs {
        media: true,
        links: true,
        ..Needs::default()
    };
    let mut loaded = kind::load(state, ctx, &subjects, &[], needs).await?;
    let menu = una_social::rows::Menu::new(state, ctx, MEDIA_ROW, list);

    Ok(rows
        .into_iter()
        .map(|r| {
            let subject = r.subject();
            // `file_items` holds these three kinds only.
            let spec = Family::of_kind(&r.kind).unwrap_or(Family::File).spec();
            let upload = r
                .media_id
                .and_then(|m| loaded.media(r.id).into_iter().find(|a| a.id == m));
            let viewer = loaded.viewer(&spec, &subject, r.comments_enabled);
            let actions = menu.shared(viewer.as_ref(), r.id, loaded.owns(&subject), r.featured);
            FileItem {
                id: r.id,
                excerpt: excerpt(&r.text),
                text_html: with_text.then_some(r.text_html),
                title: r.title,
                media: upload,
                embed_url: r.embed_url,
                album_id: r.album_id,
                author: loaded.profile(r.author_id),
                audience: r.audience,
                selected: loaded.selected(r.id),
                context_id: r.context_id,
                state: r.state,
                moderation: r.moderation,
                links: loaded.links(r.id),
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: FileStats {
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                viewer,
                actions,
                published_at: r.published_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
                kind: r.kind,
            }
        })
        .collect())
}

/// Items for `ids` the caller has already checked visibility of, in that
/// order, without their descriptions' HTML, as rows of `list`
/// (`row_actions::lists`).
pub async fn items(
    state: &AppState,
    ctx: &ViewerCtx,
    ids: &[Id],
    list: &str,
) -> Result<Vec<FileItem>> {
    hydrate(state, ctx, rows(state, ids).await?, false, list).await
}
