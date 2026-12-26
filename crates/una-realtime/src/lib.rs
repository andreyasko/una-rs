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

mod hub;
mod socket;
mod sync;
mod topics;
pub mod valkey;
mod views;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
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
use una_kernel::http::{ApiError, ApiResult, Ext};
use una_kernel::{AppState, Manifest, Module, Registrar};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub use hub::Hub;
use hub::{
    Full, Job, Seat, Signal, batch_rounds, close_on_shutdown, dispatch_envelope, dispatch_items,
    listen,
};
pub use socket::MAX_TOPICS;
pub use sync::{
    Change, Held, HeldAsk, LIST_LIMIT, ListUpdate, MAX_CURSOR, MAX_HOLDS, Part, SyncCtx,
    SyncRequest, SyncResponse, SyncSource, SyncSources, version_of,
};
pub use topics::{Authorize, Topics};
pub use valkey::{RealtimeConfig, ValkeyStats, configure};
pub use views::{MAX_VIEWS, Paths as ViewPaths, ViewSync, view_version};

const CHANNEL: &str = "una_realtime";
/// Ids of items that may look different, comma-separated (see the
/// `una_notify_items` trigger function).
const ITEMS_CHANNEL: &str = "una_items";
/// Changes arriving within this long of each other share a round.
const DEBOUNCE: Duration = Duration::from_millis(250);
/// Messages a client may send, such as `hello` with its holds.
pub const MAX_MESSAGE: usize = 512 * 1024;
/// `NOTIFY` payloads are capped at 8000 bytes.
const MAX_PAYLOAD: usize = 7_900;
const QUEUE: usize = 64;
/// Bytes read from a socket at a time; larger messages still arrive whole.
const READ_BUFFER: usize = 8 * 1024;
/// How often the server pings a connection, unless `[realtime]
/// check_seconds` says otherwise: `ping_every` is what a socket uses.
pub const PING_EVERY: Duration = Duration::from_secs(30);
/// The version of the frames this server speaks (`hello`'s `protocol`).
pub const PROTOCOL: u32 = 1;
/// The oldest version still spoken: a `hello` below it is refused with
/// `unsupported_protocol` (`docs/api-versioning.md`).
pub const PROTOCOL_MIN: u32 = 1;
/// The version of a client whose `hello` doesn't say one.
const PROTOCOL_UNSAID: u32 = 1;

/// Codes an `error` frame carries besides problem codes
/// (`una_api::PROBLEM_CODES`): published in `docs/realtime.asyncapi.yaml`
/// as `RealtimeErrorCode`, which a guardrail compares with this list.
pub const INVALID_MESSAGE: &str = "invalid_message";
pub const UNAVAILABLE: &str = "unavailable";
pub const UNSUPPORTED_PROTOCOL: &str = "unsupported_protocol";
pub const ERROR_CODES: &[&str] = &[INVALID_MESSAGE, UNAVAILABLE, UNSUPPORTED_PROTOCOL];

/// Close codes a client can act on (`docs/api-versioning.md`): the session
/// ended (signed out or expired, so the handshake would answer 401), and
/// the session now acts as another profile.
pub const CLOSE_SESSION_ENDED: u16 = 4401;
pub const CLOSE_PROFILE_CHANGED: u16 = 4403;
/// Sent after an `unsupported_protocol` error: the same build reconnecting
/// would be refused again.
pub const CLOSE_UNSUPPORTED_PROTOCOL: u16 = 4400;
/// The session couldn't be read twice in a row (RFC 6455's "internal
/// error"): the client reconnects with its usual backoff.
pub const CLOSE_UNAVAILABLE: u16 = 1011;
/// The server is stopping (RFC 6455's "service restart"): another server,
/// or this one once it is back, takes the connection.
pub const CLOSE_RESTARTING: u16 = 1012;
/// The profile has as many connections as one profile may (RFC 6455's "try
/// again later"): the next try is taken once one of them has closed.
pub const CLOSE_TRY_LATER: u16 = 1013;
/// The reason sent with `CLOSE_TRY_LATER`.
const TOO_MANY_CONNECTIONS: &str = "too_many_connections";
/// The close codes this server sends, as the AsyncAPI document lists them.
pub const CLOSE_CODES: &[u16] = &[
    CLOSE_UNAVAILABLE,
    CLOSE_RESTARTING,
    CLOSE_TRY_LATER,
    CLOSE_UNSUPPORTED_PROTOCOL,
    CLOSE_SESSION_ENDED,
    CLOSE_PROFILE_CHANGED,
];

/// A limit as discovery states it.
fn limit(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// How often a socket is pinged and its session read again: `[realtime]
/// check_seconds` when set, `PING_EVERY` otherwise. The socket and
/// discovery both ask here, so discovery states what the socket does.
pub(crate) fn ping_every(state: &AppState) -> Duration {
    state
        .config()
        .section::<RealtimeConfig>("realtime")
        .ok()
        .and_then(|config| config.check_seconds)
        // An interval of nothing panics.
        .map_or(PING_EVERY, |seconds| Duration::from_secs(seconds.max(1)))
}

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
        r.requires::<una_acl::Acl>();
        r.config::<RealtimeConfig>("realtime");
        // Half the pool for rounds at most; requests keep the rest.
        r.extension(|state: AppState| async move {
            let limits = state.config().section::<RealtimeConfig>("realtime")?;
            Ok(Hub::new(
                state.config().database.max_connections as usize / 2,
                limits.max_connections,
                limits.max_connections_per_profile,
            ))
        });
        r.extension(|_state: AppState| async { Ok(SyncSources::default()) });
        r.extension(|_state: AppState| async { Ok(Topics::default()) });
        r.extension(|_state: AppState| async { Ok(ValkeyStats::default()) });
        // Discovery reads the limits from here, so what it states is what
        // the socket enforces.
        r.extension(|state: AppState| async move {
            let limits = state.config().section::<RealtimeConfig>("realtime")?;
            Ok(una_kernel::RealtimeInfo {
                path: "/realtime",
                protocols: &[PROTOCOL],
                limits: una_kernel::RealtimeLimits {
                    max_frame_bytes: limit(MAX_MESSAGE),
                    max_holds: limit(MAX_HOLDS),
                    max_topics: limit(MAX_TOPICS),
                    list_limit: limit(LIST_LIMIT),
                    max_cursor_bytes: limit(MAX_CURSOR),
                    ping_seconds: u32::try_from(ping_every(&state).as_secs()).unwrap_or(u32::MAX),
                    max_connections_per_profile: limit(limits.max_connections_per_profile),
                },
            })
        });
        // An account's standing or roles changed: its sockets here read
        // their viewer again and send `me`. Without an account (a change to
        // many at once) nothing is sent: each socket's periodic check reads
        // it within a ping, and clients ask `/me` when they connect again.
        r.on_change_detail(
            una_identity::SESSIONS_CHANGED,
            |state: AppState, account: Option<String>| async move {
                if let Some(account) = account.and_then(|a| a.parse::<Id>().ok())
                    && let Some(hub) = state.try_ext::<Hub>()
                {
                    hub.account_changed(account);
                }
                Ok(())
            },
        );
        r.background("realtime.listener", listen);
        r.background("realtime.rounds", batch_rounds);
        r.background("realtime.close", close_on_shutdown);
        r.gauges("realtime", gauges);
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(socket::connect))
                .routes(routes!(sync::sync, sync::poll)),
        );
    }
}

/// Rows counted in the outbox at most, as the kernel's gauges stop.
const COUNT_CAP: i64 = una_kernel::telemetry::COUNT_CAP;

async fn gauges(state: AppState) -> anyhow::Result<()> {
    metrics::gauge!("una_realtime_connections").set(state.ext::<Hub>().connections() as f64);
    // A server without Valkey never adds to these: they're exported at
    // zero from the start, so a query over them needs no special case.
    for name in [
        "una_realtime_relayed_rows_total",
        "una_realtime_published_total",
        "una_realtime_received_total",
    ] {
        metrics::counter!(name).increment(0);
    }
    // Asked on every server, with Valkey or not: rows written by servers
    // that have it wait for ever where no server relays them.
    let rows = sqlx::query_scalar!(
        r#"SELECT count(*) AS "rows!" FROM (SELECT 1 FROM realtime_outbox LIMIT $1) waiting"#,
        COUNT_CAP,
    )
    .fetch_one(state.db().rw())
    .await?;
    metrics::gauge!("una_realtime_outbox_rows").set(rows as f64);
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope {
    /// For a topic's subscribers instead of profiles (see [`Topics`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    topic: Option<String>,
    /// For every open connection on every node (site-wide hints such as `config.changed`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    broadcast: bool,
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
        broadcast: false,
        profiles: Vec::new(),
        profile: Some(profile),
        kind: kind.to_owned(),
        data,
    };
    notify(conn, &envelope).await
}

/// [`publish`] to several profiles, each its own `data`, in one round trip.
pub async fn publish_each(
    conn: &mut PgConnection,
    kind: &str,
    messages: Vec<(Id, Value)>,
) -> Result<()> {
    let mut payloads = Vec::with_capacity(messages.len());
    for (profile, data) in messages {
        payloads.extend(payload(&Envelope {
            topic: None,
            broadcast: false,
            profiles: Vec::new(),
            profile: Some(profile),
            kind: kind.to_owned(),
            data,
        })?);
    }
    if payloads.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "SELECT una_realtime_send($1, p) FROM unnest($2::text[]) AS p",
        CHANNEL,
        &payloads,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The kind of an envelope that no client is sent: it has each connection
/// of its profiles check everything it holds ([`recheck`]).
const RECHECK: &str = "realtime.recheck";

/// Has every connection of `profiles` check, once `conn`'s transaction
/// commits, everything it holds and lists, as on `hello`: for a change in
/// who may see what that no item's row records, such as a block. Held
/// entities the viewer may no longer see come back as tombstones. Clients
/// that poll `POST /sync` check their holds on every round anyway.
pub async fn recheck(conn: &mut PgConnection, profiles: &[Id]) -> Result<()> {
    let envelope = Envelope {
        topic: None,
        broadcast: false,
        profiles: profiles.to_vec(),
        profile: None,
        kind: RECHECK.to_owned(),
        data: Value::Null,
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
            broadcast: false,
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
        broadcast: false,
        profiles: Vec::new(),
        profile: None,
        kind: topic.to_owned(),
        data,
    };
    notify(conn, &envelope).await
}

/// Sends `{"type": kind, "data": data}` to every open connection on every
/// node once `conn`'s transaction commits. Reserved for small site-wide
/// hints such as `config.changed`.
pub async fn broadcast(conn: &mut PgConnection, kind: &str, data: Value) -> Result<()> {
    let envelope = Envelope {
        topic: None,
        broadcast: true,
        profiles: Vec::new(),
        profile: None,
        kind: kind.to_owned(),
        data,
    };
    notify(conn, &envelope).await
}

/// What `envelope` is sent as; `None` for one that's too large, which is
/// dropped.
fn payload(envelope: &Envelope) -> Result<Option<String>> {
    let kind = envelope.kind.as_str();
    let payload = serde_json::to_string(envelope).map_err(anyhow::Error::from)?;
    if payload.len() > MAX_PAYLOAD {
        tracing::warn!(
            kind,
            size = payload.len(),
            "realtime message too large; dropped"
        );
        return Ok(None);
    }
    Ok(Some(payload))
}

async fn notify(conn: &mut PgConnection, envelope: &Envelope) -> Result<()> {
    let Some(payload) = payload(envelope)? else {
        return Ok(());
    };
    // NOTIFY, or the outbox on a server that relays over Valkey.
    sqlx::query!("SELECT una_realtime_send($1, $2)", CHANNEL, payload)
        .execute(conn)
        .await?;
    Ok(())
}
