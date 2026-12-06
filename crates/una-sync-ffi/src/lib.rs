//! The sync core for Swift and Kotlin (UniFFI), and the native library a
//! Tauri app links (docs/stage5-spike.md). Full parity with the browser
//! worker's `SyncStore` (`crates/una-sync-wasm`) and desktop host
//! (`crates/una-sync-host`), over a SQLite file in the app's sandbox. UniFFI
//! objects are shared across threads, so the core sits behind a mutex here,
//! not in the core.
// UniFFI's scaffolding is `unsafe extern "C"` by nature; nothing written here is.
#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use una_sync_core::{Config, NewWrite, Outcome, SyncCore};
use una_sync_sqlite::SqliteStore;

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
pub enum SyncError {
    Failed { message: String },
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for SyncError {}

fn failed(e: impl std::fmt::Display) -> SyncError {
    SyncError::Failed {
        message: e.to_string(),
    }
}

type R<T> = Result<T, SyncError>;

/// A write as Swift and Kotlin see it (the host makes the key: `UUID()`, `UUID.randomUUID()`).
#[derive(Debug, uniffi::Record)]
pub struct PendingWrite {
    pub seq: i64,
    pub key: String,
    pub method: String,
    pub path: String,
    pub body: Option<String>,
    /// What the host kept to draw it while it waits.
    pub meta: Option<String>,
    pub state: String,
    pub attempts: u32,
    /// What it is about (the item, conversation or profile its path names): a tombstone for it makes it `void`.
    pub about: Option<String>,
}

fn pending(w: una_sync_core::Write) -> PendingWrite {
    PendingWrite {
        seq: w.seq,
        key: w.key,
        method: w.method,
        path: w.path,
        body: w.body,
        meta: w.meta,
        state: w.state.as_str().to_owned(),
        attempts: w.attempts,
        about: w.about,
    }
}

#[derive(uniffi::Object)]
pub struct SyncStore {
    core: Mutex<SyncCore<SqliteStore>>,
}

impl SyncStore {
    fn core(&self) -> R<MutexGuard<'_, SyncCore<SqliteStore>>> {
        self.core
            .lock()
            .map_err(|_| failed("the store's lock was poisoned"))
    }
}

#[uniffi::export]
impl SyncStore {
    /// Opens the database at `path` for `owner`; another owner finds it wiped.
    #[uniffi::constructor]
    pub fn open(path: String, owner: String) -> R<Arc<Self>> {
        let store = SqliteStore::open(&path).map_err(failed)?;
        let core = SyncCore::open(store, &owner, Config::default()).map_err(failed)?;
        Ok(Arc::new(Self {
            core: Mutex::new(core),
        }))
    }

    /// Opens the database at `path` for `owner` with a custom per-list entry cap (`max_list`).
    #[uniffi::constructor]
    pub fn open_with_max_list(path: String, owner: String, max_list: u32) -> R<Arc<Self>> {
        let store = SqliteStore::open(&path).map_err(failed)?;
        let config = Config {
            max_list: max_list as usize,
            ..Config::default()
        };
        let core = SyncCore::open(store, &owner, config).map_err(failed)?;
        Ok(Arc::new(Self {
            core: Mutex::new(core),
        }))
    }

    /// The cursor of the last applied answer: what a reconnecting socket sends in `hello`.
    pub fn cursor(&self) -> R<Option<String>> {
        self.core()?.cursor().map_err(failed)
    }

    /// Keeps the cursor everything before has been applied up to.
    pub fn set_cursor(&self, cursor: Option<String>) -> R<()> {
        self.core()?.set_cursor(cursor.as_deref()).map_err(failed)
    }

    /// `POST /sync`'s body, as JSON.
    pub fn request(&self) -> R<String> {
        self.core()?.request_json().map_err(failed)
    }

    /// `POST /sync`'s body starting from `cursor` rather than the stored cursor (for multi-round catch-up).
    pub fn request_from(&self, cursor: Option<String>) -> R<String> {
        let req = self.core()?.request_from(cursor).map_err(failed)?;
        serde_json_string(&req)
    }

    /// The socket's `hello`, as JSON.
    pub fn hello(&self) -> R<String> {
        self.core()?.hello().map_err(failed)
    }

    /// Applies `POST /sync`'s answer; answers what changed, as JSON.
    pub fn apply(&self, answer: String) -> R<String> {
        let applied = self.core()?.apply(&answer).map_err(failed)?;
        serde_json_string(&applied)
    }

    /// Applies a WebSocket frame; returns `None` for a hint frame.
    pub fn apply_frame(&self, frame: String) -> R<Option<String>> {
        match self.core()?.apply_frame(&frame).map_err(failed)? {
            Some(applied) => serde_json_string(&applied).map(Some),
            None => Ok(None),
        }
    }

    /// Applies `POST /sync`'s answer knowing the list heads sent (`told_json`), writing the cursor only when `write_cursor` is true.
    pub fn apply_with(&self, answer: String, told_json: String, write_cursor: bool) -> R<String> {
        let told: BTreeMap<String, String> = serde_json::from_str(&told_json).map_err(failed)?;
        let applied = self
            .core()?
            .apply_with(&answer, &told, write_cursor)
            .map_err(failed)?;
        serde_json_string(&applied)
    }

    /// Applies a WebSocket frame as `apply_with` applies an answer; returns `None` for a hint frame.
    pub fn apply_frame_with(
        &self,
        frame: String,
        told_json: String,
        write_cursor: bool,
    ) -> R<Option<String>> {
        let told: BTreeMap<String, String> = serde_json::from_str(&told_json).map_err(failed)?;
        match self
            .core()?
            .apply_frame_with(&frame, &told, write_cursor)
            .map_err(failed)?
        {
            Some(applied) => serde_json_string(&applied).map(Some),
            None => Ok(None),
        }
    }

    /// Stores a whole JSON document (`me`, `navigation`, `client_config`, `page:/`, ...).
    pub fn put_doc(&self, name: String, json: String) -> R<()> {
        self.core()?.put_doc(&name, &json).map_err(failed)
    }

    /// Reads a stored JSON document by name, or `None`.
    pub fn doc(&self, name: String) -> R<Option<String>> {
        self.core()?.doc(&name).map_err(failed)
    }

    /// Returns stored badge counts as a JSON object.
    pub fn badges(&self) -> R<String> {
        self.core()?.badges().map_err(failed)
    }

    /// Trims lists to `max_list` and removes unreferenced entities; returns how many were removed.
    pub fn prune(&self) -> R<u32> {
        Ok(self.core()?.prune().map_err(failed)? as u32)
    }

    pub fn keep(&self, list: Option<String>, entities: String, fresh: bool) -> R<u32> {
        let n = self
            .core()?
            .keep(list.as_deref(), &entities, fresh)
            .map_err(failed)?;
        Ok(n as u32)
    }

    /// Keeps a view a screen read (`page`, `messages`, `connections`) at the top of its type's list; `version` is
    /// the one the answer carried, or empty.
    pub fn keep_view(&self, kind: String, id: String, version: String, data: String) -> R<()> {
        self.core()?
            .keep_view(&kind, &id, &version, &data)
            .map_err(failed)
    }

    /// A kept view as `{"version", "data"}` JSON, or none.
    pub fn view(&self, kind: String, id: String) -> R<Option<String>> {
        self.core()?.view(&kind, &id).map_err(failed)
    }

    /// Stops holding an entity in the store.
    pub fn release(&self, kind: String, id: String) -> R<()> {
        self.core()?.release(&kind, &id).map_err(failed)
    }

    /// Marks an entity stale so the next sync refreshes it.
    pub fn stale(&self, kind: String, id: String) -> R<()> {
        self.core()?.stale(&kind, &id).map_err(failed)
    }

    pub fn entity(&self, kind: String, id: String) -> R<Option<String>> {
        self.core()?.entity(&kind, &id).map_err(failed)
    }

    pub fn list(&self, name: String, limit: u32) -> R<String> {
        self.core()?.list(&name, limit as usize).map_err(failed)
    }

    /// Queues a write; answers its `seq`. A key already queued answers that write's. Its fields as arguments, as
    /// Swift and Kotlin call it, rather than a record they'd build for one call.
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue(
        &self,
        method: String,
        path: String,
        body: Option<String>,
        slot: Option<String>,
        key: String,
        meta: Option<String>,
        now_ms: i64,
    ) -> R<i64> {
        let new = NewWrite {
            method,
            path,
            body,
            slot,
            key,
            meta,
        };
        Ok(self.core()?.enqueue(new, now_ms).map_err(failed)?.seq)
    }

    /// Queues a write JSON (`{method, path, body?, slot?, key, meta?}`) and takes the next write to send in one transaction: `{"kept":...,"next":...}`.
    pub fn enqueue_then_next(
        &self,
        write_json: String,
        now_ms: i64,
        session: Option<String>,
    ) -> R<String> {
        let write: NewWrite = serde_json::from_str(&write_json).map_err(failed)?;
        let (kept, next) = self
            .core()?
            .enqueue_then_next(write, now_ms, session.as_deref())
            .map_err(failed)?;
        Ok(format!(
            r#"{{"kept":{},"next":{}}}"#,
            serde_json_string(&kept)?,
            serde_json_string(&next)?
        ))
    }

    /// The next write to send as `session` (the host's name for whose keys it sends with: the account and the
    /// profile, the same in every session of theirs, a new sign-in included), now out.
    pub fn next_write(&self, now_ms: i64, session: String) -> R<Option<PendingWrite>> {
        let w = self.core()?.next_write(now_ms, &session).map_err(failed)?;
        Ok(w.map(pending))
    }

    /// Settles `seq` with `outcome_json` (`{status, retry_after?, code?}`) and returns the next write to send in one transaction: `{"settled":...,"next":...}`.
    pub fn settle_then_next(
        &self,
        seq: i64,
        outcome_json: String,
        now_ms: i64,
        session: String,
    ) -> R<String> {
        let outcome: Outcome = serde_json::from_str(&outcome_json).map_err(failed)?;
        let (settled, next) = self
            .core()?
            .settle_then_next(seq, outcome, now_ms, &session)
            .map_err(failed)?;
        Ok(format!(
            r#"{{"settled":{},"next":{}}}"#,
            serde_json_string(&settled)?,
            serde_json_string(&next)?
        ))
    }

    /// Timestamp (ms) when the next queued write becomes eligible to send, if waiting on backoff.
    pub fn next_due(&self) -> R<Option<i64>> {
        self.core()?.next_due().map_err(failed)
    }

    /// The outbox as it is, to show.
    pub fn writes(&self) -> R<Vec<PendingWrite>> {
        Ok(self
            .core()?
            .writes()
            .map_err(failed)?
            .into_iter()
            .map(pending)
            .collect())
    }

    /// Takes a write out of the outbox; false for the one being sent.
    pub fn dismiss(&self, seq: i64) -> R<bool> {
        self.core()?.dismiss(seq).map_err(failed)
    }

    /// Sends an unsure or expired write again, as the person asked.
    pub fn resend(&self, seq: i64, now_ms: i64) -> R<bool> {
        self.core()?.resend(seq, now_ms).map_err(failed)
    }

    /// How a send went; answers what became of it, as JSON.
    pub fn settle(
        &self,
        seq: i64,
        status: u16,
        retry_after: Option<u32>,
        code: Option<String>,
        now_ms: i64,
    ) -> R<String> {
        let outcome = Outcome {
            status,
            retry_after,
            code,
        };
        let settled = self.core()?.settle(seq, outcome, now_ms).map_err(failed)?;
        serde_json_string(&settled)
    }

    pub fn signed_in(&self, now_ms: i64) -> R<()> {
        self.core()?.signed_in(now_ms).map_err(failed)
    }

    pub fn online(&self, now_ms: i64) -> R<()> {
        self.core()?.online(now_ms).map_err(failed)
    }

    pub fn sign_out(&self) -> R<()> {
        self.core()?.sign_out().map_err(failed)
    }

    /// Returns SQLite engine diagnostics as JSON (`{store, sqlite, synchronous, journal_mode}`).
    pub fn info(&self) -> R<String> {
        let mut core = self.core()?;
        let s = core.store().settings().map_err(failed)?;
        Ok(format!(
            r#"{{"store":"sqlite","sqlite":{},"synchronous":{},"journal_mode":{}}}"#,
            serde_json_string(&s.sqlite)?,
            s.synchronous,
            serde_json_string(&s.journal_mode)?,
        ))
    }
}

fn serde_json_string(value: &impl serde::Serialize) -> R<String> {
    serde_json::to_string(value).map_err(failed)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn ffi_store_covers_full_sync_doc_and_outbox_parity() {
        let path =
            std::env::temp_dir().join(format!("una_sync_ffi_parity_{}.db", std::process::id()));
        let path_str = path.to_string_lossy().into_owned();
        let store = SyncStore::open_with_max_list(path_str.clone(), "owner-1".into(), 20).unwrap();

        // Diagnostics & documents
        let info: serde_json::Value = serde_json::from_str(&store.info().unwrap()).unwrap();
        assert_eq!(info["store"], "sqlite");

        store
            .put_doc("me".into(), r#"{"id":"1","handle":"ana"}"#.into())
            .unwrap();
        assert_eq!(
            store.doc("me".into()).unwrap().as_deref(),
            Some(r#"{"id":"1","handle":"ana"}"#)
        );
        assert_eq!(store.badges().unwrap(), "{}");

        // Cursor, request_from, apply_with, apply_frame
        assert_eq!(store.cursor().unwrap(), None);
        store.set_cursor(Some("c0".into())).unwrap();
        assert_eq!(store.cursor().unwrap().as_deref(), Some("c0"));
        let req_from = store.request_from(Some("c0".into())).unwrap();
        assert!(req_from.contains("\"cursor\":\"c0\""));

        let page = r#"[{"type":"activity","id":"30","version":"a","data":{"id":"30"}},{"type":"activity","id":"20","version":"b","data":{"id":"20"}}]"#;
        assert_eq!(
            store.keep(Some("home".into()), page.into(), true).unwrap(),
            2
        );
        let applied = store
            .apply_with(
                r#"{"cursor":"c1","changes":[{"type":"activity","id":"20","gone":true}],"lists":{"home":{"entries":[{"type":"activity","id":"40","version":"d","data":{"id":"40"}}],"gap":false}}}"#.into(),
                r#"{"home":"30"}"#.into(),
                true,
            )
            .unwrap();
        assert!(applied.contains("\"cursor\":\"c1\""));
        assert_eq!(store.cursor().unwrap().as_deref(), Some("c1"));
        assert!(
            store
                .apply_frame(r#"{"type":"sync.hint"}"#.into())
                .unwrap()
                .is_none()
        );
        store.stale("activity".into(), "30".into()).unwrap();
        store.release("activity".into(), "30".into()).unwrap();
        let _ = store.prune().unwrap();

        // Atomic outbox enqueue_then_next + settle_then_next + next_due
        let now = 1_700_000_000_000_i64;
        let enq: serde_json::Value = serde_json::from_str(
            &store
                .enqueue_then_next(
                    r#"{"method":"POST","path":"/posts","body":"{}","key":"k1"}"#.into(),
                    now,
                    Some("sess-1".into()),
                )
                .unwrap(),
        )
        .unwrap();
        let seq = enq["next"]["seq"].as_i64().unwrap();
        let settled: serde_json::Value = serde_json::from_str(
            &store
                .settle_then_next(seq, r#"{"status":201}"#.into(), now + 10, "sess-1".into())
                .unwrap(),
        )
        .unwrap();
        assert!(settled["next"].is_null());
        assert_eq!(store.next_due().unwrap(), None);

        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
