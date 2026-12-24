use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;
use utoipa::ToSchema;

/// The charge of a subscription's renewal, or its first after a trial,
/// failed; the provider tries again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChargeFailed {
    pub profile_id: Id,
    pub notice: ChargeFailedNotice,
}

impl DomainEvent for ChargeFailed {
    const TYPE: &'static str = "payments.charge_failed";
}

/// A subscription's charge is coming that its buyer may not expect
/// (docs/payments.md, "Mails").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenewalAhead {
    pub profile_id: Id,
    pub notice: RenewalAheadNotice,
}

impl DomainEvent for RenewalAhead {
    const TYPE: &'static str = "payments.renewal_ahead";
}

/// `data` of a `payments.charge_failed` notification.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChargeFailedNotice {
    pub subscription_id: Id,
    /// What it was sold as.
    pub title: String,
    /// What the charge was for, in the currency's minor unit.
    pub amount: i64,
    /// ISO 4217.
    pub currency: String,
}

/// `data` of a `payments.renewal_ahead` notification.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RenewalAheadNotice {
    pub subscription_id: Id,
    /// What it was sold as.
    pub title: String,
    /// What will be charged, in the currency's minor unit.
    pub amount: i64,
    /// ISO 4217.
    pub currency: String,
    pub charges_at: DateTime<Utc>,
    /// It is the first charge: a free trial, or the wait for other paid
    /// time to end, is over then.
    pub first: bool,
}
