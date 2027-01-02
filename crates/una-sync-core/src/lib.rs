//! A client's sync core: the stage 5 spike (docs/stage5-spike.md).
//!
//! One implementation of what every una-rs client keeps in step with the
//! server (docs/sync-design.md, sections 2 to 4): the stream's cursor, the
//! entities and lists it holds with their versions, tombstones, and an
//! outbox of writes sent with an `Idempotency-Key`. The same code runs in a
//! browser worker (WebAssembly, SQLite on OPFS), natively in Tauri, and in
//! Swift and Kotlin through UniFFI.
//!
//! It does no I/O and reads no clock: the host sends `POST /sync` or the
//! socket's `hello` with what [`SyncCore::request`] makes, hands back what
//! the server answered to [`SyncCore::apply`], sends the writes
//! [`SyncCore::next_write`] gives it and says how each went
//! ([`SyncCore::settle`]), and passes the time in milliseconds wherever it
//! matters. Keys for writes come from the host's random source too.
//!
//! Not part of the server: nothing in `bin/una` depends on it. The SQLite
//! store and the hosts (WebAssembly, UniFFI) are the crates beside it,
//! `una-sync-sqlite`, `una-sync-wasm` and `una-sync-ffi`
//! (docs/web-offline.md, "The crates").

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
mod memory;
mod outbox;
pub mod protocol;
mod store;

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

pub use memory::MemoryStore;
pub use outbox::{KEY_KEPT, MAX_WRITE, NewWrite, Outcome, Settled, is_unkeyed};
use protocol::{Change, Frame, Hello, ListUpdate, PROTOCOL, SyncAnswer, SyncRequest};
pub use store::{Store, Stored, Write, WriteState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The store failed.
    Store(String),
    /// What the host passed, or the server answered, isn't the JSON expected.
    Json(String),
    /// The store was made by another schema version.
    Schema(i64),
    /// A write that is never queued: sign-ins and the routes `send` sends without a key.
    Unkeyed(String),
    /// No write by that `seq`.
    NoWrite(i64),
    /// A write the outbox doesn't take: too large, or a key the server would refuse.
    Write(String),
    /// A document the host may not keep: a name it doesn't keep, or more than [`MAX_DOC`] bytes.
    Doc(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => write!(f, "store: {e}"),
            Self::Json(e) => write!(f, "json: {e}"),
            Self::Schema(v) => write!(f, "the store has schema version {v}"),
            Self::Unkeyed(p) => write!(f, "{p} is never queued"),
            Self::NoWrite(s) => write!(f, "no write {s}"),
            Self::Write(e) => write!(f, "write: {e}"),
            Self::Doc(d) => write!(f, "document {d}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The largest document a host keeps whole ([`SyncCore::put_doc`]), in bytes.
pub const MAX_DOC: usize = 1 << 20;

/// The types a host holds: every type the server's change stream declares (`x-una-sync-types` in its OpenAPI
/// document) but `notification`, which comes only on the viewer's own list. `tests::held_are_the_servers_sync_types`
/// reads the document and fails when the two differ, so a type the server adds is held here, and nowhere else: the
/// hosts take this list ([`Config::default`]).
pub const HELD: &[&str] = &[
    "activity",
    "conversation",
    "page",
    "messages",
    "connections",
    "saved_views",
    "threads",
    "thread_message",
];

/// The views a host keeps (docs/web-offline.md, "Pages from the store"), each on a list of its own
/// ([`view_list`]), the most recently kept first, and how many of each: an item's, a profile's or a group's page,
/// a conversation's newest messages, a profile's connections.
pub const VIEWS: &[(&str, usize)] = &[("page", 20), ("messages", 20), ("connections", 20)];

/// The largest view kept ([`SyncCore::keep_view`]), in bytes: a page with a feed of twenty activities is about a
/// tenth of it.
pub const MAX_VIEW: usize = 512 * 1024;

/// The list a view's type is kept on.
pub fn view_list(kind: &str) -> String {
    format!("view:{kind}")
}

/// What a write is about, from its path under `/api/v1`: the item of `/content/{id}/...`, the conversation of
/// `/conversations/{id}/...`, the profile of `/profiles/{id}/...`. A tombstone for it makes the write void
/// ([`WriteState::Void`]).
pub fn about(path: &str) -> Option<String> {
    let mut parts = path.trim_start_matches('/').split('/');
    let base = parts.next()?;
    let id = parts.next()?;
    let digits = !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit());
    (matches!(base, "content" | "conversations" | "profiles") && digits && parts.next().is_some())
        .then(|| id.to_owned())
}

/// What a host holds and keeps.
#[derive(Debug, Clone)]
pub struct Config {
    /// The types told to the server as held: it answers their changes and tombstones.
    pub held: Vec<String>,
    /// Types the server sends from lists the viewer owns, by the list they go on (`notification` on
    /// `notifications`; `conversation` on `inbox`, as the stream sends the viewer's conversations, held or not).
    pub owned: Vec<(String, String)>,
    /// The lists whose heads are sent (`home`).
    pub heads: Vec<String>,
    /// The documents a host keeps whole, by name, each at most [`MAX_DOC`] bytes: what it draws a page from when
    /// it can't ask (docs/web-offline.md, "Opening offline"). A fixed set, so what is kept is bounded.
    pub docs: Vec<String>,
    /// The most entries a list keeps: the newest; the older go, and [`SyncCore::prune`] forgets the entities no
    /// list shows. No bound by default: each host says its own (the web app keeps 60, `una-sync-wasm`).
    pub max_list: usize,
    /// The views kept ([`SyncCore::keep_view`]), by type, and how many of each: [`VIEWS`].
    pub views: Vec<(String, usize)>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            held: HELD.iter().map(|t| (*t).to_owned()).collect(),
            owned: vec![
                ("notification".into(), "notifications".into()),
                ("conversation".into(), "inbox".into()),
            ],
            heads: vec!["home".into()],
            docs: [
                "me",
                "navigation",
                "branding",
                "languages",
                "catalog",
                "page:/",
                "saved",
            ]
            .map(String::from)
            .to_vec(),
            max_list: usize::MAX,
            views: VIEWS.iter().map(|(t, n)| ((*t).to_owned(), *n)).collect(),
        }
    }
}

/// Ids are time-ordered strings of digits, as the API sends them: a longer one is newer.
fn newer(a: &str, b: &str) -> bool {
    a.len() > b.len() || (a.len() == b.len() && a > b)
}

/// An entity's type and id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Key {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

/// What one answer changed, for the host to show.
#[derive(Debug, Default, Serialize)]
pub struct Applied {
    /// Held entities that are different now (read them with [`SyncCore::entity`]).
    pub changed: Vec<Key>,
    /// Entities the viewer may no longer see: deleted here, and out of every list.
    pub gone: Vec<Key>,
    /// By list, the ids put at its top, and whether it started over (`gap`).
    pub lists: BTreeMap<String, ListApplied>,
    pub badges: BTreeMap<String, i64>,
    /// Sync again at once.
    pub more: bool,
    /// The answer's cursor: where a host that applied it without keeping the cursor goes on from.
    pub cursor: Option<String>,
    /// The cursor was another profile's or too old: lists the stream feeds were cleared; read them again.
    pub reset: bool,
    /// Writes made void by a tombstone, by `seq`: what they were about is gone ([`WriteState::Void`]).
    pub void: Vec<i64>,
}

#[derive(Debug, Default, Serialize)]
pub struct ListApplied {
    pub added: Vec<String>,
    pub gap: bool,
}

const OWNER: &str = "owner";
const CURSOR: &str = "cursor";
const BADGES: &str = "badges";
/// A kept document's meta key: `doc:<name>`.
const DOC: &str = "doc:";

/// The core over a store. One per profile: [`SyncCore::open`] with another
/// owner wipes what the store held.
pub struct SyncCore<S: Store> {
    store: S,
    config: Config,
    /// The counter `seen` is stamped from.
    tick: i64,
    /// The write handed to the host to send, until it says how that went: kept here, not in the store.
    in_flight: Option<i64>,
}

impl<S: Store> SyncCore<S> {
    /// Opens the store for `owner` (the profile the session acts as). What
    /// another owner left is wiped first, outbox and all: none of it is
    /// theirs. A write left in flight by a host that stopped goes back to
    /// waiting, to be sent again with its key.
    pub fn open(mut store: S, owner: &str, config: Config) -> Result<Self> {
        store.begin()?;
        let run = (|| {
            if store.get_meta(OWNER)?.as_deref() != Some(owner) {
                store.wipe()?;
                store.set_meta(OWNER, Some(owner))?;
            }
            for mut w in store.writes()? {
                if w.state == WriteState::InFlight {
                    w.state = WriteState::Pending;
                    store.put_write(&w)?;
                }
            }
            store.max_seen()
        })();
        let tick = finish(&mut store, run)?;
        Ok(Self {
            store,
            config,
            tick,
            in_flight: None,
        })
    }

    pub fn store(&mut self) -> &mut S {
        &mut self.store
    }

    /// The store back, to open again (another owner, a restart).
    pub fn into_store(self) -> S {
        self.store
    }

    pub fn cursor(&mut self) -> Result<Option<String>> {
        self.store.get_meta(CURSOR)
    }

    /// Runs `f` in one transaction: all of it is kept, or none (and the write it took out, if any, isn't out).
    fn tx<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R>) -> Result<R> {
        let out = self.in_flight;
        self.store.begin()?;
        let run = f(self);
        let done = finish(&mut self.store, run);
        if done.is_err() {
            self.in_flight = out;
        }
        done
    }

    fn next_tick(&mut self) -> i64 {
        self.tick += 1;
        self.tick
    }

    // ---------- What the host loaded ----------

    /// Keeps entities the API answered (a feed's page: `[{type, id, version, data}]`), and with `list`, puts them
    /// on it: at its top when `fresh` (its first page, which starts it over), else at its bottom (an older page).
    pub fn keep(&mut self, list: Option<&str>, entities: &str, fresh: bool) -> Result<usize> {
        let entities: Vec<Change> = serde_json::from_str(entities)?;
        self.tx(|core| {
            if let (Some(list), true) = (list, fresh) {
                core.store.list_clear(list)?;
            }
            for e in &entities {
                let (Some(version), Some(data)) = (&e.version, &e.data) else {
                    continue;
                };
                let seen = core.next_tick();
                core.store.put_entity(&Stored {
                    kind: e.kind.clone(),
                    id: e.id.clone(),
                    version: version.clone(),
                    data: data.get().to_owned(),
                    seen,
                })?;
                if let Some(list) = list {
                    core.store.list_push_bottom(list, &e.kind, &e.id)?;
                }
            }
            if let Some(list) = list {
                core.store.list_trim(list, core.config.max_list)?;
            }
            Ok(entities.len())
        })
    }

    /// Keeps a document whole as `name` (one of [`Config::docs`]), replacing what was kept: the JSON as given,
    /// at most [`MAX_DOC`] bytes. Wiped with everything else for another owner or a sign-out.
    pub fn put_doc(&mut self, name: &str, json: &str) -> Result<()> {
        if !self.config.docs.iter().any(|d| d == name) {
            return Err(Error::Doc(format!("{name:?} is not one this host keeps")));
        }
        if json.len() > MAX_DOC {
            return Err(Error::Doc(format!(
                "{name:?} is {} bytes, over {MAX_DOC}",
                json.len()
            )));
        }
        let _: &serde_json::value::RawValue = serde_json::from_str(json)?;
        let key = format!("{DOC}{name}");
        self.tx(|core| core.store.set_meta(&key, Some(json)))
    }

    /// A document as kept, if it is.
    pub fn doc(&mut self, name: &str) -> Result<Option<String>> {
        if !self.config.docs.iter().any(|d| d == name) {
            return Ok(None);
        }
        self.store.get_meta(&format!("{DOC}{name}"))
    }

    /// Keeps a view a page read from the API (an item's page, a conversation's newest messages, a profile's
    /// connections: [`Config::views`]) at the top of its type's list, the oldest past its bound let go. `version`
    /// is the one the answer carried, or `""` when it carried none: the stream then sends it whole the next time it
    /// is held, with its version. At most [`MAX_VIEW`] bytes.
    pub fn keep_view(&mut self, kind: &str, id: &str, version: &str, data: &str) -> Result<()> {
        let Some(bound) = self
            .config
            .views
            .iter()
            .find(|(t, _)| t == kind)
            .map(|(_, n)| *n)
        else {
            return Err(Error::Doc(format!(
                "{kind:?} is not a view this host keeps"
            )));
        };
        if data.len() > MAX_VIEW {
            return Err(Error::Doc(format!(
                "a {kind} of {} bytes, over {MAX_VIEW}",
                data.len()
            )));
        }
        let _: &serde_json::value::RawValue = serde_json::from_str(data)?;
        let list = view_list(kind);
        self.tx(|core| {
            let seen = core.next_tick();
            core.store.put_entity(&Stored {
                kind: kind.to_owned(),
                id: id.to_owned(),
                version: version.to_owned(),
                data: data.to_owned(),
                seen,
            })?;
            core.store.list_push_top(&list, kind, id)?;
            // Past the bound: off the list, and forgotten unless another list shows it.
            let dropped: Vec<Stored> = core
                .store
                .list(&list, usize::MAX)?
                .into_iter()
                .skip(bound)
                .collect();
            core.store.list_trim(&list, bound)?;
            for e in dropped {
                core.store.delete_entity(&e.kind, &e.id)?;
            }
            Ok(())
        })
    }

    /// A kept view as `{"version": ..., "data": ...}`, written without parsing; none when it isn't kept.
    pub fn view(&mut self, kind: &str, id: &str) -> Result<Option<String>> {
        if !self.config.views.iter().any(|(t, _)| t == kind) {
            return Ok(None);
        }
        let Some(e) = self.store.get_entity(kind, id)? else {
            return Ok(None);
        };
        Ok(Some(format!(
            "{{\"version\":{},\"data\":{}}}",
            serde_json::to_string(&e.version)?,
            e.data
        )))
    }

    /// The badges the last answers left, as JSON (`{}` before any).
    pub fn badges(&mut self) -> Result<String> {
        Ok(self
            .store
            .get_meta(BADGES)?
            .unwrap_or_else(|| "{}".to_owned()))
    }

    /// Sets the cursor kept: after a host applied answers without keeping theirs ([`SyncCore::apply_with`]),
    /// the one everything before is applied up to.
    pub fn set_cursor(&mut self, cursor: Option<&str>) -> Result<()> {
        self.tx(|core| core.store.set_meta(CURSOR, cursor))
    }

    /// Trims every list the stream feeds to [`Config::max_list`] and forgets the entities no list shows: once a
    /// session, so the store stays the size of what its lists show. Answers how many entities went.
    pub fn prune(&mut self) -> Result<usize> {
        self.tx(|core| {
            let lists: Vec<String> = core
                .config
                .heads
                .iter()
                .cloned()
                .chain(core.config.owned.iter().map(|(_, list)| list.clone()))
                .collect();
            for list in lists {
                core.store.list_trim(&list, core.config.max_list)?;
            }
            for (kind, bound) in core.config.views.clone() {
                core.store.list_trim(&view_list(&kind), bound)?;
            }
            core.store.delete_unlisted()
        })
    }

    /// Lets go of an entity no list and no page shows.
    pub fn release(&mut self, kind: &str, id: &str) -> Result<()> {
        self.tx(|core| core.store.delete_entity(kind, id))
    }

    /// Marks a held entity stale (a write to it was refused): the next round sends it as the server has it.
    pub fn stale(&mut self, kind: &str, id: &str) -> Result<()> {
        self.tx(|core| {
            if let Some(mut e) = core.store.get_entity(kind, id)? {
                e.version = String::new();
                core.store.put_entity(&e)?;
            }
            Ok(())
        })
    }

    /// An entity's JSON as kept.
    pub fn entity(&mut self, kind: &str, id: &str) -> Result<Option<String>> {
        Ok(self.store.get_entity(kind, id)?.map(|e| e.data))
    }

    /// A list's entities as JSON, newest first: `[{"type", "id", "version", "data"}]`, written without parsing.
    pub fn list(&mut self, list: &str, limit: usize) -> Result<String> {
        let rows = self.store.list(list, limit)?;
        let mut out = String::with_capacity(rows.iter().map(|r| r.data.len() + 64).sum());
        out.push('[');
        for (i, r) in rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"type\":");
            out.push_str(&serde_json::to_string(&r.kind)?);
            out.push_str(",\"id\":");
            out.push_str(&serde_json::to_string(&r.id)?);
            out.push_str(",\"version\":");
            out.push_str(&serde_json::to_string(&r.version)?);
            out.push_str(",\"data\":");
            out.push_str(&r.data);
            out.push('}');
        }
        out.push(']');
        Ok(out)
    }

    // ---------- The stream ----------

    /// `POST /sync`'s body: the cursor, what is held (the most recent 2,000) and each list's head.
    pub fn request(&mut self) -> Result<SyncRequest> {
        let cursor = self.store.get_meta(CURSOR)?;
        self.request_from(cursor)
    }

    /// [`SyncCore::request`] from `cursor` rather than the one kept: a host catching up in rounds whose cursors
    /// it doesn't keep yet.
    pub fn request_from(&mut self, cursor: Option<String>) -> Result<SyncRequest> {
        let holds = self.store.holds(&self.config.held, protocol::MAX_HOLDS)?;
        let mut heads = BTreeMap::new();
        for list in self.config.heads.clone() {
            if let Some(head) = self.store.list_head(&list)? {
                heads.insert(list, head);
            }
        }
        Ok(SyncRequest {
            cursor,
            holds,
            heads,
        })
    }

    pub fn request_json(&mut self) -> Result<String> {
        Ok(serde_json::to_string(&self.request()?)?)
    }

    /// The socket's `hello`, with the same as [`SyncCore::request`].
    pub fn hello(&mut self) -> Result<String> {
        let request = self.request()?;
        Ok(serde_json::to_string(&Hello {
            kind: "hello",
            protocol: PROTOCOL,
            request: &request,
        })?)
    }

    /// Applies `POST /sync`'s answer: changes, tombstones, list entries, badges and the cursor in one
    /// transaction, so the cursor kept never runs ahead of what is kept.
    pub fn apply(&mut self, answer: &str) -> Result<Applied> {
        self.apply_with(answer, &BTreeMap::new(), true)
    }

    /// [`SyncCore::apply`], knowing the heads the server was told (`told`, by list), and keeping the answer's
    /// cursor only with `write_cursor`.
    ///
    /// A list's new entries are those above the head the server was told. When that head is newer than the
    /// list's kept one, what lies between was never sent: the list starts over from these entries, as on a
    /// `gap`, so a kept list never has a hole in it. A host that applies answers without their cursor (it
    /// catches up in rounds, or another stream ran meanwhile) keeps one with [`SyncCore::set_cursor`] once
    /// everything before it is applied.
    pub fn apply_with(
        &mut self,
        answer: &str,
        told: &BTreeMap<String, String>,
        write_cursor: bool,
    ) -> Result<Applied> {
        let answer: SyncAnswer = serde_json::from_str(answer)?;
        self.tx(|core| core.apply_answer(answer, told, write_cursor))
    }

    /// Applies a socket frame: a `sync` frame's answer, or `None` for a hint, which is the host's.
    pub fn apply_frame(&mut self, frame: &str) -> Result<Option<Applied>> {
        self.apply_frame_with(frame, &BTreeMap::new(), true)
    }

    /// [`SyncCore::apply_frame`] as [`SyncCore::apply_with`] applies an answer.
    pub fn apply_frame_with(
        &mut self,
        frame: &str,
        told: &BTreeMap<String, String>,
        write_cursor: bool,
    ) -> Result<Option<Applied>> {
        let frame: Frame = serde_json::from_str(frame)?;
        match (frame.kind.as_deref(), frame.data) {
            (Some("sync"), Some(data)) => {
                let answer: SyncAnswer = serde_json::from_str(data.get())?;
                Ok(Some(self.tx(|core| {
                    core.apply_answer(answer, told, write_cursor)
                })?))
            }
            _ => Ok(None),
        }
    }

    fn apply_answer(
        &mut self,
        answer: SyncAnswer,
        told: &BTreeMap<String, String>,
        write_cursor: bool,
    ) -> Result<Applied> {
        let mut applied = Applied {
            more: answer.more,
            reset: answer.reset,
            cursor: answer.cursor.clone(),
            ..Applied::default()
        };
        if answer.reset {
            self.clear_fed_lists()?;
        }
        for change in answer.changes {
            self.apply_change(change, &mut applied)?;
        }
        self.apply_lists(answer.lists, told, &mut applied)?;
        if !answer.badges.is_empty() {
            self.apply_badges(answer.badges, &mut applied)?;
        }
        if let (Some(cursor), true) = (answer.cursor, write_cursor) {
            self.store.set_meta(CURSOR, Some(&cursor))?;
        }
        Ok(applied)
    }

    fn clear_fed_lists(&mut self) -> Result<()> {
        // The cursor was another profile's or too old: lists the stream feeds read again from their top.
        // Held entities stay: the holds sent with the next round check them.
        for list in self.config.heads.clone() {
            self.store.list_clear(&list)?;
        }
        for (_, list) in self.config.owned.clone() {
            self.store.list_clear(&list)?;
        }
        Ok(())
    }

    fn apply_change(&mut self, change: Change, applied: &mut Applied) -> Result<()> {
        if change.gone {
            return self.apply_gone(change, applied);
        }
        let (Some(version), Some(data)) = (change.version, change.data) else {
            return Ok(());
        };
        let kept = self.store.version_of(&change.kind, &change.id)?;
        // Repeats come (a snapshot with many transactions in flight is kept as its oldest): dropped by version.
        if kept.as_deref() == Some(version.as_str()) {
            return Ok(());
        }
        let owned = self
            .config
            .owned
            .iter()
            .find(|(kind, _)| *kind == change.kind)
            .map(|(_, list)| list.clone());
        if kept.is_none() && owned.is_none() {
            // Not held any more (released while the round ran): nothing to keep.
            return Ok(());
        }
        let seen = self.next_tick();
        self.store.put_entity(&Stored {
            kind: change.kind.clone(),
            id: change.id.clone(),
            version,
            data: data.get().to_owned(),
            seen,
        })?;
        if let (Some(list), None) = (owned, &kept) {
            self.store.list_push_top(&list, &change.kind, &change.id)?;
            self.store.list_trim(&list, self.config.max_list)?;
            applied
                .lists
                .entry(list)
                .or_default()
                .added
                .push(change.id.clone());
        }
        applied.changed.push(Key {
            kind: change.kind,
            id: change.id,
        });
        Ok(())
    }

    fn apply_gone(&mut self, change: Change, applied: &mut Applied) -> Result<()> {
        // The viewer may no longer see it: whatever else is kept of the same thing goes with it (a
        // conversation's newest messages, a profile's connections with its page), and a write about it that
        // hasn't gone out is void.
        for kind in self.config.held.clone() {
            if kind != change.kind && self.store.version_of(&kind, &change.id)?.is_some() {
                self.store.delete_entity(&kind, &change.id)?;
                applied.gone.push(Key {
                    kind,
                    id: change.id.clone(),
                });
            }
        }
        self.store.delete_entity(&change.kind, &change.id)?;
        applied.void.extend(self.void_about(&change.id)?);
        applied.gone.push(Key {
            kind: change.kind,
            id: change.id,
        });
        Ok(())
    }

    fn apply_lists(
        &mut self,
        lists: BTreeMap<String, ListUpdate>,
        told: &BTreeMap<String, String>,
        applied: &mut Applied,
    ) -> Result<()> {
        for (name, update) in lists {
            let entry = applied.lists.entry(name.clone()).or_default();
            // Told a head above the kept one: the entries between were never sent, and the list starts over.
            let behind = match (told.get(&name), self.store.list_head(&name)?) {
                (Some(told), Some(kept)) => newer(told, &kept),
                _ => false,
            };
            if update.gap || (behind && !update.entries.is_empty()) {
                // More arrived than fit: the list starts over from these.
                self.store.list_clear(&name)?;
                entry.gap = true;
            }
            // Newest first: put on top from the oldest.
            for e in update.entries.into_iter().rev() {
                let (Some(version), Some(data)) = (e.version, e.data) else {
                    continue;
                };
                let seen = self.next_tick();
                self.store.put_entity(&Stored {
                    kind: e.kind.clone(),
                    id: e.id.clone(),
                    version,
                    data: data.get().to_owned(),
                    seen,
                })?;
                self.store.list_push_top(&name, &e.kind, &e.id)?;
                entry.added.push(e.id);
            }
            entry.added.reverse();
            self.store.list_trim(&name, self.config.max_list)?;
        }
        Ok(())
    }

    fn apply_badges(&mut self, given: BTreeMap<String, i64>, applied: &mut Applied) -> Result<()> {
        let mut badges: BTreeMap<String, i64> = match self.store.get_meta(BADGES)? {
            Some(b) => serde_json::from_str(&b)?,
            None => BTreeMap::new(),
        };
        badges.extend(given);
        self.store
            .set_meta(BADGES, Some(&serde_json::to_string(&badges)?))?;
        applied.badges = badges;
        Ok(())
    }

    /// Forgets everything: the viewer signed out. The next [`SyncCore::open`] starts afresh.
    pub fn sign_out(&mut self) -> Result<()> {
        self.tx(|core| core.store.wipe())?;
        self.in_flight = None;
        Ok(())
    }
}

/// Commits when `run` succeeded, rolls back when it didn't.
fn finish<S: Store, R>(store: &mut S, run: Result<R>) -> Result<R> {
    match run {
        Ok(r) => {
            store.commit()?;
            Ok(r)
        }
        Err(e) => {
            store.rollback()?;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests;
