//! Typed domain events through a transactional outbox.
//!
//! [`publish`] writes an event in the same transaction as the change that
//! caused it, so an event exists exactly when its change commits. The
//! dispatcher then turns every event into one job per subscriber; each
//! subscriber retries independently and sees the event at least once.
//! Events are facts about the past: subscribers react to them, they never
//! veto or rewrite the change.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::warn;
use una_core::{Id, IdGenerator};

use crate::jobs::{Enqueue, JobEntry};
use crate::state::AppState;

const BATCH: i64 = 200;
pub(crate) const SUBSCRIBER_MAX_ATTEMPTS: i32 = 10;

pub trait DomainEvent: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Unique, stable name, prefixed with the module name: `posts.created`.
    const TYPE: &'static str;
}

/// An event as a subscriber receives it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope<E> {
    /// Outbox id: unique per event, so subscribers can deduplicate.
    pub id: Id,
    pub event: E,
}

/// Records `event` in the outbox on `conn`, normally the transaction that
/// makes the change.
pub async fn publish<E: DomainEvent>(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    event: &E,
) -> anyhow::Result<Id> {
    let id = crate::node::patient_id(ids).await?;
    let payload = serde_json::to_value(event).context("encoding event")?;
    sqlx::query!(
        "INSERT INTO outbox (id, event_type, payload, trace) VALUES ($1, $2, $3, $4)",
        id.get(),
        E::TYPE,
        payload,
        crate::trace::current(),
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query("SELECT pg_notify('una_outbox', '')")
        .execute(&mut *conn)
        .await?;
    Ok(id)
}

/// Any event, as an [`on_any`](crate::Registrar::on_any) subscriber gets it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnyEvent {
    pub id: Id,
    pub event_type: String,
    pub event: serde_json::Value,
}

pub(crate) type EventFilter = Arc<dyn Fn(&AppState, &str) -> bool + Send + Sync>;

pub(crate) struct AnySubscriber {
    pub(crate) subscriber: Subscriber,
    pub(crate) wants: EventFilter,
}

#[derive(Debug, Clone)]
pub(crate) struct Subscriber {
    pub(crate) kind: String,
    pub(crate) max_attempts: i32,
}

pub(crate) fn subscriber_entry<E, F, Fut>(f: F) -> JobEntry
where
    E: DomainEvent,
    F: Fn(AppState, Envelope<E>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
{
    let f = Arc::new(f);
    JobEntry {
        max_attempts: SUBSCRIBER_MAX_ATTEMPTS,
        heavy: false,
        handler: Arc::new(move |state, payload| {
            let f = f.clone();
            Box::pin(async move {
                let envelope: Envelope<E> =
                    serde_json::from_value(payload).context("decoding event")?;
                f(state, envelope).await
            })
        }),
    }
}

pub(crate) struct Dispatcher {
    pub(crate) state: AppState,
    pub(crate) subscribers: Arc<HashMap<&'static str, Vec<Subscriber>>>,
    pub(crate) any_subscribers: Arc<Vec<AnySubscriber>>,
    pub(crate) wake: Arc<Notify>,
}

impl Dispatcher {
    pub(crate) async fn run(self, shutdown: CancellationToken) {
        let poll = Duration::from_millis(self.state.config().worker.poll_interval_ms);
        while !shutdown.is_cancelled() {
            match self.dispatch_batch().await {
                Ok(n) if n as i64 >= BATCH => continue,
                Ok(_) => tokio::select! {
                    () = self.wake.notified() => {}
                    () = tokio::time::sleep(poll) => {}
                    () = shutdown.cancelled() => {}
                },
                Err(e) => {
                    warn!(error = format!("{e:#}"), "failed to dispatch events");
                    tokio::select! {
                        () = tokio::time::sleep(poll) => {}
                        () = shutdown.cancelled() => {}
                    }
                }
            }
        }
    }

    /// Fans one batch of pending events out to subscriber jobs. Returns the
    /// number of events dispatched.
    pub(crate) async fn dispatch_batch(&self) -> anyhow::Result<usize> {
        let mut tx = self.state.db().rw().begin().await?;
        let events = sqlx::query!(
            r#"SELECT id AS "id: Id", event_type, payload, trace FROM outbox
               WHERE dispatched_at IS NULL
               ORDER BY id
               LIMIT $1
               FOR UPDATE SKIP LOCKED"#,
            BATCH,
        )
        .fetch_all(&mut *tx)
        .await?;
        if events.is_empty() {
            return Ok(0);
        }

        let mut jobs = Vec::new();
        for event in &events {
            for subscriber in self
                .subscribers
                .get(event.event_type.as_str())
                .into_iter()
                .flatten()
            {
                jobs.push(
                    Enqueue::raw(
                        subscriber.kind.clone(),
                        json!({ "id": event.id, "event": event.payload }),
                        subscriber.max_attempts,
                    )
                    .unique_key(format!("{}:{}", subscriber.kind, event.id))
                    .queued_in(event.trace.clone()),
                );
            }
            for any in self.any_subscribers.iter() {
                if !(any.wants)(&self.state, &event.event_type) {
                    continue;
                }
                let payload = AnyEvent {
                    id: event.id,
                    event_type: event.event_type.clone(),
                    event: event.payload.clone(),
                };
                jobs.push(
                    Enqueue::raw(
                        any.subscriber.kind.clone(),
                        serde_json::to_value(&payload)?,
                        any.subscriber.max_attempts,
                    )
                    .unique_key(format!("{}:{}", any.subscriber.kind, event.id))
                    .queued_in(event.trace.clone()),
                );
            }
        }
        // In one statement: this transaction holds the batch's rows.
        Enqueue::send_all(jobs, &mut tx, self.state.ids()).await?;
        let ids: Vec<i64> = events.iter().map(|e| e.id.get()).collect();
        sqlx::query!(
            "UPDATE outbox SET dispatched_at = now() WHERE id = ANY($1)",
            &ids
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(events.len())
    }
}
