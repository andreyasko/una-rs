use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::jobs::in_batches;
use una_kernel::{AppState, Enqueue, Job};

use crate::{orders, refunds, subscriptions, terms};

/// Settles an order with what the provider says of it: queued by the
/// webhook, once per event, and by [`Lapse`] for checkouts left open.
/// Settling twice changes nothing.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SettleOrder {
    pub(crate) order: Id,
    /// The provider said a delayed payment failed.
    #[serde(default)]
    pub(crate) failed: bool,
}

impl Job for SettleOrder {
    const KIND: &'static str = "payments.settle_order";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        orders::settle(&state, self.order, self.failed).await?;
        Ok(())
    }
}

/// Delivers a subscription's renewal: queued by `invoice.paid`, once per
/// event. Delivering an invoice twice changes nothing.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct RenewSubscription {
    /// The provider's invoice (`in_…`).
    pub(crate) invoice: String,
}

impl Job for RenewSubscription {
    const KIND: &'static str = "payments.renew_subscription";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        subscriptions::renew(&state, &self.invoice).await?;
        Ok(())
    }
}

/// Reads a subscription back from the provider: queued by its events and a
/// failed charge, and by [`Lapse`] for one past its period.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SyncSubscription {
    /// The provider's subscription (`sub_…`).
    pub(crate) subscription: String,
}

impl Job for SyncSubscription {
    const KIND: &'static str = "payments.sync_subscription";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        subscriptions::sync(&state, &self.subscription).await?;
        Ok(())
    }
}

/// Ends a subscription at the provider now: its profile is gone, its item
/// was refused, or it duplicates another.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CancelSubscription {
    pub(crate) subscription: String,
}

impl Job for CancelSubscription {
    const KIND: &'static str = "payments.cancel_subscription";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        subscriptions::cancel_now(&state, &self.subscription).await?;
        Ok(())
    }
}

/// Starts a role term bought while other paid time ran, when that time
/// ends: queued for then, and by [`Lapse`] for one that is due. Starting
/// one twice changes nothing.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct StartTerm {
    pub(crate) order: Id,
}

impl Job for StartTerm {
    const KIND: &'static str = "payments.start_term";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        terms::start(&state, self.order).await?;
        Ok(())
    }
}

/// Makes a subscription end with its paid period: the buyer bought another
/// role to start then.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct StopRenewing {
    pub(crate) subscription: String,
}

impl Job for StopRenewing {
    const KIND: &'static str = "payments.stop_renewing";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        subscriptions::stop_renewing(&state, &self.subscription).await?;
        Ok(())
    }
}

/// Reads a refund back from the provider and applies it to its order:
/// queued by the provider's refund events, once per event. Applying one
/// twice changes nothing.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SyncRefund {
    /// The provider's refund (`re_…`).
    pub(crate) refund: String,
}

impl Job for SyncRefund {
    const KIND: &'static str = "payments.sync_refund";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        refunds::sync(&state, &self.refund).await?;
        Ok(())
    }
}

/// Looks at orders whose checkout should have closed: one whose checkout
/// was never opened fails, the others are settled with the provider
/// (expired, or paid if a webhook was missed). One the provider still
/// can't settle is asked about for 3 days, after which it waits for a
/// webhook or staff. A live subscription an hour past its period is read
/// back from the provider, so a renewal or an end whose webhook was missed
/// still counts. Queued role terms that are due start. Forgets provider
/// events after 30 days, by when Stripe
/// has stopped sending them again.
#[derive(Debug, Serialize, Deserialize)]
pub struct Lapse;

/// Orders settled per run; the next run takes the rest.
const SETTLE_PER_RUN: i64 = 500;

impl Job for Lapse {
    const KIND: &'static str = "payments.lapse";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let db = state.db().rw();
        in_batches(1_000, Duration::from_secs(20), || async {
            sqlx::query!(
                "UPDATE payment_orders SET status = 'failed', failure = 'checkout_not_opened'
                 WHERE id IN (SELECT id FROM payment_orders
                              WHERE status = 'pending' AND checkout_ref IS NULL
                                AND expires_at < now() - interval '10 minutes'
                              LIMIT 1000)",
            )
            .execute(db)
            .await
            .map(|r| r.rows_affected())
        })
        .await?;
        let lapsed = sqlx::query_scalar!(
            r#"SELECT id AS "id: Id" FROM payment_orders
               WHERE status = 'pending' AND checkout_ref IS NOT NULL
                 AND expires_at < now() - interval '10 minutes'
                 AND expires_at > now() - interval '3 days'
               ORDER BY expires_at LIMIT $1"#,
            SETTLE_PER_RUN,
        )
        .fetch_all(db)
        .await?;
        if !lapsed.is_empty() {
            let jobs = lapsed
                .into_iter()
                .map(|order| {
                    Ok(Enqueue::new(&SettleOrder {
                        order,
                        failed: false,
                    })?
                    .unique_key(format!("payments.settle_order:{order}")))
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            let mut conn = db.acquire().await?;
            Enqueue::send_all(jobs, &mut conn, state.ids()).await?;
        }
        // Each is asked about at most hourly, longest unasked first, so one
        // Stripe never ends can't keep the others waiting.
        let overdue = sqlx::query_scalar!(
            "UPDATE payment_subscriptions SET updated_at = now()
             WHERE id IN (SELECT id FROM payment_subscriptions
                          WHERE status <> 'ended' AND current_period_end < now() - interval '1 hour'
                            AND updated_at < now() - interval '1 hour'
                          ORDER BY updated_at LIMIT $1)
             RETURNING provider_ref",
            SETTLE_PER_RUN,
        )
        .fetch_all(db)
        .await?;
        if !overdue.is_empty() {
            let jobs = overdue
                .into_iter()
                .map(|subscription| {
                    let key = format!("payments.sync_subscription:{subscription}");
                    Ok(Enqueue::new(&SyncSubscription { subscription })?.unique_key(key))
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            let mut conn = db.acquire().await?;
            Enqueue::send_all(jobs, &mut conn, state.ids()).await?;
        }
        let due = sqlx::query_scalar!(
            r#"SELECT order_id AS "order: Id" FROM role_terms
               WHERE queued AND ended_at IS NULL AND starts_at <= now()
               ORDER BY starts_at LIMIT $1"#,
            SETTLE_PER_RUN,
        )
        .fetch_all(db)
        .await?;
        if !due.is_empty() {
            let jobs = due
                .into_iter()
                .map(|order| {
                    Ok(Enqueue::new(&StartTerm { order })?
                        .unique_key(format!("payments.start_term:{order}")))
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            let mut conn = db.acquire().await?;
            Enqueue::send_all(jobs, &mut conn, state.ids()).await?;
        }
        in_batches(1_000, Duration::from_secs(20), || async {
            sqlx::query!(
                "DELETE FROM payment_events
                 WHERE (provider, event_id) IN (
                     SELECT provider, event_id FROM payment_events
                     WHERE received_at < now() - interval '30 days' LIMIT 1000)",
            )
            .execute(db)
            .await
            .map(|r| r.rows_affected())
        })
        .await?;
        Ok(())
    }
}
