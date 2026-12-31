//! What a notification is about, as its reader may see it now: the item
//! (its kind, its page and what it is called) and the comment, for a client
//! to link the row. Resolved when the list is read, never stored: an item
//! the reader may no longer see (deleted, its audience narrowed, its author
//! blocked either way) is about nothing, and its title isn't sent.
//!
//! A page of notifications costs one query for all their items and
//! comments, with the visibility rule in it, and the cards of the items'
//! kinds (kept in memory for cacheable kinds), whatever the page's size.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;
use sqlx::QueryBuilder;
use una_content::{Gates, ViewerCtx, ViewerValues, push_visible_by_id};
use una_core::{Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use utoipa::ToSchema;

/// The longest title a notification carries of an item without one: the
/// start of its text, as the email's is.
const TITLE: usize = 60;

/// The item a notification is about, as the reader may see it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NotificationItem {
    /// The item's content id. For a notification about a comment (a
    /// reaction to one, a mention in one), the item the comment is on.
    pub id: Id,
    /// Its content kind: `post`, `feed_post`, `photo` and the like.
    pub kind: String,
    /// Its page, under the app's address (`/posts/12`); null for a kind
    /// with no page of its own.
    pub path: Option<String>,
    /// Its title, or the start of its text; null when it has neither.
    pub title: Option<String>,
    /// The comment it's about, when it's about one the reader may see: the
    /// one written, replied, reacted to or mentioned in. Its element on
    /// the item's page is `comment-{id}` in una-rs's templates.
    pub comment_id: Option<Id>,
    /// The comment that `comment_id` replies to, when it is a reply, so a
    /// client can open the replies it is among.
    pub comment_parent_id: Option<Id>,
}

/// A content row of a page's notifications, as the reader may see it: an
/// item, or a comment with the item it is on.
#[derive(sqlx::FromRow)]
struct Seen {
    id: i64,
    kind: String,
    target_id: Option<i64>,
    target_kind: Option<String>,
    parent_id: Option<i64>,
}

/// The comment a notification's data names (`comment_id`, as comments',
/// replies' and discussions' notifications carry it).
fn named_comment(data: &Value) -> Option<Id> {
    match data.get("comment_id")? {
        Value::String(s) => s.parse::<i64>().ok().map(Id::from_raw),
        Value::Number(n) => n.as_i64().map(Id::from_raw),
        _ => None,
    }
}

/// What each of `rows` (a notification's object and its data) is about, as
/// `viewer` may see it now, in their order. Rows with no object ask for
/// nothing; a page with no objects costs no query.
pub(crate) async fn about(
    state: &AppState,
    viewer: &Viewer,
    rows: &[(Option<Id>, &Value)],
) -> Result<Vec<Option<NotificationItem>>> {
    if rows.iter().all(|(object, _)| object.is_none()) {
        return Ok(vec![None; rows.len()]);
    }
    let ctx = ViewerCtx::load(state, &MaybeViewer(Some(viewer.clone()))).await?;
    about_for(state, &ctx, rows).await
}

/// [`about`] for a reader's context: a viewer's, or a recipient's as a
/// job sees it (`recipients::recipient_ctx`, the audience alone).
pub(crate) async fn about_for(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: &[(Option<Id>, &Value)],
) -> Result<Vec<Option<NotificationItem>>> {
    let mut ids: Vec<i64> = Vec::new();
    for (object, data) in rows {
        if let Some(object) = object {
            ids.push(object.get());
            ids.extend(named_comment(data).map(Id::get));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(vec![None; rows.len()]);
    }
    let seen = load_seen(state, ctx, ids).await?;
    let found = found_rows(rows, &seen);

    let mut items: Vec<(Id, String)> = found
        .iter()
        .flatten()
        .map(|f| (f.item, f.kind.clone()))
        .collect();
    items.sort_unstable();
    items.dedup();
    let cards = state
        .ext::<una_content::Cards>()
        .load(state, &items)
        .await?;
    let paths = state.ext::<una_social::kind::Paths>();
    Ok(found
        .into_iter()
        .map(|f| {
            let f = f?;
            let title = cards.get(&f.item).map(|card| {
                card.title
                    .clone()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| una_social::kind::excerpt(&card.text, TITLE))
            });
            Some(NotificationItem {
                id: f.item,
                path: paths.item(&f.kind, f.item),
                kind: f.kind,
                title: title.filter(|t| !t.trim().is_empty()),
                comment_id: f.comment.map(|c| c.0),
                comment_parent_id: f.comment.and_then(|c| c.1),
            })
        })
        .collect())
}

/// The objects (and named comments) among `ids` that the reader may see,
/// with the item each comment is on.
async fn load_seen(state: &AppState, ctx: &ViewerCtx, ids: Vec<i64>) -> Result<HashMap<i64, Seen>> {
    // A comment's own row is public: what it shows is its item's to say.
    let mut query = QueryBuilder::new(
        "SELECT o.id, o.kind, cm.target_id, t.kind AS target_kind, cm.parent_id
         FROM content o
         LEFT JOIN comments cm ON cm.id = o.id
         LEFT JOIN content t ON t.id = cm.target_id
         WHERE o.id = ANY(",
    );
    query.push_bind(ids).push(") AND ");
    let (viewer, gates) = (ViewerValues::Bound(ctx), state.ext::<Gates>());
    push_visible_by_id(&mut query, "o", viewer, &gates);
    query.push(" AND (cm.id IS NULL OR (t.id IS NOT NULL AND ");
    push_visible_by_id(&mut query, "t", viewer, &gates);
    query.push("))");
    Ok(query
        .build_query_as::<Seen>()
        .fetch_all(state.db().ro())
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect())
}

/// Each row's item and comment.
struct Found {
    item: Id,
    kind: String,
    comment: Option<(Id, Option<Id>)>,
}

fn found_rows(rows: &[(Option<Id>, &Value)], seen: &HashMap<i64, Seen>) -> Vec<Option<Found>> {
    let comment_of = |id: Id| -> Option<(Id, Option<Id>)> {
        let s = seen.get(&id.get())?;
        s.target_id?;
        Some((id, s.parent_id.map(Id::from_raw)))
    };
    rows.iter()
        .map(|(object, data)| {
            let s = seen.get(&(*object)?.get())?;
            Some(match (s.target_id, &s.target_kind) {
                (Some(target), Some(kind)) => Found {
                    item: Id::from_raw(target),
                    kind: kind.clone(),
                    comment: comment_of(Id::from_raw(s.id)),
                },
                _ => Found {
                    item: Id::from_raw(s.id),
                    kind: s.kind.clone(),
                    comment: named_comment(data).and_then(comment_of),
                },
            })
        })
        .collect()
}
