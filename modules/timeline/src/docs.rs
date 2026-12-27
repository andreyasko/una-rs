//! Prebuilt item documents: what every viewer sees the same way about an
//! item (its card, media, link previews and poll), built once and kept in
//! `content_docs` and in memory until the item changes.
//!
//! Triggers give an item a new version in the same transaction as any
//! change to those rows, and a feed's page query reads each item's current
//! version. A document is used only when it was built at that version, so
//! the kept copies need no notifications to stay correct: a changed item
//! simply misses and is built again. Building reads the primary directly,
//! never the in-memory caches, which may not have heard of a change yet,
//! and a document is stored only if its item is still at the version it
//! was built for.
//!
//! A kind that can't tell when its card changes opts out
//! (`CardSource::cacheable`) and is built for every page. Albums, whose
//! cards show other items, are kept: triggers watch those items too.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use una_content::{Card, Cards};
use una_core::{Id, Result};
use una_kernel::{AppState, IdCache};
use una_media::StoredMedia;
use una_social::{LinkPreview, PollDef};

/// Bumped when the document's shape or meaning changes, so kept documents
/// built by older servers are rebuilt rather than misread.
const FORMAT: u32 = 1;

/// Documents one server keeps in memory at most.
const CAPACITY: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ItemDoc {
    format: u32,
    title: Option<String>,
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body_html: Option<String>,
    #[serde(default)]
    pub(crate) media: Vec<StoredMedia>,
    #[serde(default)]
    pub(crate) links: Vec<LinkPreview>,
    #[serde(default)]
    pub(crate) poll: Option<PollDef>,
}

impl ItemDoc {
    pub(crate) fn card(&self) -> Card {
        Card {
            title: self.title.clone(),
            text: self.text.clone(),
            body_html: self.body_html.clone(),
            media_of: Vec::new(),
        }
    }
}

/// Kept documents by item, with the version each was built at.
pub(crate) struct Docs(IdCache<(i64, Arc<ItemDoc>)>);

impl Docs {
    pub(crate) fn new(ttl: std::time::Duration) -> Self {
        Self(IdCache::with_capacity("timeline.docs", ttl, CAPACITY))
    }
}

/// An item a page shows: its id, kind and current version.
pub(crate) struct Wanted<'a> {
    pub(crate) id: Id,
    pub(crate) kind: &'a str,
    pub(crate) version: i64,
}

/// Documents for `items`: from memory, then from `content_docs`, and the
/// rest built and stored. A page whose documents are all in memory costs
/// no query.
pub(crate) async fn resolve(
    state: &AppState,
    items: &[Wanted<'_>],
) -> Result<HashMap<Id, Arc<ItemDoc>>> {
    let cards = state.ext::<Cards>();
    let docs = state.ext::<Docs>();
    let mut out: HashMap<Id, Arc<ItemDoc>> = HashMap::new();
    let mut wanted: HashMap<Id, i64> = HashMap::new();
    let mut live: Vec<(Id, String)> = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        if !seen.insert(item.id) {
            continue;
        }
        if cards.keepable(item.kind) {
            wanted.insert(item.id, item.version);
        } else {
            live.push((item.id, item.kind.to_owned()));
        }
    }

    let ids: Vec<Id> = wanted.keys().copied().collect();
    let lookup = docs.0.lookup(&ids);
    for (id, (version, doc)) in &lookup.found {
        if wanted.get(id) == Some(version) {
            out.insert(*id, doc.clone());
        }
    }
    let mut missing: Vec<Id> = ids.into_iter().filter(|id| !out.contains_key(id)).collect();

    if !missing.is_empty() {
        let raw: Vec<i64> = missing.iter().map(|id| id.get()).collect();
        let stored = sqlx::query!(
            r#"SELECT content_id AS "id: Id", built AS "built!", doc AS "doc!" FROM content_docs
               WHERE content_id = ANY($1) AND built IS NOT NULL"#,
            &raw,
        )
        .fetch_all(state.db().ro())
        .await?;
        let mut found = Vec::new();
        for row in stored {
            if wanted.get(&row.id) != Some(&row.built) {
                continue;
            }
            // A document an older server wrote in another shape is rebuilt.
            let Ok(doc) = serde_json::from_value::<ItemDoc>(row.doc) else {
                continue;
            };
            if doc.format != FORMAT {
                continue;
            }
            let doc = Arc::new(doc);
            out.insert(row.id, doc.clone());
            found.push((row.id, (row.built, doc)));
        }
        docs.0.store(&lookup, found);
        missing.retain(|id| !out.contains_key(id));
    }

    if missing.is_empty() && live.is_empty() {
        return Ok(out);
    }
    let kinds: HashMap<Id, &str> = items.iter().map(|i| (i.id, i.kind)).collect();
    let mut to_build: Vec<(Id, String)> = missing
        .iter()
        .map(|id| (*id, kinds.get(id).copied().unwrap_or_default().to_owned()))
        .collect();
    to_build.extend(live.iter().cloned());
    let built = build(state, &to_build).await?;

    let mut keep = Vec::new();
    for id in &missing {
        if let (Some(doc), Some(version)) = (built.get(id), wanted.get(id)) {
            keep.push((*id, *version, doc.clone()));
        }
    }
    store(state, &keep).await?;
    docs.0.store(
        &lookup,
        keep.iter()
            .map(|(id, version, doc)| (*id, (*version, Arc::new(doc.clone())))),
    );
    for (id, doc) in built {
        out.insert(id, Arc::new(doc));
    }
    Ok(out)
}

/// Builds documents from the primary: cards, media, link previews and
/// polls, one query per kind and source, run at once.
async fn build(state: &AppState, items: &[(Id, String)]) -> Result<HashMap<Id, ItemDoc>> {
    let ids: Vec<Id> = items.iter().map(|(id, _)| *id).collect();
    let sources = state.ext::<Cards>();
    let (cards, mut media, mut links, mut polls) = futures::try_join!(
        sources.load_fresh(state, items),
        una_media::load_stored_for_content(state, &ids),
        una_social::load_links_for(state, &ids),
        una_social::poll_definitions(state, &ids),
    )?;
    // Cards can borrow other items' media (an album shows its first photos).
    let borrowed: Vec<Id> = cards
        .values()
        .flat_map(|c| c.media_of.iter().copied())
        .collect();
    let lent = if borrowed.is_empty() {
        HashMap::new()
    } else {
        una_media::load_stored_for_content(state, &borrowed).await?
    };
    Ok(ids
        .into_iter()
        .map(|id| {
            let card = cards.get(&id).cloned().unwrap_or_default();
            let mut own = media.remove(&id).unwrap_or_default();
            if own.is_empty() {
                own = card
                    .media_of
                    .iter()
                    .filter_map(|other| lent.get(other))
                    .flatten()
                    .cloned()
                    .collect();
            }
            let doc = ItemDoc {
                format: FORMAT,
                title: card.title,
                text: card.text,
                body_html: card.body_html,
                media: own,
                links: links.remove(&id).unwrap_or_default(),
                poll: polls.remove(&id),
            };
            (id, doc)
        })
        .collect())
}

/// Stores documents built at `version`, unless their item has moved on
/// since: a change that committed while they were built gave it a newer one.
///
/// Rows are written in id order. Pages that build overlapping items at
/// once each lock the rows they write until they commit, and two that took
/// them in different orders (`docs` comes from a map, so any order) would
/// each wait for the other.
async fn store(state: &AppState, docs: &[(Id, i64, ItemDoc)]) -> Result<()> {
    if docs.is_empty() {
        return Ok(());
    }
    let mut ids = Vec::with_capacity(docs.len());
    let mut versions = Vec::with_capacity(docs.len());
    let mut values = Vec::with_capacity(docs.len());
    for (id, version, doc) in docs {
        ids.push(id.get());
        versions.push(*version);
        values.push(serde_json::to_value(doc).map_err(anyhow::Error::from)?);
    }
    sqlx::query!(
        "INSERT INTO content_docs (content_id, version, built, doc)
         SELECT d.id, d.version, d.version, d.doc
         FROM UNNEST($1::bigint[], $2::bigint[], $3::jsonb[]) AS d(id, version, doc)
         WHERE EXISTS (SELECT 1 FROM content c WHERE c.id = d.id)
         ORDER BY d.id
         ON CONFLICT (content_id) DO UPDATE SET built = EXCLUDED.built, doc = EXCLUDED.doc
         WHERE content_docs.version = EXCLUDED.built",
        &ids,
        &versions,
        &values,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// Builds the document of a new activity's item ahead of its first reader.
pub(crate) async fn warm(state: &AppState, activity: Id) -> Result<()> {
    let Some(row) = sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.kind, COALESCE(d.version, 0) AS "version!"
           FROM activities a JOIN content c ON c.id = a.object_id
           LEFT JOIN content_docs d ON d.content_id = c.id
           WHERE a.id = $1"#,
        activity.get(),
    )
    .fetch_optional(state.db().rw())
    .await?
    else {
        return Ok(());
    };
    if !state.ext::<Cards>().keepable(&row.kind) {
        return Ok(());
    }
    resolve(
        state,
        &[Wanted {
            id: row.id,
            kind: &row.kind,
            version: row.version,
        }],
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use serde_json::json;
    use sqlx::PgPool;
    use una_testkit::{TestApp, racing};

    /// Waits until `n` statements on the test's database wait for a lock.
    /// It counts waiters rather than sleeping for a while, so it holds on a
    /// slow machine as on a fast one.
    async fn until_waiting(pool: &PgPool, n: i64) {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting >= n {
                return;
            }
            tokio::task::yield_now().await;
        }
    }

    #[sqlx::test(migrator = "una_db::MIGRATOR")]
    async fn overlapping_builds_store_their_documents_in_one_order(pool: PgPool) {
        let app = TestApp::new(
            &racing(&pool),
            vec![
                Arc::new(una_graph::GraphModule),
                Arc::new(una_content::ContentModule),
                Arc::new(una_social::SocialModule),
                Arc::new(una_media::MediaModule),
                Arc::new(una_realtime::RealtimeModule),
                Arc::new(una_notify::NotifyModule),
                Arc::new(una_groups::GroupsModule),
                Arc::new(crate::TimelineModule),
            ],
        )
        .await;
        let ana = app.member("ana").await;
        let mut items = Vec::new();
        for text in ["One", "Two"] {
            let posted = app
                .post(
                    "/api/v1/feed-posts",
                    &ana.auth,
                    json!({ "body_html": format!("<p>{text}</p>") }),
                )
                .await;
            let id: i64 = posted.body["object"]["id"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            // A kept row to lock, as an item that was read before has.
            sqlx::query(
                "INSERT INTO content_docs (content_id, version) VALUES ($1, 0)
                 ON CONFLICT DO NOTHING",
            )
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
            let version: i64 =
                sqlx::query_scalar("SELECT version FROM content_docs WHERE content_id = $1")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            let doc = ItemDoc {
                format: FORMAT,
                title: None,
                text: text.to_owned(),
                body_html: None,
                media: Vec::new(),
                links: Vec::new(),
                poll: None,
            };
            items.push((Id::from_raw(id), version, doc));
        }
        items.sort_by_key(|(id, _, _)| *id);
        let reversed: Vec<_> = items.iter().rev().cloned().collect();

        // Another writer holds the lower row, so the first page to store
        // waits for it there while the second, with the two the other way
        // round, gets as far as it can. Taken in the order given, the
        // second would hold the higher row while it waits for the lower
        // one, and the first would wait for it: a deadlock.
        let mut holder = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM content_docs WHERE content_id = $1 FOR UPDATE")
            .bind(items[0].0.get())
            .execute(&mut *holder)
            .await
            .unwrap();
        let state = app.state();
        let first = store(state, &items);
        let second = async {
            until_waiting(&pool, 1).await;
            store(state, &reversed).await
        };
        let release = async {
            until_waiting(&pool, 2).await;
            holder.commit().await.unwrap();
        };
        let (first, second, ()) = tokio::join!(first, second, release);
        first.unwrap();
        second.unwrap();
    }
}
