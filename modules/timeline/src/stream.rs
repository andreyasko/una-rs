//! The timeline's part of the change stream: activities clients hold, and
//! new entries at the top of the viewer's home feed.

use std::collections::{HashMap, HashSet};

use futures::future::BoxFuture;
use sqlx::{Postgres, QueryBuilder};
use una_content::ViewerCtx;
use una_core::{Id, PageRequest, Result};
use una_identity::MaybeViewer;
use una_realtime::{Change, ListUpdate, Part, SyncCtx, SyncSource};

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
                let held: HashMap<Id, &una_realtime::Held> =
                    ctx.held.iter().map(|h| (h.id, *h)).collect();
                let mut shown = HashSet::new();
                for activity in activities {
                    let Some(h) = held.get(&activity.id) else {
                        continue;
                    };
                    shown.insert(activity.id);
                    part.watch.push(((*h).clone(), vec![activity.object.id]));
                    if activity.version != h.version {
                        part.changes.push(changed(&activity)?);
                    }
                }
                for h in &ctx.held {
                    if !shown.contains(&h.id) {
                        part.changes.push(Change::gone(ACTIVITY, h.id));
                    }
                }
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

fn changed(activity: &view::Activity) -> Result<Change> {
    Ok(Change::changed(
        ACTIVITY,
        activity.id,
        activity.version.clone(),
        serde_json::to_value(activity).map_err(anyhow::Error::from)?,
    ))
}
