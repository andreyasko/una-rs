//! `GET /threads`: the threads of every group the viewer is in, in one list,
//! the one last replied to first. The same reading answers one viewer's page
//! and, for the change stream, the first page of many viewers at once. And
//! `GET /threads/groups`: which groups those are.

use std::collections::HashMap;

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Postgres, QueryBuilder};
use una_content::{Gates, VIEWER_COLUMNS, ViewerCtx, ViewerValues, push_visible_by_id, viewer_row};
use una_core::{Error, Id, Page, PageRequest, Result, search_words};
use una_identity::{Profile, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
use una_social::kind;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::view;

/// The first page as the change stream sends it (`threads`): what
/// `GET /threads` answers with this `limit`.
pub(crate) const FIRST_PAGE: u32 = 30;
/// Characters of a message a row shows.
const EXCERPT: usize = 280;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_threads))
        .routes(routes!(list_thread_groups))
}

/// Which threads are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThreadFilter {
    /// Every one in the viewer's groups, by when it was last replied to.
    #[default]
    All,
    /// Those with something the viewer was told of and hasn't read, by when
    /// they were last told.
    Unread,
    /// Those the viewer follows, or a part of, by when they were last told.
    Following,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ThreadListQuery {
    #[serde(default)]
    #[param(inline)]
    pub filter: ThreadFilter,
    /// Those of one group.
    pub context_id: Option<Id>,
    /// Those with a message, the first or a reply, that has these words: 2
    /// to 200 characters, the last word matching as the start of one.
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Where a thread is in its list, and the list it is in.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct ListCursor {
    of: ThreadFilter,
    at: DateTime<Utc>,
    id: Id,
}

/// The channel a thread is in.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadChannelName {
    pub id: Id,
    pub slug: String,
    pub name: String,
}

/// The start of a message.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadExcerpt {
    pub id: Id,
    pub author: Option<Profile>,
    /// Plain text on one line, up to 280 characters; empty when it is only
    /// its uploads.
    pub text: String,
    /// How many uploads it shows.
    pub uploads: i32,
    pub created_at: DateTime<Utc>,
}

/// A thread in a list of them.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadSummary {
    /// The message that started it.
    pub id: Id,
    pub channel: ThreadChannelName,
    /// The group its channel is in.
    pub group: Profile,
    /// How it starts; `null` once that message was deleted, or where the
    /// viewer may not read it.
    pub message: Option<ThreadExcerpt>,
    /// The last reply, however deep; `null` when there is none, or the
    /// viewer may not read it.
    pub last_reply: Option<ThreadExcerpt>,
    /// With `q`, the newest reply that has the words, cut to what is around
    /// them; `null` where the first message has them itself.
    pub found: Option<ThreadExcerpt>,
    /// Direct replies to the first message.
    pub replies: i32,
    /// Whether the viewer follows it, or a part of it.
    pub following: bool,
    /// Whether it has something the viewer was told of and hasn't read.
    pub unread: bool,
    /// When it was last replied to, however deep, or started.
    pub active_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    /// Changes when anything the viewer sees of it does.
    pub version: String,
}

/// The threads of the groups the viewer is in, the one last replied to
/// first: all of them, those with something unread, or those the viewer
/// follows. A thread is unread to whoever was told of it, for following it
/// or its channel, and hasn't read it since. Archived channels are left out.
/// With `q`, those in which a message the viewer may read has the words. A
/// page may have fewer than `limit` and still a cursor.
#[utoipa::path(
    get, path = "/threads", tag = "threads", operation_id = "listThreads",
    params(ThreadListQuery),
    responses((status = 200, body = Page<ThreadSummary>)),
)]
async fn list_threads(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ThreadListQuery>,
) -> ApiResult<Json<Page<ThreadSummary>>> {
    viewer.require_profile()?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<ListCursor> = request.after()?;
    if after.is_some_and(|c| c.of != query.filter) {
        let detail = "The cursor doesn't match the filter.";
        return Err(Error::invalid("cursor", "invalid_cursor", detail).into());
    }
    let words = search_words(query.q.as_deref())?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let window = Window {
        filter: query.filter,
        context: query.context_id,
        words,
        after,
        limit: request.limit(),
    };
    let mut pages = pages(&state, &[&ctx], &window).await?;
    Ok(Json(pages.pop().unwrap_or(Page {
        items: Vec::new(),
        next_cursor: None,
    })))
}

/// Where a group is in the list of them: by name, then id.
#[derive(Debug, Serialize, Deserialize)]
struct GroupCursor(String, Id);

#[derive(sqlx::FromRow)]
struct GroupName {
    id: Id,
    display_name: String,
}

/// The groups the viewer is in that have channels, by name: whose threads
/// `GET /threads` lists, and where they may start one. What they may do in a
/// channel is said with the group's channels (`GET /threads/channels`).
#[utoipa::path(
    get, path = "/threads/groups", tag = "threads", operation_id = "listThreadGroups",
    params(PageRequest),
    responses((status = 200, body = Page<Profile>)),
)]
async fn list_thread_groups(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Profile>>> {
    viewer.require_profile()?;
    let after: Option<GroupCursor> = request.after()?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let mut query = QueryBuilder::new(
        "SELECT p.id, p.display_name FROM (SELECT DISTINCT ch.context_id FROM thread_channels ch WHERE ",
    );
    push_own(&mut query, ViewerValues::Bound(&ctx));
    query.push(") own JOIN profiles p ON p.id = own.context_id");
    if let Some(GroupCursor(name, id)) = after {
        query
            .push(" WHERE (p.display_name, p.id) > (")
            .push_bind(name)
            .push(", ")
            .push_bind(id.get())
            .push(")");
    }
    query
        .push(" ORDER BY p.display_name, p.id LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<GroupName> = query.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(rows, request.limit(), |g| {
        GroupCursor(g.display_name.clone(), g.id)
    });
    let ids: Vec<Id> = page.items.iter().map(|g| g.id).collect();
    let mut groups: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(&state, &ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    Ok(Json(Page {
        items: ids.iter().filter_map(|id| groups.remove(id)).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// The first page of each of `viewers`, in order.
pub(crate) async fn first_pages(
    state: &AppState,
    viewers: &[&ViewerCtx],
) -> Result<Vec<Page<ThreadSummary>>> {
    let window = Window {
        filter: ThreadFilter::All,
        context: None,
        words: None,
        after: None,
        limit: FIRST_PAGE,
    };
    pages(state, viewers, &window).await
}

/// The part of a list a page is.
struct Window {
    filter: ThreadFilter,
    context: Option<Id>,
    /// What a message of the thread has to say.
    words: Option<String>,
    after: Option<ListCursor>,
    limit: u32,
}

/// A thread in the window of the viewer `n`, and in a search the message of
/// it that was `found`.
#[derive(sqlx::FromRow)]
struct Place {
    n: i32,
    id: Id,
    at: DateTime<Utc>,
    found: Option<Id>,
}

/// How many messages with the words are looked up at once. With more, the
/// threads are read from the newest until the page is full, which is soon
/// unless a word said so often has not been said for long.
const FEW: usize = 20_000;

/// A search of the threads.
struct Search<'a> {
    words: &'a str,
    few: Option<Hits>,
}

/// Every message of the viewers' channels with the words, where they are
/// [`FEW`]. Whether a viewer may read one is for the list's query.
struct Hits {
    messages: Vec<i64>,
    /// The threads they are in, each once.
    threads: Vec<i64>,
}

impl<'a> Search<'a> {
    async fn new(
        state: &AppState,
        viewers: &[&ViewerCtx],
        window: &Window,
        words: &'a str,
    ) -> Result<Self> {
        let contexts = viewers.iter().flat_map(|v| &v.contexts);
        let contexts: Vec<i64> = contexts.map(|id| id.get()).collect();
        // The words' index first and then each message by its id. The
        // planner can't tell how many have the words, and on its guess
        // reads every message there is.
        let mut query = QueryBuilder::new(
            "WITH s AS MATERIALIZED (SELECT content_id FROM content_search WHERE document @@ ",
        );
        kind::push_words_query(&mut query, words);
        query
            .push(
                ") SELECT x.id, x.root_id FROM s CROSS JOIN LATERAL (
                     SELECT x.id, x.root_id, x.channel_id FROM thread_messages x
                     WHERE x.id = s.content_id AND x.shown OFFSET 0
                 ) x JOIN thread_channels ch ON ch.id = x.channel_id
                 WHERE ch.archived_at IS NULL AND ch.context_id = ANY(",
            )
            .push_bind(contexts)
            .push(")");
        push_context(&mut query, window);
        query
            .push(" LIMIT ")
            .push_bind(i64::try_from(FEW + 1).unwrap_or(i64::MAX));
        let found: Vec<(i64, i64)> = query.build_query_as().fetch_all(state.db().ro()).await?;
        let few = (found.len() <= FEW).then(|| {
            let (messages, mut threads): (Vec<_>, Vec<_>) = found.into_iter().unzip();
            threads.sort_unstable();
            threads.dedup();
            Hits { messages, threads }
        });
        Ok(Self { words, few })
    }
}

/// A page for each of `viewers`: which threads are in it, then what the
/// viewer sees of each, a query each for all of them. Where the next page
/// starts is taken from the first, so one that hides a thread from the
/// viewer is short and doesn't end the list.
async fn pages(
    state: &AppState,
    viewers: &[&ViewerCtx],
    window: &Window,
) -> Result<Vec<Page<ThreadSummary>>> {
    let search = match window.words.as_deref() {
        Some(words) => Some(Search::new(state, viewers, window, words).await?),
        None => None,
    };
    let mut query = QueryBuilder::new("SELECT v.n, t.id, t.at, t.found FROM ");
    push_viewers(&mut query, viewers, |_| (Vec::new(), Vec::new()));
    query.push(" CROSS JOIN LATERAL (");
    match (&search, window.filter) {
        (Some(search), _) => push_found(&mut query, state, window, search),
        (None, ThreadFilter::All) => push_all(&mut query, window),
        (None, ThreadFilter::Unread | ThreadFilter::Following) => {
            query.push("SELECT k.thread_id AS id, k.last_at AS at, NULL::bigint AS found");
            push_told(&mut query, state, window);
            query
                .push(" ORDER BY k.last_at DESC, k.thread_id DESC LIMIT ")
                .push_bind(i64::from(window.limit) + 1);
        }
    }
    query.push(") t ORDER BY v.n, t.at DESC, t.id DESC");
    let places: Vec<Place> = query.build_query_as().fetch_all(state.db().ro()).await?;
    let mut found: Vec<Vec<Place>> = viewers.iter().map(|_| Vec::new()).collect();
    for place in places {
        if let Some(theirs) = usize::try_from(place.n).ok().and_then(|n| found.get_mut(n)) {
            theirs.push(place);
        }
    }
    let found: Vec<Page<Place>> = found
        .into_iter()
        .map(|places| {
            Page::from_overfetch(places, window.limit, |p| ListCursor {
                of: window.filter,
                at: p.at,
                id: p.id,
            })
        })
        .collect();
    let mut threads = summaries(state, viewers, &found, window.words.as_deref()).await?;
    Ok(found
        .into_iter()
        .enumerate()
        .map(|(n, page)| Page {
            items: page
                .items
                .into_iter()
                .filter_map(|place| threads.remove(&(n, place.id)))
                .collect(),
            next_cursor: page.next_cursor,
        })
        .collect())
}

/// `jsonb_to_recordset(...) AS v(...)`: the viewers, each with its place
/// `n`, and the `threads` asked for it with the message `found` in each, if
/// they were searched for.
fn push_viewers(
    query: &mut QueryBuilder<Postgres>,
    viewers: &[&ViewerCtx],
    asked: impl Fn(usize) -> (Vec<i64>, Vec<i64>),
) {
    let rows = viewers.iter().enumerate().map(|(n, ctx)| {
        let mut row = viewer_row(ctx);
        let (threads, found) = asked(n);
        row.insert("n".into(), n.into());
        row.insert("threads".into(), threads.into());
        row.insert("found".into(), found.into());
        Value::Object(row)
    });
    query
        .push("jsonb_to_recordset(")
        .push_bind(Value::Array(rows.collect()))
        .push(format!(
            ") AS v(n integer, threads bigint[], found bigint[], {VIEWER_COLUMNS})"
        ));
}

/// Appends the condition under which the marked thread `k` is listed for
/// the viewer, and counted: its channel is one of theirs, and it says
/// something to them, or has replies.
pub(crate) fn push_marked(
    query: &mut QueryBuilder<Postgres>,
    state: &AppState,
    viewer: ViewerValues<'_>,
) {
    push_own(query, viewer);
    query.push(
        " AND (m.replies > 0 OR (m.shown AND EXISTS (SELECT 1 FROM content c WHERE c.id = m.content_id AND ",
    );
    push_visible_by_id(query, "c", viewer, &state.ext::<Gates>());
    query.push(")))");
}

/// Appends the condition under which the channel `ch` is one the list is of:
/// in a group the viewer is in, which has them read all its channels, and
/// not archived. One open to everyone elsewhere is read there.
fn push_own(query: &mut QueryBuilder<Postgres>, viewer: ViewerValues<'_>) {
    query.push("ch.archived_at IS NULL AND ch.context_id = ANY(");
    viewer.push_contexts(query);
    query.push(
        ") AND EXISTS (SELECT 1 FROM profiles cx WHERE cx.id = ch.context_id AND cx.status = 'active')",
    );
}

/// Threads of the viewer's groups by their last reply. A channel's are read
/// from its index, so of the channels only those with the newest threads
/// are gone into: each of the page's is in one of as many channels.
fn push_all(query: &mut QueryBuilder<Postgres>, window: &Window) {
    let newest = |query: &mut QueryBuilder<Postgres>, limit: i64| {
        query.push(
            "SELECT m.id, m.active_at AS at FROM thread_messages m
             WHERE m.channel_id = ch.id AND m.parent_id IS NULL AND (m.shown OR m.replies > 0)",
        );
        push_after(query, window, "m.active_at", "m.id");
        query
            .push(" ORDER BY m.active_at DESC, m.id DESC LIMIT ")
            .push_bind(limit);
    };
    let limit = i64::from(window.limit) + 1;
    query.push(
        "SELECT t.id, t.at, NULL::bigint AS found FROM (
             SELECT ch.id FROM thread_channels ch CROSS JOIN LATERAL (",
    );
    newest(query, 1);
    query.push(") top WHERE ");
    push_own(query, ViewerValues::Columns("v"));
    push_context(query, window);
    query
        .push(" ORDER BY top.at DESC, top.id DESC LIMIT ")
        .push_bind(limit)
        .push(") ch CROSS JOIN LATERAL (");
    newest(query, limit);
    query
        .push(") t ORDER BY t.at DESC, t.id DESC LIMIT ")
        .push_bind(limit);
}

/// Threads a search finds, by their last reply, with the message it found in
/// each: the first where that has the words, else the newest reply that
/// does. They are put in order before any is looked into, and looked into
/// only until the page is full.
fn push_found(
    query: &mut QueryBuilder<Postgres>,
    state: &AppState,
    window: &Window,
    search: &Search<'_>,
) {
    let (id, at) = match window.filter {
        ThreadFilter::All => ("m.id", "m.active_at"),
        ThreadFilter::Unread | ThreadFilter::Following => ("k.thread_id", "k.last_at"),
    };
    query.push(format!(
        "SELECT t.id, t.at, hit.id AS found FROM (SELECT {id} AS id, {at} AS at"
    ));
    match (window.filter, &search.few) {
        (ThreadFilter::All, few) => {
            query.push(" FROM ");
            match few {
                // Each by its id, as the messages were.
                Some(hits) => query.push("unnest(").push_bind(hits.threads.clone()).push(
                    ") AS f(id) CROSS JOIN LATERAL (
                             SELECT * FROM thread_messages m WHERE m.id = f.id OFFSET 0) m",
                ),
                None => query.push("thread_messages m"),
            };
            query.push(
                " JOIN thread_channels ch ON ch.id = m.channel_id WHERE m.parent_id IS NULL AND ",
            );
            push_own(query, ViewerValues::Columns("v"));
            push_context(query, window);
            push_after(query, window, at, id);
        }
        (ThreadFilter::Unread | ThreadFilter::Following, few) => {
            push_told(query, state, window);
            if let Some(hits) = few {
                query
                    .push(" AND m.id = ANY(")
                    .push_bind(hits.threads.clone())
                    .push(")");
            }
        }
    }
    query.push(format!(
        " ORDER BY {at} DESC, {id} DESC OFFSET 0) t CROSS JOIN LATERAL (
             SELECT h.id FROM (("
    ));
    push_having(query, state, search, "x.id = t.id");
    query.push(") UNION ALL (");
    push_having(
        query,
        state,
        search,
        "x.root_id = t.id AND x.parent_id IS NOT NULL",
    );
    query
        .push(
            " ORDER BY x.posted_at DESC, x.id DESC LIMIT 1)) h ORDER BY h.reply LIMIT 1
             ) hit ORDER BY t.at DESC, t.id DESC LIMIT ",
        )
        .push_bind(i64::from(window.limit) + 1);
}

/// The messages `which` of a thread that have the words, as sections' lists
/// find them ([`kind::push_words`]), and that the viewer `v` may read: words
/// of somebody they block, or of a reply that is held, find nothing.
fn push_having(
    query: &mut QueryBuilder<Postgres>,
    state: &AppState,
    search: &Search<'_>,
    which: &str,
) {
    query.push(format!(
        "SELECT x.id, x.parent_id IS NOT NULL AS reply
         FROM thread_messages x JOIN content c ON c.id = x.id WHERE x.shown AND {which}"
    ));
    match &search.few {
        Some(hits) => {
            query
                .push(" AND x.id = ANY(")
                .push_bind(hits.messages.clone())
                .push(")");
        }
        None => kind::push_words(query, Some(search.words)),
    }
    query.push(" AND ");
    push_visible_by_id(
        query,
        "c",
        ViewerValues::Columns("v"),
        &state.ext::<Gates>(),
    );
}

/// Appends where the threads the viewer has a mark for are read from, and
/// which of them.
fn push_told(query: &mut QueryBuilder<Postgres>, state: &AppState, window: &Window) {
    query.push(
        " FROM thread_marks k
         JOIN thread_messages m ON m.id = k.thread_id JOIN thread_channels ch ON ch.id = m.channel_id
         WHERE k.profile_id = v.acting AND ",
    );
    query.push(if window.filter == ThreadFilter::Unread {
        "k.unread AND "
    } else {
        "k.following AND "
    });
    push_marked(query, state, ViewerValues::Columns("v"));
    push_context(query, window);
    push_after(query, window, "k.last_at", "k.thread_id");
}

fn push_context(query: &mut QueryBuilder<Postgres>, window: &Window) {
    if let Some(context) = window.context {
        query.push(" AND ch.context_id = ").push_bind(context.get());
    }
}

fn push_after(query: &mut QueryBuilder<Postgres>, window: &Window, at: &str, id: &str) {
    if let Some(after) = window.after {
        query
            .push(format!(" AND ({at}, {id}) < ("))
            .push_bind(after.at)
            .push(", ")
            .push_bind(after.id.get())
            .push(")");
    }
}

/// A thread as the viewer `n` sees it.
#[derive(sqlx::FromRow)]
struct Row {
    n: i32,
    id: Id,
    channel_id: Id,
    slug: String,
    name: String,
    context_id: Id,
    replies: i32,
    active_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    following: bool,
    unread: bool,
    author_id: Option<Id>,
    text: Option<String>,
    uploads: Option<i32>,
    seen: bool,
    last_id: Option<Id>,
    last_author_id: Option<Id>,
    last_text: Option<String>,
    last_uploads: Option<i32>,
    last_at: Option<DateTime<Utc>>,
    last_seen: bool,
    hit_id: Option<Id>,
    hit_author_id: Option<Id>,
    hit_text: Option<String>,
    hit_uploads: Option<i32>,
    hit_at: Option<DateTime<Utc>>,
}

/// What each viewer sees of its threads, by its place and the thread's id.
/// One that says nothing to them, for a block, is left out while nobody
/// has replied.
async fn summaries(
    state: &AppState,
    viewers: &[&ViewerCtx],
    pages: &[Page<Place>],
    words: Option<&str>,
) -> Result<HashMap<(usize, Id), ThreadSummary>> {
    if pages.iter().all(|page| page.items.is_empty()) {
        return Ok(HashMap::new());
    }
    let viewer = ViewerValues::Columns("v");
    let mut query = QueryBuilder::new(format!(
        "SELECT v.n, m.id, ch.id AS channel_id, ch.slug, ch.name, ch.context_id, m.replies, m.active_at,
                m.created_at, COALESCE(k.following, FALSE) AS following, COALESCE(k.unread, FALSE) AS unread,
                c.author_id, left(r.body_text, {cut}) AS text, cardinality(r.media_ids) AS uploads, see.seen,
                l.id AS last_id, lc.author_id AS last_author_id, left(lr.body_text, {cut}) AS last_text,
                cardinality(lr.media_ids) AS last_uploads, l.posted_at AS last_at, last_see.seen AS last_seen,
                hit.id AS hit_id, hc.author_id AS hit_author_id, cardinality(hr.media_ids) AS hit_uploads,
                hit.posted_at AS hit_at, ts_headline('simple', hr.body_text, ",
        // More than is shown, for the spaces taken out of it.
        cut = EXCERPT * 2,
    ));
    kind::push_words_query(&mut query, words.unwrap_or_default());
    query.push(
        ", 'StartSel=\"\", StopSel=\"\", MaxFragments=1, MaxWords=30, MinWords=15, ShortWord=0') AS hit_text
         FROM ",
    );
    push_viewers(&mut query, viewers, |n| {
        pages
            .get(n)
            .map(|page| {
                let found = page.items.iter().filter_map(|p| p.found);
                (
                    page.items.iter().map(|p| p.id.get()).collect(),
                    found.map(Id::get).collect(),
                )
            })
            .unwrap_or_default()
    });
    query.push(
        " JOIN thread_messages m ON m.id = ANY(v.threads)
         JOIN thread_channels ch ON ch.id = m.channel_id
         LEFT JOIN thread_marks k ON k.thread_id = m.id AND k.profile_id = v.acting
         LEFT JOIN content c ON c.id = m.content_id
         LEFT JOIN thread_revisions r ON r.message_id = m.content_id AND r.revision = m.revision
         LEFT JOIN LATERAL (
             SELECT x.id, x.revision, x.posted_at FROM thread_messages x
             WHERE x.root_id = m.id AND x.shown AND x.parent_id IS NOT NULL
             ORDER BY x.posted_at DESC, x.id DESC LIMIT 1
         ) l ON TRUE
         LEFT JOIN content lc ON lc.id = l.id
         LEFT JOIN thread_revisions lr ON lr.message_id = l.id AND lr.revision = l.revision
         LEFT JOIN thread_messages hit ON hit.id = v.found[array_position(v.threads, m.id)] AND hit.parent_id IS NOT NULL
         LEFT JOIN content hc ON hc.id = hit.id
         LEFT JOIN thread_revisions hr ON hr.message_id = hit.id AND hr.revision = hit.revision",
    );
    view::push_seen(&mut query, state, "c", "see", viewer);
    view::push_seen(&mut query, state, "lc", "last_see", viewer);
    let rows: Vec<Row> = query.build_query_as().fetch_all(state.db().ro()).await?;
    let mut people: Vec<Id> = rows
        .iter()
        .flat_map(|r| {
            [
                Some(r.context_id),
                r.author_id,
                r.last_author_id,
                r.hit_author_id,
            ]
        })
        .flatten()
        .collect();
    people.sort_unstable();
    people.dedup();
    let people: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(state, &people)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    rows.into_iter()
        .filter_map(|row| {
            let at = (usize::try_from(row.n).ok()?, row.id);
            Some(summary(row, &people)?.map(|thread| (at, thread)))
        })
        .collect()
}

/// `None` where there is nothing to list for the viewer.
fn summary(row: Row, people: &HashMap<Id, Profile>) -> Option<Result<ThreadSummary>> {
    if !row.seen && row.replies == 0 {
        return None;
    }
    let author = |id: Option<Id>| id.and_then(|id| people.get(&id).cloned());
    let excerpt =
        |text: Option<String>| kind::excerpt(&one_line(&text.unwrap_or_default()), EXCERPT);
    let mut thread = ThreadSummary {
        id: row.id,
        channel: ThreadChannelName {
            id: row.channel_id,
            slug: row.slug,
            name: row.name,
        },
        group: people.get(&row.context_id).cloned()?,
        message: row.seen.then(|| ThreadExcerpt {
            id: row.id,
            author: author(row.author_id),
            text: excerpt(row.text),
            uploads: row.uploads.unwrap_or(0),
            created_at: row.created_at,
        }),
        last_reply: row.last_id.zip(row.last_at).filter(|_| row.last_seen).map(
            |(id, created_at)| ThreadExcerpt {
                id,
                author: author(row.last_author_id),
                text: excerpt(row.last_text),
                uploads: row.last_uploads.unwrap_or(0),
                created_at,
            },
        ),
        found: row
            .hit_id
            .zip(row.hit_at)
            .map(|(id, created_at)| ThreadExcerpt {
                id,
                author: author(row.hit_author_id),
                text: excerpt(row.hit_text),
                uploads: row.hit_uploads.unwrap_or(0),
                created_at,
            }),
        replies: row.replies,
        following: row.following,
        unread: row.unread,
        active_at: row.active_at,
        created_at: row.created_at,
        version: String::new(),
    };
    Some(view::version_of(&thread).map(|version| {
        thread.version = version;
        thread
    }))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
