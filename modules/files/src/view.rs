//! Items as clients see them, loaded for many items in a fixed number of
//! queries whatever families they mix.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_acl::{Acl, RoleSet};
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_kernel::AppState;
use una_media::Media;
use una_social::{ItemViewer, ViewerMarks};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_html: Option<String>,
    /// The upload; absent for a video that's a link.
    pub media: Option<Media>,
    /// A video on another site; its preview is in `links`.
    pub embed_url: Option<String>,
    /// The album it's in.
    pub album_id: Option<Id>,
    pub author: Option<Profile>,
    pub audience: Audience,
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
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
    Ok(rows)
}

/// Turns rows into items with authors, media, links and the viewer's
/// marks, in a fixed number of queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_text: bool,
) -> Result<Vec<FileItem>> {
    let author_ids: Vec<Id> = rows.iter().map(|r| r.author_id).collect();
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let contexts = state.ext::<una_content::Contexts>();
    let (authors, mut media, marks, mut links, moderated) = futures::try_join!(
        una_identity::load_profiles_by_ids(state.db(), &author_ids),
        una_media::for_content(state, &ids),
        ViewerMarks::load(state, ctx, &ids),
        una_social::links_for(state, &ids),
        contexts.moderated(state, ctx, rows.iter().map(|r| r.context_id)),
    )?;
    let authors: HashMap<Id, Profile> = authors.into_iter().map(|p| (p.id, p)).collect();
    let acl = state.ext::<Acl>();
    let roles = RoleSet::from_names(ctx.roles.iter().cloned());
    let may = |family: Option<Family>, pick: fn(crate::Permissions) -> &'static str| {
        family.is_some_and(|f| acl.allows(&roles, pick(f.permissions())))
    };

    Ok(rows
        .into_iter()
        .map(|r| {
            let family = Family::of_kind(&r.kind);
            let owner = ctx.owns(r.author_id);
            let attached = media.remove(&r.id).unwrap_or_default();
            let upload = r
                .media_id
                .and_then(|m| attached.into_iter().find(|a| a.id == m));
            FileItem {
                id: r.id,
                excerpt: excerpt(&r.text),
                text_html: with_text.then_some(r.text_html),
                title: r.title,
                media: upload,
                embed_url: r.embed_url,
                album_id: r.album_id,
                author: authors.get(&r.author_id).cloned(),
                audience: r.audience,
                context_id: r.context_id,
                state: r.state,
                moderation: r.moderation,
                links: links.remove(&r.id).unwrap_or_default(),
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: FileStats {
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                viewer: marks.viewer(
                    r.id,
                    r.comments_enabled,
                    owner || may(family, |p| p.edit_any),
                    owner
                        || may(family, |p| p.delete_any)
                        || r.context_id.is_some_and(|c| moderated.contains(&c)),
                ),
                published_at: r.published_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
                kind: r.kind,
            }
        })
        .collect())
}

/// Items for `ids` the caller has already checked visibility of, in that
/// order, without their descriptions' HTML.
pub async fn items(state: &AppState, ctx: &ViewerCtx, ids: &[Id]) -> Result<Vec<FileItem>> {
    hydrate(state, ctx, rows(state, ids).await?, false).await
}
