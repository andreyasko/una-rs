//! Scheduled jobs.
//!
//! One worker process at a time is the scheduler: it holds a Postgres
//! session-level advisory lock and queues each due entry as an ordinary job.
//! The job's unique key includes the fire time, so a leadership hand-over
//! can't queue the same occurrence twice. Occurrences missed while no
//! scheduler was running are skipped, not replayed.

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chrono::{DateTime, Utc};
use cron::Schedule;
use serde_json::Value;
use sqlx::PgConnection;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::jobs::{Enqueue, Job};
use crate::module::to_payload;
use crate::state::AppState;

/// Advisory lock key held by the scheduling leader ("unacron").
const LEADER_LOCK: i64 = 0x0075_6e61_6372_6f6e;
const FOLLOWER_RETRY: Duration = Duration::from_secs(15);
/// Upper bound on one sleep, so a lost database session is noticed promptly.
const MAX_IDLE: Duration = Duration::from_secs(30);
/// How soon a fire time that got no id is tried again.
const RETRY_QUEUEING: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct CronSpec {
    pub(crate) name: &'static str,
    schedule: Schedule,
    kind: &'static str,
    payload: Value,
    max_attempts: i32,
}

impl CronSpec {
    pub(crate) fn new<J: Job>(
        name: &'static str,
        expression: &str,
        job: &J,
    ) -> anyhow::Result<Self> {
        let schedule = Schedule::from_str(expression)
            .with_context(|| format!("invalid cron expression `{expression}`"))?;
        Ok(Self {
            name,
            schedule,
            kind: J::KIND,
            payload: to_payload(job)?,
            max_attempts: J::MAX_ATTEMPTS,
        })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The first occurrence strictly after `t`.
    pub fn next_after(&self, t: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.schedule.after(&t).next()
    }

    pub(crate) fn job_for(&self, fire_at: DateTime<Utc>) -> Enqueue {
        Enqueue::raw(self.kind, self.payload.clone(), self.max_attempts).unique_key(format!(
            "cron:{}:{}",
            self.name,
            fire_at.timestamp()
        ))
    }
}

pub(crate) struct Scheduler {
    pub(crate) state: AppState,
    pub(crate) specs: Arc<Vec<CronSpec>>,
}

impl Scheduler {
    pub(crate) async fn run(self, shutdown: CancellationToken) {
        if self.specs.is_empty() {
            return;
        }
        while !shutdown.is_cancelled() {
            // The lock belongs to a session, so the leader keeps one for as
            // long as it leads: from the direct pool, not the requests'.
            match self.state.db().direct().acquire().await {
                Ok(mut conn) => {
                    let leader = sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_lock($1)")
                        .bind(LEADER_LOCK)
                        .fetch_one(&mut *conn)
                        .await;
                    match leader {
                        Ok(true) => {
                            info!(entries = self.specs.len(), "acquired cron leadership");
                            if let Err(e) = self.lead(&mut conn, &shutdown).await {
                                warn!(error = format!("{e:#}"), "cron leadership lost");
                            }
                            let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
                                .bind(LEADER_LOCK)
                                .execute(&mut *conn)
                                .await;
                        }
                        Ok(false) => {}
                        Err(e) => warn!(error = %e, "failed to contend for cron leadership"),
                    }
                }
                Err(e) => warn!(error = %e, "cron scheduler can't reach the database"),
            }
            tokio::select! {
                () = tokio::time::sleep(FOLLOWER_RETRY) => {}
                () = shutdown.cancelled() => {}
            }
        }
    }

    async fn lead(
        &self,
        conn: &mut PgConnection,
        shutdown: &CancellationToken,
    ) -> anyhow::Result<()> {
        let clock = self.state.clock();
        // Per entry: a fire time that couldn't be queued stays due.
        let mut queued = vec![clock.now(); self.specs.len()];
        loop {
            let now = clock.now();
            let mut held_up = false;
            for (spec, queued) in self.specs.iter().zip(&mut queued) {
                while let Some(fire_at) = spec.next_after(*queued).filter(|f| *f <= now) {
                    match spec.job_for(fire_at).send(conn, self.state.ids()).await {
                        Ok(_) => *queued = fire_at,
                        // No id to give the job right now. Ending
                        // leadership over it would skip this fire time:
                        // whoever leads next starts from its own present.
                        Err(una_core::Error::Unavailable { .. }) => {
                            held_up = true;
                            break;
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                if !held_up {
                    *queued = now.max(*queued);
                }
            }

            let wait = if held_up {
                RETRY_QUEUEING
            } else {
                self.specs
                    .iter()
                    .filter_map(|s| s.next_after(now))
                    .min()
                    .and_then(|next| (next - clock.now()).to_std().ok())
                    .unwrap_or(MAX_IDLE)
                    .min(MAX_IDLE)
            };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = shutdown.cancelled() => return Ok(()),
            }
            // The lock lives as long as this session; make sure it's still alive.
            sqlx::query("SELECT 1").execute(&mut *conn).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::builtin::PruneOutbox;

    #[test]
    fn computes_next_occurrence_in_utc() {
        let spec = CronSpec::new("t", "0 15 3 * * *", &PruneOutbox).unwrap();
        let t = Utc.with_ymd_and_hms(2026, 11, 3, 3, 15, 0).unwrap();
        assert_eq!(
            spec.next_after(t),
            Some(Utc.with_ymd_and_hms(2026, 11, 4, 3, 15, 0).unwrap())
        );
    }

    #[test]
    fn rejects_bad_expressions() {
        assert!(CronSpec::new("t", "every day", &PruneOutbox).is_err());
    }
}
