//! Lists of albums, and the photos and videos of one album. Visibility is
//! part of every query, so pages are always full.

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest};
use una_files::FileItem;
use una_identity::MaybeViewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::KIND;
use crate::view::{self, Album};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_albums))
        .routes(routes!(album_items))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = AlbumSort)]
pub enum Sort {
    /// Newest first.
    #[default]
    Recent,
    /// Most recently changed or added to first.
    Updated,
    /// Most viewed first.
    Popular,
    /// Most reacted to first.
    Top,
    /// Featured albums only, most recently featured first.
    Featured,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    #[param(inline)]
    pub sort: Sort,
    pub author: Option<Id>,
    /// Only albums in this group.
    pub context: Option<Id>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the album list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AlbumListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub author: Option<Id>,
    pub context: Option<Id>,
    pub limit: Option<u32>,
}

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

/// Albums the viewer may see.
#[utoipa::path(get, path = "/albums", tag = "albums", operation_id = "listAlbums", params(ListQuery), responses((status = 200, body = Page<Album>)))]
async fn list_albums(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Album>>> {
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
         WHERE c.kind = 'album' AND c.state = 'published' AND ",
        time_column.unwrap_or("NULL::timestamptz"),
        count_column.unwrap_or("NULL::bigint"),
    ));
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
    let albums = view::hydrate(&state, &ctx, view::rows(&state, &ids).await?, false).await?;
    Ok(Json(Page {
        items: albums,
        next_cursor: page.next_cursor,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ItemsQuery {
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Position in an album: its order, then the id.
#[derive(Debug, Serialize, Deserialize)]
struct ItemCursor {
    p: i32,
    id: Id,
}

#[derive(sqlx::FromRow)]
struct ItemKey {
    id: i64,
    p: i32,
}

/// An album's photos and videos the viewer may see, in the album's order.
/// Its author also sees videos still being processed.
#[utoipa::path(
    get, path = "/albums/{id}/items", tag = "albums", operation_id = "listAlbumItems",
    params(("id" = Id, Path), ItemsQuery),
    responses((status = 200, body = Page<FileItem>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn album_items(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<ItemsQuery>,
) -> ApiResult<Json<Page<FileItem>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let album = una_content::visible(state.db(), &ctx, id).await?;
    if album.kind != KIND {
        return Err(Error::not_found("album").into());
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<ItemCursor> = request.after()?;
    let mut sql = QueryBuilder::new(
        "SELECT c.id, f.album_position AS p FROM file_items f JOIN content c ON c.id = f.id WHERE f.album_id = ",
    );
    sql.push_bind(id.get()).push(" AND ");
    push_visible(&mut sql, "c", &ctx);
    if let Some(cursor) = after {
        sql.push(" AND (f.album_position, c.id) > (")
            .push_bind(cursor.p)
            .push(", ")
            .push_bind(cursor.id.get())
            .push(")");
    }
    sql.push(" ORDER BY f.album_position, c.id LIMIT ")
        .push_bind(request.fetch_limit());
    let keys: Vec<ItemKey> = sql
        .build_query_as()
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?;
    let page = Page::from_overfetch(keys, request.limit(), |k: &ItemKey| ItemCursor {
        p: k.p,
        id: Id::from_raw(k.id),
    });
    let ids: Vec<Id> = page.items.iter().map(|k| Id::from_raw(k.id)).collect();
    Ok(Json(Page {
        items: una_files::items(&state, &ctx, &ids).await?,
        next_cursor: page.next_cursor,
    }))
}
