//! In-memory copies of rows that every viewer sees the same way (a feed
//! card, an item's media, a profile), keyed by id and dropped when the
//! database says they changed.
//!
//! The owner of a cache registers a change hook for its topic
//! (`Registrar::on_change_detail`) and calls [`IdCache::changed`]; database
//! triggers send `ext:<topic>:<id>` for each changed row, or `ext:<topic>`
//! when too many changed at once. A server that reconnects to the database
//! forgets everything, and no entry outlives the configured lifetime, which
//! bounds how stale a missed notification can leave it.
//!
//! Fill a cache from the primary: a replica can lag behind the change whose
//! notification just emptied the entry.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use una_core::Id;

/// Entries one cache holds at most; a full cache starts over.
const DEFAULT_CAPACITY: usize = 100_000;

/// What a lookup found, what it didn't, and the generation to store under.
pub struct Lookup<K, V> {
    pub found: HashMap<K, V>,
    pub missing: Vec<K>,
    generation: u64,
}

/// A cache's counters and gauge, labelled with its name
/// (`una_cache_*` in `telemetry::METRICS`).
pub struct CacheMetrics {
    hits: metrics::Counter,
    misses: metrics::Counter,
    entries: metrics::Gauge,
    evictions: metrics::Counter,
}

impl CacheMetrics {
    /// `name` is the `cache` label: `<module>.<what>`, one per cache.
    pub fn new(name: &'static str) -> Self {
        Self {
            hits: metrics::counter!("una_cache_lookups_total", "cache" => name, "outcome" => "hit"),
            misses: metrics::counter!("una_cache_lookups_total", "cache" => name, "outcome" => "miss"),
            entries: metrics::gauge!("una_cache_entries", "cache" => name),
            evictions: metrics::counter!("una_cache_evictions_total", "cache" => name),
        }
    }

    pub fn looked_up(&self, hits: usize, misses: usize) {
        self.hits.increment(hits as u64);
        self.misses.increment(misses as u64);
    }

    /// The cache now holds `len` entries.
    pub fn holds(&self, len: usize) {
        self.entries.set(len as f64);
    }

    /// A full cache dropped `entries` to start over.
    pub fn evicted(&self, entries: usize) {
        self.evictions.increment(entries as u64);
    }
}

pub struct IdCache<V, K = Id> {
    metrics: CacheMetrics,
    ttl: Duration,
    capacity: usize,
    entries: RwLock<HashMap<K, (Instant, V)>>,
    /// Bumped by every forget, so a load that raced a change isn't kept.
    generation: AtomicU64,
}

impl<V: Clone, K: Copy + Eq + Hash> IdCache<V, K> {
    /// A cache whose entries live for `ttl`; a zero `ttl` keeps nothing.
    /// `name` labels its metrics: `<module>.<what>`.
    pub fn new(name: &'static str, ttl: Duration) -> Self {
        Self::with_capacity(name, ttl, DEFAULT_CAPACITY)
    }

    pub fn with_capacity(name: &'static str, ttl: Duration, capacity: usize) -> Self {
        Self {
            metrics: CacheMetrics::new(name),
            ttl,
            capacity: capacity.max(1),
            entries: RwLock::default(),
            generation: AtomicU64::new(0),
        }
    }

    pub fn enabled(&self) -> bool {
        !self.ttl.is_zero()
    }

    /// Splits `ids` into cached values and ids to load. Duplicates are
    /// looked up once.
    pub fn lookup(&self, ids: &[K]) -> Lookup<K, V> {
        let generation = self.generation.load(Ordering::Acquire);
        let mut found = HashMap::new();
        let mut missing = Vec::new();
        if !self.enabled() {
            for id in ids {
                if !missing.contains(id) {
                    missing.push(*id);
                }
            }
            return Lookup {
                found,
                missing,
                generation,
            };
        }
        let entries = self.entries.read().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            if found.contains_key(id) || missing.contains(id) {
                continue;
            }
            match entries.get(id) {
                Some((at, value)) if at.elapsed() < self.ttl => {
                    found.insert(*id, value.clone());
                }
                _ => missing.push(*id),
            }
        }
        self.metrics.looked_up(found.len(), missing.len());
        Lookup {
            found,
            missing,
            generation,
        }
    }

    /// Keeps values loaded after `lookup`, unless something changed since.
    pub fn store(&self, lookup: &Lookup<K, V>, values: impl IntoIterator<Item = (K, V)>) {
        if !self.enabled() {
            return;
        }
        let mut entries = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if self.generation.load(Ordering::Acquire) != lookup.generation {
            return;
        }
        let now = Instant::now();
        for (id, value) in values {
            if entries.len() >= self.capacity {
                self.metrics.evicted(entries.len());
                entries.clear();
            }
            entries.insert(id, (now, value));
        }
        self.metrics.holds(entries.len());
    }

    pub fn forget(&self, id: K) {
        let mut entries = self.entries.write().unwrap_or_else(|e| e.into_inner());
        self.generation.fetch_add(1, Ordering::AcqRel);
        entries.remove(&id);
        self.metrics.holds(entries.len());
    }

    pub fn forget_all(&self) {
        let mut entries = self.entries.write().unwrap_or_else(|e| e.into_inner());
        self.generation.fetch_add(1, Ordering::AcqRel);
        entries.clear();
        self.metrics.holds(0);
    }

    pub fn len(&self) -> usize {
        self.entries.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<V: Clone> IdCache<V, Id> {
    /// Applies a change notification's detail: an id, or `None` for all.
    pub fn changed(&self, detail: Option<&str>) {
        match detail.and_then(|d| d.parse::<Id>().ok()) {
            Some(id) => self.forget(id),
            None => self.forget_all(),
        }
    }

    /// Values for `ids`: cached ones, and the rest from `load`, which gets
    /// only the missing ids and returns what exists. Ids `load` doesn't
    /// return are kept as `absent` when given (an item with no media, say),
    /// and otherwise asked for again next time.
    pub async fn get_or_load<F, Fut, E>(
        &self,
        ids: &[Id],
        absent: Option<V>,
        load: F,
    ) -> Result<HashMap<Id, V>, E>
    where
        F: FnOnce(Vec<Id>) -> Fut,
        Fut: Future<Output = Result<HashMap<Id, V>, E>>,
    {
        let lookup = self.lookup(ids);
        if lookup.missing.is_empty() {
            return Ok(lookup.found);
        }
        let loaded = load(lookup.missing.clone()).await?;
        let mut stored: Vec<(Id, V)> = loaded.iter().map(|(k, v)| (*k, v.clone())).collect();
        if let Some(absent) = &absent {
            stored.extend(
                lookup
                    .missing
                    .iter()
                    .filter(|id| !loaded.contains_key(id))
                    .map(|id| (*id, absent.clone())),
            );
        }
        self.store(&lookup, stored);
        let mut all = lookup.found;
        all.extend(loaded);
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn id(n: i64) -> Id {
        Id::from_raw(n)
    }

    #[tokio::test]
    async fn loads_only_what_is_missing() {
        let cache: IdCache<String> = IdCache::new("test", Duration::from_secs(60));
        let first = cache
            .get_or_load(&[id(1), id(2)], None, |ids| async move {
                assert_eq!(ids, vec![id(1), id(2)]);
                Ok::<_, ()>(HashMap::from([(id(1), "one".to_owned())]))
            })
            .await
            .unwrap();
        assert_eq!(first.len(), 1);
        // 2 wasn't found and there's no `absent`, so it's asked for again.
        let second = cache
            .get_or_load(&[id(1), id(2)], None, |ids| async move {
                assert_eq!(ids, vec![id(2)]);
                Ok::<_, ()>(HashMap::new())
            })
            .await
            .unwrap();
        assert_eq!(second[&id(1)], "one");
    }

    #[tokio::test]
    async fn absent_values_are_kept_when_given() {
        let cache: IdCache<Vec<u8>> = IdCache::new("test", Duration::from_secs(60));
        cache
            .get_or_load(&[id(1)], Some(Vec::new()), |_| async {
                Ok::<_, ()>(HashMap::new())
            })
            .await
            .unwrap();
        let again = cache
            .get_or_load(&[id(1)], Some(Vec::new()), |_| async {
                panic!("cached as absent");
                #[allow(unreachable_code)]
                Ok::<_, ()>(HashMap::new())
            })
            .await
            .unwrap();
        assert!(again[&id(1)].is_empty());
    }

    #[test]
    fn changes_forget_one_or_all_and_void_racing_loads() {
        let cache: IdCache<u8> = IdCache::new("test", Duration::from_secs(60));
        let lookup = cache.lookup(&[id(1), id(2), id(3)]);
        cache.store(&lookup, [(id(1), 1), (id(2), 2)]);
        cache.changed(Some("1"));
        assert_eq!(cache.lookup(&[id(1), id(2)]).found.len(), 1);
        // A load that started before a change isn't kept.
        cache.store(&lookup, [(id(3), 3)]);
        assert!(cache.lookup(&[id(3)]).found.is_empty());
        cache.changed(None);
        assert!(cache.is_empty());
    }

    #[test]
    fn zero_lifetime_keeps_nothing() {
        let cache: IdCache<u8> = IdCache::new("test", Duration::ZERO);
        let lookup = cache.lookup(&[id(1)]);
        cache.store(&lookup, [(id(1), 1)]);
        assert!(cache.is_empty());
    }

    #[test]
    fn a_full_cache_starts_over() {
        let cache: IdCache<u8> = IdCache::with_capacity("test", Duration::from_secs(60), 2);
        let lookup = cache.lookup(&[]);
        cache.store(&lookup, [(id(1), 1), (id(2), 2), (id(3), 3)]);
        assert_eq!(cache.len(), 1);
    }
}
