//! The audit log (`admin_audit`): who did what, to whom, and why
//! (docs/access-model.md, "The audit log").
//!
//! A row is written in the transaction of the change it records
//! ([`Record::write_in`]), so a change without its record can't commit,
//! and a read of private data writes its row before the data is served.
//! Rows are append-only: the database refuses to change one, or to remove
//! one before `audit.retention_days` have passed (a trigger, and a site
//! may also withhold UPDATE and DELETE from the application's role;
//! docs/upgrade.md). Retention removes old rows in batches
//! ([`PruneAudit`]).

use std::net::IpAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use una_core::{FieldError, Id, IdGenerator, Result};
use una_kernel::{AppState, Job, SettingsGroup};
use utoipa::ToSchema;

/// Whom a row is about. An item's or a profile's account is filled in
/// from the profile when it isn't given, so that everything recorded about
/// one person is found by their account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Subject {
    pub account: Option<Id>,
    pub profile: Option<Id>,
    pub item: Option<Id>,
}

impl Subject {
    pub fn account(account: Id) -> Self {
        Self {
            account: Some(account),
            ..Self::default()
        }
    }

    pub fn profile(profile: Id) -> Self {
        Self {
            profile: Some(profile),
            ..Self::default()
        }
    }

    /// An item and the profile that wrote it.
    pub fn item(item: Id, author: Option<Id>) -> Self {
        Self {
            item: Some(item),
            profile: author,
            ..Self::default()
        }
    }
}

/// One row of the audit log.
#[derive(Debug, Clone, Default)]
pub struct Record<'a> {
    /// `<family>.<what>`: `role.grant`, `moderation.approve`,
    /// `elevation.read`.
    pub action: &'a str,
    pub target: String,
    pub details: Value,
    /// The account that acted; `None` for the command line, an import or
    /// the site itself, which `details.by` names.
    pub account: Option<Id>,
    /// The profile it acted as.
    pub profile: Option<Id>,
    pub ip: Option<IpAddr>,
    pub subject: Subject,
    /// The elevation a read of private data was made under.
    pub elevation: Option<Id>,
}

impl Record<'_> {
    /// Writes the row in the caller's transaction and answers its id.
    pub async fn write_in(&self, conn: &mut PgConnection, ids: &IdGenerator) -> Result<Id> {
        let id = ids.next_id()?;
        let details = match &self.details {
            Value::Null => json!({}),
            other => other.clone(),
        };
        sqlx::query!(
            r#"INSERT INTO admin_audit
                   (id, account_id, profile_id, action, target, details, ip,
                    subject_account_id, subject_profile_id, subject_item_id, elevation_id)
               VALUES ($1, $2, $3, $4, $5, $6, $7,
                       COALESCE($8, (SELECT account_id FROM profiles WHERE id = $9)), $9, $10, $11)"#,
            id.get(),
            self.account.map(Id::get),
            self.profile.map(Id::get),
            self.action,
            self.target,
            details,
            self.ip.map(|ip| ip.to_string()),
            self.subject.account.map(Id::get),
            self.subject.profile.map(Id::get),
            self.subject.item.map(Id::get),
            self.elevation.map(Id::get),
        )
        .execute(conn)
        .await?;
        Ok(id)
    }
}

/// How long the audit log keeps what it records. The log holds personal
/// data (who read whose messages, from which address), so it has a
/// retention like any other. Owners only, as how Studio is guarded is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct AuditSettings {
    /// Days a row is kept, 30 to 3650; older rows are removed daily
    /// (`acl.prune_audit`). The database reads the same value: it refuses
    /// to remove a younger row, whoever asks.
    pub retention_days: u32,
}

impl Default for AuditSettings {
    fn default() -> Self {
        Self {
            retention_days: DEFAULT_RETENTION_DAYS,
        }
    }
}

pub const DEFAULT_RETENTION_DAYS: u32 = 400;
/// The bounds the database holds `retention_days` to as well
/// (`audit_retention_days()`).
pub const RETENTION_DAYS: std::ops::RangeInclusive<u32> = 30..=3650;

impl SettingsGroup for AuditSettings {
    const KEY: &'static str = "audit";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        if RETENTION_DAYS.contains(&self.retention_days) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "retention_days",
                "out_of_range",
                "Keep rows for 30 to 3650 days.",
            )])
        }
    }
}

/// Rows removed per statement, and how long one run goes on.
pub const PRUNE_BATCH: i32 = 1_000;
const PRUNE_BUDGET: Duration = Duration::from_secs(20);

/// Removes audit rows older than `audit.retention_days`, daily, in
/// batches; what a run leaves waits for the next. Removing what is
/// already gone removes nothing, so a run delivered twice is one run.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PruneAudit;

impl Job for PruneAudit {
    const KIND: &'static str = "acl.prune_audit";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let removed = prune_audit(state.db()).await?;
        if removed > 0 {
            tracing::info!(removed, "pruned audit rows past their retention");
        }
        Ok(())
    }
}

/// One retention run ([`PruneAudit`]): answers how many rows went.
pub async fn prune_audit(db: &una_db::Db) -> anyhow::Result<u64> {
    una_kernel::jobs::in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
        let removed = sqlx::query_scalar!(r#"SELECT audit_prune($1) AS "removed!""#, PRUNE_BATCH)
            .fetch_one(db.rw())
            .await?;
        Ok(u64::try_from(removed).unwrap_or(0))
    })
    .await
}
