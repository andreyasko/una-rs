//! Albums as clients see them, loaded for a page in a fixed number of
//! queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_identity::row_actions::{ALBUM_ROW, RowAction, lists};
use una_kernel::AppState;
use una_media::Media;
use una_social::ItemViewer;
use una_social::kind::{self, Needs, Subject};
use utoipa::ToSchema;

use crate::SPEC;

/// Album cards show this many photos and videos.
const CARD_PREVIEW: i64 = 4;
const EXCERPT_LENGTH: usize = 280;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AlbumStats {
    /// Published photos and videos in it.
    pub items: i64,
    pub comments: i32,
    pub reactions: i32,
    pub views: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Album {
    pub id: Id,
    pub title: String,
    /// The start of the description, as plain text.
    pub excerpt: String,
    /// Sanitized HTML. Only on single-album responses.
    pub text_html: Option<String>,
    /// The media of its first photos and videos; the first is the cover.
    pub preview: Vec<Media>,
    pub author: Option<Profile>,
    pub audience: Audience,
    /// With the audience `selected`, who it is shown to: for its author
    /// and staff alone, `null` for everyone else.
    pub selected: Option<una_social::kind::Selected>,
    pub context_id: Option<Id>,
    pub state: ContentState,
    pub moderation: Moderation,
    /// Previews of links in the description.
    pub links: Vec<una_social::LinkPreview>,
    pub comments_enabled: bool,
    pub featured: bool,
    pub stats: AlbumStats,
    /// What the viewer did with it and may do; absent for guests.
    /// `can_edit` also means they may add to it.
    pub viewer: Option<ItemViewer>,
    /// What the row's menu (`album_row`, which Studio edits) offers the
    /// viewer, in its order: none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) struct Row {
    pub(crate) id: Id,
    pub(crate) title: String,
    pub(crate) text_html: String,
    pub(crate) text: String,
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

/// Rows for `ids`, in the order given. Callers have already checked
/// visibility.
pub(crate) async fn rows(state: &AppState, ids: &[Id]) -> Result<Vec<Row>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows: Vec<Row> = sqlx::query_as!(
        Row,
        r#"SELECT a.id AS "id: Id", a.title, a.text_html, a.text,
                  c.author_id AS "author_id: Id", c.audience AS "audience: Audience",
                  c.context_id AS "context_id: Id", c.state AS "state: ContentState",
                  c.moderation AS "moderation: Moderation", c.comments_enabled,
                  c.featured_at IS NOT NULL AS "featured!", c.published_at, c.created_at, c.updated_at,
                  s.comments, s.reactions, s.views
           FROM albums a JOIN content c ON c.id = a.id JOIN content_stats s ON s.content_id = a.id
           WHERE a.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?;
    kind::in_order(&mut rows, ids, |r| r.id);
    Ok(rows)
}

/// The first `per_album` published, approved items of each album, in
/// order, among those sharing the album's author, audience and group:
/// they're visible to whoever may see the album. Read from `pool`: the
/// primary when the result is kept.
pub(crate) async fn preview_items(
    pool: &sqlx::PgPool,
    albums: &[Id],
    per_album: i64,
) -> Result<HashMap<Id, Vec<Id>>> {
    let raw: Vec<i64> = albums.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT f.album_id AS "album_id!: Id", f.id AS "id!: Id"
           FROM content a
           CROSS JOIN LATERAL (
               SELECT i.album_id, i.id FROM file_items i JOIN content c ON c.id = i.id
               WHERE i.album_id = a.id AND c.state = 'published' AND c.moderation = 'approved'
                 AND c.author_id = a.author_id AND c.audience = a.audience
                 AND c.context_id IS NOT DISTINCT FROM a.context_id AND c.allowed_roles IS NULL
               ORDER BY i.album_position, i.id LIMIT $2
           ) f
           WHERE a.id = ANY($1)"#,
        &raw,
        per_album,
    )
    .fetch_all(pool)
    .await?;
    let mut grouped: HashMap<Id, Vec<Id>> = HashMap::new();
    for r in rows {
        grouped.entry(r.album_id).or_default().push(r.id);
    }
    Ok(grouped)
}

/// Published, approved items in each album.
async fn item_counts(state: &AppState, albums: &[Id]) -> Result<HashMap<Id, i64>> {
    let raw: Vec<i64> = albums.iter().map(|id| id.get()).collect();
    Ok(sqlx::query!(
        r#"SELECT f.album_id AS "album_id!: Id", count(*) AS "n!"
           FROM file_items f JOIN content c ON c.id = f.id
           WHERE f.album_id = ANY($1) AND c.state = 'published' AND c.moderation = 'approved'
           GROUP BY f.album_id"#,
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?
    .into_iter()
    .map(|r| (r.album_id, r.n))
    .collect())
}

/// Turns rows into albums with authors, previews and the viewer's marks.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_text: bool,
) -> Result<Vec<Album>> {
    let subjects: Vec<Subject> = rows.iter().map(Row::subject).collect();
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let needs = Needs {
        links: true,
        ..Needs::default()
    };
    let (mut loaded, preview, counts) = futures::try_join!(
        kind::load(state, ctx, &subjects, &[], needs),
        preview_items(state.db().ro(), &ids, CARD_PREVIEW),
        item_counts(state, &ids),
    )?;
    // An album shows its items' media, not its own.
    let lent: Vec<Id> = preview.values().flatten().copied().collect();
    let mut media = una_media::for_content(state, &lent).await?;
    let menu = una_social::rows::Menu::new(state, ctx, ALBUM_ROW, lists::ALBUMS);

    Ok(rows
        .into_iter()
        .map(|r| {
            let subject = r.subject();
            let preview: Vec<Media> = preview
                .get(&r.id)
                .into_iter()
                .flatten()
                .filter_map(|item| media.remove(item)?.into_iter().next())
                .collect();
            let viewer = loaded.viewer(&SPEC, &subject, r.comments_enabled);
            let actions = menu.shared(viewer.as_ref(), r.id, loaded.owns(&subject), r.featured);
            Album {
                id: r.id,
                excerpt: excerpt(&r.text),
                text_html: with_text.then_some(r.text_html),
                title: r.title,
                preview,
                author: loaded.profile(r.author_id),
                audience: r.audience,
                selected: loaded.selected(r.id),
                context_id: r.context_id,
                state: r.state,
                moderation: r.moderation,
                links: loaded.links(r.id),
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: AlbumStats {
                    items: counts.get(&r.id).copied().unwrap_or(0),
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                viewer,
                actions,
                published_at: r.published_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
