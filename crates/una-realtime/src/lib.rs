//! Push to signed-in profiles over WebSocket, and the change stream.
//!
//! A module calls [`publish`] inside its transaction; the message travels
//! when that transaction commits, through Postgres `NOTIFY` or, with
//! `[realtime] valkey_url`, through Valkey ([`valkey`]), so every API node
//! gets it, and each node delivers it to its own connections for that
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
mod topics;
pub mod valkey;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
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
    Change, Held, HeldAsk, LIST_LIMIT, ListUpdate, Part, SyncCtx, SyncRequest, SyncResponse,
    SyncSource, SyncSources, version_of,
};
pub use topics::{Authorize, Topics};
pub use valkey::{RealtimeConfig, ValkeyStats, configure};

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
/// Bytes read from a socket at a time; larger messages still arrive whole.
const READ_BUFFER: usize = 8 * 1024;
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
        // Half the pool for rounds at most; requests keep the rest.
        r.extension(|state: AppState| async move {
            Ok(Hub::new(
                state.config().database.max_connections as usize / 2,
            ))
        });
        r.extension(|_state: AppState| async { Ok(SyncSources::default()) });
        r.extension(|_state: AppState| async { Ok(Topics::default()) });
        r.extension(|_state: AppState| async { Ok(ValkeyStats::default()) });
        r.background("realtime.listener", listen);
        r.background("realtime.rounds", batch_rounds);
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(connect))
                .routes(routes!(sync::sync, sync::poll)),
        );
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope {
    /// For a topic's subscribers instead of profiles (see [`Topics`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    topic: Option<String>,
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
        topic: None,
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
            topic: None,
            profiles: chunk.to_vec(),
            profile: None,
            kind: kind.to_owned(),
            data: data.clone(),
        };
        notify(conn, &envelope).await?;
    }
    Ok(())
}

/// Sends `{"type": topic, "data": data}` to every connection subscribed to
/// `topic` once `conn`'s transaction commits. Triggers can do the same with
/// `una_publish_topic` (see `migrations/*_realtime_topics.sql`).
pub async fn publish_topic(conn: &mut PgConnection, topic: &str, data: Value) -> Result<()> {
    let envelope = Envelope {
        topic: Some(topic.to_owned()),
        profiles: Vec::new(),
        profile: None,
        kind: topic.to_owned(),
        data,
    };
    notify(conn, &envelope).await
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
    // NOTIFY, or the outbox on a server that relays over Valkey.
    sqlx::query!("SELECT una_realtime_send($1, $2)", CHANNEL, payload)
        .execute(conn)
        .await?;
    Ok(())
}

/// What the hub hands a connection.
enum Signal {
    /// A hint for its profile, as a JSON text frame.
    Hint(String),
}

/// Items that may look different to one connection, gathered until its
/// next round. A set rather than queued messages, so a connection whose
/// rounds fall behind covers everything at once and never misses a change.
#[derive(Default)]
struct Changed {
    items: Mutex<HashSet<Id>>,
    notify: tokio::sync::Notify,
}

impl Changed {
    fn take(&self) -> HashSet<Id> {
        std::mem::take(&mut *self.items.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[derive(Default)]
struct Connections {
    senders: HashMap<u64, mpsc::Sender<Signal>>,
    changed: HashMap<u64, Arc<Changed>>,
    by_profile: HashMap<Id, HashSet<u64>>,
    /// Who holds something concerning each item.
    by_item: HashMap<Id, HashSet<u64>>,
    watching: HashMap<u64, HashSet<Id>>,
    by_topic: HashMap<String, HashSet<u64>>,
}

/// This node's open connections, by profile and by the items they hold.
pub struct Hub {
    next: AtomicU64,
    connections: Mutex<Connections>,
    /// Rounds running at once on this node. They share the database pool
    /// with requests: past this many, rounds wait (and cover more when they
    /// run) rather than make writes wait.
    rounds: Arc<tokio::sync::Semaphore>,
    /// Where connections send item rounds to be answered in batches, while
    /// the batcher runs ([`batch_rounds`]).
    batcher: Mutex<Option<mpsc::UnboundedSender<Job>>>,
}

/// An item round for the batcher: what one connection holds that changed.
struct Job {
    viewer: Viewer,
    holds: Vec<Held>,
    reply: tokio::sync::oneshot::Sender<std::result::Result<sync::Answer, String>>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new(8)
    }
}

impl Hub {
    fn new(rounds: usize) -> Self {
        Self {
            next: AtomicU64::new(0),
            connections: Mutex::new(Connections::default()),
            rounds: Arc::new(tokio::sync::Semaphore::new(rounds.max(1))),
            batcher: Mutex::new(None),
        }
    }

    fn join(&self, profile: Id) -> (u64, mpsc::Receiver<Signal>, Arc<Changed>) {
        let (sender, receiver) = mpsc::channel(QUEUE);
        let changed = Arc::new(Changed::default());
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut c = self.lock();
        c.senders.insert(id, sender);
        c.changed.insert(id, changed.clone());
        c.by_profile.entry(profile).or_default().insert(id);
        (id, receiver, changed)
    }

    fn leave(&self, profile: Id, id: u64) {
        let mut c = self.lock();
        c.senders.remove(&id);
        c.changed.remove(&id);
        if let Some(of_profile) = c.by_profile.get_mut(&profile) {
            of_profile.remove(&id);
            if of_profile.is_empty() {
                c.by_profile.remove(&profile);
            }
        }
        Self::unwatch_all(&mut c, id);
        c.by_topic.retain(|_, subscribers| {
            subscribers.remove(&id);
            !subscribers.is_empty()
        });
    }

    fn subscribe(&self, id: u64, topic: &str) {
        self.lock()
            .by_topic
            .entry(topic.to_owned())
            .or_default()
            .insert(id);
    }

    fn unsubscribe(&self, id: u64, topic: &str) {
        let mut c = self.lock();
        if let Some(subscribers) = c.by_topic.get_mut(topic) {
            subscribers.remove(&id);
            if subscribers.is_empty() {
                c.by_topic.remove(topic);
            }
        }
    }

    /// Whether a connection on this node is subscribed to `topic`, for
    /// work done only while someone watches.
    pub fn listening(&self, topic: &str) -> bool {
        self.lock().by_topic.contains_key(topic)
    }

    /// Hands `{"type": topic, "data": data}` to this node's subscribers of
    /// `topic`, for what each node computes for itself.
    pub fn deliver_topic(&self, topic: &str, data: &Value) {
        let text = serde_json::json!({ "type": topic, "data": data }).to_string();
        let c = self.lock();
        for id in c.by_topic.get(topic).into_iter().flatten() {
            if let Some(sender) = c.senders.get(id) {
                let _ = sender.try_send(Signal::Hint(text.clone()));
            }
        }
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
            if let Some(changed) = c.changed.get(&id) {
                changed
                    .items
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend(items);
                changed.notify.notify_one();
            }
        }
    }

    fn batcher(&self) -> Option<mpsc::UnboundedSender<Job>> {
        self.batcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_batcher(&self, sender: Option<mpsc::UnboundedSender<Job>>) {
        *self.batcher.lock().unwrap_or_else(|e| e.into_inner()) = sender;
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
    let config = state
        .config()
        .section::<RealtimeConfig>("realtime")
        .unwrap_or_default();
    // Postgres is listened to either way: connections without the outbox
    // setting (psql, scripts) still NOTIFY.
    let valkey = config
        .valkey_url
        .map(|url| tokio::spawn(valkey::run(state.clone(), shutdown.clone(), url)));
    while !shutdown.is_cancelled() {
        if let Err(e) = relay(&state, &shutdown).await {
            tracing::warn!(error = %e, "realtime listener failed; reconnecting");
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
            () = shutdown.cancelled() => {}
        }
    }
    if let Some(valkey) = valkey {
        let _ = valkey.await;
    }
}

/// How long the batcher waits after a round arrives for others to join it.
/// Connections that saw the same change are due at nearly the same time.
const BATCH_WINDOW: Duration = Duration::from_millis(3);
/// Connections answered in one batch at most.
const MAX_BATCH: usize = 64;

/// Answers item rounds a batch at a time ([`SyncSource::held_many`]), each
/// batch taking one of the node's turns: a change to an item many
/// connections hold costs a few queries, not a few per connection.
async fn batch_rounds(state: AppState, shutdown: CancellationToken) {
    let hub = state.ext::<Hub>();
    let (sender, mut jobs) = mpsc::unbounded_channel::<Job>();
    hub.set_batcher(Some(sender));
    loop {
        let first = tokio::select! {
            job = jobs.recv() => match job {
                Some(job) => job,
                None => break,
            },
            () = shutdown.cancelled() => break,
        };
        tokio::time::sleep(BATCH_WINDOW).await;
        // Waiting for a turn lets the batch grow.
        let Ok(turn) = hub.rounds.clone().acquire_owned().await else {
            break;
        };
        let mut batch = vec![first];
        while batch.len() < MAX_BATCH {
            match jobs.try_recv() {
                Ok(job) => batch.push(job),
                Err(_) => break,
            }
        }
        let state = state.clone();
        tokio::spawn(async move {
            let _turn = turn;
            let (asks, replies): (Vec<_>, Vec<_>) = batch
                .into_iter()
                .map(|job| ((job.viewer, job.holds), job.reply))
                .unzip();
            match sync::held_many(&state, &asks).await {
                Ok(answers) => {
                    for (reply, answer) in replies.into_iter().zip(answers) {
                        let _ = reply.send(Ok(answer));
                    }
                }
                Err(e) => {
                    let code = una_kernel::http::ApiError::from(e).code().to_owned();
                    for reply in replies {
                        let _ = reply.send(Err(code.clone()));
                    }
                }
            }
        });
    }
    hub.set_batcher(None);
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
            dispatch_items(&hub, notification.payload());
        } else {
            dispatch_envelope(&hub, notification.payload());
        }
    }
}

/// Item ids, comma-separated, to the connections holding them.
fn dispatch_items(hub: &Hub, payload: &str) {
    let items: Vec<Id> = payload
        .split(',')
        .filter_map(|id| id.parse::<i64>().ok())
        .map(Id::from_raw)
        .collect();
    hub.items_changed(&items);
}

/// One [`Envelope`] to its profiles' or topic's connections.
fn dispatch_envelope(hub: &Hub, payload: &str) {
    match serde_json::from_str::<Envelope>(payload) {
        Ok(envelope) => {
            if let Some(topic) = &envelope.topic {
                hub.deliver_topic(topic, &envelope.data);
                return;
            }
            let text =
                serde_json::json!({ "type": envelope.kind, "data": envelope.data }).to_string();
            for profile in envelope.profile.iter().chain(&envelope.profiles) {
                hub.deliver(*profile, &text);
            }
        }
        Err(e) => tracing::warn!(error = %e, "ignoring a malformed realtime message"),
    }
}

/// Opens a WebSocket that receives the acting profile's messages, as JSON
/// text frames `{"type": ..., "data": ...}`. Reconnect after switching
/// profiles.
///
/// To receive the change stream, send `{"type": "hello", "cursor": ...,
/// "holds": [...], "heads": {...}}` (as `POST /sync` takes them). The answer
/// is a `sync` frame shaped like `POST /sync`'s, and more follow as things
/// change. Then `{"type": "hold", "holds": [...], "heads": {...}}` adds
/// entities and lists,
/// `{"type": "release", "holds": [...]}` drops them (versions ignored) and
/// `{"type": "sync"}` asks for a round now, such as when the app returns to
/// the foreground. A refused message is answered with an `error` frame.
///
/// `{"type": "subscribe", "topics": [...]}` subscribes to topics such as
/// `admin.dashboard`, each checked against the viewer's permissions when
/// asked and again every half minute; the answer is a `subscribed` frame
/// listing what was accepted and refused. Topic messages arrive as
/// `{"type": <topic>, "data": ...}`. `unsubscribe` takes the same shape.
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
        // Frames are small and written as they're made: the library's
        // 128 KiB buffers would cost each connection a quarter megabyte.
        .read_buffer_size(READ_BUFFER)
        .write_buffer_size(0)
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
        #[serde(default)]
        holds: Vec<Held>,
        /// Lists the client started showing since `hello`.
        #[serde(default)]
        heads: BTreeMap<String, Id>,
    },
    Release {
        holds: Vec<Held>,
    },
    Sync,
    Subscribe {
        topics: Vec<String>,
    },
    Unsubscribe {
        topics: Vec<String>,
    },
}

/// Topics one connection may subscribe to at once.
const MAX_TOPICS: usize = 16;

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
    /// Items that changed: the holds they concern are checked.
    items: HashSet<Id>,
    /// Holds to check by key, such as ones just added.
    held: HashSet<(String, Id)>,
}

impl Due {
    fn mark(&mut self) {
        if self.at.is_none() {
            self.at = Some(Instant::now() + DEBOUNCE);
        }
    }
}

async fn session(state: AppState, mut viewer: Viewer, mut socket: WebSocket) {
    let Some(profile) = viewer.profile_id else {
        return;
    };
    let hub = state.ext::<Hub>();
    let (id, mut signals, changed) = hub.join(profile);
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut stream: Option<Stream> = None;
    let mut due = Due::default();
    let mut rewatch = false;
    let mut topics: HashSet<String> = HashSet::new();
    let mut unchecked = 0;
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
                None => break,
            },
            () = changed.notify.notified() => {
                let items = changed.take();
                if stream.is_some() && !items.is_empty() {
                    due.items.extend(items);
                    due.mark();
                }
                None
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(Message::Text(text))) => {
                    match serde_json::from_str::<ClientMessage>(&text) {
                        Ok(ClientMessage::Subscribe { topics: asked }) => {
                            let mut accepted = Vec::new();
                            let mut refused = Vec::new();
                            for topic in asked {
                                let allowed = topics.len() < MAX_TOPICS
                                    && state.ext::<Topics>().authorize(&state, &viewer, &topic).await;
                                if allowed {
                                    hub.subscribe(id, &topic);
                                    topics.insert(topic.clone());
                                    accepted.push(topic);
                                } else {
                                    refused.push(topic);
                                }
                            }
                            Some(serde_json::json!({
                                "type": "subscribed",
                                "data": { "topics": accepted, "refused": refused },
                            }).to_string())
                        }
                        Ok(ClientMessage::Unsubscribe { topics: dropped }) => {
                            for topic in dropped {
                                hub.unsubscribe(id, &topic);
                                topics.remove(&topic);
                            }
                            None
                        }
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
                                ClientMessage::Hold { holds, heads } => {
                                    due.held.extend(holds.iter().map(|h| (h.kind.clone(), h.id)));
                                    hold(s, holds);
                                    if !heads.is_empty() {
                                        s.heads.extend(heads);
                                        due.lists = true;
                                    }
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
                                // Answered above.
                                ClientMessage::Subscribe { .. } | ClientMessage::Unsubscribe { .. } => None,
                            }
                        }
                        Err(_) => Some(error_frame("invalid_message")),
                    }
                }
                Some(Ok(_)) => None,
            },
            () = sleep_until(wake), if wake.is_some() => {
                // Rounds over held items only go to the batcher, which takes
                // turns for its batches; others take a turn here. Waiting
                // for one gathers whatever else changed meanwhile.
                let batcher = (!due.lists && !due.all_holds).then(|| hub.batcher()).flatten();
                let _turn = match batcher {
                    Some(_) => None,
                    None => hub.rounds.acquire().await.ok(),
                };
                due.items.extend(changed.take());
                let round = std::mem::take(&mut due);
                match &mut stream {
                    Some(s) => {
                        rewatch = true;
                        match run_round(&state, &viewer, s, round, batcher).await {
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
                // A signed-out or suspended session stops receiving, and the
                // viewer's roles and profile are read again: they can change
                // while the connection stays open. One failed check is let
                // pass; a second in a row closes, so the client reconnects.
                match una_identity::viewer_for_session(&state, viewer.session_id).await {
                    Ok(Some(now)) if now.profile_id == viewer.profile_id => {
                        viewer = now;
                        unchecked = 0;
                    }
                    Err(_) if unchecked == 0 => unchecked = 1,
                    _ => {
                        let _ = socket.send(Message::Close(None)).await;
                        break;
                    }
                }
                // Permissions can be taken away while a topic stays open.
                let mut lost = Vec::new();
                for topic in &topics {
                    if !state.ext::<Topics>().authorize(&state, &viewer, topic).await {
                        lost.push(topic.clone());
                    }
                }
                for topic in &lost {
                    hub.unsubscribe(id, topic);
                    topics.remove(topic);
                }
                if !lost.is_empty() {
                    let frame = serde_json::json!({ "type": "unsubscribed", "data": { "topics": lost } });
                    if socket.send(Message::Text(frame.to_string().into())).await.is_err() { break }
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
    batcher: Option<mpsc::UnboundedSender<Job>>,
) -> std::result::Result<(Option<String>, bool), String> {
    let holds: Vec<Held> = if due.all_holds {
        stream.holds.values().cloned().collect()
    } else {
        let mut keys = due.held.clone();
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
    let (response, watch) = match batcher {
        Some(batcher) => {
            let (reply, answer) = tokio::sync::oneshot::channel();
            batcher
                .send(Job {
                    viewer: viewer.clone(),
                    holds: request.holds.clone(),
                    reply,
                })
                .map_err(|_| "unavailable".to_owned())?;
            let (changes, watch) = answer.await.map_err(|_| "unavailable".to_owned())??;
            // Nothing but held items: the cursor, lists and badges stay.
            let response = SyncResponse {
                cursor: stream.cursor.clone().unwrap_or_default(),
                changes,
                badges: stream.badges.clone(),
                ..SyncResponse::default()
            };
            (response, watch)
        }
        None => {
            let (response, watch) = sync::round(state, viewer, &request, due.lists)
                .await
                .map_err(|e| una_kernel::http::ApiError::from(e).code().to_owned())?;
            stream.cursor = Some(response.cursor.clone());
            (response, watch)
        }
    };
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
