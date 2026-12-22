//! Lists of posts: everyone's, by author or category, in several orders,
//! and the viewer's own drafts and schedules. Visibility is part of every
//! query, so pages are always full.

use serde::{Deserialize, Serialize};
use una_content::{ContentState, ViewerCtx};
use una_core::{Error, Id, Page, PageRequest, search_words};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
use una_social::kind::{self, Period, SortKey};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use axum::extract::State;

use crate::KIND;
use crate::view::{self, Post};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_posts))
        .routes(routes!(my_posts))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = PostSort)]
pub enum Sort {
    /// Newest first.
    #[default]
    Recent,
    /// Most recently edited first.
    Updated,
    /// Most viewed first.
    Popular,
    /// Most reacted to first.
    Top,
    /// Featured posts only, most recently featured first.
    Featured,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    #[param(inline)]
    pub sort: Sort,
    /// Only the featured posts, in the order asked for.
    #[serde(default)]
    pub featured: bool,
    /// Only posts published within this long.
    #[param(inline)]
    pub period: Option<Period>,
    pub author: Option<Id>,
    pub category: Option<Id>,
    /// Only posts in this group.
    pub context: Option<Id>,
    /// Only posts with these words in their text, 2 to 200 characters; the
    /// last may be the start of a word.
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the post list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PostListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub featured: Option<bool>,
    pub period: Option<Period>,
    pub author: Option<Id>,
    pub category: Option<Id>,
    pub context: Option<Id>,
    pub limit: Option<u32>,
}

/// Published posts the viewer may see.
#[utoipa::path(get, path = "/posts", tag = "posts", operation_id = "listPosts", security((), ("session" = []), ("bearer" = [])), params(ListQuery), responses((status = 200, body = Page<Post>)))]
async fn list_posts(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Post>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let words = search_words(query.q.as_deref())?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let key = match query.sort {
        Sort::Recent => SortKey::Time("c.published_at"),
        Sort::Updated => SortKey::Time("c.updated_at"),
        Sort::Featured => SortKey::Time("c.featured_at"),
        Sort::Popular => SortKey::Count("s.views"),
        Sort::Top => SortKey::Count("s.reactions::bigint"),
    };
    let page = kind::list_ids(
        &state,
        &ctx,
        "content c JOIN content_stats s ON s.content_id = c.id \
         WHERE c.kind = 'post' AND c.state = 'published'",
        key,
        &request,
        |sql| {
            if query.featured || query.sort == Sort::Featured {
                sql.push(" AND c.featured_at IS NOT NULL");
            }
            if let Some(period) = query.period {
                sql.push(period.condition());
            }
            if let Some(author) = query.author {
                // Anonymous posts never show up under their author.
                sql.push(" AND c.anonymous = false AND c.author_id = ")
                    .push_bind(author.get());
            }
            if let Some(context) = query.context {
                sql.push(" AND c.context_id = ").push_bind(context.get());
            }
            kind::push_words(sql, words.as_deref());
            if let Some(category) = query.category {
                sql.push(
                    " AND EXISTS (SELECT 1 FROM posts p WHERE p.id = c.id AND p.category_id = ",
                )
                .push_bind(category.get())
                .push(")");
            }
        },
    )
    .await?;
    let posts = view::hydrate(&state, &ctx, view::rows(&state, &page.items).await?, false).await?;
    Ok(Json(Page {
        items: posts,
        next_cursor: page.next_cursor,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MineQuery {
    /// Defaults to drafts.
    pub state: Option<ContentState>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MineCursor(Id);

/// The acting profile's own posts in one state, newest first.
#[utoipa::path(get, path = "/me/posts", tag = "posts", operation_id = "listMyPosts", params(MineQuery), responses((status = 200, body = Page<Post>)))]
async fn my_posts(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<MineQuery>,
) -> ApiResult<Json<Page<Post>>> {
    let author = viewer.require_profile()?;
    let wanted = query.state.unwrap_or(ContentState::Draft);
    if wanted == ContentState::Deleted {
        return Err(
            Error::invalid("state", "invalid_state", "Deleted posts aren't listed.").into(),
        );
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<MineCursor> = request.after()?;
    let ids: Vec<Id> = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM content
           WHERE kind = $1 AND author_id = $2 AND state = $3 AND id < $4
           ORDER BY id DESC LIMIT $5"#,
        KIND,
        author.get(),
        wanted as ContentState,
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().rw())
    .await?;
    let page = Page::from_overfetch(ids, request.limit(), |id| MineCursor(*id));
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer))).await?;
    let posts = view::hydrate(&state, &ctx, view::rows(&state, &page.items).await?, false).await?;
    Ok(Json(Page {
        items: posts,
        next_cursor: page.next_cursor,
    }))
}
