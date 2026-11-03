//! Lists of discussions: by category, group or author, in several orders
//! and filters. Visibility, role-limited categories included, is part of
//! every query, so pages are always full.

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, QueryBuilder};
use una_content::{ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Problem, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::DiscussionsSettings;
use crate::categories::Tree;
use crate::view::{self, Discussion};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_discussions))
        .routes(routes!(unread_count))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = DiscussionSort)]
pub enum Sort {
    /// Most recently started or replied to first.
    #[default]
    Activity,
    /// Newest first.
    Recent,
    /// Most reacted to first.
    Top,
    /// Most viewed first.
    Popular,
    /// Featured only, most recently featured first.
    Featured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = DiscussionFilter)]
pub enum Filter {
    /// Nobody has replied yet.
    Unreplied,
    /// Questions not yet resolved.
    Unresolved,
    Resolved,
    /// The viewer is subscribed.
    Subscribed,
    /// The viewer started it or replied to it.
    Partaken,
    /// Subscribed or read before, with replies since the last read.
    Unread,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    #[param(inline)]
    pub sort: Sort,
    #[param(inline)]
    pub filter: Option<Filter>,
    /// This category and its subcategories.
    pub category: Option<Id>,
    /// Only discussions in this group.
    pub context: Option<Id>,
    pub author: Option<Id>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the discussion list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DiscussionListBlock)]
pub struct ListBlock {
    pub sort: Option<Sort>,
    pub filter: Option<Filter>,
    pub category: Option<Id>,
    pub context: Option<Id>,
    pub author: Option<Id>,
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

/// Columns for the sort: a time or a count, never both.
fn sort_columns(sort: Sort) -> (Option<&'static str>, Option<&'static str>) {
    match sort {
        Sort::Activity => (Some("d.last_activity_at"), None),
        Sort::Recent => (Some("c.published_at"), None),
        Sort::Featured => (Some("c.featured_at"), None),
        Sort::Top => (None, Some("s.reactions::bigint")),
        Sort::Popular => (None, Some("s.views")),
    }
}

/// Every filter but the cursor, appended after `WHERE`.
fn push_filters(
    sql: &mut QueryBuilder<Postgres>,
    ctx: &ViewerCtx,
    query: &ListQuery,
    categories: Option<&[i64]>,
) {
    sql.push("c.kind = 'discussion' AND c.state = 'published' AND ");
    push_visible(sql, "c", ctx);
    if query.sort == Sort::Featured {
        sql.push(" AND c.featured_at IS NOT NULL");
    }
    if let Some(categories) = categories {
        sql.push(" AND d.category_id = ANY(")
            .push_bind(categories.to_vec())
            .push(")");
    }
    if let Some(context) = query.context {
        sql.push(" AND c.context_id = ").push_bind(context.get());
    }
    if let Some(author) = query.author {
        sql.push(" AND c.author_id = ").push_bind(author.get());
    }
    let me = ctx.acting.map(Id::get);
    match query.filter {
        None => {}
        Some(Filter::Unreplied) => {
            sql.push(" AND d.last_reply_id IS NULL");
        }
        Some(Filter::Unresolved) => {
            sql.push(" AND d.resolvable AND d.resolved_at IS NULL");
        }
        Some(Filter::Resolved) => {
            sql.push(" AND d.resolved_at IS NOT NULL");
        }
        Some(Filter::Subscribed) => {
            sql.push(" AND EXISTS (SELECT 1 FROM discussion_subscriptions ds WHERE ds.discussion_id = d.id AND ds.profile_id = ")
                .push_bind(me)
                .push(")");
        }
        Some(Filter::Partaken) => {
            sql.push(" AND (c.author_id = ")
                .push_bind(me)
                .push(" OR EXISTS (SELECT 1 FROM comments cm JOIN content cc ON cc.id = cm.id WHERE cm.target_id = d.id AND cc.author_id = ")
                .push_bind(me)
                .push(" AND cc.state = 'published'))");
        }
        Some(Filter::Unread) => push_unread(sql, me),
    }
}

/// Subscribed or read before, with a reply after the read position.
fn push_unread(sql: &mut QueryBuilder<Postgres>, me: Option<i64>) {
    sql.push(" AND d.last_reply_id > COALESCE((SELECT r.last_read_id FROM discussion_reads r WHERE r.discussion_id = d.id AND r.profile_id = ")
        .push_bind(me)
        .push("), 0) AND (EXISTS (SELECT 1 FROM discussion_subscriptions ds WHERE ds.discussion_id = d.id AND ds.profile_id = ")
        .push_bind(me)
        .push(") OR EXISTS (SELECT 1 FROM discussion_reads r WHERE r.discussion_id = d.id AND r.profile_id = ")
        .push_bind(me)
        .push("))");
}

const FROM: &str = " FROM discussions d JOIN content c ON c.id = d.id \
                    JOIN content_stats s ON s.content_id = d.id WHERE ";

/// Discussions the viewer may see. With the default listing (no filter,
/// sorted by activity or recency) the first page starts with the pinned
/// discussions, which then don't appear again further down.
#[utoipa::path(
    get, path = "/discussions", tag = "discussions", operation_id = "listDiscussions", params(ListQuery),
    responses((status = 200, body = Page<Discussion>), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
async fn list_discussions(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Discussion>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    if query
        .filter
        .is_some_and(|f| matches!(f, Filter::Subscribed | Filter::Partaken | Filter::Unread))
        && ctx.acting.is_none()
    {
        return Err(Error::unauthenticated().into());
    }
    let request = PageRequest {
        cursor: query.cursor.clone(),
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let categories = match query.category {
        Some(category) => {
            let mut conn = state.db().ro().acquire().await.map_err(Error::from)?;
            let tree = Tree::load(&mut conn).await?;
            let all: Vec<i64> = tree.subtree(category).into_iter().map(Id::get).collect();
            Some(all)
        }
        None => None,
    };
    let pin_first = query.filter.is_none() && matches!(query.sort, Sort::Activity | Sort::Recent);

    let mut pinned: Vec<Id> = Vec::new();
    if pin_first && after.is_none() {
        let max = state.settings().get::<DiscussionsSettings>().max_pinned;
        let mut sql = QueryBuilder::new(format!("SELECT d.id{FROM}"));
        push_filters(&mut sql, &ctx, &query, categories.as_deref());
        sql.push(" AND d.pinned_at IS NOT NULL ORDER BY d.pinned_at DESC, d.id DESC LIMIT ")
            .push_bind(i64::from(max));
        let ids: Vec<i64> = sql
            .build_query_scalar()
            .fetch_all(state.db().ro())
            .await
            .map_err(Error::from)?;
        pinned = ids.into_iter().map(Id::from_raw).collect();
    }

    let (time_column, count_column) = sort_columns(query.sort);
    let key = time_column.or(count_column).unwrap_or("d.last_activity_at");
    let mut sql = QueryBuilder::new(format!(
        "SELECT d.id, {} AS t, {} AS n{FROM}",
        time_column.unwrap_or("NULL::timestamptz"),
        count_column.unwrap_or("NULL::bigint"),
    ));
    push_filters(&mut sql, &ctx, &query, categories.as_deref());
    if pin_first {
        sql.push(" AND d.pinned_at IS NULL");
    }
    if let Some(cursor) = after {
        sql.push(format!(" AND ({key}, d.id) < ("));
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
    sql.push(format!(" ORDER BY {key} DESC, d.id DESC LIMIT "))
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
    let ids: Vec<Id> = pinned
        .into_iter()
        .chain(page.items.iter().map(|k| Id::from_raw(k.id)))
        .collect();
    let rows = view::rows(&state, &ids).await?;
    let items = view::hydrate(&state, &ctx, &viewer, rows, false).await?;
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DiscussionUnreadCount)]
pub struct UnreadCount {
    /// Subscribed or previously read discussions with new replies, up to 1000.
    pub discussions: i64,
}

/// How many discussions have replies the acting profile hasn't read.
#[utoipa::path(get, path = "/me/discussions/unread-count", tag = "discussions", operation_id = "countUnreadDiscussions", responses((status = 200, body = UnreadCount)))]
async fn unread_count(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<UnreadCount>> {
    let me = viewer.require_profile()?;
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer))).await?;
    // Candidates come from the viewer's own subscriptions and reads, so
    // the count stays cheap however many discussions the site has.
    let mut sql = QueryBuilder::new(
        "SELECT count(*) FROM (SELECT 1 FROM discussions d JOIN content c ON c.id = d.id \
         WHERE d.id IN (SELECT discussion_id FROM discussion_subscriptions WHERE profile_id = ",
    );
    sql.push_bind(me.get())
        .push(" UNION SELECT discussion_id FROM discussion_reads WHERE profile_id = ")
        .push_bind(me.get())
        .push(") AND c.state = 'published' AND ");
    push_visible(&mut sql, "c", &ctx);
    push_unread(&mut sql, Some(me.get()));
    sql.push(" LIMIT 1000) unread");
    let discussions: i64 = sql
        .build_query_scalar()
        .fetch_one(state.db().ro())
        .await
        .map_err(Error::from)?;
    Ok(Json(UnreadCount { discussions }))
}
