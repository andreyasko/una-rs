//! Time-ordered 63-bit identifiers.
//!
//! Layout, most significant bits first: 42 bits of milliseconds since
//! [`EPOCH_MS`], 9 bits of node id, 12 bits of per-millisecond sequence.
//! Ids sort by creation time (so keyset pagination on `id` is chronological),
//! fit a Postgres `bigint`, and need no coordination between nodes beyond a
//! node id nobody else stamps in the same millisecond (`una_kernel::node`). They are serialized as JSON strings because JavaScript
//! numbers lose precision above 2^53.

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use utoipa::ToSchema;

use crate::clock::Clock;

/// 2000-01-01T00:00:00Z: early enough to give imported legacy UNA content
/// ids that match its original creation time.
pub const EPOCH_MS: i64 = 946_684_800_000;
const NODE_BITS: u32 = 9;
const SEQ_BITS: u32 = 12;
const TIME_SHIFT: u32 = NODE_BITS + SEQ_BITS;
const MAX_SEQ: u64 = (1 << SEQ_BITS) - 1;
/// Highest node id that fits the layout.
pub const MAX_NODE: u16 = (1 << NODE_BITS) - 1;
/// Node ids from here up are reserved for imported rows, so their ids never
/// collide with ids servers generate.
pub const IMPORT_NODES: u16 = 480;

/// Time-ordered identifier, encoded in JSON as a decimal string.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, sqlx::Type, ToSchema)]
#[sqlx(transparent)]
#[schema(value_type = String, example = "1203897410298712064")]
pub struct Id(i64);

impl Id {
    /// Wraps a raw value read from storage. Use [`IdGenerator`] for new ids.
    pub const fn from_raw(raw: i64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    /// Creation time in Unix milliseconds.
    pub const fn timestamp_ms(self) -> i64 {
        (self.0 >> TIME_SHIFT) + EPOCH_MS
    }

    pub const fn node(self) -> u16 {
        ((self.0 >> SEQ_BITS) & MAX_NODE as i64) as u16
    }

    pub const fn sequence(self) -> u16 {
        (self.0 & MAX_SEQ as i64) as u16
    }

    /// The id at `unix_ms` with the given node and sequence. For imports,
    /// which derive ids from a row's original creation time.
    pub const fn compose(unix_ms: i64, node: u16, sequence: u16) -> Self {
        let base = Self::min_at(unix_ms).0;
        Self(base | (((node & MAX_NODE) as i64) << SEQ_BITS) | ((sequence as u64 & MAX_SEQ) as i64))
    }

    /// The smallest id that can exist at `unix_ms`; a keyset bound for time ranges.
    pub const fn min_at(unix_ms: i64) -> Self {
        let ms = if unix_ms > EPOCH_MS {
            unix_ms - EPOCH_MS
        } else {
            0
        };
        Self(ms << TIME_SHIFT)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Id({})", self.0)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid id")]
pub struct ParseIdError;

impl FromStr for Id {
    type Err = ParseIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.parse::<i64>() {
            Ok(v) if v > 0 => Ok(Self(v)),
            _ => Err(ParseIdError),
        }
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct IdVisitor;

        impl Visitor<'_> for IdVisitor {
            type Value = Id;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a positive integer id, as a string or a number")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Id, E> {
                v.parse()
                    .map_err(|_| E::invalid_value(de::Unexpected::Str(v), &self))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Id, E> {
                if v > 0 {
                    Ok(Id(v))
                } else {
                    Err(E::invalid_value(de::Unexpected::Signed(v), &self))
                }
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Id, E> {
                i64::try_from(v)
                    .ok()
                    .filter(|v| *v > 0)
                    .map(Id)
                    .ok_or_else(|| E::invalid_value(de::Unexpected::Unsigned(v), &self))
            }
        }

        deserializer.deserialize_any(IdVisitor)
    }
}

/// Why no id could be made. Callers fail the one call; none of these lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoId {
    /// This process holds no node id right now: it is taking one.
    #[error("this process holds no node id")]
    NoNode,
    /// Every millisecond this process reserved is used up and the
    /// reservation hasn't been renewed.
    #[error("the reserved ids are used up")]
    Exhausted,
    /// The generator was sealed: the process gave its node id back.
    #[error("the process is stopping and gave its node id back")]
    Stopped,
}

/// Set in `state` once the generator is sealed.
const SEALED: u64 = 1 << 63;
/// Set in `grant` while the generator has a node id.
const GRANTED: u64 = 1 << 63;
const TIME_BITS: u32 = 42;
const MAX_MS: u64 = (1 << TIME_BITS) - 1;

type Nudge = Box<dyn Fn() + Send + Sync>;

/// Lock-free generator of [`Id`]s for one process.
///
/// Within a millisecond the sequence increments; if it is exhausted, or the
/// wall clock moves backwards, the generator keeps counting from the last
/// millisecond it issued so ids stay strictly increasing.
///
/// A generator stamps a node id only while it holds a *grant*: a node id
/// with the last millisecond it may stamp under it (the ceiling). The
/// ceiling is compared with the millisecond that goes into the id, not with
/// a clock reading taken at another moment, so a thread or a whole machine
/// frozen at any point still can't stamp past it. When the clock is past
/// the ceiling the generator stays on the ceiling's millisecond while its
/// sequence numbers last, and then refuses.
pub struct IdGenerator {
    /// `SEALED | (milliseconds since EPOCH_MS) << SEQ_BITS | sequence` of
    /// the last issued id. It never decreases.
    state: AtomicU64,
    /// 0, or `GRANTED | ceiling << NODE_BITS | node`: one word, so a node
    /// is never read with another node's ceiling.
    grant: AtomicU64,
    clock: Arc<dyn Clock>,
    nudge: OnceLock<Nudge>,
    /// See [`patience`](Self::patience), in milliseconds.
    patience_ms: AtomicU64,
}

impl IdGenerator {
    /// A generator that owns `node` outright, with no ceiling: for tests
    /// and for tools whose node id nothing else uses. A server's generator
    /// is [`unclaimed`](Self::unclaimed) and is granted what it claimed.
    ///
    /// # Panics
    /// If `node` exceeds [`MAX_NODE`]; configuration is validated before this.
    pub fn new(node: u16, clock: Arc<dyn Clock>) -> Self {
        assert!(node <= MAX_NODE, "node id {node} exceeds {MAX_NODE}");
        let ids = Self::unclaimed(clock);
        ids.grant
            .store(pack(u64::from(node), MAX_MS), Ordering::Release);
        ids
    }

    /// A generator that refuses until it is [granted](Self::grant) a node id.
    pub fn unclaimed(clock: Arc<dyn Clock>) -> Self {
        Self {
            state: AtomicU64::new(0),
            grant: AtomicU64::new(0),
            clock,
            nudge: OnceLock::new(),
            patience_ms: AtomicU64::new(0),
        }
    }

    pub fn next_id(&self) -> Result<Id, NoId> {
        let now = since_epoch(self.clock.now_ms());
        let mut current = self.state.load(Ordering::Acquire);
        loop {
            if current & SEALED != 0 {
                return Err(NoId::Stopped);
            }
            // Read on every attempt: after `grant` raised the state, the
            // attempt that follows must stamp the new node, not the old.
            let grant = self.grant.load(Ordering::Acquire);
            if grant == 0 {
                return Err(NoId::NoNode);
            }
            let ceiling = (grant & !GRANTED) >> NODE_BITS;
            let current_ms = current >> SEQ_BITS;
            let next = if now.min(ceiling) > current_ms {
                now.min(ceiling) << SEQ_BITS
            } else if current & MAX_SEQ < MAX_SEQ {
                current + 1
            } else {
                // Sequence exhausted for this millisecond: borrow the next one.
                (current_ms + 1) << SEQ_BITS
            };
            if next >> SEQ_BITS > ceiling {
                self.call_nudge();
                return Err(NoId::Exhausted);
            }
            match self.state.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    if now > ceiling {
                        self.call_nudge();
                    }
                    return Ok(compose(next, grant & u64::from(MAX_NODE)));
                }
                Err(actual) => current = actual,
            }
        }
    }

    /// Whether [`next_id`](Self::next_id) would make an id if it were called
    /// now, and why not when it wouldn't. It makes none. For whoever would
    /// rather not start work that fails at its first id: a job worker
    /// before it claims a job, a readiness probe. Holding a node id isn't
    /// enough for that: a reservation that ran out leaves the node and
    /// nothing to stamp under it.
    pub fn available(&self) -> Result<(), NoId> {
        let now = since_epoch(self.clock.now_ms());
        let current = self.state.load(Ordering::Acquire);
        if current & SEALED != 0 {
            return Err(NoId::Stopped);
        }
        let grant = self.grant.load(Ordering::Acquire);
        if grant == 0 {
            return Err(NoId::NoNode);
        }
        let ceiling = (grant & !GRANTED) >> NODE_BITS;
        let current_ms = current >> SEQ_BITS;
        // As `next_id` chooses: a later millisecond the clock has reached,
        // the next sequence number, or the next millisecond borrowed.
        let left = now.min(ceiling) > current_ms
            || (current & MAX_SEQ < MAX_SEQ && current_ms <= ceiling)
            || current_ms < ceiling;
        if left {
            Ok(())
        } else {
            // Nobody may be calling `next_id` any more, for this answer.
            self.call_nudge();
            Err(NoId::Exhausted)
        }
    }

    /// Starts issuing under `node`, for milliseconds after `floor_ms` and up
    /// to `ceiling_ms` (Unix milliseconds). Whoever held the node before
    /// may have stamped the floor, so nothing at or below it is stamped
    /// here, wherever this host's clock stands.
    pub fn grant(&self, node: u16, floor_ms: i64, ceiling_ms: i64) {
        assert!(node <= MAX_NODE, "node id {node} exceeds {MAX_NODE}");
        // The state first: an id made between the two steps carries the
        // previous grant, which stays this process's own range.
        self.state.fetch_max(
            (since_epoch(floor_ms) << SEQ_BITS) | MAX_SEQ,
            Ordering::AcqRel,
        );
        self.grant.store(
            pack(u64::from(node), since_epoch(ceiling_ms)),
            Ordering::Release,
        );
    }

    /// Moves the ceiling up, if `node` is still the one granted. It never
    /// moves down: a ceiling once given stays safe to use.
    pub fn raise(&self, node: u16, ceiling_ms: i64) {
        let wanted = pack(u64::from(node), since_epoch(ceiling_ms));
        let _ = self
            .grant
            .try_update(Ordering::AcqRel, Ordering::Acquire, |grant| {
                let same_node =
                    grant & GRANTED != 0 && grant & u64::from(MAX_NODE) == u64::from(node);
                (same_node && wanted > grant).then_some(wanted)
            });
    }

    /// Stops issuing until the next [`grant`](Self::grant).
    pub fn revoke(&self) {
        self.grant.store(0, Ordering::Release);
    }

    /// Stops issuing for good and returns the last millisecond stamped
    /// (Unix milliseconds): no id is made after the value this returns was
    /// read, so it is safe to tell others they may use what follows it.
    pub fn seal(&self) -> i64 {
        let before = self.state.fetch_or(SEALED, Ordering::AcqRel);
        self.grant.store(0, Ordering::Release);
        unix_ms(before)
    }

    /// The last millisecond stamped, or the floor of the latest grant when
    /// that is later (Unix milliseconds).
    pub fn last_ms(&self) -> i64 {
        unix_ms(self.state.load(Ordering::Acquire))
    }

    /// The node id being stamped, if the generator has one.
    pub fn node(&self) -> Option<u16> {
        let grant = self.grant.load(Ordering::Acquire);
        (grant != 0).then_some((grant & u64::from(MAX_NODE)) as u16)
    }

    /// The last millisecond the generator may stamp (Unix milliseconds).
    pub fn ceiling_ms(&self) -> Option<i64> {
        let grant = self.grant.load(Ordering::Acquire);
        (grant != 0).then_some(((grant & !GRANTED) >> NODE_BITS) as i64 + EPOCH_MS)
    }

    /// Calls `nudge` whenever the clock is found past the ceiling, so
    /// whoever renews the reservation can do it now rather than on its
    /// timer. Only the first call sets it.
    pub fn on_short(&self, nudge: impl Fn() + Send + Sync + 'static) {
        let _ = self.nudge.set(Box::new(nudge));
    }

    /// How long a refusal is worth waiting out: what whoever renews the
    /// reservation needs to bring ids back. Zero when nobody renews it.
    pub fn patience(&self) -> Duration {
        Duration::from_millis(self.patience_ms.load(Ordering::Relaxed))
    }

    pub fn set_patience(&self, patience: Duration) {
        let ms = u64::try_from(patience.as_millis()).unwrap_or(u64::MAX);
        self.patience_ms.store(ms, Ordering::Relaxed);
    }

    fn call_nudge(&self) {
        if let Some(nudge) = self.nudge.get() {
            nudge();
        }
    }
}

fn since_epoch(unix_ms: i64) -> u64 {
    u64::try_from(unix_ms.saturating_sub(EPOCH_MS))
        .unwrap_or(0)
        .min(MAX_MS)
}

fn unix_ms(state: u64) -> i64 {
    ((state & !SEALED) >> SEQ_BITS) as i64 + EPOCH_MS
}

fn pack(node: u64, ceiling: u64) -> u64 {
    GRANTED | (ceiling << NODE_BITS) | node
}

fn compose(state: u64, node: u64) -> Id {
    let ms = state >> SEQ_BITS;
    let seq = state & MAX_SEQ;
    let raw = (ms << TIME_SHIFT) | (node << SEQ_BITS) | seq;
    // 42 bits of time cover until the year 2139, so the top bit stays clear.
    Id(raw as i64)
}

impl fmt::Debug for IdGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdGenerator")
            .field("node", &self.node())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::collections::HashSet;
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    use chrono::{TimeZone, Utc};
    use proptest::prelude::*;

    use super::*;
    use crate::clock::{ManualClock, SystemClock};

    const T0: i64 = 1_762_000_000_000;

    fn clock_at(unix_ms: i64) -> Arc<ManualClock> {
        Arc::new(ManualClock::new(Utc.timestamp_millis_opt(unix_ms).unwrap()))
    }

    fn set(clock: &ManualClock, unix_ms: i64) {
        clock.set(Utc.timestamp_millis_opt(unix_ms).unwrap());
    }

    #[test]
    fn components_round_trip() {
        let ids = IdGenerator::new(311, clock_at(T0 + 123));
        let id = ids.next_id().unwrap();
        assert_eq!(id.timestamp_ms(), T0 + 123);
        assert_eq!(id.node(), 311);
        assert_eq!(id.sequence(), 0);
        assert_eq!(ids.next_id().unwrap().sequence(), 1);
    }

    #[test]
    fn stays_monotonic_when_clock_goes_back_or_sequence_runs_out() {
        let clock = clock_at(T0);
        let ids = IdGenerator::new(1, clock.clone());
        let mut last = ids.next_id().unwrap();
        for _ in 0..10_000 {
            let id = ids.next_id().unwrap();
            assert!(id > last);
            last = id;
        }
        clock.advance(chrono::Duration::seconds(-5));
        let id = ids.next_id().unwrap();
        assert!(id > last);
    }

    #[test]
    fn unique_across_threads() {
        let ids = Arc::new(IdGenerator::new(7, Arc::new(SystemClock)));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let ids = ids.clone();
                thread::spawn(move || {
                    (0..20_000)
                        .map(|_| ids.next_id().unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut seen = HashSet::new();
        for h in handles {
            for id in h.join().unwrap() {
                assert!(seen.insert(id), "duplicate {id}");
            }
        }
    }

    #[test]
    fn serializes_as_string_and_accepts_numbers() {
        let id = Id::from_raw(1_203_897_410_298_712_064);
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            "\"1203897410298712064\""
        );
        assert_eq!(
            serde_json::from_str::<Id>("\"1203897410298712064\"").unwrap(),
            id
        );
        assert_eq!(serde_json::from_str::<Id>("42").unwrap(), Id::from_raw(42));
        assert!(serde_json::from_str::<Id>("\"0\"").is_err());
        assert!(serde_json::from_str::<Id>("-3").is_err());
        assert!(serde_json::from_str::<Id>("\"abc\"").is_err());
    }

    #[test]
    fn min_at_bounds_ids_of_that_millisecond() {
        let id = IdGenerator::new(MAX_NODE, clock_at(T0 + 500))
            .next_id()
            .unwrap();
        assert!(Id::min_at(T0 + 500) <= id);
        assert!(Id::min_at(T0 + 501) > id);
        assert_eq!(Id::min_at(0).get(), 0);
    }

    #[test]
    fn makes_no_id_without_a_grant() {
        let ids = IdGenerator::unclaimed(clock_at(T0));
        assert_eq!(ids.next_id(), Err(NoId::NoNode));
        assert_eq!(ids.node(), None);
        ids.grant(9, T0 - 1_000, T0 + 1_000);
        assert_eq!(ids.next_id().unwrap().node(), 9);
        ids.revoke();
        assert_eq!(ids.next_id(), Err(NoId::NoNode));
    }

    /// A clock past the ceiling, as after a freeze or with the database
    /// away: the last reserved millisecond is used up, then calls fail, and
    /// nothing is ever stamped past the ceiling.
    #[test]
    fn stays_on_the_ceiling_then_refuses_until_it_is_raised() {
        let clock = clock_at(T0);
        let ids = IdGenerator::unclaimed(clock.clone());
        let nudged = Arc::new(AtomicUsize::new(0));
        ids.on_short({
            let nudged = nudged.clone();
            move || {
                nudged.fetch_add(1, Ordering::Relaxed);
            }
        });
        ids.grant(3, T0 - 1, T0 + 100);
        assert_eq!(ids.next_id().unwrap().timestamp_ms(), T0);
        assert_eq!(nudged.load(Ordering::Relaxed), 0);

        set(&clock, T0 + 3_600_000);
        for sequence in 0..=MAX_SEQ {
            let id = ids.next_id().unwrap();
            assert_eq!(id.timestamp_ms(), T0 + 100);
            assert_eq!(u64::from(id.sequence()), sequence);
        }
        assert_eq!(ids.next_id(), Err(NoId::Exhausted));
        assert_eq!(ids.next_id(), Err(NoId::Exhausted));
        assert_eq!(ids.last_ms(), T0 + 100);
        assert!(nudged.load(Ordering::Relaxed) > 0, "the keeper is told");

        // Another node's ceiling isn't this one's.
        ids.raise(4, T0 + 4_000_000);
        assert_eq!(ids.next_id(), Err(NoId::Exhausted));
        ids.raise(3, T0 + 4_000_000);
        let id = ids.next_id().unwrap();
        assert_eq!((id.timestamp_ms(), id.node()), (T0 + 3_600_000, 3));
        // And a ceiling never comes down.
        ids.raise(3, T0);
        assert_eq!(ids.ceiling_ms(), Some(T0 + 4_000_000));
    }

    /// `available` answers what `next_id` would, without making an id: a
    /// node whose reservation is used up is not one that can issue.
    #[test]
    fn available_says_what_next_id_would_do() {
        let clock = clock_at(T0);
        let ids = IdGenerator::unclaimed(clock.clone());
        let nudged = Arc::new(AtomicUsize::new(0));
        ids.on_short({
            let nudged = nudged.clone();
            move || {
                nudged.fetch_add(1, Ordering::Relaxed);
            }
        });
        assert_eq!(ids.available(), Err(NoId::NoNode));
        ids.grant(3, T0 - 1, T0 + 100);
        assert_eq!(ids.available(), Ok(()));
        assert_eq!(ids.last_ms(), T0 - 1, "asking makes no id");

        // Past the ceiling: its millisecond's sequence numbers, then nothing.
        set(&clock, T0 + 3_600_000);
        for _ in 0..=MAX_SEQ {
            assert_eq!(ids.available(), Ok(()));
            ids.next_id().unwrap();
        }
        assert_eq!(nudged.load(Ordering::Relaxed), 4096);
        assert_eq!(ids.node(), Some(3), "it still holds the node");
        assert_eq!(ids.available(), Err(NoId::Exhausted));
        assert_eq!(ids.next_id(), Err(NoId::Exhausted));
        assert!(nudged.load(Ordering::Relaxed) > 4097, "the keeper is told");
        ids.raise(3, T0 + 4_000_000);
        assert_eq!(ids.available(), Ok(()));
        ids.next_id().unwrap();

        // A grant whose ceiling is behind what was already stamped.
        ids.grant(4, T0, T0 + 10);
        assert_eq!(ids.available(), Err(NoId::Exhausted));
        assert_eq!(ids.next_id(), Err(NoId::Exhausted));

        ids.seal();
        assert_eq!(ids.available(), Err(NoId::Stopped));
    }

    /// The previous holder of a node may have stamped the floor, on a
    /// clock ahead of this one.
    #[test]
    fn stamps_nothing_at_or_below_the_floor_whatever_the_clock_says() {
        let clock = clock_at(T0 - 60_000);
        let ids = IdGenerator::unclaimed(clock.clone());
        ids.grant(3, T0, T0 + 5);
        let first = ids.next_id().unwrap();
        assert_eq!(first.timestamp_ms(), T0 + 1);
        // The clock jumping further back changes nothing.
        set(&clock, T0 - 3_600_000);
        assert!(ids.next_id().unwrap() > first);
    }

    #[test]
    fn a_new_grant_never_lowers_what_was_stamped() {
        let clock = clock_at(T0);
        let ids = IdGenerator::unclaimed(clock.clone());
        ids.grant(3, T0 - 10, T0 + 10);
        let before = ids.next_id().unwrap();
        // Another node, whose floor is behind what was already stamped.
        ids.grant(4, T0 - 5_000, T0 + 10);
        let after = ids.next_id().unwrap();
        assert_eq!(after.node(), 4);
        assert!(after > before);
        assert!(after.timestamp_ms() >= before.timestamp_ms());
    }

    #[test]
    fn sealing_stops_for_good_and_says_where() {
        let clock = clock_at(T0);
        let ids = IdGenerator::unclaimed(clock);
        ids.grant(3, T0 - 10, T0 + 10);
        ids.next_id().unwrap();
        assert_eq!(ids.seal(), T0);
        assert_eq!(ids.next_id(), Err(NoId::Stopped));
        ids.grant(3, T0, T0 + 1_000);
        assert_eq!(ids.next_id(), Err(NoId::Stopped));
    }

    /// Nothing stamped is later than what `seal` returned, with threads
    /// in the middle of making ids.
    #[test]
    fn nothing_is_stamped_after_the_millisecond_seal_returns() {
        for _ in 0..20 {
            let ids = Arc::new(IdGenerator::unclaimed(Arc::new(SystemClock)));
            let now = SystemClock.now_ms();
            ids.grant(3, now - 1, now + 60_000);
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    let ids = ids.clone();
                    thread::spawn(move || {
                        let mut latest = 0;
                        while let Ok(id) = ids.next_id() {
                            latest = id.timestamp_ms();
                        }
                        latest
                    })
                })
                .collect();
            thread::yield_now();
            let sealed_at = ids.seal();
            for handle in handles {
                assert!(handle.join().unwrap() <= sealed_at);
            }
        }
    }

    /// Threads make ids while the ceiling moves, the clock runs ahead of
    /// it and the node changes: every id is unique and inside a range its
    /// node was granted.
    #[test]
    fn concurrent_ids_stay_inside_what_their_node_was_granted() {
        let clock = clock_at(T0);
        let ids = Arc::new(IdGenerator::unclaimed(clock.clone()));
        // Node 3 gets (T0 - 1, T0 + 400]; node 4 gets (T0 + 400, T0 + 900].
        ids.grant(3, T0 - 1, T0 + 50);
        let count = Arc::new(AtomicUsize::new(0));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let ids = ids.clone();
                let count = count.clone();
                thread::spawn(move || {
                    let mut made = Vec::new();
                    loop {
                        match ids.next_id() {
                            Ok(id) => {
                                count.fetch_add(1, Ordering::Relaxed);
                                made.push(id);
                            }
                            Err(NoId::Stopped) => return made,
                            Err(_) => thread::yield_now(),
                        }
                    }
                })
            })
            .collect();
        // On a busy machine the threads may not have run yet: the clock moves once one has made an id.
        let started = std::time::Instant::now();
        while count.load(Ordering::Relaxed) == 0 && started.elapsed() < Duration::from_secs(10) {
            thread::yield_now();
        }
        for step in 1..=1_000_i64 {
            set(&clock, T0 + step);
            match step {
                1..=400 if step % 50 == 0 => ids.raise(3, (T0 + step + 30).min(T0 + 400)),
                450 => ids.revoke(),
                500 => ids.grant(4, T0 + 400, T0 + 600),
                501..=900 if step % 50 == 0 => ids.raise(4, (T0 + step + 30).min(T0 + 900)),
                _ => {}
            }
            thread::yield_now();
        }
        ids.seal();
        let mut seen = HashSet::new();
        for worker in workers {
            for id in worker.join().unwrap() {
                let ms = id.timestamp_ms();
                match id.node() {
                    3 => assert!(ms > T0 - 1 && ms <= T0 + 400, "{ms} under node 3"),
                    4 => assert!(ms > T0 + 400 && ms <= T0 + 900, "{ms} under node 4"),
                    node => panic!("node {node}"),
                }
                assert!(seen.insert(id), "duplicate {id}");
            }
        }
        assert!(!seen.is_empty());
    }

    #[derive(Debug, Clone)]
    enum Op {
        Clock(i64),
        Raise(i64),
        Regrant(i64, i64),
        Revoke,
        Next(u16),
    }

    fn ops() -> impl Strategy<Value = Vec<Op>> {
        prop::collection::vec(
            prop_oneof![
                (-2_000_i64..5_000).prop_map(Op::Clock),
                (0_i64..3_000).prop_map(Op::Raise),
                ((-3_000_i64..3_000), (0_i64..3_000)).prop_map(|(f, c)| Op::Regrant(f, c)),
                Just(Op::Revoke),
                (1_u16..6_000).prop_map(Op::Next),
            ],
            1..60,
        )
    }

    proptest! {
        /// Whatever the clock does and however grants come and go, every id
        /// is above the floor and at or below the ceiling of the grant it
        /// was made under, and later than the one before.
        #[test]
        fn every_id_is_inside_its_grant(ops in ops()) {
            let clock = clock_at(T0);
            let ids = IdGenerator::unclaimed(clock.clone());
            let mut now = T0;
            // (node, floor, ceiling) as the generator was last told.
            let mut grant: Option<(u16, i64, i64)> = None;
            let mut node = 0;
            let mut last: Option<Id> = None;
            for op in ops {
                match op {
                    Op::Clock(by) => {
                        now += by;
                        set(&clock, now);
                    }
                    Op::Raise(by) => {
                        if let Some((node, _, ceiling)) = &mut grant {
                            *ceiling += by;
                            ids.raise(*node, *ceiling);
                        }
                    }
                    Op::Regrant(floor, length) => {
                        node += 1;
                        let (floor, ceiling) = (now + floor, now + floor + length);
                        ids.grant(node, floor, ceiling);
                        grant = Some((node, floor, ceiling));
                    }
                    Op::Revoke => {
                        ids.revoke();
                        grant = None;
                    }
                    Op::Next(count) => {
                        for _ in 0..count {
                            let foretold = ids.available();
                            let made = ids.next_id();
                            prop_assert_eq!(foretold.err(), made.err());
                            match (made, grant) {
                                (Ok(id), Some((node, floor, ceiling))) => {
                                    prop_assert_eq!(id.node(), node);
                                    prop_assert!(id.timestamp_ms() > floor);
                                    prop_assert!(id.timestamp_ms() <= ceiling);
                                    prop_assert!(last.is_none_or(|last| id > last));
                                    last = Some(id);
                                }
                                (Err(NoId::NoNode), None) => break,
                                (Err(NoId::Exhausted), Some((_, _, ceiling))) => {
                                    prop_assert!(now > ceiling || ids.last_ms() >= ceiling);
                                    break;
                                }
                                (other, _) => prop_assert!(false, "{:?} under {:?}", other, grant),
                            }
                        }
                    }
                }
            }
        }
    }
}
