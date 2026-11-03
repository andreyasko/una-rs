//! Lists of posts: everyone's, by author or category, in several orders,
//! and the viewer's own drafts and schedules. Visibility is part of every
//! query, so pages are always full.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_acl::Acl;
use una_content::{ContentState, ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use axum::extract::State;

use crate::view::{self, Post};
use crate::{KIND, permissions};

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
    pub author: Option<Id>,
    pub category: Option<Id>,
    /// Only posts in this group.
    pub context: Option<Id>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the post list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PostListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub author: Option<Id>,
    pub category: Option<Id>,
    pub context: Option<Id>,
    pub limit: Option<u32>,
}

/// Keyset position: the sort value (time or count) and the id.
#[derive(Debug, Serialize, Deserialize)]
struct Cursor {
    t: Option<DateTime<Utc>>,
    n: Option<i64>,
    id: Id,
}

#[derive(sqlx::FromRow)]
struct Key {
    id: i64,
    t: Option<DateTime<Utc>>,
    n: Option<i64>,
}

/// Published posts the viewer may see.
#[utoipa::path(get, path = "/posts", tag = "posts", operation_id = "listPosts", params(ListQuery), responses((status = 200, body = Page<Post>)))]
async fn list_posts(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Post>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;

    let (time_column, count_column) = match query.sort {
        Sort::Recent => (Some("c.published_at"), None),
        Sort::Updated => (Some("c.updated_at"), None),
        Sort::Featured => (Some("c.featured_at"), None),
        Sort::Popular => (None, Some("s.views")),
        Sort::Top => (None, Some("s.reactions::bigint")),
    };
    let key = time_column.or(count_column).unwrap_or("c.published_at");
    let mut sql = QueryBuilder::new(format!(
        "SELECT c.id, {} AS t, {} AS n FROM content c JOIN content_stats s ON s.content_id = c.id
         WHERE c.kind = 'post' AND c.state = 'published' AND ",
        time_column.unwrap_or("NULL::timestamptz"),
        count_column.unwrap_or("NULL::bigint"),
    ));
    push_visible(&mut sql, "c", &ctx);
    if query.sort == Sort::Featured {
        sql.push(" AND c.featured_at IS NOT NULL");
    }
    if let Some(author) = query.author {
        // Anonymous posts never show up under their author.
        sql.push(" AND c.anonymous = false AND c.author_id = ")
            .push_bind(author.get());
    }
    if let Some(context) = query.context {
        sql.push(" AND c.context_id = ").push_bind(context.get());
    }
    if let Some(category) = query.category {
        sql.push(" AND EXISTS (SELECT 1 FROM posts p WHERE p.id = c.id AND p.category_id = ")
            .push_bind(category.get())
            .push(")");
    }
    if let Some(cursor) = after {
        sql.push(format!(" AND ({key}, c.id) < ("));
        match (cursor.t, cursor.n) {
            (Some(t), _) if time_column.is_some() => sql.push_bind(t),
            (_, Some(n)) if count_column.is_some() => sql.push_bind(n),
            _ => {
                return Err(Error::invalid(
                    "cursor",
                    "invalid_cursor",
                    "The cursor doesn't match the sort.",
                )
                .into());
            }
        };
        sql.push(", ").push_bind(cursor.id.get()).push(")");
    }
    sql.push(format!(" ORDER BY {key} DESC, c.id DESC LIMIT "))
        .push_bind(request.fetch_limit());
    let keys: Vec<Key> = sql
        .build_query_as()
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?;

    let page = Page::from_overfetch(keys, request.limit(), |k: &Key| Cursor {
        t: k.t,
        n: k.n,
        id: Id::from_raw(k.id),
    });
    let ids: Vec<Id> = page.items.iter().map(|k| Id::from_raw(k.id)).collect();
    let edit_any = viewer
        .0
        .as_ref()
        .is_some_and(|v| state.ext::<Acl>().allows(&v.roles, permissions::EDIT_ANY));
    let posts = view::hydrate(
        &state,
        &ctx,
        view::rows(&state, &ids).await?,
        false,
        edit_any,
    )
    .await?;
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
    .await
    .map_err(Error::from)?;
    let page = Page::from_overfetch(ids, request.limit(), |id| MineCursor(*id));
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer))).await?;
    let posts = view::hydrate(
        &state,
        &ctx,
        view::rows(&state, &page.items).await?,
        false,
        false,
    )
    .await?;
    Ok(Json(Page {
        items: posts,
        next_cursor: page.next_cursor,
    }))
}
