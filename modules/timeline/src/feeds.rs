//! Feeds. Each is a keyset walk over an index with the visibility rule in
//! the query, so pages are full and never repeat. The home feed merges the
//! inbox with activities read on demand from accounts and groups too large
//! to fan out.

use std::collections::{BTreeSet, HashSet};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, QueryBuilder};
use una_content::{ViewerCtx, ViewerValues, push_visible_as};
use una_core::{Cursor, Id, Page, PageRequest, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query};
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::view::{self, Activity, COLUMNS, FROM, Row};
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

/// One page of activities and where the next one starts.
pub(crate) struct Window {
    pub(crate) rows: Vec<Row>,
    pub(crate) next: Option<String>,
}

/// A row from a query whose parts are the activities shown above the
/// first page (sticky, pinned or promoted: part 0, newest `top_at` first)
/// and the page itself (part 1).
#[derive(sqlx::FromRow)]
struct Ranked {
    #[sqlx(flatten)]
    row: Row,
    part: i32,
}

/// The visibility rule for the item, plus the actor: nothing from or
/// reposted by a profile blocked either way, and, in feeds, nothing from
/// muted profiles. Anonymous items ignore mutes, which would reveal who
/// wrote them.
pub(crate) fn push_filter(sql: &mut QueryBuilder<Postgres>, ctx: &ViewerCtx, mutes: bool) {
    push_filter_as(sql, ViewerValues::Bound(ctx), mutes);
}

/// [`push_filter`] with the viewer's values bound or read from a viewers
/// row, so one statement answers for many viewers.
pub(crate) fn push_filter_as(
    sql: &mut QueryBuilder<Postgres>,
    viewer: ViewerValues<'_>,
    mutes: bool,
) {
    push_visible_as(sql, "c", viewer);
    // A hidden actor's activity stays across a block, as an anonymous item does.
    sql.push(" AND (a.actor_hidden OR NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = ");
    viewer.push_acting(sql);
    sql.push(" AND b.blocked_id = a.actor_id) OR (b.blocker_id = a.actor_id AND b.blocked_id = ");
    viewer.push_acting(sql);
    sql.push(")))");
    if mutes {
        sql.push(" AND NOT EXISTS (SELECT 1 FROM mutes m WHERE m.muter_id = ");
        viewer.push_acting(sql);
        sql.push(
            " AND ((m.muted_id = a.actor_id AND NOT a.actor_hidden) \
             OR (m.muted_id = c.author_id AND NOT c.anonymous)))",
        );
    }
}

/// Starts one part of a feed query: `(SELECT <row>, part, top_at FROM … WHERE `.
fn push_part(sql: &mut QueryBuilder<Postgres>, part: i32, top_at: &str) {
    sql.push(format!(
        "(SELECT {COLUMNS}, {part} AS part, {top_at} AS top_at{FROM} WHERE "
    ));
}

/// Runs a query of parts made with [`push_part`] (each closed by the
/// caller), in order: tops first, then the page.
async fn fetch_parts(
    state: &AppState,
    mut sql: QueryBuilder<Postgres>,
) -> Result<(Vec<Row>, Vec<Row>)> {
    sql.push(") u ORDER BY part, top_at DESC NULLS LAST, id DESC");
    let rows: Vec<Ranked> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let (tops, page): (Vec<Ranked>, Vec<Ranked>) = rows.into_iter().partition(|r| r.part == 0);
    Ok((
        tops.into_iter().map(|r| r.row).collect(),
        page.into_iter().map(|r| r.row).collect(),
    ))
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

/// What one part of a feed reads. A timeline is two, each in the order of
/// its own index: as one `OR` neither index gives the order, and a page read
/// every activity of the profile, or every newer one of the site.
#[derive(Clone, Copy)]
enum Source {
    Public,
    /// What is on the profile's timeline, whoever did it.
    OwnedBy(Id),
    /// What the profile did elsewhere: `activities_actor_elsewhere`.
    ElsewhereBy(Id),
}

impl Scope {
    fn sources(self) -> Vec<Source> {
        match self {
            Self::Public => vec![Source::Public],
            Self::Timeline(owner) => vec![Source::OwnedBy(owner), Source::ElsewhereBy(owner)],
        }
    }
}

impl Source {
    /// Newest first, in the words of the source's index. The planner leaves
    /// a column an `=` holds out of the order; given the range of
    /// [`push_source`] it keeps it, so only that index has the order. By the
    /// id alone it may walk the site's newest activities instead, which for
    /// a profile gone quiet are all somebody else's.
    fn newest_first(self) -> &'static str {
        match self {
            Self::Public => "a.id DESC",
            Self::OwnedBy(_) => "a.owner_id, a.id DESC",
            Self::ElsewhereBy(_) => "a.actor_id, a.id DESC",
        }
    }

    /// Leaves out what the first page shows above the rest.
    fn not_on_top(self) -> &'static str {
        match self {
            Self::Public => " AND a.sticky_at IS NULL",
            Self::OwnedBy(_) => " AND a.pinned_at IS NULL",
            Self::ElsewhereBy(_) => "",
        }
    }
}

fn push_source(sql: &mut QueryBuilder<Postgres>, source: Source) {
    let (column, id) = match source {
        Source::Public => {
            sql.push("a.verb = 'posted' AND c.audience = 'public' AND ");
            return;
        }
        Source::OwnedBy(owner) => ("a.owner_id", owner),
        Source::ElsewhereBy(actor) => {
            sql.push("NOT a.actor_hidden AND a.owner_id IS DISTINCT FROM a.actor_id AND ");
            ("a.actor_id", actor)
        }
    };
    sql.push(column)
        .push(" BETWEEN ")
        .push_bind(id.get())
        .push(" AND ")
        .push_bind(id.get())
        .push(" AND ");
}

/// Appends the activities shown above the first page: sticky ones in
/// public, pinned ones on a timeline.
fn push_tops(sql: &mut QueryBuilder<Postgres>, state: &AppState, ctx: &ViewerCtx, scope: Scope) {
    let top_at = match scope {
        Scope::Public => "a.sticky_at",
        Scope::Timeline(_) => "a.pinned_at",
    };
    push_part(sql, 0, top_at);
    push_source(
        sql,
        match scope {
            Scope::Public => Source::Public,
            Scope::Timeline(owner) => Source::OwnedBy(owner),
        },
    );
    push_filter(sql, ctx, matches!(scope, Scope::Public));
    match scope {
        Scope::Public => sql
            .push(" AND a.sticky_at IS NOT NULL ORDER BY a.sticky_at DESC LIMIT ")
            .push_bind(MAX_STICKY),
        Scope::Timeline(_) => sql
            .push(" AND a.pinned_at IS NOT NULL ORDER BY a.pinned_at DESC LIMIT ")
            .push_bind(i64::from(
                state.settings().get::<TimelineSettings>().max_pinned,
            )),
    };
    sql.push(")");
}

/// Appends the newest activities of one source, below `after`.
fn push_page(
    sql: &mut QueryBuilder<Postgres>,
    ctx: &ViewerCtx,
    scope: Scope,
    source: Source,
    after: Option<Before>,
    limit: i64,
) {
    push_part(sql, 1, "NULL::timestamptz");
    push_source(sql, source);
    push_filter(sql, ctx, matches!(scope, Scope::Public));
    sql.push(source.not_on_top());
    if let Some(Before(before)) = after {
        sql.push(" AND a.id < ").push_bind(before.get());
    }
    sql.push(format!(" ORDER BY {} LIMIT ", source.newest_first()))
        .push_bind(limit)
        .push(")");
}

/// A chronological feed in one query, with its tops on the first page.
async fn chronological(
    state: &AppState,
    ctx: &ViewerCtx,
    scope: Scope,
    request: &PageRequest,
) -> Result<Window> {
    let after: Option<Before> = request.after()?;
    let mut sql = QueryBuilder::new("SELECT * FROM (");
    if after.is_none() {
        push_tops(&mut sql, state, ctx, scope);
        sql.push(" UNION ALL ");
    }
    for (n, source) in scope.sources().into_iter().enumerate() {
        if n > 0 {
            sql.push(" UNION ALL ");
        }
        push_page(&mut sql, ctx, scope, source, after, request.fetch_limit());
    }
    let (mut rows, page) = fetch_parts(state, sql).await?;
    let page = Page::from_overfetch(page, request.limit(), |r| Before(r.id));
    rows.extend(page.items);
    Ok(Window {
        rows,
        next: page.next_cursor,
    })
}

/// Appends the promoted activities the viewer may see, for the top of the
/// first page.
fn push_promoted(sql: &mut QueryBuilder<Postgres>, ctx: &ViewerCtx) {
    push_part(sql, 0, "a.promoted_at");
    push_filter(sql, ctx, true);
    sql.push(" AND a.promoted_at IS NOT NULL ORDER BY a.promoted_at DESC LIMIT ")
        .push_bind(MAX_PROMOTED)
        .push(")");
}

/// Ids from the three home streams, each newest first, below `before`:
/// the inbox, large accounts the viewer follows, and large groups they're
/// in. One query, so one round trip.
async fn streams(
    state: &AppState,
    ctx: &ViewerCtx,
    me: Id,
    before: i64,
    horizon: i64,
    k: i64,
) -> Result<[Vec<i64>; 3]> {
    let contexts: Vec<i64> = ctx.contexts.iter().map(|c| c.get()).collect();
    let rows = sqlx::query!(
        r#"(SELECT activity_id AS "id!", 0 AS "stream!" FROM feed_inbox
            WHERE profile_id = $1 AND activity_id < $2 AND activity_id >= $3
            ORDER BY activity_id DESC LIMIT $4)
           UNION ALL
           (SELECT a.id, 1 FROM activities a
            WHERE a.pull_actor AND a.id < $2 AND a.id >= $3
              AND a.actor_id IN (SELECT followee_id FROM follows WHERE follower_id = $1)
            ORDER BY a.id DESC LIMIT $4)
           UNION ALL
           (SELECT a.id, 2 FROM activities a
            WHERE a.pull_context AND a.id < $2 AND a.id >= $3 AND a.context_id = ANY($5)
            ORDER BY a.id DESC LIMIT $4)"#,
        me.get(),
        before,
        horizon,
        k,
        &contexts,
    )
    .fetch_all(state.db().ro())
    .await?;
    let mut streams: [Vec<i64>; 3] = Default::default();
    for row in rows {
        if let Some(stream) = usize::try_from(row.stream)
            .ok()
            .and_then(|s| streams.get_mut(s))
        {
            stream.push(row.id);
        }
    }
    for stream in &mut streams {
        stream.sort_unstable_by(|a, b| b.cmp(a));
    }
    Ok(streams)
}

/// The viewer's home feed: their inbox, merged with what large accounts
/// they follow and large groups they're in posted.
pub(crate) async fn home_window(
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
    let mut found: Vec<Row> = Vec::new();
    let mut objects = HashSet::new();
    // Promoted activities ride along with the first round's query.
    let mut tops = after.is_none();
    let mut promoted_count = 0;
    let mut exhausted = false;
    for _ in 0..HOME_ROUNDS {
        let streams = streams(state, ctx, me, before, horizon, k).await?;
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
        if !candidates.is_empty() || tops {
            let mut sql = QueryBuilder::new("SELECT * FROM (");
            if tops {
                push_promoted(&mut sql, ctx);
            }
            if !candidates.is_empty() {
                if tops {
                    sql.push(" UNION ALL ");
                }
                push_part(&mut sql, 1, "NULL::timestamptz");
                sql.push("a.id = ANY(")
                    .push_bind(candidates.into_iter().collect::<Vec<_>>())
                    .push(") AND a.promoted_at IS NULL AND ");
                push_filter(&mut sql, ctx, true);
                sql.push(")");
            }
            let (promoted, page) = fetch_parts(state, sql).await?;
            for row in promoted {
                if objects.insert(row.object_id) {
                    found.push(row);
                    promoted_count += 1;
                }
            }
            for row in page {
                // A repost of something already in the page adds nothing.
                if objects.insert(row.object_id) {
                    found.push(row);
                }
            }
            tops = false;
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
        next = found.last().map(|r| Cursor::encode(&Before(r.id)));
    } else if !exhausted {
        next = Some(Cursor::encode(&Before(Id::from_raw(before))));
    }
    Ok(Window { rows: found, next })
}

/// A hot-feed row: the activity and its score.
#[derive(sqlx::FromRow)]
struct Scored {
    #[sqlx(flatten)]
    row: Row,
    score: f64,
}

async fn hot_window(state: &AppState, ctx: &ViewerCtx, request: &PageRequest) -> Result<Window> {
    let after: Option<HotAt> = request.after()?;
    let mut sql = QueryBuilder::new(format!(
        "SELECT {COLUMNS}, h.score{FROM} JOIN hot_scores h ON h.activity_id = a.id WHERE "
    ));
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
    let rows: Vec<Scored> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| HotAt(r.score, r.row.id));
    Ok(Window {
        rows: page.items.into_iter().map(|r| r.row).collect(),
        next: page.next_cursor,
    })
}

async fn render(state: &AppState, ctx: &ViewerCtx, window: Window) -> Result<Page<Activity>> {
    Ok(Page {
        items: view::render(state, ctx, window.rows).await?,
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
#[utoipa::path(get, path = "/feeds/public", tag = "timeline", operation_id = "publicFeed", security((), ("session" = []), ("bearer" = [])), params(FeedQuery), responses((status = 200, body = Page<Activity>)))]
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
#[utoipa::path(get, path = "/feeds/hot", tag = "timeline", operation_id = "hotFeed", security((), ("session" = []), ("bearer" = [])), params(FeedQuery), responses((status = 200, body = Page<Activity>)))]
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
#[utoipa::path(get, path = "/feeds/for-you", tag = "timeline", operation_id = "forYouFeed", security((), ("session" = []), ("bearer" = [])), params(FeedQuery), responses((status = 200, body = Page<Activity>)))]
async fn for_you(
    State(state): State<AppState>,
    Ext(for_you): Ext<ForYou>,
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

    // The two windows are independent; read them at once.
    let main = async {
        match at.main.request(main_share) {
            Some(sub) => Ok::<_, una_core::Error>(Some(match ctx.acting {
                Some(me) => home_window(&state, &ctx, me, &sub).await?,
                None => chronological(&state, &ctx, Scope::Public, &sub).await?,
            })),
            None => Ok(None),
        }
    };
    let hot = async {
        match at.hot.request(hot_share) {
            Some(sub) => Ok::<_, una_core::Error>(Some(hot_window(&state, &ctx, &sub).await?)),
            None => Ok(None),
        }
    };
    let (main, hot) = futures::try_join!(main, hot)?;
    let (mut rows, main_next) = main.map_or((Vec::new(), None), |w| (w.rows, w.next));
    let (hot_rows, hot_next) = hot.map_or((Vec::new(), None), |w| (w.rows, w.next));
    let main_len = rows.len();
    rows.extend(hot_rows);
    // One render, so the page's live state is one query.
    let mut main_items = view::render(&state, &ctx, rows).await?;
    let hot_items = main_items.split_off(main_len.min(main_items.len()));
    let ranked = for_you.ranker().rank(main_items, hot_items);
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
///
/// A person's or organization's timeline is only for viewers its
/// `visible_to` reaches. Its items keep their own audiences wherever else
/// they are listed.
#[utoipa::path(
    get, path = "/profiles/{id}/timeline", tag = "timeline", operation_id = "profileTimeline", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), FeedQuery),
    responses(
        (status = 200, body = Page<Activity>),
        (status = 403, description = "`profile_restricted`: the profile isn't visible to the viewer.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn timeline(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<FeedQuery>,
) -> ApiResult<Json<Page<Activity>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let window = chronological(&state, &ctx, Scope::Timeline(id), &query.request()).await?;
    // Whose timeline it is comes with the page's authors, so a page costs
    // what it did; the page is dropped when the profile's audience doesn't
    // reach the viewer. A group has no audience here: its content has.
    let (items, subject) = view::render_about(&state, &ctx, window.rows, id).await?;
    if let Some(subject) = subject {
        una_identity::require_view(&state, &viewer, &subject).await?;
    }
    Ok(Json(Page {
        items,
        next_cursor: window.next,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// How Postgres reads one source's page when it may neither sort nor
    /// scan the table, so that a plan which has the order from its index is
    /// taken however few rows there are.
    async fn plan(pool: &sqlx::PgPool, source: Source) -> String {
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(
            "SET LOCAL enable_seqscan = off; SET LOCAL enable_bitmapscan = off;
             SET LOCAL enable_sort = off; SET LOCAL enable_incremental_sort = off",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        let mut sql = QueryBuilder::new("EXPLAIN SELECT * FROM (");
        let (ctx, after) = (ViewerCtx::guest(), Some(Before(Id::from_raw(9))));
        push_page(
            &mut sql,
            &ctx,
            Scope::Timeline(Id::from_raw(1)),
            source,
            after,
            21,
        );
        sql.push(") u");
        let lines: Vec<String> = sql.build_query_scalar().fetch_all(&mut *tx).await.unwrap();
        lines.join("\n")
    }

    /// Any other plan reads every activity of the profile, or the site's.
    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn a_timeline_is_read_in_the_order_of_its_indexes(pool: sqlx::PgPool) {
        for (source, index) in [
            (Source::OwnedBy(Id::from_raw(1)), "activities_owner"),
            (
                Source::ElsewhereBy(Id::from_raw(1)),
                "activities_actor_elsewhere",
            ),
        ] {
            let plan = plan(&pool, source).await;
            assert!(
                plan.contains(&format!("using {index} on activities")) && !plan.contains("Sort"),
                "{plan}"
            );
        }
    }
}
