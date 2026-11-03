//! Feeds. Each is a keyset walk over an index with the visibility rule in
//! the query, so pages are full and never repeat. The home feed merges the
//! inbox with activities read on demand from accounts and groups too large
//! to fan out.

use std::collections::{BTreeSet, HashSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, QueryBuilder};
use una_content::{ViewerCtx, push_visible};
use una_core::{Cursor, Id, Page, PageRequest, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::view::{self, Activity};
use crate::{ForYou, TimelineSettings};

/// Promoted activities shown above the first page of home and For You.
const MAX_PROMOTED: i64 = 3;
/// Sticky activities shown above the first page of the public feed.
const MAX_STICKY: i64 = 10;
/// Rounds of reading the home streams before returning a short page.
const HOME_ROUNDS: usize = 4;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(home))
        .routes(routes!(public))
        .routes(routes!(hot))
        .routes(routes!(for_you))
        .routes(routes!(timeline))
}

/// The oldest activity home feeds reach.
pub(crate) fn horizon(state: &AppState) -> Id {
    let days = state.settings().get::<TimelineSettings>().inbox_days;
    let since = state.clock().now() - chrono::Duration::days(i64::from(days));
    Id::min_at(since.timestamp_millis())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FeedQuery {
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

impl FeedQuery {
    fn request(&self) -> PageRequest {
        PageRequest {
            cursor: self.cursor.clone(),
            limit: self.limit,
        }
    }
}

/// Activities newer than this are already shown.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Before(Id);

#[derive(Debug, Serialize, Deserialize)]
struct HotAt(f64, Id);

/// One page of activity ids and where the next one starts.
struct Window {
    ids: Vec<(Id, Id)>,
    next: Option<String>,
}

/// The visibility rule for the item, plus the actor: nothing from or
/// reposted by a profile blocked either way, and, in feeds, nothing from
/// muted profiles. Anonymous items ignore mutes, which would reveal who
/// wrote them.
fn push_filter(sql: &mut QueryBuilder<Postgres>, ctx: &ViewerCtx, mutes: bool) {
    push_visible(sql, "c", ctx);
    let me = ctx.acting.map(Id::get);
    sql.push(" AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = ")
        .push_bind(me)
        .push(" AND b.blocked_id = a.actor_id) OR (b.blocker_id = a.actor_id AND b.blocked_id = ")
        .push_bind(me)
        .push("))");
    if mutes {
        sql.push(" AND NOT EXISTS (SELECT 1 FROM mutes m WHERE m.muter_id = ")
            .push_bind(me)
            .push(
                " AND ((m.muted_id = a.actor_id AND NOT a.actor_hidden) \
                 OR (m.muted_id = c.author_id AND NOT c.anonymous)))",
            );
    }
}

const FROM: &str = " FROM activities a JOIN content c ON c.id = a.object_id WHERE ";

async fn fetch_pairs(state: &AppState, mut sql: QueryBuilder<Postgres>) -> Result<Vec<(Id, Id)>> {
    let rows: Vec<(i64, i64)> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    Ok(rows
        .into_iter()
        .map(|(a, o)| (Id::from_raw(a), Id::from_raw(o)))
        .collect())
}

/// Where a chronological feed reads.
#[derive(Clone, Copy)]
enum Scope {
    /// Public items as they were posted.
    Public,
    /// A profile's or group's timeline: what it owns, and what the profile
    /// posted or reposted elsewhere.
    Timeline(Id),
}

fn push_scope(sql: &mut QueryBuilder<Postgres>, scope: Scope) {
    match scope {
        Scope::Public => {
            sql.push("a.verb = 'posted' AND c.audience = 'public' AND ");
        }
        Scope::Timeline(owner) => {
            sql.push("(a.owner_id = ")
                .push_bind(owner.get())
                .push(" OR (a.actor_id = ")
                .push_bind(owner.get())
                .push(" AND NOT a.actor_hidden)) AND ");
        }
    }
}

/// Activities shown above the first page: sticky ones in public, pinned
/// ones on a timeline.
async fn tops(state: &AppState, ctx: &ViewerCtx, scope: Scope) -> Result<Vec<(Id, Id)>> {
    let mut sql = QueryBuilder::new(format!("SELECT a.id, a.object_id{FROM}"));
    push_scope(&mut sql, scope);
    push_filter(&mut sql, ctx, matches!(scope, Scope::Public));
    match scope {
        Scope::Public => sql
            .push(" AND a.sticky_at IS NOT NULL ORDER BY a.sticky_at DESC LIMIT ")
            .push_bind(MAX_STICKY),
        Scope::Timeline(owner) => sql
            .push(" AND a.owner_id = ")
            .push_bind(owner.get())
            .push(" AND a.pinned_at IS NOT NULL ORDER BY a.pinned_at DESC LIMIT ")
            .push_bind(i64::from(
                state.settings().get::<TimelineSettings>().max_pinned,
            )),
    };
    fetch_pairs(state, sql).await
}

async fn chronological(
    state: &AppState,
    ctx: &ViewerCtx,
    scope: Scope,
    request: &PageRequest,
) -> Result<Window> {
    let after: Option<Before> = request.after()?;
    let mut ids = match after {
        None => tops(state, ctx, scope).await?,
        Some(_) => Vec::new(),
    };
    let mut sql = QueryBuilder::new(format!("SELECT a.id, a.object_id{FROM}"));
    push_scope(&mut sql, scope);
    push_filter(&mut sql, ctx, matches!(scope, Scope::Public));
    match scope {
        Scope::Public => sql.push(" AND a.sticky_at IS NULL"),
        Scope::Timeline(owner) => sql
            .push(" AND NOT (a.pinned_at IS NOT NULL AND a.owner_id IS NOT DISTINCT FROM ")
            .push_bind(owner.get())
            .push(")"),
    };
    if let Some(Before(before)) = after {
        sql.push(" AND a.id < ").push_bind(before.get());
    }
    sql.push(" ORDER BY a.id DESC LIMIT ")
        .push_bind(request.fetch_limit());
    let page = Page::from_overfetch(fetch_pairs(state, sql).await?, request.limit(), |p| {
        Before(p.0)
    });
    ids.extend(page.items);
    Ok(Window {
        ids,
        next: page.next_cursor,
    })
}

/// Promoted activities the viewer may see, for the top of the first page.
async fn promoted(state: &AppState, ctx: &ViewerCtx) -> Result<Vec<(Id, Id)>> {
    let mut sql = QueryBuilder::new(format!("SELECT a.id, a.object_id{FROM}"));
    push_filter(&mut sql, ctx, true);
    sql.push(" AND a.promoted_at IS NOT NULL ORDER BY a.promoted_at DESC LIMIT ")
        .push_bind(MAX_PROMOTED);
    fetch_pairs(state, sql).await
}

/// Ids from one home stream, newest first, below `before`.
async fn stream(
    state: &AppState,
    ctx: &ViewerCtx,
    me: Id,
    which: usize,
    before: i64,
    horizon: i64,
    k: i64,
) -> Result<Vec<i64>> {
    let rows = match which {
        0 => {
            sqlx::query_scalar!(
                "SELECT activity_id FROM feed_inbox
                 WHERE profile_id = $1 AND activity_id < $2 AND activity_id >= $3
                 ORDER BY activity_id DESC LIMIT $4",
                me.get(),
                before,
                horizon,
                k,
            )
            .fetch_all(state.db().ro())
            .await?
        }
        1 => {
            sqlx::query_scalar!(
                "SELECT a.id FROM activities a
                 WHERE a.pull_actor AND a.id < $2 AND a.id >= $3
                   AND a.actor_id IN (SELECT followee_id FROM follows WHERE follower_id = $1)
                 ORDER BY a.id DESC LIMIT $4",
                me.get(),
                before,
                horizon,
                k,
            )
            .fetch_all(state.db().ro())
            .await?
        }
        _ => {
            let contexts: Vec<i64> = ctx.contexts.iter().map(|c| c.get()).collect();
            if contexts.is_empty() {
                return Ok(Vec::new());
            }
            sqlx::query_scalar!(
                "SELECT a.id FROM activities a
                 WHERE a.pull_context AND a.id < $2 AND a.id >= $3 AND a.context_id = ANY($1)
                 ORDER BY a.id DESC LIMIT $4",
                &contexts,
                before,
                horizon,
                k,
            )
            .fetch_all(state.db().ro())
            .await?
        }
    };
    Ok(rows)
}

/// The viewer's home feed: their inbox, merged with what large accounts
/// they follow and large groups they're in posted.
async fn home_window(
    state: &AppState,
    ctx: &ViewerCtx,
    me: Id,
    request: &PageRequest,
) -> Result<Window> {
    let after: Option<Before> = request.after()?;
    let limit = request.limit() as usize;
    let k = i64::from(request.limit()) * 2 + 10;
    let horizon = horizon(state).get();
    let mut before = after.map_or(i64::MAX, |b| b.0.get());
    let mut found: Vec<(Id, Id)> = Vec::new();
    let mut objects = HashSet::new();
    if after.is_none() {
        for pair in promoted(state, ctx).await? {
            objects.insert(pair.1);
            found.push(pair);
        }
    }
    let promoted_count = found.len();
    let mut exhausted = false;
    for _ in 0..HOME_ROUNDS {
        let mut streams = Vec::with_capacity(3);
        for which in 0..3 {
            streams.push(stream(state, ctx, me, which, before, horizon, k).await?);
        }
        // Ids at or above the frontier are complete: every stream that
        // was cut off by `k` has been read at least that far.
        let frontier = streams
            .iter()
            .filter(|s| s.len() as i64 == k)
            .filter_map(|s| s.last().copied())
            .max();
        let candidates: BTreeSet<i64> = streams
            .into_iter()
            .flatten()
            .filter(|id| frontier.is_none_or(|f| *id >= f))
            .collect();
        if !candidates.is_empty() {
            let mut sql = QueryBuilder::new(format!("SELECT a.id, a.object_id{FROM}a.id = ANY("));
            sql.push_bind(candidates.into_iter().collect::<Vec<_>>())
                .push(") AND a.promoted_at IS NULL AND ");
            push_filter(&mut sql, ctx, true);
            sql.push(" ORDER BY a.id DESC");
            for (id, object) in fetch_pairs(state, sql).await? {
                // A repost of something already in the page adds nothing.
                if objects.insert(object) {
                    found.push((id, object));
                }
            }
        }
        match frontier {
            None => {
                exhausted = true;
                break;
            }
            Some(f) => before = f,
        }
        if found.len() - promoted_count > limit {
            break;
        }
    }
    let mut next = None;
    if found.len() - promoted_count > limit {
        found.truncate(promoted_count + limit);
        next = found.last().map(|p| Cursor::encode(&Before(p.0)));
    } else if !exhausted {
        next = Some(Cursor::encode(&Before(Id::from_raw(before))));
    }
    Ok(Window { ids: found, next })
}

async fn hot_window(state: &AppState, ctx: &ViewerCtx, request: &PageRequest) -> Result<Window> {
    let after: Option<HotAt> = request.after()?;
    let mut sql = QueryBuilder::new(
        "SELECT a.id, a.object_id, h.score FROM hot_scores h \
         JOIN activities a ON a.id = h.activity_id JOIN content c ON c.id = a.object_id WHERE ",
    );
    push_filter(&mut sql, ctx, true);
    if let Some(HotAt(score, id)) = after {
        sql.push(" AND (h.score, a.id) < (")
            .push_bind(score)
            .push(", ")
            .push_bind(id.get())
            .push(")");
    }
    sql.push(" ORDER BY h.score DESC, a.id DESC LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<(i64, i64, f64)> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| HotAt(r.2, Id::from_raw(r.0)));
    Ok(Window {
        ids: page
            .items
            .into_iter()
            .map(|(a, o, _)| (Id::from_raw(a), Id::from_raw(o)))
            .collect(),
        next: page.next_cursor,
    })
}

async fn render(state: &AppState, ctx: &ViewerCtx, window: Window) -> Result<Page<Activity>> {
    let ids: Vec<Id> = window.ids.iter().map(|p| p.0).collect();
    Ok(Page {
        items: view::load(state, ctx, &ids).await?,
        next_cursor: window.next,
    })
}

/// The viewer's home feed: what they, the profiles they follow and their
/// groups posted or reposted over the last `inbox_days`, newest first,
/// after any promoted activities.
#[utoipa::path(
    get, path = "/feeds/home", tag = "timeline", operation_id = "homeFeed", params(FeedQuery),
    responses((status = 200, body = Page<Activity>), (status = 401, body = Problem, content_type = "application/problem+json")),
)]
async fn home(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<FeedQuery>,
) -> ApiResult<Json<Page<Activity>>> {
    let me = viewer.require_profile()?;
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer))).await?;
    let window = home_window(&state, &ctx, me, &query.request()).await?;
    Ok(Json(render(&state, &ctx, window).await?))
}

/// Public items as they're posted, after any sticky activities.
#[utoipa::path(get, path = "/feeds/public", tag = "timeline", operation_id = "publicFeed", params(FeedQuery), responses((status = 200, body = Page<Activity>)))]
async fn public(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<FeedQuery>,
) -> ApiResult<Json<Page<Activity>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let window = chronological(&state, &ctx, Scope::Public, &query.request()).await?;
    Ok(Json(render(&state, &ctx, window).await?))
}

/// Recent posts with the most reactions, replies and reposts, cooling
/// down with age. Scores are refreshed every few minutes.
#[utoipa::path(get, path = "/feeds/hot", tag = "timeline", operation_id = "hotFeed", params(FeedQuery), responses((status = 200, body = Page<Activity>)))]
async fn hot(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<FeedQuery>,
) -> ApiResult<Json<Page<Activity>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let window = hot_window(&state, &ctx, &query.request()).await?;
    Ok(Json(render(&state, &ctx, window).await?))
}

/// Where one of For You's streams is.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Position {
    Start,
    At(String),
    Done,
}

impl Position {
    fn request(&self, limit: u32) -> Option<PageRequest> {
        match self {
            Self::Start => Some(PageRequest {
                cursor: None,
                limit: Some(limit),
            }),
            Self::At(cursor) => Some(PageRequest {
                cursor: Some(cursor.clone()),
                limit: Some(limit),
            }),
            Self::Done => None,
        }
    }

    fn after(next: Option<String>) -> Self {
        next.map_or(Self::Done, Self::At)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Mixed {
    main: Position,
    hot: Position,
}

/// The home feed (the public feed for guests) mixed with the hot feed by
/// the site's ranker; by default two home items, then one hot item.
#[utoipa::path(get, path = "/feeds/for-you", tag = "timeline", operation_id = "forYouFeed", params(FeedQuery), responses((status = 200, body = Page<Activity>)))]
async fn for_you(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<FeedQuery>,
) -> ApiResult<Json<Page<Activity>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let request = query.request();
    let at: Mixed = request.after()?.unwrap_or(Mixed {
        main: Position::Start,
        hot: Position::Start,
    });
    let limit = request.limit();
    let hot_share = (limit / 3).max(1);
    let main_share = limit.saturating_sub(hot_share).max(1);

    let main = match at.main.request(main_share) {
        Some(sub) => Some(match ctx.acting {
            Some(me) => home_window(&state, &ctx, me, &sub).await?,
            None => chronological(&state, &ctx, Scope::Public, &sub).await?,
        }),
        None => None,
    };
    let hot = match at.hot.request(hot_share) {
        Some(sub) => Some(hot_window(&state, &ctx, &sub).await?),
        None => None,
    };
    let (main_ids, main_next) = main.map_or((Vec::new(), None), |w| (w.ids, w.next));
    let (hot_ids, hot_next) = hot.map_or((Vec::new(), None), |w| (w.ids, w.next));
    let main_items = view::load(
        &state,
        &ctx,
        &main_ids.iter().map(|p| p.0).collect::<Vec<_>>(),
    )
    .await?;
    let hot_items = view::load(
        &state,
        &ctx,
        &hot_ids.iter().map(|p| p.0).collect::<Vec<_>>(),
    )
    .await?;
    let ranked = state.ext::<ForYou>().ranker().rank(main_items, hot_items);
    let mut seen = HashSet::new();
    let items = ranked
        .into_iter()
        .filter(|a| seen.insert(a.object.id))
        .collect();
    let next = Mixed {
        main: Position::after(main_next),
        hot: Position::after(hot_next),
    };
    let more = !matches!((&next.main, &next.hot), (Position::Done, Position::Done));
    Ok(Json(Page {
        items,
        next_cursor: more.then(|| Cursor::encode(&next)),
    }))
}

/// A profile's or group's timeline: pinned activities first, then what it
/// owns and what the profile posted or reposted elsewhere, newest first.
/// Anonymous items never appear on their author's timeline.
#[utoipa::path(
    get, path = "/profiles/{id}/timeline", tag = "timeline", operation_id = "profileTimeline",
    params(("id" = Id, Path), FeedQuery), responses((status = 200, body = Page<Activity>)),
)]
async fn timeline(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<FeedQuery>,
) -> ApiResult<Json<Page<Activity>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let window = chronological(&state, &ctx, Scope::Timeline(id), &query.request()).await?;
    Ok(Json(render(&state, &ctx, window).await?))
}
