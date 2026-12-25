//! `payments.json` in a member's export: what the account bought, its
//! subscriptions, and what was refunded. Never the provider's ids, which
//! are the site's to look up, nor who of the staff refunded and what reason they
//! chose.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct PaymentsExport;

impl ExportSource for PaymentsExport {
    fn name(&self) -> &'static str {
        "payments"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let account = scope.account.get();
            let orders = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', o.id::text, 'profile', o.profile_id::text, 'status', o.status,
                       'item_kind', o.item_kind, 'item', o.item_id::text, 'title', o.title,
                       'amount', o.amount, 'currency', o.currency,
                       'period_unit', o.period_unit, 'period_count', o.period_count,
                       'recurring', o.recurring, 'trial_days', o.trial_days,
                       'subscription', o.subscription_id::text, 'created_at', o.created_at,
                       'paid_at', o.paid_at, 'starts_at', o.starts_at,
                       'refunded_amount', o.refunded_amount, 'refunded_at', o.refunded_at,
                       'failure', o.failure,
                       'role', t.role, 'role_from', t.starts_at, 'role_until', t.ends_at,
                       'role_ended_at', t.ended_at
                   ) ORDER BY o.id), '[]') AS "rows!"
                   FROM payment_orders o LEFT JOIN role_terms t ON t.order_id = o.id
                   WHERE o.account_id = $1"#,
                account,
            )
            .fetch_one(db)
            .await?;
            let subscriptions = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', id::text, 'order', order_id::text, 'profile', profile_id::text,
                       'status', status, 'item_kind', item_kind, 'item', item_id::text,
                       'title', title, 'amount', amount, 'currency', currency,
                       'period_unit', period_unit, 'period_count', period_count,
                       'cancel_at_period_end', cancel_at_period_end,
                       'current_period_end', current_period_end, 'trial_end', trial_end,
                       'starts_at', starts_at, 'created_at', created_at, 'ended_at', ended_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM payment_subscriptions WHERE account_id = $1"#,
                account,
            )
            .fetch_one(db)
            .await?;
            let refunds = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', r.id::text, 'order', r.order_id::text, 'amount', r.amount,
                       'currency', r.currency, 'status', r.status,
                       'created_at', r.created_at
                   ) ORDER BY r.id), '[]') AS "rows!"
                   FROM payment_refunds r JOIN payment_orders o ON o.id = r.order_id
                   WHERE o.account_id = $1"#,
                account,
            )
            .fetch_one(db)
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({
                    "orders": orders,
                    "subscriptions": subscriptions,
                    "refunds": refunds,
                }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
