//! Albums as clients see them, loaded for a page in a fixed number of
//! queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_kernel::AppState;
use una_media::Media;
use una_social::{ItemViewer, ViewerMarks};
use utoipa::ToSchema;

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_html: Option<String>,
    /// The media of its first photos and videos; the first is the cover.
    pub preview: Vec<Media>,
    pub author: Option<Profile>,
    pub audience: Audience,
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

pub(crate) fn excerpt(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= EXCERPT_LENGTH {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(EXCERPT_LENGTH).collect();
    if let Some(space) = cut.rfind(char::is_whitespace) {
        cut.truncate(space);
    }
    cut.push('…');
    cut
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
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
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
    let author_ids: Vec<Id> = rows.iter().map(|r| r.author_id).collect();
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let contexts = state.ext::<una_content::Contexts>();
    let (authors, preview, counts, marks, mut links, moderated) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &author_ids),
        preview_items(state.db().ro(), &ids, CARD_PREVIEW),
        item_counts(state, &ids),
        ViewerMarks::load(state, ctx, &ids),
        una_social::links_for(state, &ids),
        contexts.moderated(state, ctx, rows.iter().map(|r| r.context_id)),
    )?;
    let lent: Vec<Id> = preview.values().flatten().copied().collect();
    let mut media = una_media::for_content(state, &lent).await?;
    let authors: HashMap<Id, Profile> = authors.into_iter().map(|p| (p.id, p)).collect();
    let acl = state.ext::<una_acl::Acl>();
    let roles = una_acl::RoleSet::from_names(ctx.roles.iter().cloned());
    let edit_any = acl.allows(&roles, crate::permissions::EDIT_ANY);
    let delete_any = acl.allows(&roles, crate::permissions::DELETE_ANY);

    Ok(rows
        .into_iter()
        .map(|r| {
            let owner = ctx.owns(r.author_id);
            let preview: Vec<Media> = preview
                .get(&r.id)
                .into_iter()
                .flatten()
                .filter_map(|item| media.remove(item)?.into_iter().next())
                .collect();
            Album {
                id: r.id,
                excerpt: excerpt(&r.text),
                text_html: with_text.then_some(r.text_html),
                title: r.title,
                preview,
                author: authors.get(&r.author_id).cloned(),
                audience: r.audience,
                context_id: r.context_id,
                state: r.state,
                moderation: r.moderation,
                links: links.remove(&r.id).unwrap_or_default(),
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: AlbumStats {
                    items: counts.get(&r.id).copied().unwrap_or(0),
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                viewer: marks.viewer(
                    r.id,
                    r.comments_enabled,
                    owner || edit_any,
                    owner || delete_any || r.context_id.is_some_and(|c| moderated.contains(&c)),
                ),
                published_at: r.published_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
