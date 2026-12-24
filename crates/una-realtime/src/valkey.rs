//! Realtime messages between servers over Valkey (`[realtime] valkey_url`),
//! instead of Postgres `NOTIFY` (`docs/sync-design.md`, section 4).
//!
//! A server configured with Valkey opens its database connections with
//! `una.realtime = 'outbox'`, so what they send (hints, topics, item ids from
//! triggers) goes into `realtime_outbox` rather than `NOTIFY`, which locks
//! the whole cluster as each transaction commits. Every server drains that
//! table in batches (`FOR UPDATE SKIP LOCKED`, so a row goes out once),
//! merges the item ids of the whole batch, and publishes them over Valkey;
//! every server subscribes and hands what arrives to its connections.
//!
//! Servers keep listening on Postgres too: connections without the setting
//! (psql, scripts, PgBouncer in transaction mode) still `NOTIFY`, and are
//! still heard. Channels are named after the database, so sites sharing a
//! Valkey don't hear each other. A message lost between servers is made up
//! for by the client's next round, as with `NOTIFY`.

use std::collections::{BTreeSet, HashSet};
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use fred::clients::{Client, SubscriberClient};
use fred::error::Error;
use fred::interfaces::{ClientLike, EventInterface, PubsubInterface};
use fred::types::config::{Config, ReconnectPolicy, Server};
use fred::types::{Builder, Message};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use una_kernel::{AppState, Config as ServerConfig};

use crate::{CHANNEL, Hub, ITEMS_CHANNEL, dispatch_envelope, dispatch_items};

/// `[realtime]` in the server's configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RealtimeConfig {
    /// `redis://host:port`: servers exchange realtime messages over Valkey
    /// (or Redis) instead of `NOTIFY`.
    pub valkey_url: Option<String>,
    /// Seconds between a connection's pings and looks at its session, in
    /// place of `PING_EVERY`; discovery states it as `ping_seconds`. Tests
    /// set it too, as they can't wait half a minute.
    pub check_seconds: Option<u64>,
    /// The most WebSocket connections one process holds; a handshake past
    /// it answers `503 overloaded`. 0 for no limit.
    pub max_connections: usize,
    /// The most of them one profile may have on one process; one more is
    /// closed with 1013. 0 for no limit.
    pub max_connections_per_profile: usize,
}

impl Default for RealtimeConfig {
    fn default() -> Self {
        Self {
            valkey_url: None,
            check_seconds: None,
            max_connections: 20_000,
            max_connections_per_profile: 8,
        }
    }
}

/// Prepares the database connections for the configured transport: call it
/// before connecting. With Valkey, connections write their messages to the
/// outbox.
pub fn configure(config: &mut ServerConfig) {
    let realtime = config
        .section::<RealtimeConfig>("realtime")
        .unwrap_or_default();
    if realtime.valkey_url.is_some() {
        config
            .database
            .session
            .insert("una.realtime".into(), "outbox".into());
    }
}

/// Rows taken from the outbox at once.
const BATCH: i64 = 5_000;
/// Item ids per published message.
const IDS_PER_MESSAGE: usize = 2_000;
/// Bytes of hints per published message.
const BYTES_PER_MESSAGE: usize = 256 * 1024;
/// How long an idle server waits between looks at the outbox, at most.
const IDLE_MAX: Duration = Duration::from_millis(50);
const IDLE_MIN: Duration = Duration::from_millis(5);
/// How long a command waits for its answer. A publish waits inside the
/// transaction that holds its batch, so it may not wait for ever.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a step that failed waits for its next try: twice as long each
/// time, from the first to the second.
const RETRY_MIN: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_secs(5);

/// What this server sent and heard over Valkey, for tests; the metrics
/// count the same.
#[derive(Debug, Default)]
pub struct ValkeyStats {
    /// Outbox rows this server took and published.
    pub relayed_rows: AtomicU64,
    /// Messages this server published.
    pub published: AtomicU64,
    /// Messages this server received.
    pub received: AtomicU64,
    /// Whether this server's subscriber sent its first `SUBSCRIBE`.
    pub subscribed: AtomicBool,
}

pub(crate) async fn run(state: AppState, shutdown: CancellationToken, url: String) {
    let (publisher, subscriber) = match clients(&url) {
        Ok(clients) => clients,
        Err(e) => {
            tracing::error!(error = %e, "realtime: bad valkey_url; Valkey off");
            return;
        }
    };
    let database = retried(&shutdown, "couldn't read the database name", || {
        sqlx::query_scalar!(r#"SELECT current_database() AS "name!""#).fetch_one(state.db().rw())
    });
    let Some(database) = database.await else {
        return;
    };
    let prefix = format!("una:{database}:");
    // Listened to before connecting, so the first connection is heard of.
    let (messages, connections) = (subscriber.message_rx(), subscriber.reconnect_rx());
    let failures = publisher.on_error(|(error, _)| async move {
        tracing::warn!(%error, "realtime: no connection to Valkey; messages wait in the outbox");
        Ok(())
    });
    // Both keep connecting until they're stopped: Valkey may come up after
    // this server, or go away and come back.
    let connecting = [publisher.connect(), subscriber.connect()];
    tracing::info!(prefix, "realtime messages travel over Valkey");
    tokio::join!(
        relay(&state, &shutdown, &publisher, &subscriber, &prefix),
        receive(&state, &shutdown, messages, &prefix),
        stay_subscribed(&state, &shutdown, &subscriber, connections, &prefix),
    );
    tokio::join!(close(&publisher), close(&subscriber));
    for task in connecting {
        task.abort();
    }
    failures.abort();
}

fn clients(url: &str) -> Result<(Client, SubscriberClient), Error> {
    let mut config = Config::from_url(url)?;
    // With it, a first connection that fails is the last one tried.
    config.fail_fast = false;
    let builder = {
        let mut b = Builder::from_config(config);
        b.with_performance_config(|p| {
            p.broadcast_channel_capacity = 4_096;
            p.default_command_timeout = COMMAND_TIMEOUT;
        })
        .set_policy(ReconnectPolicy::new_exponential(0, 100, 5_000, 2));
        b
    };
    Ok((builder.build()?, builder.build_subscriber_client()?))
}

/// Says goodbye to Valkey, if it's there to hear it: a client that is
/// connecting answers nothing until it has.
async fn close(client: &impl ClientLike) {
    if client.is_connected() {
        let _ = client.quit().await;
    }
}

/// `step`'s result once it succeeds, however often it fails first; none
/// when the server stops before that.
async fn retried<T, E, F, Fut>(shutdown: &CancellationToken, failed: &str, step: F) -> Option<T>
where
    E: Display,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut wait = RETRY_MIN;
    let trying = async {
        loop {
            match step().await {
                Ok(done) => return done,
                Err(error) => tracing::warn!(%error, "realtime: {failed}; retrying"),
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RETRY_MAX);
        }
    };
    shutdown.run_until_cancelled(trying).await
}

/// Moves the outbox to Valkey, a batch at a time, while this server also
/// hears what it sends: after an outage its publisher may be back seconds
/// before its subscriber, and what waited would go out to nobody here.
async fn relay(
    state: &AppState,
    shutdown: &CancellationToken,
    publisher: &Client,
    subscriber: &SubscriberClient,
    prefix: &str,
) {
    let stats = state.ext::<ValkeyStats>();
    let mut idle = IDLE_MIN;
    while !shutdown.is_cancelled() {
        let hears = subscriber.is_connected() && stats.subscribed.load(Ordering::Acquire);
        let wait = if publisher.is_connected() && hears {
            match drain(state, publisher, prefix).await {
                Ok(n) if n as i64 >= BATCH => Duration::ZERO,
                Ok(0) => {
                    idle = (idle * 2).min(IDLE_MAX);
                    idle
                }
                Ok(_) => {
                    idle = IDLE_MIN;
                    IDLE_MIN
                }
                Err(e) => {
                    tracing::warn!(error = %e, "realtime: couldn't relay the outbox; retrying");
                    Duration::from_secs(1)
                }
            }
        } else {
            // Without a publisher, a batch taken now would only be held until
            // its publish gave up.
            IDLE_MAX
        };
        if wait.is_zero() {
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = shutdown.cancelled() => {}
        }
    }
}

/// Takes a batch, publishes it and only then deletes it: if Valkey is down
/// the batch stays for the next try. What was published of it by then, or
/// is still on its way when a publish gives up waiting, is sent again with
/// each try, so a message may be heard more than once. That is harmless: a
/// socket passes a hint on again, which names what to read or says how
/// things are and never adds to what came before, and its extra round of
/// the stream finds nothing new.
async fn drain(state: &AppState, publisher: &Client, prefix: &str) -> anyhow::Result<usize> {
    let mut tx = state.db().rw().begin().await?;
    let rows = sqlx::query!(
        "DELETE FROM realtime_outbox WHERE id IN (
             SELECT id FROM realtime_outbox ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED)
         RETURNING id, channel, payload",
        BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut rows = rows;
    rows.sort_by_key(|r| r.id);
    let mut items = BTreeSet::new();
    let mut seen = HashSet::new();
    let mut hints = Vec::new();
    for row in &rows {
        if row.channel == ITEMS_CHANNEL {
            items.extend(
                row.payload
                    .split(',')
                    .filter_map(|id| id.parse::<i64>().ok()),
            );
        } else if row.channel == CHANNEL {
            // A hint repeated within a batch is said once, as NOTIFY folds them.
            if seen.insert(row.payload.as_str()) {
                hints.push(row.payload.as_str());
            }
        }
    }
    let mut published = 0u64;
    let items: Vec<String> = items.iter().map(i64::to_string).collect();
    for chunk in items.chunks(IDS_PER_MESSAGE) {
        let _: () = publisher
            .publish(format!("{prefix}{ITEMS_CHANNEL}"), chunk.join(","))
            .await?;
        published += 1;
    }
    let mut message = String::new();
    for hint in hints {
        if !message.is_empty() && message.len() + hint.len() > BYTES_PER_MESSAGE {
            let _: () = publisher
                .publish(format!("{prefix}{CHANNEL}"), std::mem::take(&mut message))
                .await?;
            published += 1;
        }
        if !message.is_empty() {
            message.push('\n');
        }
        message.push_str(hint);
    }
    if !message.is_empty() {
        let _: () = publisher
            .publish(format!("{prefix}{CHANNEL}"), message)
            .await?;
        published += 1;
    }
    let stats = state.ext::<ValkeyStats>();
    stats
        .relayed_rows
        .fetch_add(rows.len() as u64, Ordering::Relaxed);
    stats.published.fetch_add(published, Ordering::Release);
    tx.commit().await?;
    metrics::counter!("una_realtime_relayed_rows_total").increment(rows.len() as u64);
    metrics::counter!("una_realtime_published_total").increment(published);
    Ok(rows.len())
}

/// Subscribes on every connection the client makes, the first one
/// included. fred's own `manage_subscriptions` tries once after each
/// reconnect, and not at all for channels it couldn't subscribe to before.
async fn stay_subscribed(
    state: &AppState,
    shutdown: &CancellationToken,
    subscriber: &SubscriberClient,
    mut connections: Receiver<Server>,
    prefix: &str,
) {
    let channels = [ITEMS_CHANNEL, CHANNEL].map(|channel| format!("{prefix}{channel}"));
    let stats = state.ext::<ValkeyStats>();
    // Missing some of many connections (`Lagged`) is no matter: it's the
    // latest that is subscribed on.
    while let Some(Ok(_) | Err(RecvError::Lagged(_))) =
        shutdown.run_until_cancelled(connections.recv()).await
    {
        let subscribed = retried(shutdown, "couldn't subscribe to Valkey", || {
            subscriber.subscribe(channels.to_vec())
        });
        if subscribed.await.is_some() {
            stats.subscribed.store(true, Ordering::Release);
        }
    }
}

/// Hands what arrives over Valkey to this server's connections.
async fn receive(
    state: &AppState,
    shutdown: &CancellationToken,
    mut messages: Receiver<Message>,
    prefix: &str,
) {
    let items_channel = format!("{prefix}{ITEMS_CHANNEL}");
    let hints_channel = format!("{prefix}{CHANNEL}");
    let hub = state.ext::<Hub>();
    let stats = state.ext::<ValkeyStats>();
    loop {
        let message = tokio::select! {
            m = messages.recv() => m,
            () = shutdown.cancelled() => break,
        };
        match message {
            Ok(message) => {
                let Ok(payload) = message.value.convert::<String>() else {
                    continue;
                };
                stats.received.fetch_add(1, Ordering::Relaxed);
                metrics::counter!("una_realtime_received_total").increment(1);
                if *message.channel == *items_channel {
                    dispatch_items(&hub, &payload);
                } else if *message.channel == *hints_channel {
                    for line in payload.split('\n') {
                        dispatch_envelope(&hub, line);
                    }
                }
            }
            Err(RecvError::Lagged(missed)) => {
                tracing::warn!(
                    missed,
                    "realtime: fell behind Valkey; clients catch up on their next round"
                );
            }
            Err(RecvError::Closed) => break,
        }
    }
}
