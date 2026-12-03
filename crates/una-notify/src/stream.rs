//! Notifications in the change stream: new ones, ones coalesced into and
//! ones marked read since the cursor, and the unread count as a badge.
//!
//! The cursor is the database snapshot this round read with (see
//! `migrations/*_sync_stream.sql`): rows remember the transaction that last
//! wrote them, and the next round sends the rows that snapshot couldn't
//! see. Transaction ids are shared by the whole cluster, so a snapshot with
//! many transactions in flight is kept as its oldest one, and rows from
//! after it may be sent again; clients drop repeats by version.

use std::collections::HashMap;

use chrono::{DateTime, Utc};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_identity::Profile;
use una_realtime::{Change, LIST_LIMIT, Part, SyncCtx, SyncSource};

use crate::Notification;

const NOTIFICATION: &str = "notification";

pub(crate) struct NotificationsSync;

#[derive(Debug, Serialize, Deserialize)]
struct NotificationsCursor {
    /// The snapshot (`pg_snapshot` text) rows were last read with.
    seen: String,
    /// Within a round cut short by the limit: the round's own snapshot,
    /// which becomes `seen` once it's done, and the last row sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<(i64, Id)>,
}

impl SyncSource for NotificationsSync {
    fn name(&self) -> &'static str {
        "notifications"
    }

    fn types(&self) -> &'static [&'static str] {
        &[]
    }

    fn sends(&self) -> &'static [&'static str] {
        &[NOTIFICATION]
    }

    fn sync<'a>(&'a self, ctx: SyncCtx<'a>) -> BoxFuture<'a, Result<Part>> {
        Box::pin(async move {
            let mut part = Part::default();
            if !ctx.lists {
                return Ok(part);
            }
            let given: Option<NotificationsCursor> = ctx
                .cursor
                .and_then(|c| serde_json::from_value(c.clone()).ok());
            let limit = i64::try_from(LIST_LIMIT).unwrap_or(200);
            let rows = changed_since(&ctx, given.as_ref(), limit).await?;
            let snapshot = rows.first().map(|r| r.snap.clone()).unwrap_or_default();
            let mut found: Vec<_> = rows.into_iter().filter(|r| r.id.is_some()).collect();

            let cursor = next_cursor(given, snapshot, &mut found, &mut part, limit);
            part.cursor = Some(serde_json::to_value(&cursor).map_err(anyhow::Error::from)?);

            part.changes.extend(changes(&ctx, found).await?);

            let mut conn = ctx.state.db().rw().acquire().await?;
            part.badges.push((
                "notifications".to_owned(),
                crate::unread(&mut conn, ctx.profile).await?,
            ));
            Ok(part)
        })
    }
}

/// A notification written since the cursor's snapshot, with the snapshot
/// this round reads with (and only that when there is none).
struct Changed {
    snap: String,
    id: Option<Id>,
    kind: Option<String>,
    actor_id: Option<Id>,
    actors: Option<i32>,
    object_id: Option<Id>,
    data: Option<serde_json::Value>,
    read: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    updated_at: Option<DateTime<Utc>>,
    xact: Option<i64>,
}

async fn changed_since(
    ctx: &SyncCtx<'_>,
    given: Option<&NotificationsCursor>,
    limit: i64,
) -> Result<Vec<Changed>> {
    // A missing cursor reads no rows, only where to start.
    Ok(sqlx::query_as!(
        Changed,
        r#"SELECT CASE WHEN (SELECT count(*) FROM pg_snapshot_xip(s.snap)) > 32
                               THEN pg_snapshot_xmin(s.snap)::text || ':' || pg_snapshot_xmin(s.snap)::text || ':'
                               ELSE s.snap::text END AS "snap!",
                          n.id AS "id?: Id", n.kind AS "kind?",
                          n.actor_id AS "actor_id: Id", n.actors AS "actors?", n.object_id AS "object_id: Id",
                          n.data AS "data?", n.read_at IS NOT NULL AS "read?", n.created_at AS "created_at?",
                          n.updated_at AS "updated_at?", n.xact::text::bigint AS "xact?"
                   FROM (SELECT pg_current_snapshot() AS snap) s
                   LEFT JOIN LATERAL (
                       SELECT * FROM notifications
                       WHERE recipient_id = $1 AND channels & 1 <> 0
                         AND xact >= pg_snapshot_xmin($2::text::pg_snapshot)
                         AND NOT pg_visible_in_snapshot(xact, $2::text::pg_snapshot)
                         AND ($3::bigint IS NULL OR (xact, id) > ($3::bigint::text::xid8, $4::bigint))
                       ORDER BY xact, id LIMIT $5
                   ) n ON true"#,
        ctx.profile.get(),
        given.map_or("1:1:", |c| c.seen.as_str()),
        given.and_then(|c| c.after.map(|a| a.0)),
        given.and_then(|c| c.after.map(|a| a.1.get())).unwrap_or(0),
        if given.is_some() { limit + 1 } else { 0 },
    )
    .fetch_all(ctx.state.db().rw())
    .await?)
}

/// Where the next round starts: past this one, or within it when the
/// limit cut it short.
fn next_cursor(
    given: Option<NotificationsCursor>,
    snapshot: String,
    found: &mut Vec<Changed>,
    part: &mut Part,
    limit: i64,
) -> NotificationsCursor {
    match given {
        None => NotificationsCursor {
            seen: snapshot,
            next: None,
            after: None,
        },
        Some(c) => {
            let next = c.next.unwrap_or(snapshot);
            if found.len() as i64 > limit {
                found.truncate(LIST_LIMIT);
                part.more = true;
                let last = found.last();
                NotificationsCursor {
                    seen: c.seen,
                    next: Some(next),
                    after: last.and_then(|r| Some((r.xact?, r.id?))),
                }
            } else {
                NotificationsCursor {
                    seen: next,
                    next: None,
                    after: None,
                }
            }
        }
    }
}

/// The changes `found` makes, each as the viewer may see it.
async fn changes(ctx: &SyncCtx<'_>, found: Vec<Changed>) -> Result<Vec<Change>> {
    let actor_ids: Vec<Id> = found.iter().filter_map(|r| r.actor_id).collect();
    let actors: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(ctx.state, &actor_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let objects: Vec<(Option<Id>, &serde_json::Value)> = found
        .iter()
        .map(|r| {
            (
                r.object_id,
                r.data.as_ref().unwrap_or(&serde_json::Value::Null),
            )
        })
        .collect();
    let mut items = crate::about::about(ctx.state, ctx.viewer, &objects)
        .await?
        .into_iter();
    let mut changes = Vec::new();
    for r in found {
        let item = items.next().flatten();
        let (
            Some(id),
            Some(kind),
            Some(actors_n),
            Some(data),
            Some(read),
            Some(created_at),
            Some(updated_at),
        ) = (
            r.id,
            r.kind,
            r.actors,
            r.data,
            r.read,
            r.created_at,
            r.updated_at,
        )
        else {
            continue;
        };
        let notification = Notification {
            id,
            kind,
            actor: r.actor_id.and_then(|a| actors.get(&a).cloned()),
            actors: actors_n,
            object_id: r.object_id,
            item,
            data,
            read,
            created_at,
            updated_at,
        };
        changes.push(Change::changed(
            NOTIFICATION,
            id,
            r.xact.unwrap_or_default().to_string(),
            serde_json::to_value(&notification).map_err(anyhow::Error::from)?,
        ));
    }
    Ok(changes)
}
