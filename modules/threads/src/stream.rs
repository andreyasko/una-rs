//! Threads in the change stream (docs/sync-design.md, section 2):
//!
//! - **`threads`**, held with the acting profile's id: the first page of
//!   `GET /threads` with its default filter, sent again when anything in the
//!   viewer's groups or their own marks changes it. Whatever is replied to
//!   moves to the top, so what happens anywhere in the list is in it.
//! - **`thread_message`**, held with the message's id: the message as its
//!   viewer sees it, sent again when it is edited, reacted to, answered or
//!   deleted. A client that sees `replies` grow reads the ones it lacks.
//! - **The `threads` badge**: how many threads are unread.
//!
//! What a page concerns is its viewer's groups and the viewer
//! (`thread_messages_items_changed`), not each thread in it: a thread
//! started a moment ago, or an old one replied to, is in no page yet.

use std::collections::HashMap;

use futures::future::BoxFuture;
use una_content::ViewerCtx;
use una_core::{Id, Page, Result};
use una_identity::MaybeViewer;
use una_kernel::{AppState, PayloadSpec, Registrar};
use una_realtime::{Change, Held, HeldAsk, Part, SyncCtx, SyncSource};

use crate::list::{self, ThreadSummary};
use crate::marks;
use crate::view::{self, ThreadMessage};

const THREADS: &str = "threads";
const MESSAGE: &str = "thread_message";

pub(crate) fn register(r: &mut Registrar<'_>) {
    r.sync_type(PayloadSpec::of::<Page<ThreadSummary>>(
        THREADS,
        "The first page of `GET /threads?limit=30`, held with the id of the profile the viewer acts as.",
    ));
    r.sync_type(PayloadSpec::of::<ThreadMessage>(
        MESSAGE,
        "A message in a thread, as `GET /threads/messages/{id}` answers it.",
    ));
}

/// Answers for both types and the badge.
pub struct ThreadsSync;

impl SyncSource for ThreadsSync {
    fn name(&self) -> &'static str {
        "threads"
    }

    fn types(&self) -> &'static [&'static str] {
        &[THREADS, MESSAGE]
    }

    fn held_many<'a>(
        &'a self,
        state: &'a AppState,
        asks: &'a [HeldAsk<'a>],
    ) -> BoxFuture<'a, Result<Vec<Part>>> {
        Box::pin(async move {
            let state = state.reading_primary();
            let mut ctxs = Vec::with_capacity(asks.len());
            for ask in asks {
                let viewer = MaybeViewer(Some(ask.viewer.clone()));
                ctxs.push(ViewerCtx::load(&state, &viewer).await?);
            }
            let batch: Vec<Ask<'_>> = asks
                .iter()
                .zip(&ctxs)
                .map(|(ask, ctx)| Ask {
                    ctx,
                    profile: ask.profile,
                    held: &ask.held,
                })
                .collect();
            answer(&state, &batch).await
        })
    }

    fn sync<'a>(&'a self, ctx: SyncCtx<'a>) -> BoxFuture<'a, Result<Part>> {
        Box::pin(async move {
            let state = ctx.state.reading_primary();
            let viewer = MaybeViewer(Some(ctx.viewer.clone()));
            let viewer = ViewerCtx::load(&state, &viewer).await?;
            let ask = Ask {
                ctx: &viewer,
                profile: ctx.profile,
                held: &ctx.held,
            };
            let mut part = answer(&state, &[ask]).await?.pop().unwrap_or_default();
            if ctx.lists {
                let unread = marks::count(&state, &viewer).await?;
                part.badges.push((marks::BADGE.to_owned(), unread));
            }
            Ok(part)
        })
    }
}

/// What one viewer holds of these types.
struct Ask<'a> {
    ctx: &'a ViewerCtx,
    profile: Id,
    held: &'a [&'a Held],
}

impl Ask<'_> {
    fn of(&self, kind: &str) -> impl Iterator<Item = &Held> {
        self.held.iter().copied().filter(move |h| h.kind == kind)
    }
}

/// What changed for each of `asks`: as many queries for all of them as for
/// one.
async fn answer(state: &AppState, asks: &[Ask<'_>]) -> Result<Vec<Part>> {
    let mut parts: Vec<Part> = asks.iter().map(|_| Part::default()).collect();
    lists(state, asks, &mut parts).await?;
    messages(state, asks, &mut parts).await?;
    Ok(parts)
}

async fn lists(state: &AppState, asks: &[Ask<'_>], parts: &mut [Part]) -> Result<()> {
    let mut whose = Vec::new();
    for (n, ask) in asks.iter().enumerate() {
        for held in ask.of(THREADS) {
            // A list is its own profile's alone.
            if held.id == ask.profile {
                whose.push((n, held));
            } else {
                parts[n].changes.push(Change::gone(THREADS, held.id));
            }
        }
    }
    if whose.is_empty() {
        return Ok(());
    }
    let ctxs: Vec<&ViewerCtx> = whose.iter().map(|(n, _)| asks[*n].ctx).collect();
    let pages = list::first_pages(state, &ctxs).await?;
    for ((n, held), page) in whose.into_iter().zip(pages) {
        let mut concerns = asks[n].ctx.contexts.clone();
        concerns.push(held.id);
        parts[n].watch.push((held.clone(), concerns));
        let version = view::version_of(&page)?;
        if version != held.version {
            let data = serde_json::to_value(&page).map_err(anyhow::Error::from)?;
            let change = Change::changed(THREADS, held.id, version, data);
            parts[n].changes.push(change);
        }
    }
    Ok(())
}

async fn messages(state: &AppState, asks: &[Ask<'_>], parts: &mut [Part]) -> Result<()> {
    let ids = |ask: &Ask<'_>| ask.of(MESSAGE).map(|h| h.id).collect::<Vec<_>>();
    if asks.iter().all(|ask| ids(ask).is_empty()) {
        return Ok(());
    }
    let wanted: Vec<_> = asks.iter().map(|ask| (ask.ctx, ids(ask))).collect();
    let shown = view::held(state, &wanted).await?;
    for ((ask, shown), part) in asks.iter().zip(shown).zip(parts) {
        let mut shown: HashMap<Id, ThreadMessage> = shown.into_iter().map(|m| (m.id, m)).collect();
        for held in ask.of(MESSAGE) {
            let Some(message) = shown.remove(&held.id) else {
                part.changes.push(Change::gone(MESSAGE, held.id));
                continue;
            };
            part.watch.push((held.clone(), vec![held.id]));
            if message.version != held.version {
                let data = serde_json::to_value(&message).map_err(anyhow::Error::from)?;
                let change = Change::changed(MESSAGE, held.id, message.version, data);
                part.changes.push(change);
            }
        }
    }
    Ok(())
}
