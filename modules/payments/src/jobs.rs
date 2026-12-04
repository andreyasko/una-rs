use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::jobs::in_batches;
use una_kernel::{AppState, Enqueue, Job};

use crate::orders;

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

/// Looks at orders whose checkout should have closed: one whose checkout
/// was never opened fails, the others are settled with the provider
/// (expired, or paid if a webhook was missed). One the provider still
/// can't settle is asked about for 3 days, after which it waits for a
/// webhook or staff. Forgets provider events after 30 days, by when
/// Stripe has stopped sending them again.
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
