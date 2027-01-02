//! Signed-in sessions in memory for a few seconds, so a signed-in request
//! doesn't spend a query learning who is asking.
//!
//! Every change to what a session may do (a sign-out, a revoked session, a
//! switched profile, a role, a suspension) tells every server which account
//! to forget, from triggers in the database. A server that loses its
//! notification connection forgets everyone when it reconnects, and entries
//! never outlive `[cache] sessions_seconds`, a session's expiry or a role's
//! expiry.

use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use una_core::Id;

use crate::viewer::SessionRow;

/// The change topic the triggers notify, with an account id as detail.
pub(crate) const CHANGE_TOPIC: &str = "identity.sessions";
/// Sessions kept at most; a full cache starts over.
const MAX_SESSIONS: usize = 200_000;

struct Cached {
    row: SessionRow,
    fetched: Instant,
}

#[derive(Default)]
struct Inner {
    by_token: HashMap<Vec<u8>, Cached>,
    by_account: HashMap<Id, Vec<Vec<u8>>>,
}

pub(crate) struct SessionCache {
    metrics: una_kernel::cache::CacheMetrics,
    ttl: Duration,
    inner: RwLock<Inner>,
    /// Bumped by every forget, so a lookup that raced a change isn't kept.
    generation: AtomicU64,
}

impl SessionCache {
    pub(crate) fn new(ttl: Duration) -> Self {
        Self {
            metrics: una_kernel::cache::CacheMetrics::new("identity.sessions"),
            ttl,
            inner: RwLock::default(),
            generation: AtomicU64::new(0),
        }
    }

    fn enabled(&self) -> bool {
        !self.ttl.is_zero()
    }

    /// The session, unless it or a role it holds has ended by `now`, the
    /// database's time.
    pub(crate) fn get(&self, token_hash: &[u8], now: DateTime<Utc>) -> Option<SessionRow> {
        if !self.enabled() {
            return None;
        }
        let inner = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let found = inner
            .by_token
            .get(token_hash)
            .filter(|cached| cached.fetched.elapsed() < self.ttl && now < cached.row.valid_until)
            .map(|cached| cached.row.clone());
        self.metrics
            .looked_up(usize::from(found.is_some()), usize::from(found.is_none()));
        found
    }

    /// Taken before a lookup and handed to [`SessionCache::insert`].
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub(crate) fn insert(&self, token_hash: Vec<u8>, mut row: SessionRow, generation: u64) {
        if !self.enabled() {
            return;
        }
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        // Something changed while the row was read; it may already be stale.
        if self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        if inner.by_token.len() >= MAX_SESSIONS {
            self.metrics.evicted(inner.by_token.len());
            *inner = Inner::default();
        }
        // Read before a request that came with this one marked it as seen.
        if let Some(held) = inner.by_token.get(&token_hash)
            && held.fetched.elapsed() < self.ttl
        {
            row.last_seen_at = row.last_seen_at.max(held.row.last_seen_at);
        }
        let account = row.account_id;
        if inner
            .by_token
            .insert(
                token_hash.clone(),
                Cached {
                    row,
                    fetched: Instant::now(),
                },
            )
            .is_none()
        {
            inner
                .by_account
                .entry(account)
                .or_default()
                .push(token_hash);
        }
        self.metrics.holds(inner.by_token.len());
    }

    /// Marks a session last seen at `seen` as seen `now`, and answers whether
    /// that is for the caller to write down: not when a request that came
    /// with it is doing so. A session that isn't kept is everyone's to write.
    pub(crate) fn touch(&self, token_hash: &[u8], seen: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        match inner.by_token.get_mut(token_hash) {
            Some(cached) if cached.row.last_seen_at > seen => false,
            Some(cached) => {
                cached.row.last_seen_at = now;
                true
            }
            None => true,
        }
    }

    /// Takes a [`SessionCache::touch`] back that couldn't be written, so a
    /// later request tries again.
    pub(crate) fn untouch(&self, token_hash: &[u8], seen: DateTime<Utc>) {
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = inner.by_token.get_mut(token_hash) {
            cached.row.last_seen_at = seen;
        }
    }

    pub(crate) fn forget_account(&self, account: Id) {
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Some(tokens) = inner.by_account.remove(&account) {
            for token in tokens {
                inner.by_token.remove(&token);
            }
        }
        self.metrics.holds(inner.by_token.len());
    }

    pub(crate) fn forget_all(&self) {
        let mut inner = self.inner.write().unwrap_or_else(|e| e.into_inner());
        self.generation.fetch_add(1, Ordering::AcqRel);
        *inner = Inner::default();
        self.metrics.holds(0);
    }

    /// Applies a change notification: an account id, or `None` for everyone.
    pub(crate) fn changed(&self, detail: Option<&str>) {
        match detail.and_then(|d| d.parse::<Id>().ok()) {
            Some(account) => self.forget_account(account),
            None => self.forget_all(),
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner.read().unwrap().by_token.len()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::model::{AccountStatus, SessionKind};

    fn row(account: i64, session: i64) -> SessionRow {
        SessionRow {
            id: Id::from_raw(session),
            account_id: Id::from_raw(account),
            kind: SessionKind::Native,
            active_profile_id: None,
            workspace_id: None,
            workspace_role: None,
            last_seen_at: Utc::now(),
            account_status: AccountStatus::Active,
            email_verified: true,
            locale: "en".into(),
            profile_status: None,
            roles: vec![],
            studio_roles: vec![],
            valid_until: Utc::now() + chrono::Duration::days(1),
        }
    }

    fn cache() -> SessionCache {
        SessionCache::new(Duration::from_secs(30))
    }

    fn put(cache: &SessionCache, token: &[u8], row: SessionRow) {
        cache.insert(token.to_vec(), row, cache.generation());
    }

    #[test]
    fn forgetting_an_account_drops_only_its_sessions() {
        let cache = cache();
        put(&cache, b"a1", row(1, 10));
        put(&cache, b"a2", row(1, 11));
        put(&cache, b"b1", row(2, 20));
        cache.changed(Some("1"));
        assert!(cache.get(b"a1", Utc::now()).is_none() && cache.get(b"a2", Utc::now()).is_none());
        assert!(cache.get(b"b1", Utc::now()).is_some());
        cache.changed(None);
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn a_lookup_that_raced_a_change_is_not_kept() {
        let cache = cache();
        let before = cache.generation();
        cache.forget_account(Id::from_raw(1));
        cache.insert(b"a1".to_vec(), row(1, 10), before);
        assert!(cache.get(b"a1", Utc::now()).is_none());
    }

    #[test]
    fn entries_end_with_the_session_or_a_role() {
        let cache = cache();
        let mut r = row(1, 10);
        r.valid_until = Utc::now() - chrono::Duration::seconds(1);
        put(&cache, b"a1", r);
        assert!(cache.get(b"a1", Utc::now()).is_none());
    }

    #[test]
    fn one_of_the_requests_that_come_at_once_marks_a_session() {
        let cache = cache();
        let old = SessionRow {
            last_seen_at: Utc::now() - chrono::Duration::hours(1),
            ..row(1, 10)
        };
        let seen = old.last_seen_at;
        put(&cache, b"a1", old.clone());
        assert!(cache.touch(b"a1", seen, Utc::now()));
        assert!(!cache.touch(b"a1", seen, Utc::now()));
        // Nor one whose lookup read the row before it was written.
        put(&cache, b"a1", old);
        assert!(!cache.touch(b"a1", seen, Utc::now()));
        // One that couldn't be written is tried again.
        cache.untouch(b"a1", seen);
        assert!(cache.touch(b"a1", seen, Utc::now()));
        // A session that isn't kept can't be told apart here.
        assert!(cache.touch(b"b1", seen, Utc::now()) && cache.touch(b"b1", seen, Utc::now()));
    }

    #[test]
    fn zero_seconds_turns_it_off() {
        let cache = SessionCache::new(Duration::ZERO);
        put(&cache, b"a1", row(1, 10));
        assert!(cache.get(b"a1", Utc::now()).is_none());
    }
}
