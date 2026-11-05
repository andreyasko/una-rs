//! Push to signed-in profiles over WebSocket, and the change stream.
//!
//! A module calls [`publish`] inside its transaction; the message travels
//! through Postgres `NOTIFY` when that transaction commits, so every API
//! node gets it, and each node delivers it to its own connections for that
//! profile. Messages are small hints such as "you have a new notification".
//!
//! A connection that says `hello` also gets the change stream ([`sync`]):
//! what changed since its cursor at once, then what changes while it stays
//! open. Hints for its profile start a round over its lists; an item it
//! holds changing (`una_items`, sent by triggers) starts a round over the
//! entities concerned, re-rendered for this viewer.
//!
//! UNA's public Pusher channels let anyone subscribe to anyone's events.
//! Here a connection only ever receives its own profile's messages and the
//! entities it may see.

mod sync;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::header::ORIGIN;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use sqlx::postgres::PgListener;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use una_core::{Id, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiError, ApiResult};
use una_kernel::{AppState, Manifest, Module, Registrar};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub use sync::{
    Change, Held, LIST_LIMIT, ListUpdate, Part, SyncCtx, SyncRequest, SyncResponse, SyncSource,
    SyncSources, version_of,
};

const CHANNEL: &str = "una_realtime";
/// Ids of items that may look different, comma-separated (see the
/// `una_notify_items` trigger function).
const ITEMS_CHANNEL: &str = "una_items";
/// Changes arriving within this long of each other share a round.
const DEBOUNCE: Duration = Duration::from_millis(250);
/// Messages a client may send, such as `hello` with its holds.
const MAX_MESSAGE: usize = 512 * 1024;
/// `NOTIFY` payloads are capped at 8000 bytes.
const MAX_PAYLOAD: usize = 7_900;
const QUEUE: usize = 64;
const PING_EVERY: Duration = Duration::from_secs(30);

pub struct RealtimeModule;

impl Module for RealtimeModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "realtime",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|_state: AppState| async { Ok(Hub::default()) });
        r.extension(|_state: AppState| async { Ok(SyncSources::default()) });
        r.background("realtime.listener", listen);
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(connect))
                .routes(routes!(sync::sync)),
        );
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    profiles: Vec<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<Id>,
    #[serde(rename = "type")]
    kind: String,
    data: Value,
}

/// Sends `{"type": kind, "data": data}` to every connection of `profile`
/// once `conn`'s transaction commits. Oversized messages are dropped.
pub async fn publish(conn: &mut PgConnection, profile: Id, kind: &str, data: Value) -> Result<()> {
    let envelope = Envelope {
        profiles: Vec::new(),
        profile: Some(profile),
        kind: kind.to_owned(),
        data,
    };
    notify(conn, &envelope).await
}

/// Profiles per `NOTIFY` when one message goes to many.
const PROFILES_PER_MESSAGE: usize = 250;

/// Sends the same message to every connection of each of `profiles`, in
/// as few `NOTIFY`s as fit the payload cap. For fan-outs such as feeds.
pub async fn publish_many(
    conn: &mut PgConnection,
    profiles: &[Id],
    kind: &str,
    data: Value,
) -> Result<()> {
    for chunk in profiles.chunks(PROFILES_PER_MESSAGE) {
        let envelope = Envelope {
            profiles: chunk.to_vec(),
            profile: None,
            kind: kind.to_owned(),
            data: data.clone(),
        };
        notify(conn, &envelope).await?;
    }
    Ok(())
}

async fn notify(conn: &mut PgConnection, envelope: &Envelope) -> Result<()> {
    let kind = envelope.kind.as_str();
    let payload = serde_json::to_string(envelope).map_err(anyhow::Error::from)?;
    if payload.len() > MAX_PAYLOAD {
        tracing::warn!(
            kind,
            size = payload.len(),
            "realtime message too large; dropped"
        );
        return Ok(());
    }
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(CHANNEL)
        .bind(payload)
        .execute(conn)
        .await?;
    Ok(())
}

/// What the hub hands a connection.
enum Signal {
    /// A hint for its profile, as a JSON text frame.
    Hint(String),
    /// Items that may look different.
    Items(Vec<Id>),
}

#[derive(Default)]
struct Connections {
    senders: HashMap<u64, mpsc::Sender<Signal>>,
    by_profile: HashMap<Id, HashSet<u64>>,
    /// Who holds something concerning each item.
    by_item: HashMap<Id, HashSet<u64>>,
    watching: HashMap<u64, HashSet<Id>>,
}

/// This node's open connections, by profile and by the items they hold.
#[derive(Default)]
pub struct Hub {
    next: AtomicU64,
    connections: Mutex<Connections>,
}

impl Hub {
    fn join(&self, profile: Id) -> (u64, mpsc::Receiver<Signal>) {
        let (sender, receiver) = mpsc::channel(QUEUE);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut c = self.lock();
        c.senders.insert(id, sender);
        c.by_profile.entry(profile).or_default().insert(id);
        (id, receiver)
    }

    fn leave(&self, profile: Id, id: u64) {
        let mut c = self.lock();
        c.senders.remove(&id);
        if let Some(of_profile) = c.by_profile.get_mut(&profile) {
            of_profile.remove(&id);
            if of_profile.is_empty() {
                c.by_profile.remove(&profile);
            }
        }
        Self::unwatch_all(&mut c, id);
    }

    /// Replaces what connection `id` listens for.
    fn watch(&self, id: u64, items: HashSet<Id>) {
        let mut c = self.lock();
        Self::unwatch_all(&mut c, id);
        for item in &items {
            c.by_item.entry(*item).or_default().insert(id);
        }
        if !items.is_empty() {
            c.watching.insert(id, items);
        }
    }

    fn unwatch_all(c: &mut Connections, id: u64) {
        for item in c.watching.remove(&id).unwrap_or_default() {
            if let Some(holders) = c.by_item.get_mut(&item) {
                holders.remove(&id);
                if holders.is_empty() {
                    c.by_item.remove(&item);
                }
            }
        }
    }

    /// Hands a message to each connection; a full queue means the client
    /// isn't reading, and it misses the message rather than slowing others.
    fn deliver(&self, profile: Id, text: &str) {
        let c = self.lock();
        for id in c.by_profile.get(&profile).into_iter().flatten() {
            if let Some(sender) = c.senders.get(id) {
                let _ = sender.try_send(Signal::Hint(text.to_owned()));
            }
        }
    }

    fn items_changed(&self, items: &[Id]) {
        let c = self.lock();
        let mut by_connection: HashMap<u64, Vec<Id>> = HashMap::new();
        for item in items {
            for id in c.by_item.get(item).into_iter().flatten() {
                by_connection.entry(*id).or_default().push(*item);
            }
        }
        for (id, items) in by_connection {
            if let Some(sender) = c.senders.get(&id) {
                let _ = sender.try_send(Signal::Items(items));
            }
        }
    }

    /// Open connections on this node.
    pub fn connections(&self) -> usize {
        self.lock().senders.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections.lock().unwrap_or_else(|e| e.into_inner())
    }
}

async fn listen(state: AppState, shutdown: CancellationToken) {
    while !shutdown.is_cancelled() {
        if let Err(e) = relay(&state, &shutdown).await {
            tracing::warn!(error = %e, "realtime listener failed; reconnecting");
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
            () = shutdown.cancelled() => {}
        }
    }
}

async fn relay(state: &AppState, shutdown: &CancellationToken) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(&state.db().listener_pool()).await?;
    listener.listen_all([CHANNEL, ITEMS_CHANNEL]).await?;
    let hub = state.ext::<Hub>();
    loop {
        let notification = tokio::select! {
            n = listener.recv() => n?,
            () = shutdown.cancelled() => return Ok(()),
        };
        if notification.channel() == ITEMS_CHANNEL {
            let items: Vec<Id> = notification
                .payload()
                .split(',')
                .filter_map(|id| id.parse::<i64>().ok())
                .map(Id::from_raw)
                .collect();
            hub.items_changed(&items);
            continue;
        }
        match serde_json::from_str::<Envelope>(notification.payload()) {
            Ok(envelope) => {
                let text =
                    serde_json::json!({ "type": envelope.kind, "data": envelope.data }).to_string();
                for profile in envelope.profile.iter().chain(&envelope.profiles) {
                    hub.deliver(*profile, &text);
                }
            }
            Err(e) => tracing::warn!(error = %e, "ignoring a malformed realtime message"),
        }
    }
}

/// Opens a WebSocket that receives the acting profile's messages, as JSON
/// text frames `{"type": ..., "data": ...}`. Reconnect after switching
/// profiles.
///
/// To receive the change stream, send `{"type": "hello", "cursor": ...,
/// "holds": [...], "heads": {...}}` (as `POST /sync` takes them). The answer
/// is a `sync` frame shaped like `POST /sync`'s, and more follow as things
/// change. Then `{"type": "hold", "holds": [...]}` adds entities,
/// `{"type": "release", "holds": [...]}` drops them (versions ignored) and
/// `{"type": "sync"}` asks for a round now, such as when the app returns to
/// the foreground. A refused message is answered with an `error` frame.
#[utoipa::path(
    get, path = "/realtime", tag = "realtime", operation_id = "connectRealtime",
    responses((status = 101, description = "Switched to the WebSocket protocol.")),
)]
async fn connect(
    State(state): State<AppState>,
    viewer: Viewer,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    // Browsers send cookies with cross-site WebSocket handshakes; refuse
    // origins we don't trust so other sites can't read a member's stream.
    if let Some(origin) = headers.get(ORIGIN)
        && !origin
            .to_str()
            .is_ok_and(|o| state.config().http.is_trusted_origin(o))
    {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "origin_not_allowed"));
    }
    viewer.require_profile()?;
    Ok(upgrade
        .max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| session(state, viewer, socket)))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientMessage {
    Hello {
        cursor: Option<String>,
        #[serde(default)]
        holds: Vec<Held>,
        #[serde(default)]
        heads: BTreeMap<String, Id>,
    },
    Hold {
        holds: Vec<Held>,
    },
    Release {
        holds: Vec<Held>,
    },
    Sync,
}

/// A connection's side of the change stream, once it said hello.
#[derive(Default)]
struct Stream {
    cursor: Option<String>,
    holds: HashMap<(String, Id), Held>,
    heads: BTreeMap<String, Id>,
    /// Which held entities each watched item concerns.
    concerns: HashMap<Id, HashSet<(String, Id)>>,
    badges: BTreeMap<String, i64>,
}

/// What the next round covers.
#[derive(Default)]
struct Due {
    at: Option<Instant>,
    lists: bool,
    all_holds: bool,
    items: HashSet<Id>,
}

impl Due {
    fn mark(&mut self) {
        if self.at.is_none() {
            self.at = Some(Instant::now() + DEBOUNCE);
        }
    }
}

async fn session(state: AppState, viewer: Viewer, mut socket: WebSocket) {
    let Some(profile) = viewer.profile_id else {
        return;
    };
    let hub = state.ext::<Hub>();
    let (id, mut signals) = hub.join(profile);
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut stream: Option<Stream> = None;
    let mut due = Due::default();
    let mut rewatch = false;
    loop {
        let wake = due.at;
        let outgoing: Option<String> = tokio::select! {
            signal = signals.recv() => match signal {
                Some(Signal::Hint(text)) => {
                    if stream.is_some() {
                        due.lists = true;
                        due.mark();
                    }
                    Some(text)
                }
                Some(Signal::Items(items)) => {
                    if stream.is_some() {
                        due.items.extend(items);
                        due.mark();
                    }
                    None
                }
                None => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(Message::Text(text))) => {
                    match serde_json::from_str::<ClientMessage>(&text) {
                        Ok(message) => {
                            let s = stream.get_or_insert_with(Stream::default);
                            match message {
                                ClientMessage::Hello { cursor, holds, heads } => {
                                    *s = Stream { cursor, heads, ..Stream::default() };
                                    hold(s, holds);
                                    due.lists = true;
                                    due.all_holds = true;
                                    due.at = Some(Instant::now());
                                    None
                                }
                                ClientMessage::Hold { holds } => {
                                    due.items.extend(holds.iter().map(|h| h.id));
                                    due.all_holds = true;
                                    hold(s, holds);
                                    due.mark();
                                    None
                                }
                                ClientMessage::Release { holds } => {
                                    for h in holds {
                                        let key = (h.kind, h.id);
                                        s.holds.remove(&key);
                                        for concerned in s.concerns.values_mut() {
                                            concerned.remove(&key);
                                        }
                                    }
                                    s.concerns.retain(|_, held| !held.is_empty());
                                    rewatch = true;
                                    None
                                }
                                ClientMessage::Sync => {
                                    due.lists = true;
                                    due.all_holds = true;
                                    due.at = Some(Instant::now());
                                    None
                                }
                            }
                        }
                        Err(_) => Some(error_frame("invalid_message")),
                    }
                }
                Some(Ok(_)) => None,
            },
            () = sleep_until(wake), if wake.is_some() => {
                let round = std::mem::take(&mut due);
                match &mut stream {
                    Some(s) => {
                        rewatch = true;
                        match run_round(&state, &viewer, s, round).await {
                            Ok((text, more)) => {
                                if more {
                                    due.lists = true;
                                    due.at = Some(Instant::now());
                                }
                                text
                            }
                            Err(code) => Some(error_frame(&code)),
                        }
                    }
                    None => None,
                }
            },
            _ = ping.tick() => {
                // A signed-out or suspended session stops receiving.
                if !una_identity::session_live(&state, viewer.session_id).await.unwrap_or(true) {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
                if socket.send(Message::Ping(Default::default())).await.is_err() { break }
                None
            },
        };
        if rewatch && let Some(stream) = &stream {
            hub.watch(id, stream.concerns.keys().copied().collect());
            rewatch = false;
        }
        if let Some(text) = outgoing
            && socket.send(Message::Text(text.into())).await.is_err()
        {
            break;
        }
    }
    hub.leave(profile, id);
}

async fn sleep_until(at: Option<Instant>) {
    if let Some(at) = at {
        tokio::time::sleep_until(at).await;
    }
}

fn hold(stream: &mut Stream, holds: Vec<Held>) {
    for h in holds {
        if stream.holds.len() >= sync::MAX_HOLDS
            && !stream.holds.contains_key(&(h.kind.clone(), h.id))
        {
            break;
        }
        stream.holds.insert((h.kind.clone(), h.id), h);
    }
}

fn error_frame(code: &str) -> String {
    serde_json::json!({ "type": "error", "data": { "code": code } }).to_string()
}

/// Runs one round for an open connection and updates what it holds.
/// Returns the frame to send, if anything changed, and whether more is
/// waiting.
async fn run_round(
    state: &AppState,
    viewer: &Viewer,
    stream: &mut Stream,
    due: Due,
) -> std::result::Result<(Option<String>, bool), String> {
    let holds: Vec<Held> = if due.all_holds {
        stream.holds.values().cloned().collect()
    } else {
        let mut keys = HashSet::new();
        for item in &due.items {
            keys.extend(stream.concerns.get(item).into_iter().flatten().cloned());
        }
        keys.iter()
            .filter_map(|k| stream.holds.get(k).cloned())
            .collect()
    };
    if !due.lists && holds.is_empty() {
        return Ok((None, false));
    }
    let request = SyncRequest {
        cursor: stream.cursor.clone(),
        holds,
        heads: if due.lists {
            stream.heads.clone()
        } else {
            BTreeMap::new()
        },
    };
    let (response, watch) = sync::round(state, viewer, &request, due.lists)
        .await
        .map_err(|e| una_kernel::http::ApiError::from(e).code().to_owned())?;

    stream.cursor = Some(response.cursor.clone());
    let checked: HashSet<(String, Id)> = request
        .holds
        .iter()
        .map(|h| (h.kind.clone(), h.id))
        .collect();
    for concerned in stream.concerns.values_mut() {
        concerned.retain(|k| !checked.contains(k));
    }
    for (held, items) in watch {
        let key = (held.kind.clone(), held.id);
        for item in items {
            stream.concerns.entry(item).or_default().insert(key.clone());
        }
    }
    stream.concerns.retain(|_, held| !held.is_empty());
    for change in &response.changes {
        let key = (change.kind.clone(), change.id);
        match &change.version {
            Some(version) if !change.gone => {
                if let Some(h) = stream.holds.get_mut(&key) {
                    h.version.clone_from(version);
                }
            }
            _ => {
                stream.holds.remove(&key);
            }
        }
    }
    for (list, update) in &response.lists {
        if let Some(newest) = update.entries.first() {
            stream.heads.insert(list.clone(), newest.id);
        }
    }
    let badges_changed = response.badges != stream.badges;
    stream.badges.clone_from(&response.badges);
    let lists_changed = response
        .lists
        .values()
        .any(|l| !l.entries.is_empty() || l.gap);
    let more = response.more;
    if response.changes.is_empty() && !lists_changed && !badges_changed && !response.reset && !more
    {
        return Ok((None, false));
    }
    Ok((
        Some(serde_json::json!({ "type": "sync", "data": response }).to_string()),
        more,
    ))
}
