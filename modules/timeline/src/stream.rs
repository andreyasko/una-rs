//! The timeline's part of the change stream: activities clients hold, and
//! new entries at the top of the viewer's home feed.

use std::collections::{HashMap, HashSet};

use futures::future::BoxFuture;
use serde_json::Value;
use sqlx::{Postgres, QueryBuilder};
use una_content::{VIEWER_COLUMNS, ViewerCtx, ViewerValues, viewer_row};
use una_core::{Id, PageRequest, Result};
use una_identity::MaybeViewer;
use una_kernel::AppState;
use una_realtime::{Change, Held, HeldAsk, ListUpdate, Part, SyncCtx, SyncSource};

use crate::{feeds, view};

const ACTIVITY: &str = "activity";
/// New home entries one round sends; more and the client reloads.
const HOME_NEWER: u32 = 50;

pub(crate) struct TimelineSync;

impl SyncSource for TimelineSync {
    fn name(&self) -> &'static str {
        "timeline"
    }

    fn types(&self) -> &'static [&'static str] {
        &[ACTIVITY]
    }

    fn held_many<'a>(
        &'a self,
        state: &'a AppState,
        asks: &'a [HeldAsk<'a>],
    ) -> BoxFuture<'a, Result<Vec<Part>>> {
        Box::pin(self.held_batch(state, asks))
    }

    fn sync<'a>(&'a self, ctx: SyncCtx<'a>) -> BoxFuture<'a, Result<Part>> {
        Box::pin(async move {
            let home = ctx.heads.get("home").filter(|_| ctx.lists);
            let mut part = Part::default();
            if ctx.held.is_empty() && home.is_none() {
                return Ok(part);
            }
            let viewer = ViewerCtx::load(ctx.state, &MaybeViewer(Some(ctx.viewer.clone()))).await?;

            if !ctx.held.is_empty() {
                let ids: Vec<i64> = ctx.held.iter().map(|h| h.id.get()).collect();
                // Who may see what is the feeds' rule, mutes aside: muting
                // hides people from feeds but doesn't take what's shown away.
                let mut query: QueryBuilder<Postgres> = QueryBuilder::new(
                    "SELECT a.id FROM activities a JOIN content c ON c.id = a.object_id WHERE a.id = ANY(",
                );
                query.push_bind(ids).push(") AND ");
                feeds::push_filter(&mut query, &viewer, false);
                let visible: Vec<Id> = query
                    .build_query_scalar()
                    .fetch_all(ctx.state.db().rw())
                    .await?;
                let activities = view::load(ctx.state, &viewer, &visible).await?;
                compare(&ctx.held, activities, &mut part)?;
            }

            if let Some(&head) = home {
                let request = PageRequest {
                    cursor: None,
                    limit: Some(HOME_NEWER),
                };
                let window = feeds::home_window(ctx.state, &viewer, ctx.profile, &request).await?;
                let gap =
                    window.next.is_some() && window.rows.iter().all(|r| r.id > head || r.promoted);
                let newer: Vec<view::Row> =
                    window.rows.into_iter().filter(|r| r.id > head).collect();
                let entries = view::render(ctx.state, &viewer, newer)
                    .await?
                    .iter()
                    .map(changed)
                    .collect::<Result<Vec<_>>>()?;
                part.lists
                    .push(("home".to_owned(), ListUpdate { entries, gap }));
            }
            Ok(part)
        })
    }
}

impl TimelineSync {
    /// [`SyncSource::held_many`]: three queries for the whole batch. Who
    /// may see what comes from one statement over a row per viewer (the
    /// same rule as feeds, `push_filter_as`), the activities' rows once,
    /// and what's each viewer's own in one query (`view::render_many`).
    async fn held_batch(&self, state: &AppState, asks: &[HeldAsk<'_>]) -> Result<Vec<Part>> {
        let mut contexts = Vec::with_capacity(asks.len());
        for ask in asks {
            contexts.push(ViewerCtx::load(state, &MaybeViewer(Some(ask.viewer.clone()))).await?);
        }
        let viewers: Vec<Value> = asks
            .iter()
            .zip(&contexts)
            .enumerate()
            .map(|(n, (ask, ctx))| {
                let mut row = viewer_row(ctx);
                row.insert("n".into(), n.into());
                row.insert(
                    "holds".into(),
                    ask.held
                        .iter()
                        .map(|h| h.id.get())
                        .collect::<Vec<_>>()
                        .into(),
                );
                Value::Object(row)
            })
            .collect();
        let mut held: Vec<i64> = asks
            .iter()
            .flat_map(|ask| ask.held.iter().map(|h| h.id.get()))
            .collect();
        held.sort_unstable();
        held.dedup();
        // The batch's few activities and items first, then every viewer
        // against them: joined directly, the planner reads all of
        // `content` into a hash for each batch.
        let mut query: QueryBuilder<Postgres> = QueryBuilder::new(
            "WITH held AS MATERIALIZED (\
               SELECT a.id AS held_id, a.actor_id AS held_actor, a.actor_hidden AS held_actor_hidden, c.* \
               FROM activities a JOIN content c ON c.id = a.object_id WHERE a.id = ANY(",
        );
        query
            .push_bind(held)
            .push(")) SELECT v.n, c.held_id FROM jsonb_to_recordset(");
        query.push_bind(Value::Array(viewers)).push(format!(
            ") AS v(n integer, holds bigint[], {VIEWER_COLUMNS}) \
             JOIN held c ON c.held_id = ANY(v.holds) \
             CROSS JOIN LATERAL (SELECT c.held_id AS id, c.held_actor AS actor_id, \
                                        c.held_actor_hidden AS actor_hidden) a WHERE "
        ));
        // Mutes aside, as for one viewer.
        feeds::push_filter_as(&mut query, ViewerValues::Columns("v"), false);
        let visible: Vec<(i32, i64)> = query.build_query_as().fetch_all(state.db().rw()).await?;
        let mut seen: Vec<Vec<Id>> = vec![Vec::new(); asks.len()];
        for (n, id) in visible {
            if let Some(ids) = usize::try_from(n).ok().and_then(|n| seen.get_mut(n)) {
                ids.push(Id::from_raw(id));
            }
        }
        let mut ids: Vec<Id> = seen.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let rows: HashMap<Id, view::Row> = view::rows(state, &ids)
            .await?
            .into_iter()
            .map(|r| (r.id, r))
            .collect();
        let batch = contexts
            .iter()
            .zip(&seen)
            .map(|(ctx, ids)| {
                (
                    ctx,
                    ids.iter().filter_map(|id| rows.get(id).cloned()).collect(),
                )
            })
            .collect();
        let rendered = view::render_many(state, batch).await?;
        let mut parts = Vec::with_capacity(asks.len());
        for (ask, activities) in asks.iter().zip(rendered) {
            let mut part = Part::default();
            compare(&ask.held, activities, &mut part)?;
            parts.push(part);
        }
        Ok(parts)
    }
}

/// What changed in `held`, given the activities the viewer may see now:
/// those that look different, and tombstones for the rest.
fn compare(held: &[&Held], activities: Vec<view::Activity>, part: &mut Part) -> Result<()> {
    let by_id: HashMap<Id, &Held> = held.iter().map(|h| (h.id, *h)).collect();
    let mut shown = HashSet::new();
    for activity in activities {
        let Some(h) = by_id.get(&activity.id) else {
            continue;
        };
        shown.insert(activity.id);
        part.watch.push(((*h).clone(), vec![activity.object.id]));
        if activity.version != h.version {
            part.changes.push(changed(&activity)?);
        }
    }
    for h in held {
        if !shown.contains(&h.id) {
            part.changes.push(Change::gone(ACTIVITY, h.id));
        }
    }
    Ok(())
}

fn changed(activity: &view::Activity) -> Result<Change> {
    Ok(Change::changed(
        ACTIVITY,
        activity.id,
        activity.version.clone(),
        serde_json::to_value(activity).map_err(anyhow::Error::from)?,
    ))
}
