//! Conversations in the change stream: held ones that look different now
//! or that the viewer has left (or hidden), conversations of the viewer's
//! that changed since the cursor, and the unread count as the `messages`
//! badge.
//!
//! The cursor is the database snapshot the round read with, as for
//! notifications: member rows remember the transaction that last wrote
//! them, and every change to a conversation that members see writes their
//! rows (see `migrations/*_messages.sql`).

use std::collections::{HashMap, HashSet};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::AppState;
use una_realtime::{Change, Held, HeldAsk, LIST_LIMIT, Part, SyncCtx, SyncSource};

use crate::view::{self, Conversation};

const CONVERSATION: &str = "conversation";

pub(crate) struct ConversationsSync;

#[derive(Debug, Serialize, Deserialize)]
struct ConversationsCursor {
    /// The snapshot (`pg_snapshot` text) rows were last read with.
    seen: String,
    /// Within a round cut short by the limit: the round's own snapshot,
    /// which becomes `seen` once it's done, and the last row sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<(i64, Id)>,
}

/// The conversations each `(profile, conversation)` pair's profile sees
/// now: a current member who hasn't hidden it. Two queries however many.
async fn views(state: &AppState, pairs: &[(Id, Id)]) -> Result<HashMap<(Id, Id), Conversation>> {
    let rows: Vec<view::Row> = view::rows_for(state, pairs)
        .await?
        .into_iter()
        .filter(|r| !r.hidden)
        .collect();
    let keys: Vec<(Id, Id)> = rows.iter().map(|r| (r.profile_id, r.id)).collect();
    let rendered = view::render(state, rows).await?;
    Ok(keys.into_iter().zip(rendered).collect())
}

fn changed(conversation: &Conversation) -> Result<Change> {
    Ok(Change::changed(
        CONVERSATION,
        conversation.id,
        conversation.version.clone(),
        serde_json::to_value(conversation).map_err(anyhow::Error::from)?,
    ))
}

/// What changed in `held` for `profile`: conversations that look
/// different, and tombstones for those it no longer sees.
fn compare(
    profile: Id,
    held: &[&Held],
    seen: &HashMap<(Id, Id), Conversation>,
    part: &mut Part,
) -> Result<()> {
    for h in held {
        match seen.get(&(profile, h.id)) {
            Some(conversation) => {
                part.watch.push(((*h).clone(), vec![h.id]));
                if conversation.version != h.version {
                    part.changes.push(changed(conversation)?);
                }
            }
            None => part.changes.push(Change::gone(CONVERSATION, h.id)),
        }
    }
    Ok(())
}

impl SyncSource for ConversationsSync {
    fn name(&self) -> &'static str {
        "conversations"
    }

    fn types(&self) -> &'static [&'static str] {
        &[CONVERSATION]
    }

    fn held_many<'a>(
        &'a self,
        state: &'a AppState,
        asks: &'a [HeldAsk<'a>],
    ) -> BoxFuture<'a, Result<Vec<Part>>> {
        Box::pin(async move {
            let pairs: Vec<(Id, Id)> = asks
                .iter()
                .flat_map(|ask| ask.held.iter().map(|h| (ask.profile, h.id)))
                .collect();
            let seen = views(state, &pairs).await?;
            asks.iter()
                .map(|ask| {
                    let mut part = Part::default();
                    compare(ask.profile, &ask.held, &seen, &mut part)?;
                    Ok(part)
                })
                .collect()
        })
    }

    fn sync<'a>(&'a self, ctx: SyncCtx<'a>) -> BoxFuture<'a, Result<Part>> {
        Box::pin(async move {
            let mut part = Part::default();
            if !ctx.held.is_empty() {
                let pairs: Vec<(Id, Id)> = ctx.held.iter().map(|h| (ctx.profile, h.id)).collect();
                let seen = views(ctx.state, &pairs).await?;
                compare(ctx.profile, &ctx.held, &seen, &mut part)?;
            }
            if !ctx.lists {
                return Ok(part);
            }

            let given: Option<ConversationsCursor> = ctx
                .cursor
                .and_then(|c| serde_json::from_value(c.clone()).ok());
            let limit = i64::try_from(LIST_LIMIT).unwrap_or(200);
            // A missing cursor reads no rows, only where to start.
            let rows = sqlx::query!(
                r#"SELECT CASE WHEN (SELECT count(*) FROM pg_snapshot_xip(s.snap)) > 32
                               THEN pg_snapshot_xmin(s.snap)::text || ':' || pg_snapshot_xmin(s.snap)::text || ':'
                               ELSE s.snap::text END AS "snap!",
                          m.conversation_id AS "id?: Id", m.xact::text::bigint AS "xact?"
                   FROM (SELECT pg_current_snapshot() AS snap) s
                   LEFT JOIN LATERAL (
                       SELECT conversation_id, xact FROM conversation_members
                       WHERE profile_id = $1 AND xact >= pg_snapshot_xmin($2::text::pg_snapshot)
                         AND NOT pg_visible_in_snapshot(xact, $2::text::pg_snapshot)
                         AND ($3::bigint IS NULL OR (xact, conversation_id) > ($3::bigint::text::xid8, $4::bigint))
                       ORDER BY xact, conversation_id LIMIT $5
                   ) m ON true"#,
                ctx.profile.get(),
                given.as_ref().map_or("1:1:", |c| c.seen.as_str()),
                given.as_ref().and_then(|c| c.after.map(|a| a.0)),
                given.as_ref().and_then(|c| c.after.map(|a| a.1.get())).unwrap_or(0),
                if given.is_some() { limit + 1 } else { 0 },
            )
            .fetch_all(ctx.state.db().rw())
            .await?;
            let snapshot = rows.first().map(|r| r.snap.clone()).unwrap_or_default();
            let mut found: Vec<(i64, Id)> = rows
                .into_iter()
                .filter_map(|r| Some((r.xact?, r.id?)))
                .collect();
            let cursor = match given {
                None => ConversationsCursor {
                    seen: snapshot,
                    next: None,
                    after: None,
                },
                Some(c) => {
                    let next = c.next.unwrap_or(snapshot);
                    if found.len() as i64 > limit {
                        found.truncate(LIST_LIMIT);
                        part.more = true;
                        ConversationsCursor {
                            seen: c.seen,
                            next: Some(next),
                            after: found.last().copied(),
                        }
                    } else {
                        ConversationsCursor {
                            seen: next,
                            next: None,
                            after: None,
                        }
                    }
                }
            };
            part.cursor = Some(serde_json::to_value(&cursor).map_err(anyhow::Error::from)?);

            let covered: HashSet<Id> = ctx.held.iter().map(|h| h.id).collect();
            let ids: Vec<Id> = found
                .into_iter()
                .map(|(_, id)| id)
                .filter(|id| !covered.contains(id))
                .collect();
            if !ids.is_empty() {
                let pairs: Vec<(Id, Id)> = ids.iter().map(|id| (ctx.profile, *id)).collect();
                let seen = views(ctx.state, &pairs).await?;
                for id in ids {
                    match seen.get(&(ctx.profile, id)) {
                        Some(conversation) => part.changes.push(changed(conversation)?),
                        None => part.changes.push(Change::gone(CONVERSATION, id)),
                    }
                }
            }

            let mut conn = ctx.state.db().rw().acquire().await?;
            part.badges.push((
                "messages".to_owned(),
                crate::conversations::unread_count(&mut conn, ctx.profile).await?,
            ));
            Ok(part)
        })
    }
}

/// A conversation's newest messages as a client keeps them: the view of
/// `listMessages` (`limit` [`VIEW_LIMIT`]), held as `messages` with the
/// conversation's id (docs/sync-design.md, section 2, "Views"). Only for
/// its members: staff reading a conversation they aren't in do it with a
/// stated reason, each time, never through a view.
pub(crate) const MESSAGES: &str = "messages";
/// The page of newest messages a view is: what the web app's messenger reads first.
pub(crate) const VIEW_LIMIT: u32 = 30;

pub(crate) fn message_paths<'a>(
    state: &'a AppState,
    profile: Id,
    ids: &'a [Id],
) -> BoxFuture<'a, Result<HashMap<Id, String>>> {
    Box::pin(async move {
        let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
        let members = sqlx::query_scalar!(
            r#"SELECT conversation_id AS "id: Id" FROM conversation_members
               WHERE profile_id = $1 AND conversation_id = ANY($2)"#,
            profile.get(),
            &raw,
        )
        .fetch_all(state.db().rw())
        .await?;
        Ok(members
            .into_iter()
            .map(|id| {
                (
                    id,
                    format!("/api/v1/conversations/{id}/messages?limit={VIEW_LIMIT}"),
                )
            })
            .collect())
    })
}
