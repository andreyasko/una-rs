//! Time-ordered 63-bit identifiers.
//!
//! Layout, most significant bits first: 42 bits of milliseconds since
//! [`EPOCH_MS`], 9 bits of node id, 12 bits of per-millisecond sequence.
//! Ids sort by creation time (so keyset pagination on `id` is chronological),
//! fit a Postgres `bigint`, and need no coordination between nodes beyond a
//! unique node id. They are serialized as JSON strings because JavaScript
//! numbers lose precision above 2^53.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// Lock-free generator of [`Id`]s for one node.
///
/// Within a millisecond the sequence increments; if it is exhausted, or the
/// wall clock moves backwards, the generator keeps counting from the last
/// millisecond it issued so ids stay strictly increasing.
pub struct IdGenerator {
    node: u64,
    /// `(milliseconds since EPOCH_MS) << SEQ_BITS | sequence` of the last issued id.
    state: AtomicU64,
    clock: Arc<dyn Clock>,
}

impl IdGenerator {
    /// # Panics
    /// If `node` exceeds [`MAX_NODE`]; configuration is validated before this.
    pub fn new(node: u16, clock: Arc<dyn Clock>) -> Self {
        assert!(node <= MAX_NODE, "node id {node} exceeds {MAX_NODE}");
        Self {
            node: u64::from(node),
            state: AtomicU64::new(0),
            clock,
        }
    }

    pub fn next_id(&self) -> Id {
        let now = u64::try_from(self.clock.now_ms() - EPOCH_MS).unwrap_or(0);
        let mut current = self.state.load(Ordering::Relaxed);
        loop {
            let current_ms = current >> SEQ_BITS;
            let next = if now > current_ms {
                now << SEQ_BITS
            } else if current & MAX_SEQ < MAX_SEQ {
                current + 1
            } else {
                // Sequence exhausted for this millisecond: borrow the next one.
                (current_ms + 1) << SEQ_BITS
            };
            match self.state.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return self.compose(next),
                Err(actual) => current = actual,
            }
        }
    }

    fn compose(&self, state: u64) -> Id {
        let ms = state >> SEQ_BITS;
        let seq = state & MAX_SEQ;
        let raw = (ms << TIME_SHIFT) | (self.node << SEQ_BITS) | seq;
        // 42 bits of time cover until the year 2139, so the top bit stays clear.
        Id(raw as i64)
    }
}

impl fmt::Debug for IdGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdGenerator")
            .field("node", &self.node)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::thread;

    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::clock::{ManualClock, SystemClock};

    #[test]
    fn components_round_trip() {
        let clock = Arc::new(ManualClock::new(
            Utc.timestamp_millis_opt(1_762_000_000_123).unwrap(),
        ));
        let ids = IdGenerator::new(311, clock);
        let id = ids.next_id();
        assert_eq!(id.timestamp_ms(), 1_762_000_000_123);
        assert_eq!(id.node(), 311);
        assert_eq!(id.sequence(), 0);
        assert_eq!(ids.next_id().sequence(), 1);
    }

    #[test]
    fn stays_monotonic_when_clock_goes_back_or_sequence_runs_out() {
        let start = Utc.timestamp_millis_opt(1_762_000_000_000).unwrap();
        let clock = Arc::new(ManualClock::new(start));
        let ids = IdGenerator::new(1, clock.clone());
        let mut last = ids.next_id();
        for _ in 0..10_000 {
            let id = ids.next_id();
            assert!(id > last);
            last = id;
        }
        clock.advance(chrono::Duration::seconds(-5));
        let id = ids.next_id();
        assert!(id > last);
    }

    #[test]
    fn unique_across_threads() {
        let ids = Arc::new(IdGenerator::new(7, Arc::new(SystemClock)));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let ids = ids.clone();
                thread::spawn(move || (0..20_000).map(|_| ids.next_id()).collect::<Vec<_>>())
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
        let clock = Arc::new(ManualClock::new(
            Utc.timestamp_millis_opt(1_762_000_000_500).unwrap(),
        ));
        let id = IdGenerator::new(MAX_NODE, clock).next_id();
        assert!(Id::min_at(1_762_000_000_500) <= id);
        assert!(Id::min_at(1_762_000_000_501) > id);
        assert_eq!(Id::min_at(0).get(), 0);
    }
}
