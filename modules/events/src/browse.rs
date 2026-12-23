//! Lists of events: upcoming ones soonest first, past ones latest first.
//! Visibility is part of the query, so pages are always full.

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{ViewerCtx, push_visible};
use una_core::{Id, Page, PageRequest, search_words};
use una_identity::MaybeViewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::view::{self, Event};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list_events))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EventWhen {
    /// Not over yet (its end, or its start when it has none, is still to
    /// come), soonest first.
    #[default]
    Upcoming,
    /// Over, most recent first.
    Past,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    #[param(inline)]
    pub when: EventWhen,
    pub author: Option<Id>,
    /// Only events in this group.
    pub context: Option<Id>,
    /// Only featured events.
    #[serde(default)]
    pub featured: bool,
    /// Only events with these words in their text, 2 to 200 characters; the
    /// last may be the start of a word.
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the event list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = EventListBlock)]
pub struct ListBlock {
    pub when: Option<EventWhen>,
    pub author: Option<Id>,
    pub context: Option<Id>,
    pub featured: Option<bool>,
    pub limit: Option<u32>,
}

/// Keyset position: the start and the id.
#[derive(Debug, Serialize, Deserialize)]
struct Cursor {
    t: DateTime<Utc>,
    id: Id,
}

#[derive(sqlx::FromRow)]
struct Key {
    id: i64,
    t: DateTime<Utc>,
}

/// Published events the viewer may see.
#[utoipa::path(get, path = "/events", tag = "events", operation_id = "listEvents", security((), ("session" = []), ("bearer" = [])), params(ListQuery), responses((status = 200, body = Page<Event>)))]
async fn list_events(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Event>>> {
    let words = search_words(query.q.as_deref())?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let (over, compare, order) = match query.when {
        EventWhen::Upcoming => (">=", ">", "ASC"),
        EventWhen::Past => ("<", "<", "DESC"),
    };
    let mut sql = QueryBuilder::new(
        "SELECT e.id, e.starts_at AS t FROM events e JOIN content c ON c.id = e.id
         WHERE c.kind = 'event' AND c.state = 'published' AND ",
    );
    push_visible(&mut sql, "c", &ctx);
    sql.push(format!(" AND coalesce(e.ends_at, e.starts_at) {over} "))
        .push_bind(state.clock().now());
    if let Some(author) = query.author {
        sql.push(" AND c.author_id = ").push_bind(author.get());
    }
    if let Some(context) = query.context {
        sql.push(" AND c.context_id = ").push_bind(context.get());
    }
    if query.featured {
        sql.push(" AND c.featured_at IS NOT NULL");
    }
    una_social::kind::push_words(&mut sql, words.as_deref());
    if let Some(cursor) = after {
        sql.push(format!(" AND (e.starts_at, e.id) {compare} ("))
            .push_bind(cursor.t)
            .push(", ")
            .push_bind(cursor.id.get())
            .push(")");
    }
    sql.push(format!(
        " ORDER BY e.starts_at {order}, e.id {order} LIMIT "
    ))
    .push_bind(request.fetch_limit());
    let keys: Vec<Key> = sql.build_query_as().fetch_all(state.db().ro()).await?;

    let page = Page::from_overfetch(keys, request.limit(), |k: &Key| Cursor {
        t: k.t,
        id: Id::from_raw(k.id),
    });
    let ids: Vec<Id> = page.items.iter().map(|k| Id::from_raw(k.id)).collect();
    let events = view::hydrate(&state, &ctx, view::rows(&state, &ids).await?, false).await?;
    Ok(Json(Page {
        items: events,
        next_cursor: page.next_cursor,
    }))
}
