//! The post as clients see it, loaded for many posts in a fixed number of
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

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = PostCategory)]
pub struct Category {
    pub id: Id,
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PostStats {
    pub comments: i32,
    pub reactions: i32,
    pub views: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Post {
    pub id: Id,
    pub title: String,
    pub summary: String,
    /// Sanitized HTML. Only on single-post responses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_html: Option<String>,
    /// Absent for anonymous posts, except to their author and staff.
    pub author: Option<Profile>,
    pub anonymous: bool,
    /// The group it was posted in.
    pub context_id: Option<Id>,
    pub audience: Audience,
    pub state: ContentState,
    pub moderation: Moderation,
    pub category: Option<Category>,
    pub cover: Option<Media>,
    pub media: Vec<Media>,
    pub poll: Option<una_social::Poll>,
    /// Previews of links in the text.
    pub links: Vec<una_social::LinkPreview>,
    pub reading_minutes: i16,
    pub comments_enabled: bool,
    pub featured: bool,
    pub stats: PostStats,
    pub revision: i32,
    /// What the viewer did with it and may do; absent for guests.
    pub viewer: Option<ItemViewer>,
    pub published_at: Option<DateTime<Utc>>,
    pub publish_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) struct Row {
    pub(crate) id: Id,
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) body_html: String,
    pub(crate) cover_media_id: Option<Id>,
    pub(crate) category_id: Option<Id>,
    pub(crate) reading_minutes: i16,
    pub(crate) revision: i32,
    pub(crate) author_id: Id,
    pub(crate) anonymous: bool,
    pub(crate) context_id: Option<Id>,
    pub(crate) audience: Audience,
    pub(crate) state: ContentState,
    pub(crate) moderation: Moderation,
    pub(crate) comments_enabled: bool,
    pub(crate) featured: bool,
    pub(crate) published_at: Option<DateTime<Utc>>,
    pub(crate) publish_at: Option<DateTime<Utc>>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
    pub(crate) comments: i32,
    pub(crate) reactions: i32,
    pub(crate) views: i64,
}

/// Rows for `ids`, in the order given; ids that don't exist are skipped.
/// Callers have already checked visibility.
pub(crate) async fn rows(state: &AppState, ids: &[Id]) -> Result<Vec<Row>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        Row,
        r#"SELECT p.id AS "id: Id", p.title, p.summary, p.body_html, p.cover_media_id AS "cover_media_id: Id",
                  p.category_id AS "category_id: Id", p.reading_minutes, p.revision,
                  c.author_id AS "author_id: Id", c.anonymous, c.context_id AS "context_id: Id", c.audience AS "audience: Audience",
                  c.state AS "state: ContentState", c.moderation AS "moderation: Moderation", c.comments_enabled,
                  c.featured_at IS NOT NULL AS "featured!", c.published_at, c.publish_at, c.created_at, c.updated_at,
                  s.comments, s.reactions, s.views
           FROM posts p JOIN content c ON c.id = p.id JOIN content_stats s ON s.content_id = p.id
           WHERE p.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?;
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
    Ok(rows)
}

/// Turns rows into posts with authors, categories and media, in five queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_body: bool,
    can_edit_any: bool,
) -> Result<Vec<Post>> {
    let author_ids: Vec<Id> = rows.iter().map(|r| r.author_id).collect();
    let authors: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(state.db(), &author_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let category_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.category_id.map(Id::get))
        .collect();
    let categories: HashMap<Id, Category> = sqlx::query_as!(
        Category,
        r#"SELECT id AS "id: Id", slug::text AS "slug!", name FROM post_categories WHERE id = ANY($1)"#,
        &category_ids,
    )
    .fetch_all(state.db().ro())
    .await?
    .into_iter()
    .map(|c| (c.id, c))
    .collect();
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let contexts = state.ext::<una_content::Contexts>();
    let (mut media, marks, mut polls, mut links, moderated) = futures::try_join!(
        una_media::for_content(state, &ids),
        ViewerMarks::load(state, ctx, &ids),
        una_social::polls_for(state, ctx, &ids),
        una_social::links_for(state, &ids),
        contexts.moderated(state, ctx, rows.iter().map(|r| r.context_id)),
    )?;
    let delete_any = state.ext::<una_acl::Acl>().allows(
        &una_acl::RoleSet::from_names(ctx.roles.iter().cloned()),
        crate::permissions::DELETE_ANY,
    );

    Ok(rows
        .into_iter()
        .map(|r| {
            let owner = ctx.owns(r.author_id);
            let reveal = !r.anonymous || owner || ctx.staff;
            let attached = media.remove(&r.id).unwrap_or_default();
            let cover = r
                .cover_media_id
                .and_then(|cover| attached.iter().find(|m| m.id == cover).cloned());
            Post {
                id: r.id,
                title: r.title,
                summary: r.summary,
                body_html: with_body.then_some(r.body_html),
                author: if reveal {
                    authors.get(&r.author_id).cloned()
                } else {
                    None
                },
                anonymous: r.anonymous,
                context_id: r.context_id,
                audience: r.audience,
                state: r.state,
                moderation: r.moderation,
                category: r.category_id.and_then(|c| categories.get(&c).cloned()),
                cover,
                media: attached
                    .into_iter()
                    .filter(|m| Some(m.id) != r.cover_media_id)
                    .collect(),
                poll: polls.remove(&r.id),
                links: links.remove(&r.id).unwrap_or_default(),
                reading_minutes: r.reading_minutes,
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: PostStats {
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                revision: r.revision,
                viewer: marks.viewer(
                    r.id,
                    r.comments_enabled,
                    owner || can_edit_any,
                    owner || delete_any || r.context_id.is_some_and(|c| moderated.contains(&c)),
                ),
                published_at: r.published_at,
                publish_at: r.publish_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
