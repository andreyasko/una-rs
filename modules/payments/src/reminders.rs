//! Reminders of a charge that is coming (docs/payments.md, "Mails"): the
//! first after a free trial or a deferred start, and the renewals of long
//! periods. A monthly renewal has none: it comes too often to forget, and
//! each has its receipt.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::{AppState, Job};

use crate::PaymentsSettings;
use crate::events::{RenewalAhead, RenewalAheadNotice};
use crate::mails::{self, Mail};

/// Subscriptions reminded of per transaction.
const BATCH: i64 = 100;

/// How long a run goes on; the next takes the rest.
const BUDGET: Duration = Duration::from_mins(1);

/// Reminds the buyers of subscriptions that will be charged within
/// `renewal_reminder_days`: once for each charge, by a mail and in
/// the app.
#[derive(Debug, Serialize, Deserialize)]
pub struct Remind;

impl Job for Remind {
    const KIND: &'static str = "payments.remind";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let days = state
            .settings()
            .get::<PaymentsSettings>()
            .renewal_reminder_days;
        if days == 0 {
            return Ok(());
        }
        let started = Instant::now();
        while remind(&state, i32::from(days)).await? == BATCH as usize && started.elapsed() < BUDGET
        {
        }
        Ok(())
    }
}

/// Claims and reminds of one batch; answers how many it held.
async fn remind(state: &AppState, days: i32) -> anyhow::Result<usize> {
    let mut tx = state.db().rw().begin().await?;
    // A first charge is told of `days` ahead, or halfway through a shorter
    // wait, so a week's trial isn't told of as it begins; one of two days
    // or less only by the mail that began it. A renewal is told of when its
    // period is half a year or longer.
    let due = sqlx::query!(
        r#"UPDATE payment_subscriptions SET reminded_for = current_period_end
           WHERE id IN (
               SELECT id FROM payment_subscriptions
               WHERE status IN ('trialing', 'active') AND NOT cancel_at_period_end
                 AND current_period_end > now()
                 AND current_period_end <= now() + make_interval(days => $1)
                 AND reminded_for IS DISTINCT FROM current_period_end
                 AND CASE WHEN status = 'trialing'
                          THEN current_period_end - created_at > interval '2 days'
                               AND current_period_end - now() <= (current_period_end - created_at) / 2
                          ELSE period_count >= CASE period_unit WHEN 'day' THEN 180 WHEN 'week' THEN 26
                                                                WHEN 'month' THEN 6 ELSE 1 END
                     END
               ORDER BY current_period_end LIMIT $2
               FOR UPDATE SKIP LOCKED)
           RETURNING id AS "id: Id", account_id AS "account_id: Id", profile_id AS "profile_id: Id",
                     title, amount, currency, current_period_end, status = 'trialing' AS "first!""#,
        days,
        BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    let count = due.len();
    for row in due {
        let mail = Mail::ChargeAhead {
            subscription: row.id,
            charges_at: row.current_period_end,
        };
        mails::queue(&mut tx, state, row.account_id, mail).await?;
        if let Some(profile_id) = row.profile_id {
            let event = RenewalAhead {
                profile_id,
                notice: RenewalAheadNotice {
                    subscription_id: row.id,
                    title: row.title,
                    amount: row.amount,
                    currency: row.currency,
                    charges_at: row.current_period_end,
                    first: row.first,
                },
            };
            una_kernel::publish(&mut tx, state.ids(), &event).await?;
        }
    }
    tx.commit().await?;
    Ok(count)
}
