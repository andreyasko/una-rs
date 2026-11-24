//! The wire: `POST /sync`'s body and answer and the socket's `hello` and `sync`
//! frames (docs/sync-design.md, sections 2 and 4), as `una_realtime::sync`
//! defines them. Ids are the API's strings; an entity's `data` is kept as the
//! JSON it came as, never parsed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// Held entities one request may send (`una_realtime::sync::MAX_HOLDS`).
pub const MAX_HOLDS: usize = 2_000;
/// The socket protocol this core speaks (`hello`'s `protocol`).
pub const PROTOCOL: u32 = 1;

/// An entity the client holds: what it shows, at the version it came with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub version: String,
}

/// `POST /sync`'s body. The server refuses fields it doesn't know, so this
/// sends exactly these three.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncRequest {
    pub cursor: Option<String>,
    pub holds: Vec<Held>,
    pub heads: BTreeMap<String, String>,
}

/// The socket's first message: a `SyncRequest` with its type and protocol.
#[derive(Debug, Serialize)]
pub struct Hello<'a> {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub protocol: u32,
    #[serde(flatten)]
    pub request: &'a SyncRequest,
}

/// An entity as it is now, or a tombstone (`gone`).
#[derive(Debug, Deserialize)]
pub struct Change {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub data: Option<Box<RawValue>>,
    #[serde(default)]
    pub gone: bool,
}

/// New entries at the top of a list, newest first.
#[derive(Debug, Default, Deserialize)]
pub struct ListUpdate {
    #[serde(default)]
    pub entries: Vec<Change>,
    #[serde(default)]
    pub gap: bool,
}

/// `POST /sync`'s answer, and a `sync` frame's `data`.
#[derive(Debug, Default, Deserialize)]
pub struct SyncAnswer {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub lists: BTreeMap<String, ListUpdate>,
    #[serde(default)]
    pub badges: BTreeMap<String, i64>,
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub reset: bool,
}

/// A frame the socket read: `sync` with an answer, or a hint the host handles.
#[derive(Debug, Deserialize)]
pub struct Frame {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    /// Read as a [`SyncAnswer`] only when `kind` is `sync`: a hint's data is its own.
    #[serde(default)]
    pub data: Option<Box<RawValue>>,
}
