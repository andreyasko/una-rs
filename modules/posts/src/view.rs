//! The post as clients see it, loaded for many posts in a fixed number of
//! queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_identity::row_actions::{POST_ROW, RowAction, lists};
use una_kernel::AppState;
use una_media::Media;
use una_social::ItemViewer;
use una_social::kind::{self, Needs, Subject};
use utoipa::ToSchema;

use crate::SPEC;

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
    pub body_html: Option<String>,
    /// Absent for anonymous posts, except to their author and staff.
    pub author: Option<Profile>,
    pub anonymous: bool,
    /// The group it was posted in.
    pub context_id: Option<Id>,
    pub audience: Audience,
    /// With the audience `selected`, who it is shown to: for its author
    /// and staff alone, `null` for everyone else.
    pub selected: Option<una_social::kind::Selected>,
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
    /// What the row's menu (`post_row`, which Studio edits) offers the
    /// viewer, in its order: none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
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
    kind::in_order(&mut rows, ids, |r| r.id);
    Ok(rows)
}

/// Turns rows into posts with authors, categories and media, in a fixed
/// number of queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_body: bool,
) -> Result<Vec<Post>> {
    let subjects: Vec<Subject> = rows.iter().map(Row::subject).collect();
    let category_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.category_id.map(Id::get))
        .collect();
    let categories = async {
        Ok::<_, una_core::Error>(
            sqlx::query_as!(
                Category,
                r#"SELECT id AS "id: Id", slug::text AS "slug!", name FROM post_categories WHERE id = ANY($1)"#,
                &category_ids,
            )
            .fetch_all(state.db().ro())
            .await?,
        )
    };
    let needs = Needs {
        media: true,
        polls: true,
        links: true,
    };
    let (mut loaded, categories) =
        futures::try_join!(kind::load(state, ctx, &subjects, &[], needs), categories)?;
    let categories: HashMap<Id, Category> = categories.into_iter().map(|c| (c.id, c)).collect();
    let menu = una_social::rows::Menu::new(state, ctx, POST_ROW, lists::POSTS);

    Ok(rows
        .into_iter()
        .map(|r| {
            let subject = r.subject();
            let own = loaded.owns(&subject);
            let reveal = !r.anonymous || own || ctx.reveal_anonymous;
            let viewer = loaded.viewer(&SPEC, &subject, r.comments_enabled);
            let actions = menu.shared(viewer.as_ref(), r.id, own, r.featured);
            let (cover, media) = una_media::split_cover(loaded.media(r.id), r.cover_media_id);
            Post {
                id: r.id,
                title: r.title,
                summary: r.summary,
                body_html: with_body.then_some(r.body_html),
                author: if reveal {
                    loaded.profile(r.author_id)
                } else {
                    None
                },
                anonymous: r.anonymous,
                context_id: r.context_id,
                audience: r.audience,
                selected: loaded.selected(r.id),
                state: r.state,
                moderation: r.moderation,
                category: r.category_id.and_then(|c| categories.get(&c).cloned()),
                cover,
                media,
                poll: loaded.poll(r.id),
                links: loaded.links(r.id),
                reading_minutes: r.reading_minutes,
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: PostStats {
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                revision: r.revision,
                viewer,
                actions,
                published_at: r.published_at,
                publish_at: r.publish_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
