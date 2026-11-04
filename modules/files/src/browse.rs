//! Lists of photos, videos and files: everyone's, by author or group, in
//! several orders. Album media are listed in their album only. Visibility
//! is part of every query, so pages are always full.

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::MaybeViewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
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
    pub author: Option<Id>,
    /// Only items in this group.
    pub context: Option<Id>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the photo, video and file list blocks.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FileItemListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub author: Option<Id>,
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

async fn list(
    state: &AppState,
    viewer: &MaybeViewer,
    family: Family,
    query: ListQuery,
) -> Result<Page<FileItem>> {
    let ctx = ViewerCtx::load(state, viewer).await?;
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
        "SELECT c.id, {} AS t, {} AS n FROM content c
         JOIN content_stats s ON s.content_id = c.id
         JOIN file_items f ON f.id = c.id AND f.album_id IS NULL
         WHERE c.state = 'published' AND c.kind = ",
        time_column.unwrap_or("NULL::timestamptz"),
        count_column.unwrap_or("NULL::bigint"),
    ));
    sql.push_bind(family.kind()).push(" AND ");
    push_visible(&mut sql, "c", &ctx);
    if query.sort == Sort::Featured {
        sql.push(" AND c.featured_at IS NOT NULL");
    }
    if let Some(author) = query.author {
        sql.push(" AND c.author_id = ").push_bind(author.get());
    }
    if let Some(context) = query.context {
        sql.push(" AND c.context_id = ").push_bind(context.get());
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
                ));
            }
        };
        sql.push(", ").push_bind(cursor.id.get()).push(")");
    }
    sql.push(format!(" ORDER BY {key} DESC, c.id DESC LIMIT "))
        .push_bind(request.fetch_limit());
    let keys: Vec<Key> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(keys, request.limit(), |k: &Key| Cursor {
        t: k.t,
        n: k.n,
        id: Id::from_raw(k.id),
    });
    let ids: Vec<Id> = page.items.iter().map(|k| Id::from_raw(k.id)).collect();
    Ok(Page {
        items: view::items(state, &ctx, &ids).await?,
        next_cursor: page.next_cursor,
    })
}

/// Photos the viewer may see.
#[utoipa::path(get, path = "/photos", tag = "photos", operation_id = "listPhotos", params(ListQuery), responses((status = 200, body = Page<FileItem>)))]
async fn list_photos(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    Ok(Json(list(&state, &viewer, Family::Photo, query).await?))
}

/// Videos the viewer may see.
#[utoipa::path(get, path = "/videos", tag = "videos", operation_id = "listVideos", params(ListQuery), responses((status = 200, body = Page<FileItem>)))]
async fn list_videos(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    Ok(Json(list(&state, &viewer, Family::Video, query).await?))
}

/// Files the viewer may see.
#[utoipa::path(get, path = "/files", tag = "files", operation_id = "listFiles", params(ListQuery), responses((status = 200, body = Page<FileItem>)))]
async fn list_files(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    Ok(Json(list(&state, &viewer, Family::File, query).await?))
}
