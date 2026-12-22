//! Lists of photos, videos and files: everyone's, by author or group, in
//! several orders. Album media are listed in their album only. Visibility
//! is part of every query, so pages are always full.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use una_content::ViewerCtx;
use una_core::{Id, Page, PageRequest, Result, search_words};
use una_identity::MaybeViewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
use una_social::kind::{self, Period, SortKey};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::Family;
use crate::view::{self, FileItem};

pub(crate) fn routes(family: Family) -> OpenApiRouter<AppState> {
    match family {
        Family::Photo => OpenApiRouter::new().routes(routes!(list_photos)),
        Family::Video => OpenApiRouter::new().routes(routes!(list_videos)),
        Family::File => OpenApiRouter::new().routes(routes!(list_files)),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = FileItemSort)]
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
    /// Featured items only, most recently featured first.
    Featured,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    #[param(inline)]
    pub sort: Sort,
    /// Only the featured items, in the order asked for.
    #[serde(default)]
    pub featured: bool,
    /// Only items published within this long.
    #[param(inline)]
    pub period: Option<Period>,
    pub author: Option<Id>,
    /// Only items in this group.
    pub context: Option<Id>,
    /// Only items with these words in their text, 2 to 200 characters; the
    /// last may be the start of a word.
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the photo, video and file list blocks.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FileItemListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub featured: Option<bool>,
    pub period: Option<Period>,
    pub author: Option<Id>,
    pub context: Option<Id>,
    pub limit: Option<u32>,
}

async fn list(
    state: &AppState,
    viewer: &MaybeViewer,
    family: Family,
    query: ListQuery,
) -> Result<Page<FileItem>> {
    let ctx = ViewerCtx::load(state, viewer).await?;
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
    let kind_name = family.kind();
    let page = kind::list_ids(
        state,
        &ctx,
        "content c JOIN content_stats s ON s.content_id = c.id \
         JOIN file_items f ON f.id = c.id AND f.album_id IS NULL \
         WHERE c.state = 'published'",
        key,
        &request,
        |sql| {
            sql.push(" AND c.kind = ").push_bind(kind_name);
            if query.featured || query.sort == Sort::Featured {
                sql.push(" AND c.featured_at IS NOT NULL");
            }
            if let Some(period) = query.period {
                sql.push(period.condition());
            }
            if let Some(author) = query.author {
                sql.push(" AND c.author_id = ").push_bind(author.get());
            }
            if let Some(context) = query.context {
                sql.push(" AND c.context_id = ").push_bind(context.get());
            }
            kind::push_words(sql, words.as_deref());
        },
    )
    .await?;
    let ids = page.items;
    Ok(Page {
        items: view::items(state, &ctx, &ids, family.list()).await?,
        next_cursor: page.next_cursor,
    })
}

/// Photos the viewer may see.
#[utoipa::path(get, path = "/photos", tag = "photos", operation_id = "listPhotos", security((), ("session" = []), ("bearer" = [])), params(ListQuery), responses((status = 200, body = Page<FileItem>)))]
async fn list_photos(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    Ok(Json(list(&state, &viewer, Family::Photo, query).await?))
}

/// Videos the viewer may see.
#[utoipa::path(get, path = "/videos", tag = "videos", operation_id = "listVideos", security((), ("session" = []), ("bearer" = [])), params(ListQuery), responses((status = 200, body = Page<FileItem>)))]
async fn list_videos(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    Ok(Json(list(&state, &viewer, Family::Video, query).await?))
}

/// Files the viewer may see.
#[utoipa::path(get, path = "/files", tag = "files", operation_id = "listFiles", security((), ("session" = []), ("bearer" = [])), params(ListQuery), responses((status = 200, body = Page<FileItem>)))]
async fn list_files(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    Ok(Json(list(&state, &viewer, Family::File, query).await?))
}
