//! What a feed shows of an item, built by the item's kind and kept in
//! memory until the database says it changed.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use serde::Serialize;
use una_core::{Id, Result};
use una_kernel::AppState;
use utoipa::ToSchema;

/// What a feed shows of an item, beyond the shared columns.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct Card {
    pub title: Option<String>,
    /// Plain text: a summary, an excerpt or the whole short text.
    pub text: String,
    /// Sanitized HTML, for kinds whose whole body belongs in a feed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_html: Option<String>,
    /// Other items whose media a feed shows with this one, such as an
    /// album's first photos. The source returns only items exactly as
    /// visible as this one.
    #[serde(skip)]
    pub media_of: Vec<Id>,
}

/// Loads cards for one content kind. Implemented by the module that owns
/// the kind, so feeds show its items without depending on it.
pub trait CardSource: Send + Sync + 'static {
    /// Cards for `ids`, all of this kind; missing ids are skipped. Cards of
    /// cacheable sources are kept in memory, so read them from the primary.
    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<std::collections::HashMap<Id, Card>>>;

    /// The table holding the kind's own rows, keyed by content id (`id`),
    /// that its cards are read from. A cacheable source's table must have
    /// the triggers that keep copies current: `una_rows_changed('content.cards', 'id')`
    /// and `content_docs_rows_changed('id')`, after UPDATE and after DELETE.
    /// A guardrail test checks every installed source.
    fn table(&self) -> &'static str;

    /// Whether a card depends only on its item's own row in [`table`],
    /// which then tells servers when it changes. Cards of such sources are
    /// kept in memory and in prebuilt documents. An album's card shows
    /// other items, so it isn't.
    ///
    /// [`table`]: CardSource::table
    fn cacheable(&self) -> bool {
        true
    }
}

/// An installed card source, for guardrail tests.
#[derive(Debug, Clone)]
pub struct CardSourceInfo {
    pub kind: String,
    pub table: &'static str,
    pub cacheable: bool,
}

/// The change topic whose detail is an item whose card changed.
pub const CARDS_CHANGED: &str = "content.cards";

/// Card sources by content kind, and the cards of cacheable kinds.
pub struct Cards {
    sources: RwLock<std::collections::HashMap<String, Arc<dyn CardSource>>>,
    pub(crate) cache: una_kernel::IdCache<Card>,
}

impl Cards {
    pub fn new(ttl: std::time::Duration) -> Self {
        Self {
            sources: RwLock::default(),
            cache: una_kernel::IdCache::new(ttl),
        }
    }

    pub fn install(&self, kind: &str, source: Arc<dyn CardSource>) {
        self.sources
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(kind.to_owned(), source);
    }

    fn source(&self, kind: &str) -> Option<Arc<dyn CardSource>> {
        self.sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .cloned()
    }

    /// Every installed source, by kind.
    pub fn installed(&self) -> Vec<CardSourceInfo> {
        let sources = self.sources.read().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<CardSourceInfo> = sources
            .iter()
            .map(|(kind, source)| CardSourceInfo {
                kind: kind.clone(),
                table: source.table(),
                cacheable: source.cacheable(),
            })
            .collect();
        all.sort_by(|a, b| a.kind.cmp(&b.kind));
        all
    }

    /// Whether items of `kind` have cards that depend only on their own
    /// rows, so what's built from them can be kept until those rows change.
    pub fn keepable(&self, kind: &str) -> bool {
        self.source(kind).is_some_and(|s| s.cacheable())
    }

    /// Cards for items of mixed kinds, read from the primary without the
    /// in-memory copies, for building what's kept elsewhere.
    pub async fn load_fresh(
        &self,
        state: &AppState,
        items: &[(Id, String)],
    ) -> Result<std::collections::HashMap<Id, Card>> {
        let mut by_kind: std::collections::BTreeMap<&str, Vec<Id>> = Default::default();
        for (id, kind) in items {
            by_kind.entry(kind.as_str()).or_default().push(*id);
        }
        let mut all = std::collections::HashMap::new();
        for (kind, ids) in by_kind {
            if let Some(source) = self.source(kind) {
                all.extend(source.cards(state, &ids).await?);
            }
        }
        Ok(all)
    }

    /// Cards for items of mixed kinds, one query per kind. Kinds without a
    /// source get no card.
    pub async fn load(
        &self,
        state: &AppState,
        items: &[(Id, String)],
    ) -> Result<std::collections::HashMap<Id, Card>> {
        let mut by_kind: std::collections::BTreeMap<&str, Vec<Id>> = Default::default();
        for (id, kind) in items {
            by_kind.entry(kind.as_str()).or_default().push(*id);
        }
        let mut all = std::collections::HashMap::new();
        for (kind, ids) in by_kind {
            let Some(source) = self.source(kind) else {
                continue;
            };
            if source.cacheable() {
                let cards = self
                    .cache
                    .get_or_load(&ids, None, |missing| async move {
                        source.cards(state, &missing).await
                    })
                    .await?;
                all.extend(cards);
            } else {
                all.extend(source.cards(state, &ids).await?);
            }
        }
        Ok(all)
    }
}
