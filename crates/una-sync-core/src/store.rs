//! Where the core keeps what it holds: a trait with two implementations,
//! [`MemoryStore`](crate::MemoryStore) and, with the `sqlite` feature,
//! [`SqliteStore`](crate::SqliteStore), which runs natively (Tauri, Swift,
//! Kotlin) and in a browser worker on OPFS.
//!
//! Four tables, as NEO's store has (docs/sync-design.md, section 3):
//! `entities` (by type and id, with the version and the JSON they came as),
//! `list_entries` (each list's entities in order, newest first), `outbox`
//! (writes waiting) and `meta` (the owner, the cursor, the badges).

use serde::Serialize;

use crate::Result;
use crate::protocol::Held;

/// An entity as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub kind: String,
    pub id: String,
    pub version: String,
    /// The entity's JSON as the API answered it.
    pub data: String,
    /// When it was last kept or changed, by the core's own counter: holds are the most recent first.
    pub seen: i64,
}

/// Where a write is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteState {
    /// Waiting to be sent, at `next_at` or after.
    Pending,
    /// Handed to the host to send, by a core before 5.3 (it keeps the write out in memory now). A restart finds
    /// it here and sends it again with the same key.
    InFlight,
    /// The session ended (401): it waits for someone to sign in, as do the writes after it.
    WaitingSignIn,
    /// The server refused it: kept to show, with why, until dismissed. Never sent again.
    Refused,
    /// It may have run, and its key no longer protects a resend (another session, or past the day the server
    /// keeps it): kept to show until the person sends it again ([`crate::SyncCore::resend`]) or dismisses it.
    Unsure,
    /// Not sent within a week: kept to show as not sent, until sent again or dismissed.
    Expired,
    /// What it was about (an item, a conversation, a profile) is gone for the viewer: a tombstone came for it before
    /// it was sent. Kept to show where it was made, with Discard; never sent.
    Void,
}

impl WriteState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InFlight => "in_flight",
            Self::WaitingSignIn => "waiting_sign_in",
            Self::Refused => "refused",
            Self::Unsure => "unsure",
            Self::Expired => "expired",
            Self::Void => "void",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "in_flight" => Self::InFlight,
            "waiting_sign_in" => Self::WaitingSignIn,
            "refused" => Self::Refused,
            "unsure" => Self::Unsure,
            "expired" => Self::Expired,
            "void" => Self::Void,
            _ => Self::Pending,
        }
    }
}

/// A write in the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Write {
    /// What it is about, read from its path ([`crate::about`]): the item, conversation or profile whose tombstone
    /// makes it void. Not kept apart: the path says it.
    #[serde(skip_deserializing)]
    pub about: Option<String>,
    /// Its place in the queue; writes go out in this order.
    pub seq: i64,
    /// The `Idempotency-Key` it is sent with, every time.
    pub key: String,
    pub method: String,
    /// Under `/api/v1`, as `send` takes it.
    pub path: String,
    /// JSON, when it has a body.
    pub body: Option<String>,
    /// Writes to one slot (an item's reaction) replace each other while none of them has been sent.
    pub slot: Option<String>,
    /// What the host keeps to draw the write while it waits (JSON); the core never reads it.
    pub meta: Option<String>,
    pub state: WriteState,
    pub attempts: u32,
    /// Not sent before this (milliseconds since the epoch, the host's clock).
    pub next_at: i64,
    pub created_at: i64,
    /// The last answer's status (0: nothing answered) and problem `code`; none while a try has no answer.
    pub status: Option<u16>,
    pub code: Option<String>,
    /// The session (as the host names it) it was last tried in, and when it was first tried in that one: where and
    /// until when its key protects a resend.
    pub session: Option<String>,
    pub tried_at: Option<i64>,
}

/// What the core asks of a store. Every call between [`Store::begin`] and
/// [`Store::commit`] is one transaction.
pub trait Store {
    fn begin(&mut self) -> Result<()>;
    fn commit(&mut self) -> Result<()>;
    fn rollback(&mut self) -> Result<()>;

    fn get_meta(&mut self, key: &str) -> Result<Option<String>>;
    fn set_meta(&mut self, key: &str, value: Option<&str>) -> Result<()>;

    fn get_entity(&mut self, kind: &str, id: &str) -> Result<Option<Stored>>;
    /// The version kept of an entity, if it is kept.
    fn version_of(&mut self, kind: &str, id: &str) -> Result<Option<String>>;
    fn put_entity(&mut self, entity: &Stored) -> Result<()>;
    /// Deletes an entity and takes it out of every list.
    fn delete_entity(&mut self, kind: &str, id: &str) -> Result<()>;
    /// Entities of `kinds`, the most recently seen first, at most `limit`.
    fn holds(&mut self, kinds: &[String], limit: usize) -> Result<Vec<Held>>;
    /// The highest `seen` kept, where the core's counter goes on from.
    fn max_seen(&mut self) -> Result<i64>;

    /// A list's entities, newest first.
    fn list(&mut self, list: &str, limit: usize) -> Result<Vec<Stored>>;
    /// A list's newest entry's id.
    fn list_head(&mut self, list: &str) -> Result<Option<String>>;
    /// Puts an entity at the top of a list (or moves it there).
    fn list_push_top(&mut self, list: &str, kind: &str, id: &str) -> Result<()>;
    /// Puts an entity at the bottom of a list (an older page).
    fn list_push_bottom(&mut self, list: &str, kind: &str, id: &str) -> Result<()>;
    fn list_clear(&mut self, list: &str) -> Result<()>;
    fn list_len(&mut self, list: &str) -> Result<usize>;
    /// Keeps a list's `keep` newest entries and takes the rest out of it; the entities stay.
    fn list_trim(&mut self, list: &str, keep: usize) -> Result<()>;
    /// Deletes every entity no list shows; answers how many.
    fn delete_unlisted(&mut self) -> Result<usize>;

    /// The outbox, in order.
    fn writes(&mut self) -> Result<Vec<Write>>;
    /// Inserts a write when its `seq` is 0 and answers its new `seq`; otherwise updates it.
    fn put_write(&mut self, write: &Write) -> Result<i64>;
    fn delete_write(&mut self, seq: i64) -> Result<()>;

    /// Forgets everything: who it belongs to changed, or they signed out.
    fn wipe(&mut self) -> Result<()>;
}
