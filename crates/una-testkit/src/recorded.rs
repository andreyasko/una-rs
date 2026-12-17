//! What a test's requests left for others: the events published, the jobs
//! waiting and the notifications made, read back by type, so a test needn't
//! write SQL against the outbox, the queue or a module's tables.

use serde_json::Value;
use una_core::Id;
use una_kernel::{DomainEvent, Job};

use crate::TestApp;

/// A notification as its recipient's row holds it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Notified {
    pub kind: String,
    pub actor_id: Option<Id>,
    pub object_id: Option<Id>,
    /// How many actors were merged into it.
    pub actors: i32,
    pub data: Value,
    pub read: bool,
}

impl TestApp {
    /// Every `E` published so far, oldest first, whether or not its
    /// subscribers have run.
    pub async fn published<E: DomainEvent>(&self) -> Vec<E> {
        let rows: Vec<Value> =
            sqlx::query_scalar("SELECT payload FROM outbox WHERE event_type = $1 ORDER BY id")
                .bind(E::TYPE)
                .fetch_all(self.state().db().rw())
                .await
                .unwrap();
        rows.into_iter()
            .map(|payload| {
                serde_json::from_value(payload)
                    .unwrap_or_else(|e| panic!("a `{}` that doesn't decode: {e}", E::TYPE))
            })
            .collect()
    }

    /// Every `J` waiting to run (queued, not yet run or due for a retry),
    /// oldest first. Doesn't run them: call [`una_kernel::Kernel::run_pending`]
    /// for that.
    pub async fn queued<J: Job>(&self) -> Vec<J> {
        self.jobs::<J>("queued").await
    }

    /// Every `J` that gave up after its last attempt, oldest first.
    pub async fn dead<J: Job>(&self) -> Vec<J> {
        self.jobs::<J>("dead").await
    }

    async fn jobs<J: Job>(&self, status: &str) -> Vec<J> {
        let rows: Vec<Value> = sqlx::query_scalar(
            "SELECT payload FROM jobs WHERE kind = $1 AND status = $2::job_status ORDER BY id",
        )
        .bind(J::KIND)
        .bind(status)
        .fetch_all(self.state().db().rw())
        .await
        .unwrap();
        rows.into_iter()
            .map(|payload| {
                serde_json::from_value(payload)
                    .unwrap_or_else(|e| panic!("a `{}` that doesn't decode: {e}", J::KIND))
            })
            .collect()
    }

    /// The notifications of `kind` the profile has, newest first. Those a
    /// subscriber makes appear once [`una_kernel::Kernel::run_pending`] has
    /// run. Needs the notify module's tables.
    pub async fn notified(&self, profile: Id, kind: &str) -> Vec<Notified> {
        sqlx::query_as(
            "SELECT kind, actor_id, object_id, actors, data, read_at IS NOT NULL AS read
             FROM notifications WHERE recipient_id = $1 AND kind = $2 ORDER BY id DESC",
        )
        .bind(profile)
        .bind(kind)
        .fetch_all(self.state().db().rw())
        .await
        .unwrap()
    }
}
