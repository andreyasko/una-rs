//! The kernel's own module: retention of processed outbox events and dead jobs.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_core::FieldError;

use crate::jobs::{Job, in_batches};
use crate::module::{Manifest, Module, Registrar};
use crate::settings::SettingsGroup;
use crate::state::AppState;

/// Rows deleted per statement when old ones are pruned, and how long one
/// prune goes on: what's left waits for its next run.
const PRUNE_BATCH: i64 = 5_000;
const PRUNE_BUDGET: Duration = Duration::from_mins(1);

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
        r.settings::<SiteSettings>();
        r.job::<PruneRateLimits>();
        r.cron("kernel.prune_rate_limits", "0 30 * * * *", PruneRateLimits);
        r.job::<PruneOutbox>();
        r.job::<PruneDeadJobs>();
        r.cron("kernel.prune_outbox", "0 15 3 * * *", PruneOutbox);
        r.cron("kernel.prune_dead_jobs", "0 45 3 * * *", PruneDeadJobs);
        r.job::<crate::idempotency::PruneIdempotencyKeys>();
        r.job::<crate::workflow::WorkflowRunJob>();
        r.cron(
            "kernel.prune_idempotency_keys",
            "0 20 * * * *",
            crate::idempotency::PruneIdempotencyKeys,
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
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
        in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM outbox WHERE id IN (
                     SELECT id FROM outbox
                     WHERE dispatched_at < now() - make_interval(days => $1)
                     LIMIT $2
                 )",
                days,
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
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
        in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
            // `status` is asked again outside the batch: a job an admin
            // retries while this waits for its row is no longer dead.
            let done = sqlx::query!(
                "DELETE FROM jobs WHERE status = 'dead' AND id IN (
                     SELECT id FROM jobs
                     WHERE status = 'dead' AND updated_at < now() - make_interval(days => $1)
                     LIMIT $2
                 )",
                days,
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}

/// Site-wide identity shown to people, for example in emails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct SiteSettings {
    pub name: String,
    /// The site's default language: one it serves. Naming a built-in
    /// language nobody has switched on or off (`ru`) serves it.
    pub default_locale: String,
}

impl Default for SiteSettings {
    fn default() -> Self {
        Self {
            name: "UNA".into(),
            default_locale: "en".into(),
        }
    }
}

impl SettingsGroup for SiteSettings {
    const KEY: &'static str = "site";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let length = self.name.chars().count();
        if (1..=100).contains(&length) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "name",
                "invalid_length",
                "Must be 1 to 100 characters.",
            )])
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneRateLimits;

impl Job for PruneRateLimits {
    const KIND: &'static str = "kernel.prune_rate_limits";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM rate_limits WHERE (key, window_start) IN (
                     SELECT key, window_start FROM rate_limits
                     WHERE window_start < now() - interval '1 day' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}
