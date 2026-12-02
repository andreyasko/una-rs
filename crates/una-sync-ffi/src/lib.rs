//! The sync core for Swift and Kotlin (UniFFI), and the native library a
//! Tauri app links (docs/stage5-spike.md). The same calls as the browser
//! worker's `SyncStore`, over a SQLite file in the app's sandbox. UniFFI
//! objects are shared across threads, so the core sits behind a mutex here,
//! not in the core.
// UniFFI's scaffolding is `unsafe extern "C"` by nature; nothing written here is.
#![allow(unsafe_code)]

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
#[derive(uniffi::Record)]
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

    /// `POST /sync`'s body, as JSON.
    pub fn request(&self) -> R<String> {
        self.core()?.request_json().map_err(failed)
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

    /// The next write to send as `session` (the host's name for whose keys it sends with: the account and the
    /// profile, the same in every session of theirs, a new sign-in included), now out.
    pub fn next_write(&self, now_ms: i64, session: String) -> R<Option<PendingWrite>> {
        let w = self.core()?.next_write(now_ms, &session).map_err(failed)?;
        Ok(w.map(pending))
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
}

fn serde_json_string(value: &impl serde::Serialize) -> R<String> {
    serde_json::to_string(value).map_err(failed)
}
