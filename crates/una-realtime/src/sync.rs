//! The change stream: what changed for a viewer since they last looked,
//! read with `POST /sync` or kept open on the WebSocket
//! (`docs/sync-design.md`, slice 2).
//!
//! Two kinds of things change:
//!
//! - **Entities the client holds**, such as activities it shows. The client
//!   sends each one's type, id and `version`, and gets back the ones that
//!   look different now, and a tombstone (`gone`) for each it may no longer
//!   see: deleted, hidden, blocked, or in a group gone private. A version
//!   is a digest of the entity as this viewer sees it, so the viewer's own
//!   reaction and the counts are covered too.
//! - **Lists the viewer owns**, read since a cursor: new and changed
//!   notifications, new home entries. The cursor is opaque; send back the
//!   one from the previous answer. Without one, the answer starts the
//!   cursor and carries no list changes: take it before loading lists, so
//!   nothing lands between the load and the first sync.
//!
//! Modules answer for their own entities and lists by installing a
//! [`SyncSource`] in [`SyncSources`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, RwLock};

use axum::extract::State;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use una_core::{Error, FieldError, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Problem, Query};
use utoipa::{IntoParams, ToSchema};

/// Held entities one request may send.
pub const MAX_HOLDS: usize = 2_000;
/// Changes a list part sends at most before asking for another round.
pub const LIST_LIMIT: usize = 200;

/// An entity the client holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub struct Held {
    /// `activity`, …
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Id,
    /// The `version` it came with.
    pub version: String,
}

/// What the client holds. Strict: a field this server doesn't know is
/// refused with `422 invalid_body`, so check the server's version before
/// sending a field added after 0.5.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncRequest {
    /// The cursor from the previous answer; absent the first time.
    pub cursor: Option<String>,
    /// What the client shows, up to 2,000 entities.
    #[serde(default)]
    pub holds: Vec<Held>,
    /// For each list the client shows, the newest entry it has: `home`
    /// takes an activity id. Lists left out aren't checked.
    #[serde(default)]
    pub heads: BTreeMap<String, Id>,
}

/// An entity that changed, or a tombstone for one the viewer may no longer see.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Change {
    /// `activity`, `notification`, …
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Id,
    /// Send it back in `holds`. Absent on tombstones.
    pub version: Option<String>,
    /// The entity as its own endpoint answers it (an `activity` is shaped
    /// like `getActivity`'s answer). Absent on tombstones.
    #[schema(value_type = Option<Object>)]
    pub data: Option<Value>,
    /// The viewer may no longer see it: drop it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

impl Change {
    pub fn changed(kind: &str, id: Id, version: String, data: Value) -> Self {
        Self {
            kind: kind.to_owned(),
            id,
            version: Some(version),
            data: Some(data),
            gone: false,
        }
    }

    pub fn gone(kind: &str, id: Id) -> Self {
        Self {
            kind: kind.to_owned(),
            id,
            version: None,
            data: None,
            gone: true,
        }
    }
}

/// New entries at the top of a list the client shows.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct ListUpdate {
    /// Newer than the head sent, newest first, each with its `version`.
    pub entries: Vec<Change>,
    /// More arrived than fit: reload the list from the top.
    pub gap: bool,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct SyncResponse {
    /// Send it with the next sync.
    pub cursor: String,
    pub changes: Vec<Change>,
    /// By list name, for the heads sent: `home`.
    pub lists: BTreeMap<String, ListUpdate>,
    /// Counts to show on badges: `notifications` (unread).
    pub badges: BTreeMap<String, i64>,
    /// More changes are waiting: sync again at once.
    pub more: bool,
    /// The cursor was for another profile, or too old: reload lists.
    pub reset: bool,
}

/// What a source is asked for in one round.
pub struct SyncCtx<'a> {
    pub state: &'a AppState,
    pub viewer: &'a Viewer,
    /// The acting profile.
    pub profile: Id,
    /// Held entities of this source's types.
    pub held: Vec<&'a Held>,
    /// Whether to read lists this round. Rounds started by an item changing
    /// only re-check what's held.
    pub lists: bool,
    /// This source's part of the cursor; `None` starts it.
    pub cursor: Option<&'a Value>,
    pub heads: &'a BTreeMap<String, Id>,
}

/// One source's answer.
#[derive(Default)]
pub struct Part {
    pub changes: Vec<Change>,
    pub lists: Vec<(String, ListUpdate)>,
    pub badges: Vec<(String, i64)>,
    /// This source's part of the next cursor; `None` keeps the old one.
    pub cursor: Option<Value>,
    pub more: bool,
    /// For each held entity still shown, the items whose changes concern it,
    /// so an open connection re-checks it when one changes (`una_items`).
    pub watch: Vec<(Held, Vec<Id>)>,
}

/// One viewer's held entities in a batch ([`SyncSource::held_many`]).
pub struct HeldAsk<'a> {
    pub viewer: &'a Viewer,
    /// The acting profile.
    pub profile: Id,
    /// Held entities of this source's types.
    pub held: Vec<&'a Held>,
}

pub trait SyncSource: Send + Sync + 'static {
    /// Names this source's part of cursors. Never rename it.
    fn name(&self) -> &'static str;
    /// The held entity types it answers for.
    fn types(&self) -> &'static [&'static str];
    /// Every entity type its changes carry: the held ones, and those it
    /// sends only as part of a list.
    fn sends(&self) -> &'static [&'static str] {
        self.types()
    }
    fn sync<'a>(&'a self, ctx: SyncCtx<'a>) -> BoxFuture<'a, Result<Part>>;

    /// What changed in the entities many viewers hold, for rounds started
    /// by items changing: one [`Part`] per ask, in order, with changes and
    /// watches only. Each server batches the connections due at once, so a
    /// source that answers the batch in a few queries (rather than a few
    /// per viewer) makes fan-out cost the same however many hold an item.
    /// The default asks [`SyncSource::sync`] once per viewer.
    fn held_many<'a>(
        &'a self,
        state: &'a AppState,
        asks: &'a [HeldAsk<'a>],
    ) -> BoxFuture<'a, Result<Vec<Part>>> {
        Box::pin(async move {
            let heads = BTreeMap::new();
            let mut parts = Vec::with_capacity(asks.len());
            for ask in asks {
                parts.push(
                    self.sync(SyncCtx {
                        state,
                        viewer: ask.viewer,
                        profile: ask.profile,
                        held: ask.held.clone(),
                        lists: false,
                        cursor: None,
                        heads: &heads,
                    })
                    .await?,
                );
            }
            Ok(parts)
        })
    }
}

/// The installed sources.
#[derive(Default)]
pub struct SyncSources(RwLock<Vec<Arc<dyn SyncSource>>>);

impl SyncSources {
    pub fn install(&self, source: Arc<dyn SyncSource>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(source);
    }

    fn all(&self) -> Vec<Arc<dyn SyncSource>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Every entity type the installed sources send.
    pub fn sends(&self) -> Vec<&'static str> {
        self.all().iter().flat_map(|s| s.sends()).copied().collect()
    }
}

/// A version for an entity: a digest of how the viewer sees it.
pub fn version_of(value: &Value) -> String {
    let digest = Sha256::digest(value.to_string().as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CursorState {
    /// The profile it belongs to.
    p: Option<Id>,
    /// Each source's part.
    #[serde(default)]
    s: BTreeMap<String, Value>,
}

/// Sync cursors carry each source's part, so they're longer than page cursors.
pub const MAX_CURSOR: usize = 4_096;

fn decode(cursor: &str) -> Result<CursorState> {
    let invalid = || Error::invalid("cursor", "invalid_cursor", "The cursor is malformed.");
    if cursor.len() > MAX_CURSOR {
        return Err(invalid());
    }
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| invalid())?;
    serde_json::from_slice(&bytes).map_err(|_| invalid())
}

/// One round: what changed for `viewer` given `request`. The answer's
/// `watch` lists what open connections should listen for.
pub(crate) async fn round(
    state: &AppState,
    viewer: &Viewer,
    request: &SyncRequest,
    lists: bool,
) -> Result<(SyncResponse, Vec<(Held, Vec<Id>)>)> {
    let profile = viewer.require_profile()?;
    if request.holds.len() > MAX_HOLDS {
        return Err(Error::Invalid(vec![FieldError::new(
            "holds",
            "too_many",
            format!("At most {MAX_HOLDS} entities."),
        )]));
    }
    let given: Option<CursorState> = request.cursor.as_deref().map(decode).transpose()?;
    let reset = given.as_ref().is_some_and(|c| c.p != Some(profile));
    let previous = given.filter(|c| c.p == Some(profile));

    let sources = state.ext::<SyncSources>().all();
    let mut by_type: HashMap<&str, Vec<&Held>> = HashMap::new();
    let mut seen = HashSet::new();
    for held in &request.holds {
        if seen.insert((&held.kind, held.id)) {
            by_type.entry(held.kind.as_str()).or_default().push(held);
        }
    }
    let rounds = sources.iter().map(|source| {
        let held = source
            .types()
            .iter()
            .flat_map(|t| by_type.get(t).cloned().unwrap_or_default())
            .collect();
        source.sync(SyncCtx {
            state,
            viewer,
            profile,
            held,
            lists,
            cursor: previous.as_ref().and_then(|c| c.s.get(source.name())),
            heads: &request.heads,
        })
    });
    let parts = futures::future::try_join_all(rounds).await?;

    let mut response = SyncResponse {
        reset,
        ..SyncResponse::default()
    };
    let mut next = CursorState {
        p: Some(profile),
        s: previous.map(|c| c.s).unwrap_or_default(),
    };
    let mut watch = Vec::new();
    for (source, part) in sources.iter().zip(parts) {
        response.changes.extend(part.changes);
        response.lists.extend(part.lists);
        response.badges.extend(part.badges);
        response.more |= part.more;
        if let Some(cursor) = part.cursor {
            next.s.insert(source.name().to_owned(), cursor);
        }
        watch.extend(part.watch);
    }
    response.cursor = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&next).unwrap_or_default());
    Ok((response, watch))
}

/// What changed in what each viewer holds, a batch at a time: each source
/// answers for every viewer at once. Per viewer, in order: the changes and
/// what to watch.
pub(crate) type Answer = (Vec<Change>, Vec<(Held, Vec<Id>)>);

pub(crate) async fn held_many(
    state: &AppState,
    asks: &[(Viewer, Vec<Held>)],
) -> Result<Vec<Answer>> {
    let sources = state.ext::<SyncSources>().all();
    let mut out: Vec<Answer> = asks.iter().map(|_| Default::default()).collect();
    for source in sources {
        let types = source.types();
        let mut which = Vec::new();
        let mut sub = Vec::new();
        for (i, (viewer, holds)) in asks.iter().enumerate() {
            let held: Vec<&Held> = holds
                .iter()
                .filter(|h| types.contains(&h.kind.as_str()))
                .collect();
            let Some(profile) = viewer.profile_id else {
                continue;
            };
            if held.is_empty() {
                continue;
            }
            which.push(i);
            sub.push(HeldAsk {
                viewer,
                profile,
                held,
            });
        }
        if sub.is_empty() {
            continue;
        }
        let parts = source.held_many(state, &sub).await?;
        for (i, part) in which.into_iter().zip(parts) {
            out[i].0.extend(part.changes);
            out[i].1.extend(part.watch);
        }
    }
    Ok(out)
}

/// What changed for the acting profile since `cursor`: held entities that
/// look different or are gone, new list entries and badge counts. Changes
/// arrive on the WebSocket too, once it has said `hello`.
#[utoipa::path(
    post, path = "/sync", tag = "realtime", operation_id = "sync", request_body = SyncRequest,
    responses(
        (status = 200, body = SyncResponse),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn sync(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<SyncRequest>,
) -> ApiResult<Json<SyncResponse>> {
    let (response, _) = round(&state, &viewer, &request, true).await?;
    Ok(Json(response))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PollQuery {
    /// The cursor from the previous answer; absent the first time.
    pub cursor: Option<String>,
}

/// What changed for the acting profile since `cursor`, for a client that
/// polls and keeps nothing: badge counts and new notifications, no held
/// entities or lists. Clients that keep things use `POST /sync`.
#[utoipa::path(
    get, path = "/sync", tag = "realtime", operation_id = "pollSync", params(PollQuery),
    responses(
        (status = 200, body = SyncResponse),
        (status = 401, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn poll(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<PollQuery>,
) -> ApiResult<Json<SyncResponse>> {
    let request = SyncRequest {
        cursor: query.cursor,
        holds: Vec::new(),
        heads: BTreeMap::new(),
    };
    let (response, _) = round(&state, &viewer, &request, true).await?;
    Ok(Json(response))
}
