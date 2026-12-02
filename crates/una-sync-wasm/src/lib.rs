//! The sync core for a browser worker (docs/stage5-spike.md): `SyncStore`,
//! which a Web Worker opens on OPFS and the page talks to by messages. Its
//! methods take and answer JSON strings, which the page parses where it
//! needs to: a string crosses into WebAssembly as one copy, where a JS
//! object would cross field by field.
//!
//! On anything but wasm32 this crate is empty.
#![cfg(target_arch = "wasm32")]
// wasm-bindgen's generated glue is `unsafe` by nature; nothing written here is.
#![allow(unsafe_code)]

use std::collections::BTreeMap;

use una_sync_core::{Config, NewWrite, Outcome, SyncCore};
use wasm_bindgen::prelude::*;

#[cfg(feature = "sqlite")]
type Backend = una_sync_sqlite::SqliteStore;
#[cfg(not(feature = "sqlite"))]
type Backend = una_sync_core::MemoryStore;

fn js(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

/// Installs the `opfs-sahpool` VFS as SQLite's default: its files are OPFS
/// sync access handles, which need a dedicated worker but no
/// cross-origin isolation. A second install in the same worker reuses it.
///
/// The pool lives in `directory` under the origin's OPFS root, or in the
/// VFS's own `.opfs-sahpool` without one. The app gives each account a
/// directory of its own (docs/web-offline.md, "One store per account"), so
/// one account's worker never opens another's files, and wiping an
/// account's store is removing its directory.
#[cfg(feature = "sqlite")]
async fn install(directory: Option<&str>) -> Result<(), JsError> {
    use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfgBuilder, install};
    let mut config = OpfsSAHPoolCfgBuilder::new();
    if let Some(directory) = directory {
        config = config.directory(directory);
    }
    install::<sqlite_wasm_rs::WasmOsCallback>(&config.build(), true)
        .await
        .map(|_| ())
        .map_err(|e| JsError::new(&format!("opfs: {e:?}")))
}

/// Whether `directory` is a name the app gives a pool: one OPFS directory
/// at the root, of letters, digits, `.`, `-` and `_`, not `.` or `..`.
fn plain_directory(directory: &str) -> bool {
    !directory.is_empty()
        && directory.len() <= 128
        && directory != "."
        && directory != ".."
        && directory
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

#[wasm_bindgen]
pub struct SyncStore {
    core: SyncCore<Backend>,
}

#[wasm_bindgen]
impl SyncStore {
    /// Opens `name` for `owner`, the profile the session acts as; another owner finds it wiped. With
    /// `directory`, the pool's files are in that OPFS directory (one per account, in the app). With
    /// `max_list`, each list keeps at most that many entries (the app keeps 60); without, all of them.
    pub async fn open(
        name: String,
        owner: String,
        directory: Option<String>,
        max_list: Option<u32>,
    ) -> Result<SyncStore, JsError> {
        let mut config = Config::default();
        if let Some(max) = max_list {
            config.max_list = max as usize;
        }
        if let Some(directory) = &directory
            && !plain_directory(directory)
        {
            return Err(JsError::new(&format!(
                "{directory:?} is not a directory a store is kept in"
            )));
        }
        #[cfg(feature = "sqlite")]
        let store = {
            install(directory.as_deref()).await?;
            una_sync_sqlite::SqliteStore::open(&name).map_err(js)?
        };
        #[cfg(not(feature = "sqlite"))]
        let store = {
            let _ = (name, directory);
            una_sync_core::MemoryStore::new()
        };
        Ok(SyncStore {
            core: SyncCore::open(store, &owner, config).map_err(js)?,
        })
    }

    /// The cursor of the last answer applied: what a socket that opens again says in its `hello`.
    pub fn cursor(&mut self) -> Result<Option<String>, JsError> {
        self.core.cursor().map_err(js)
    }

    /// `POST /sync`'s body.
    pub fn request(&mut self) -> Result<String, JsError> {
        self.core.request_json().map_err(js)
    }

    /// The socket's `hello`.
    pub fn hello(&mut self) -> Result<String, JsError> {
        self.core.hello().map_err(js)
    }

    /// Applies `POST /sync`'s answer; answers what changed (`Applied`).
    pub fn apply(&mut self, answer: &str) -> Result<String, JsError> {
        let applied = self.core.apply(answer).map_err(js)?;
        serde_json::to_string(&applied).map_err(js)
    }

    /// Applies a socket frame; undefined for a hint.
    #[wasm_bindgen(js_name = applyFrame)]
    pub fn apply_frame(&mut self, frame: &str) -> Result<Option<String>, JsError> {
        match self.core.apply_frame(frame).map_err(js)? {
            Some(applied) => serde_json::to_string(&applied).map(Some).map_err(js),
            None => Ok(None),
        }
    }

    /// `POST /sync`'s body from `cursor` rather than the one kept: the worker catching up in rounds.
    #[wasm_bindgen(js_name = requestFrom)]
    pub fn request_from(&mut self, cursor: Option<String>) -> Result<String, JsError> {
        let request = self.core.request_from(cursor).map_err(js)?;
        serde_json::to_string(&request).map_err(js)
    }

    /// Applies `POST /sync`'s answer knowing the heads the server was told (`told`, a JSON object by list), and
    /// keeps its cursor only with `write_cursor`; answers what changed (`Applied`, with the answer's cursor).
    #[wasm_bindgen(js_name = applyWith)]
    pub fn apply_with(
        &mut self,
        answer: &str,
        told: &str,
        write_cursor: bool,
    ) -> Result<String, JsError> {
        let told: BTreeMap<String, String> = serde_json::from_str(told).map_err(js)?;
        let applied = self
            .core
            .apply_with(answer, &told, write_cursor)
            .map_err(js)?;
        serde_json::to_string(&applied).map_err(js)
    }

    /// Applies a socket frame as `applyWith` applies an answer; undefined for a hint.
    #[wasm_bindgen(js_name = applyFrameWith)]
    pub fn apply_frame_with(
        &mut self,
        frame: &str,
        told: &str,
        write_cursor: bool,
    ) -> Result<Option<String>, JsError> {
        let told: BTreeMap<String, String> = serde_json::from_str(told).map_err(js)?;
        match self
            .core
            .apply_frame_with(frame, &told, write_cursor)
            .map_err(js)?
        {
            Some(applied) => serde_json::to_string(&applied).map(Some).map_err(js),
            None => Ok(None),
        }
    }

    /// Keeps the cursor everything before is applied up to.
    #[wasm_bindgen(js_name = setCursor)]
    pub fn set_cursor(&mut self, cursor: Option<String>) -> Result<(), JsError> {
        self.core.set_cursor(cursor.as_deref()).map_err(js)
    }

    /// Keeps a document whole (`me`, `navigation`, `page:/`, …: the core's `Config::docs`).
    #[wasm_bindgen(js_name = putDoc)]
    pub fn put_doc(&mut self, name: &str, json: &str) -> Result<(), JsError> {
        self.core.put_doc(name, json).map_err(js)
    }

    /// A document as kept.
    pub fn doc(&mut self, name: &str) -> Result<Option<String>, JsError> {
        self.core.doc(name).map_err(js)
    }

    /// The badges as kept, a JSON object.
    pub fn badges(&mut self) -> Result<String, JsError> {
        self.core.badges().map_err(js)
    }

    /// Trims the lists and forgets what none shows; answers how many entities went.
    pub fn prune(&mut self) -> Result<u32, JsError> {
        Ok(self.core.prune().map_err(js)? as u32)
    }

    /// Keeps a page the API answered (`[{type, id, version, data}]`), on `list` if given.
    pub fn keep(
        &mut self,
        list: Option<String>,
        entities: &str,
        fresh: bool,
    ) -> Result<u32, JsError> {
        let n = self
            .core
            .keep(list.as_deref(), entities, fresh)
            .map_err(js)?;
        Ok(n as u32)
    }

    /// Keeps a view a page read (`page`, `messages`, `connections`: the core's `Config::views`) at the top of its
    /// type's list; `version` is the one the answer carried, or `""`.
    #[wasm_bindgen(js_name = keepView)]
    pub fn keep_view(
        &mut self,
        kind: &str,
        id: &str,
        version: &str,
        data: &str,
    ) -> Result<(), JsError> {
        self.core.keep_view(kind, id, version, data).map_err(js)
    }

    /// A kept view as `{"version", "data"}`, or nothing.
    pub fn view(&mut self, kind: &str, id: &str) -> Result<Option<String>, JsError> {
        self.core.view(kind, id).map_err(js)
    }

    pub fn release(&mut self, kind: &str, id: &str) -> Result<(), JsError> {
        self.core.release(kind, id).map_err(js)
    }

    pub fn stale(&mut self, kind: &str, id: &str) -> Result<(), JsError> {
        self.core.stale(kind, id).map_err(js)
    }

    pub fn entity(&mut self, kind: &str, id: &str) -> Result<Option<String>, JsError> {
        self.core.entity(kind, id).map_err(js)
    }

    /// A list's entities, newest first, as a JSON array.
    pub fn list(&mut self, name: &str, limit: u32) -> Result<String, JsError> {
        self.core.list(name, limit as usize).map_err(js)
    }

    /// Queues a write (`{method, path, body?, slot?, key, meta?}`); answers it as kept.
    pub fn enqueue(&mut self, write: &str, now: f64) -> Result<String, JsError> {
        let write: NewWrite = serde_json::from_str(write).map_err(js)?;
        let kept = self.core.enqueue(write, now as i64).map_err(js)?;
        serde_json::to_string(&kept).map_err(js)
    }

    /// Queues a write and, with `session`, takes the next to send in the same transaction: `{kept, next}`, `next`
    /// null while none may go.
    #[wasm_bindgen(js_name = enqueueThenNext)]
    pub fn enqueue_then_next(
        &mut self,
        write: &str,
        now: f64,
        session: Option<String>,
    ) -> Result<String, JsError> {
        let write: NewWrite = serde_json::from_str(write).map_err(js)?;
        let (kept, next) = self
            .core
            .enqueue_then_next(write, now as i64, session.as_deref())
            .map_err(js)?;
        Ok(format!(
            r#"{{"kept":{},"next":{}}}"#,
            serde_json::to_string(&kept).map_err(js)?,
            serde_json::to_string(&next).map_err(js)?
        ))
    }

    /// The next write to send as `session` (whose keys: the account and profile), now out; undefined while none
    /// may go.
    #[wasm_bindgen(js_name = nextWrite)]
    pub fn next_write(&mut self, now: f64, session: &str) -> Result<Option<String>, JsError> {
        match self.core.next_write(now as i64, session).map_err(js)? {
            Some(w) => serde_json::to_string(&w).map(Some).map_err(js),
            None => Ok(None),
        }
    }

    /// How a send went, and the next write to send in `session`, in one transaction: `{settled, next}`.
    #[wasm_bindgen(js_name = settleThenNext)]
    pub fn settle_then_next(
        &mut self,
        seq: f64,
        outcome: &str,
        now: f64,
        session: &str,
    ) -> Result<String, JsError> {
        let outcome: Outcome = serde_json::from_str(outcome).map_err(js)?;
        let (settled, next) = self
            .core
            .settle_then_next(seq as i64, outcome, now as i64, session)
            .map_err(js)?;
        Ok(format!(
            r#"{{"settled":{},"next":{}}}"#,
            serde_json::to_string(&settled).map_err(js)?,
            serde_json::to_string(&next).map_err(js)?
        ))
    }

    /// When the next write may go, if it waits for time alone.
    #[wasm_bindgen(js_name = nextDue)]
    pub fn next_due(&mut self) -> Result<Option<f64>, JsError> {
        Ok(self.core.next_due().map_err(js)?.map(|t| t as f64))
    }

    /// How a send went (`{status, retry_after?, code?}`); answers what became of it.
    pub fn settle(&mut self, seq: f64, outcome: &str, now: f64) -> Result<String, JsError> {
        let outcome: Outcome = serde_json::from_str(outcome).map_err(js)?;
        let settled = self
            .core
            .settle(seq as i64, outcome, now as i64)
            .map_err(js)?;
        serde_json::to_string(&settled).map_err(js)
    }

    #[wasm_bindgen(js_name = signedIn)]
    pub fn signed_in(&mut self, now: f64) -> Result<(), JsError> {
        self.core.signed_in(now as i64).map_err(js)
    }

    pub fn online(&mut self, now: f64) -> Result<(), JsError> {
        self.core.online(now as i64).map_err(js)
    }

    /// The outbox, to show.
    pub fn writes(&mut self) -> Result<String, JsError> {
        let writes = self.core.writes().map_err(js)?;
        serde_json::to_string(&writes).map_err(js)
    }

    /// Takes a write out of the outbox; false for the one being sent.
    pub fn dismiss(&mut self, seq: f64) -> Result<bool, JsError> {
        self.core.dismiss(seq as i64).map_err(js)
    }

    /// Sends an unsure or expired write again, as the person asked; false for one in another state.
    pub fn resend(&mut self, seq: f64, now: f64) -> Result<bool, JsError> {
        self.core.resend(seq as i64, now as i64).map_err(js)
    }

    #[wasm_bindgen(js_name = signOut)]
    pub fn sign_out(&mut self) -> Result<(), JsError> {
        self.core.sign_out().map_err(js)
    }

    /// The store underneath, as JSON: `{store: "sqlite", sqlite, synchronous, journal_mode}`, or
    /// `{store: "memory"}` for the core alone. Written by hand: `json!` would bring serde_json's `Value`
    /// into the build, about 4.5 KB gzipped.
    pub fn info(&mut self) -> Result<String, JsError> {
        #[cfg(feature = "sqlite")]
        {
            let s = self.core.store().settings().map_err(js)?;
            Ok(format!(
                r#"{{"store":"sqlite","sqlite":{},"synchronous":{},"journal_mode":{}}}"#,
                serde_json::to_string(&s.sqlite).map_err(js)?,
                s.synchronous,
                serde_json::to_string(&s.journal_mode).map_err(js)?,
            ))
        }
        #[cfg(not(feature = "sqlite"))]
        Ok(r#"{"store":"memory"}"#.to_owned())
    }
}
