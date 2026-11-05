//! Push to signed-in profiles over WebSocket.
//!
//! A module calls [`publish`] inside its transaction; the message travels
//! through Postgres `NOTIFY` when that transaction commits, so every API
//! node gets it, and each node delivers it to its own connections for that
//! profile. Messages are small hints such as "you have a new notification";
//! clients fetch the details over the REST API.
//!
//! UNA's public Pusher channels let anyone subscribe to anyone's events.
//! Here a connection only ever receives its own profile's messages.

use std::collections::HashMap;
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
use tokio_util::sync::CancellationToken;
use una_core::{Id, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiError, ApiResult};
use una_kernel::{AppState, Manifest, Module, Registrar};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

const CHANNEL: &str = "una_realtime";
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
        r.background("realtime.listener", listen);
        r.routes(OpenApiRouter::new().routes(routes!(connect)));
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

/// This node's open connections, by profile.
#[derive(Default)]
pub struct Hub {
    next: AtomicU64,
    connections: Mutex<HashMap<Id, HashMap<u64, mpsc::Sender<String>>>>,
}

impl Hub {
    fn join(&self, profile: Id) -> (u64, mpsc::Receiver<String>) {
        let (sender, receiver) = mpsc::channel(QUEUE);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.lock().entry(profile).or_default().insert(id, sender);
        (id, receiver)
    }

    fn leave(&self, profile: Id, id: u64) {
        let mut connections = self.lock();
        if let Some(of_profile) = connections.get_mut(&profile) {
            of_profile.remove(&id);
            if of_profile.is_empty() {
                connections.remove(&profile);
            }
        }
    }

    /// Hands a message to each connection; a full queue means the client
    /// isn't reading, and it misses the message rather than slowing others.
    fn deliver(&self, profile: Id, text: &str) {
        if let Some(of_profile) = self.lock().get(&profile) {
            for sender in of_profile.values() {
                let _ = sender.try_send(text.to_owned());
            }
        }
    }

    /// Open connections on this node.
    pub fn connections(&self) -> usize {
        self.lock().values().map(HashMap::len).sum()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Id, HashMap<u64, mpsc::Sender<String>>>> {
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
    listener.listen(CHANNEL).await?;
    let hub = state.ext::<Hub>();
    loop {
        let notification = tokio::select! {
            n = listener.recv() => n?,
            () = shutdown.cancelled() => return Ok(()),
        };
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
    let profile = viewer.require_profile()?;
    Ok(upgrade.on_upgrade(move |socket| session(state, profile, socket)))
}

async fn session(state: AppState, profile: Id, mut socket: WebSocket) {
    let hub = state.ext::<Hub>();
    let (id, mut messages) = hub.join(profile);
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    loop {
        tokio::select! {
            message = messages.recv() => match message {
                Some(text) => if socket.send(Message::Text(text.into())).await.is_err() { break },
                None => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = ping.tick() => if socket.send(Message::Ping(Default::default())).await.is_err() { break },
        }
    }
    hub.leave(profile, id);
}
