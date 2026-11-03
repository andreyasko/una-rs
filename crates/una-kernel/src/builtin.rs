//! The kernel's own module: retention of processed outbox events and dead jobs.

use serde::{Deserialize, Serialize};
use una_core::FieldError;

use crate::jobs::Job;
use crate::module::{Manifest, Module, Registrar};
use crate::settings::SettingsGroup;
use crate::state::AppState;

const PRUNE_BATCH: i64 = 5_000;

pub(crate) struct KernelModule;

impl Module for KernelModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "kernel",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<KernelSettings>();
        r.job::<PruneOutbox>();
        r.job::<PruneDeadJobs>();
        r.cron("kernel.prune_outbox", "0 15 3 * * *", PruneOutbox);
        r.cron("kernel.prune_dead_jobs", "0 45 3 * * *", PruneDeadJobs);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KernelSettings {
    /// Days to keep dispatched outbox events.
    pub outbox_retention_days: u32,
    /// Days to keep jobs that exhausted their attempts.
    pub dead_job_retention_days: u32,
}

impl Default for KernelSettings {
    fn default() -> Self {
        Self {
            outbox_retention_days: 7,
            dead_job_retention_days: 30,
        }
    }
}

impl SettingsGroup for KernelSettings {
    const KEY: &'static str = "kernel";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=365).contains(&self.outbox_retention_days) {
            errors.push(FieldError::new(
                "outbox_retention_days",
                "out_of_range",
                "Must be 1 to 365.",
            ));
        }
        if !(1..=3650).contains(&self.dead_job_retention_days) {
            errors.push(FieldError::new(
                "dead_job_retention_days",
                "out_of_range",
                "Must be 1 to 3650.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneOutbox;

impl Job for PruneOutbox {
    const KIND: &'static str = "kernel.prune_outbox";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let days = state
            .settings()
            .get::<KernelSettings>()
            .outbox_retention_days as i32;
        loop {
            let deleted = sqlx::query!(
                "DELETE FROM outbox WHERE id IN (
                     SELECT id FROM outbox
                     WHERE dispatched_at < now() - make_interval(days => $1)
                     LIMIT $2
                 )",
                days,
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?
            .rows_affected();
            if deleted < PRUNE_BATCH as u64 {
                return Ok(());
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneDeadJobs;

impl Job for PruneDeadJobs {
    const KIND: &'static str = "kernel.prune_dead_jobs";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let days = state
            .settings()
            .get::<KernelSettings>()
            .dead_job_retention_days as i32;
        sqlx::query!(
            "DELETE FROM jobs WHERE status = 'dead' AND updated_at < now() - make_interval(days => $1)",
            days,
        )
        .execute(state.db().rw())
        .await?;
        Ok(())
    }
}
