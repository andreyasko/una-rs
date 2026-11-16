//! Opaque keyset cursors and the page envelope every list endpoint returns.
//!
//! A cursor is the base64url-encoded JSON of the sort key of the last item on
//! a page. Clients treat it as opaque; the server decodes it back into a typed
//! key, so a tampered cursor can only move the page position, never widen
//! what a query may return.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::{Error, Result};

pub const DEFAULT_LIMIT: u32 = 20;
pub const MAX_LIMIT: u32 = 100;
/// Longest cursor accepted; real cursors are far shorter.
const MAX_CURSOR_LEN: usize = 512;

#[derive(Debug, Clone, Copy)]
pub struct Cursor;

impl Cursor {
    pub fn encode<K: Serialize>(key: &K) -> String {
        // Serializing plain keys (ids, timestamps, numbers) cannot fail.
        let json = serde_json::to_vec(key).unwrap_or_default();
        URL_SAFE_NO_PAD.encode(json)
    }

    pub fn decode<K: DeserializeOwned>(cursor: &str) -> Result<K> {
        let invalid = || Error::invalid("cursor", "invalid_cursor", "The cursor is malformed.");
        if cursor.len() > MAX_CURSOR_LEN {
            return Err(invalid());
        }
        let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| invalid())?;
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    }
}

/// Query parameters accepted by every list endpoint.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageRequest {
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

impl PageRequest {
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }

    /// Rows to fetch: one more than the limit, to learn whether a next page exists.
    pub fn fetch_limit(&self) -> i64 {
        i64::from(self.limit()) + 1
    }

    pub fn after<K: DeserializeOwned>(&self) -> Result<Option<K>> {
        self.cursor.as_deref().map(Cursor::decode).transpose()
    }
}

/// A page of results.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Send it as `cursor` for the next page; `null` on the last one. A list
    /// that bounds the work one page may do (people filtered by their
    /// fields) may answer a page with fewer items than `limit`, or none,
    /// and still a cursor: keep paging until it is `null`.
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

impl<T> Page<T> {
    /// Builds a page from up to `limit + 1` rows fetched in sort order; the
    /// extra row only signals that another page exists.
    pub fn from_overfetch<K: Serialize>(
        mut rows: Vec<T>,
        limit: u32,
        key: impl Fn(&T) -> K,
    ) -> Self {
        let limit = limit as usize;
        let next_cursor = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|last| Cursor::encode(&key(last)))
        } else {
            None
        };
        Self {
            items: rows,
            next_cursor,
        }
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            next_cursor: self.next_cursor,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::id::Id;

    #[test]
    fn round_trips_typed_keys() {
        let key = (Id::from_raw(99), 1_700_000_000_000_i64);
        let cursor = Cursor::encode(&key);
        assert!(!cursor.contains(['+', '/', '=']));
        assert_eq!(Cursor::decode::<(Id, i64)>(&cursor).unwrap(), key);
    }

    #[test]
    fn rejects_garbage_and_wrong_shapes() {
        assert!(Cursor::decode::<Id>("%%%").is_err());
        assert!(Cursor::decode::<Id>(&Cursor::encode(&"not a number")).is_err());
        assert!(Cursor::decode::<Id>(&"a".repeat(600)).is_err());
    }

    #[test]
    fn limit_is_clamped() {
        let req = |limit| PageRequest {
            cursor: None,
            limit,
        };
        assert_eq!(req(None).limit(), DEFAULT_LIMIT);
        assert_eq!(req(Some(0)).limit(), 1);
        assert_eq!(req(Some(10_000)).limit(), MAX_LIMIT);
        assert_eq!(req(Some(5)).fetch_limit(), 6);
    }

    #[test]
    fn overfetch_sets_cursor_only_when_more_rows_exist() {
        let page = Page::from_overfetch(vec![5, 4, 3], 2, |v| *v);
        assert_eq!(page.items, vec![5, 4]);
        assert_eq!(
            Cursor::decode::<i32>(page.next_cursor.as_deref().unwrap()).unwrap(),
            4
        );

        let last = Page::from_overfetch(vec![2, 1], 2, |v| *v);
        assert_eq!(last.items, vec![2, 1]);
        assert!(last.next_cursor.is_none());
    }

    proptest! {
        #[test]
        fn paging_visits_every_row_once(len in 0usize..200, limit in 1u32..30) {
            let rows: Vec<i64> = (0..len as i64).rev().collect();
            let mut seen = Vec::new();
            let mut after: Option<i64> = None;
            loop {
                let fetched: Vec<i64> = rows
                    .iter()
                    .copied()
                    .filter(|v| after.is_none_or(|a| *v < a))
                    .take(limit as usize + 1)
                    .collect();
                let page = Page::from_overfetch(fetched, limit, |v| *v);
                seen.extend(page.items.iter().copied());
                match page.next_cursor {
                    Some(c) => after = Some(Cursor::decode(&c).unwrap()),
                    None => break,
                }
            }
            prop_assert_eq!(seen, rows);
        }
    }
}
