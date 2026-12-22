//! Lists of albums, and the photos and videos of one album. Visibility is
//! part of every query, so pages are always full.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest, search_words};
use una_files::FileItem;
use una_identity::MaybeViewer;
use una_identity::row_actions::lists;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use una_social::kind::{self, Period, SortKey};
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
    /// Only the featured albums, in the order asked for.
    #[serde(default)]
    pub featured: bool,
    /// Only albums published within this long.
    #[param(inline)]
    pub period: Option<Period>,
    pub author: Option<Id>,
    /// Only albums in this group.
    pub context: Option<Id>,
    /// Only albums with these words in their text, 2 to 200 characters; the
    /// last may be the start of a word.
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the album list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AlbumListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub featured: Option<bool>,
    pub period: Option<Period>,
    pub author: Option<Id>,
    pub context: Option<Id>,
    pub limit: Option<u32>,
}

/// Albums the viewer may see.
#[utoipa::path(get, path = "/albums", tag = "albums", operation_id = "listAlbums", security((), ("session" = []), ("bearer" = [])), params(ListQuery), responses((status = 200, body = Page<Album>)))]
async fn list_albums(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Album>>> {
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
         WHERE c.kind = 'album' AND c.state = 'published'",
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
    get, path = "/albums/{id}/items", tag = "albums", operation_id = "listAlbumItems", security((), ("session" = []), ("bearer" = [])),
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
    let album = una_content::visible(&state, &ctx, id).await?;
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
    let keys: Vec<ItemKey> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(keys, request.limit(), |k: &ItemKey| ItemCursor {
        p: k.p,
        id: Id::from_raw(k.id),
    });
    let ids: Vec<Id> = page.items.iter().map(|k| Id::from_raw(k.id)).collect();
    Ok(Json(Page {
        items: una_files::items(&state, &ctx, &ids, lists::ALBUM_ITEMS).await?,
        next_cursor: page.next_cursor,
    }))
}
