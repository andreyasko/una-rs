//! Refunds (docs/payments.md, "Refunds"): money given back for an order,
//! from Studio or in the provider's dashboard. Both end in [`apply`],
//! which records what the provider says of the refund and, once an order
//! is refunded in full, takes back what it gave and stops its
//! subscription. A partial refund is money only.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::{Record, Subject};
use una_admin::audit_about_in;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_kernel::AppState;
use una_kernel::http::ClientIp;
use utoipa::ToSchema;

use crate::mails::{self, Mail};
use crate::orders::{self, Order, OrderRow};
use crate::stripe::{self, NewRefund};
use crate::{Payments, Refunded, Sellers, subscriptions};

/// Where a refund stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefundStatus {
    /// Asked for; the provider hasn't answered yet.
    Opening,
    Pending,
    /// The buyer has to do something for the money to reach them.
    RequiresAction,
    Succeeded,
    Failed,
    Canceled,
}

impl RefundStatus {
    fn parse(status: &str) -> Self {
        match status {
            "opening" => Self::Opening,
            "requires_action" => Self::RequiresAction,
            "succeeded" => Self::Succeeded,
            "failed" => Self::Failed,
            "canceled" => Self::Canceled,
            _ => Self::Pending,
        }
    }

    /// What una-rs calls the provider's status.
    fn of_remote(status: Option<&str>) -> &'static str {
        match status {
            Some("requires_action") => "requires_action",
            Some("succeeded") => "succeeded",
            Some("failed") => "failed",
            Some("canceled") => "canceled",
            _ => "pending",
        }
    }
}

/// Why money is given back, as the provider records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefundReason {
    Duplicate,
    Fraudulent,
    RequestedByCustomer,
}

impl RefundReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate",
            Self::Fraudulent => "fraudulent",
            Self::RequestedByCustomer => "requested_by_customer",
        }
    }

    fn parse(reason: &str) -> Option<Self> {
        match reason {
            "duplicate" => Some(Self::Duplicate),
            "fraudulent" => Some(Self::Fraudulent),
            "requested_by_customer" => Some(Self::RequestedByCustomer),
            _ => None,
        }
    }
}

/// Money given back for an order.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Refund {
    pub id: Id,
    pub order_id: Id,
    /// In the currency's minor unit.
    pub amount: i64,
    /// ISO 4217.
    pub currency: String,
    pub status: RefundStatus,
    pub reason: Option<RefundReason>,
    /// Who refunded it in Studio; `null` for one made at the provider.
    pub by_account: Option<Id>,
    pub created_at: DateTime<Utc>,
}

/// An order as Studio sees it: the buyer's view, who bought it, why it
/// failed, and its refunds.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AdminOrder {
    pub order: Order,
    /// The buyer's account, kept when they delete it.
    pub account_id: Option<Id>,
    /// The name of the profile it was bought for; `null` once that profile
    /// or its account is deleted.
    pub buyer_name: Option<String>,
    /// That profile's handle, without the `@`; `null` when it has none, and
    /// with the name.
    pub buyer_handle: Option<String>,
    /// Paid in the provider's live mode, not its test mode.
    pub live: bool,
    /// Why a failed order failed, or why a paid one wasn't delivered: a
    /// stable code (`paid_mismatch`, `undelivered`,
    /// `duplicate_subscription`, …).
    pub failure: Option<String>,
    /// Oldest first.
    pub refunds: Vec<Refund>,
}

/// A refund asked for in Studio.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewOrderRefund {
    /// In the order's minor unit; absent for all that is left. Refunding
    /// all of it takes back what the order gave.
    #[serde(default)]
    pub amount: Option<i64>,
    #[serde(default)]
    pub reason: Option<RefundReason>,
}

impl Validate for NewOrderRefund {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        if self.amount.is_some_and(|a| a <= 0) {
            return Err(vec![FieldError::new(
                "amount",
                "out_of_range",
                "Must be more than 0.",
            )]);
        }
        Ok(self)
    }
}

/// Studio's view of orders `ids` (rows loaded), their buyers' names and
/// their refunds read in one query.
pub(crate) async fn admin_views(
    conn: &mut PgConnection,
    rows: &[OrderRow],
) -> Result<Vec<AdminOrder>> {
    let ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
    // A row for each refund of each order, and one with no refund for an
    // order that has none.
    let found = sqlx::query!(
        r#"SELECT o.id AS "order_id: Id",
                  CASE WHEN a.id IS NOT NULL THEN p.display_name END AS buyer_name,
                  CASE WHEN a.id IS NOT NULL THEN p.handle::text END AS buyer_handle,
                  r.id AS "refund?: Id", r.amount AS "amount?", r.currency AS "currency?",
                  r.status AS "status?", r.reason, r.by_account AS "by_account: Id",
                  r.created_at AS "created_at?"
           FROM payment_orders o
           LEFT JOIN profiles p ON p.id = o.profile_id AND p.status <> 'deleted'
           LEFT JOIN accounts a ON a.id = p.account_id AND a.status <> 'deleted'
           LEFT JOIN payment_refunds r ON r.order_id = o.id
           WHERE o.id = ANY($1) ORDER BY o.id, r.id"#,
        &ids,
    )
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let mine = || found.iter().filter(|r| r.order_id == row.id);
            let buyer = mine().next();
            Ok(AdminOrder {
                order: row.view()?,
                account_id: row.account_id,
                buyer_name: buyer.and_then(|b| b.buyer_name.clone()),
                buyer_handle: buyer.and_then(|b| b.buyer_handle.clone()),
                live: row.live,
                failure: row.failure.clone(),
                refunds: mine()
                    .filter_map(|r| {
                        Some(Refund {
                            id: r.refund?,
                            order_id: row.id,
                            amount: r.amount?,
                            currency: r.currency.clone()?,
                            status: RefundStatus::parse(r.status.as_deref()?),
                            reason: r.reason.as_deref().and_then(RefundReason::parse),
                            by_account: r.by_account,
                            created_at: r.created_at?,
                        })
                    })
                    .collect(),
            })
        })
        .collect()
}

/// Studio's view of one order, or `404 order`.
pub(crate) async fn admin_view(conn: &mut PgConnection, id: Id) -> Result<AdminOrder> {
    let row = orders::load(conn, id, false)
        .await?
        .ok_or(Error::not_found("order"))?;
    admin_views(conn, &[row])
        .await?
        .pop()
        .ok_or(Error::not_found("order"))
}

/// Refunds `amount` of a paid order (all that is left when `None`) for
/// `by`, from Studio. A refund the provider never answered is looked for
/// there and sent again with its own key only if it wasn't made, whatever
/// is asked now, and one its event has told of since is answered, so asking
/// again can't refund twice. Answers the order as it now is.
pub(crate) async fn refund(
    state: &AppState,
    by: (Id, ClientIp),
    id: Id,
    input: NewOrderRefund,
) -> Result<AdminOrder> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let db = state.db().rw();
    let mut tx = db.begin().await?;
    let order = orders::load(&mut tx, id, true)
        .await?
        .ok_or(Error::not_found("order"))?;
    if order.status != "paid" {
        return Err(Error::conflict("not_refundable"));
    }
    if already_made(&mut tx, id, input.amount).await? {
        let view = admin_view(&mut tx, id).await?;
        tx.commit().await?;
        return Ok(view);
    }
    let sending = open(state, &mut tx, &order, by.0, input).await?;
    let refund = sending.id;
    // Audited with the refund it opens: an answer may never come.
    let details = json!({
        "refund": refund, "amount": sending.amount, "currency": order.currency,
        "reason": sending.reason, "sent_again": sending.again,
    });
    let subject = Subject {
        account: order.account_id,
        profile: order.profile_id,
        item: None,
    };
    audit_about_in(
        &mut tx,
        state,
        by,
        "payments.refund",
        &id.to_string(),
        details,
        subject,
    )
    .await?;
    tx.commit().await?;
    let payment = match (&order.payment_ref, &order.invoice_ref) {
        (Some(payment), _) => Some(payment.clone()),
        (None, Some(invoice)) => stripe.invoice_payment_intent(invoice).await?,
        (None, None) => None,
    };
    let Some(payment) = payment else {
        fail(db, refund).await?;
        return Err(Error::conflict("payment_unknown"));
    };
    // Stripe forgets a key after a day, so one sent before is looked for.
    // One that can't be looked for stays `opening`: it may have been made.
    let made = if sending.again {
        stripe.refund_made(&payment, refund).await?
    } else {
        None
    };
    let sent = match made {
        Some(remote) => Ok(remote),
        None => send(stripe, &order, &payment, &sending).await,
    };
    let remote = match sent {
        Ok(remote) => remote,
        // Unanswered: it stays `opening`, and the next request goes on
        // with it.
        Err(e @ Error::Unavailable { .. }) => return Err(e),
        Err(e) => {
            fail(db, refund).await?;
            return Err(e);
        }
    };
    let mut tx = db.begin().await?;
    let order = orders::load(&mut tx, id, true)
        .await?
        .ok_or(Error::not_found("order"))?;
    sqlx::query!(
        "UPDATE payment_orders SET payment_ref = COALESCE(payment_ref, $2) WHERE id = $1",
        id.get(),
        payment,
    )
    .execute(&mut *tx)
    .await?;
    apply(state, &mut tx, &order, Some(refund), &remote).await?;
    sqlx::query!(
        "UPDATE payment_refunds SET answered_at = now() WHERE id = $1",
        refund.get(),
    )
    .execute(&mut *tx)
    .await?;
    let view = admin_view(&mut tx, id).await?;
    tx.commit().await?;
    Ok(view)
}

/// Whether this request asks again for a refund of `amount` the provider
/// made and only its event told of: whoever asked was answered `503`, and
/// is answered with it now, once, rather than sent a second refund.
async fn already_made(conn: &mut PgConnection, order: Id, amount: Option<i64>) -> Result<bool> {
    let Some(amount) = amount else {
        return Ok(false);
    };
    let made = sqlx::query!(
        "UPDATE payment_refunds SET answered_at = now()
         WHERE id = (SELECT id FROM payment_refunds
                     WHERE order_id = $1 AND amount = $2 AND by_account IS NOT NULL
                       AND answered_at IS NULL
                       AND status IN ('pending', 'requires_action', 'succeeded')
                     ORDER BY id LIMIT 1)",
        order.get(),
        amount,
    )
    .execute(conn)
    .await?;
    Ok(made.rows_affected() == 1)
}

/// Asks Stripe for a refund of `order`'s `payment`.
async fn send(
    stripe: &stripe::Stripe,
    order: &OrderRow,
    payment: &str,
    sending: &Sending,
) -> Result<stripe::Refund> {
    stripe
        .create_refund(&NewRefund {
            refund: sending.id,
            order: order.id,
            payment_intent: payment,
            amount: sending.amount,
            currency: &order.currency,
            reason: sending.reason.as_deref(),
        })
        .await
}

/// A refund to send to the provider.
struct Sending {
    id: Id,
    amount: i64,
    reason: Option<String>,
    /// It was sent before, and never answered.
    again: bool,
}

/// The refund to send for `order`: one the provider never answered, else
/// a new one for what is asked (all that is left by default).
async fn open(
    state: &AppState,
    conn: &mut PgConnection,
    order: &OrderRow,
    by: Id,
    input: NewOrderRefund,
) -> Result<Sending> {
    let opening = sqlx::query!(
        r#"SELECT id AS "id: Id", amount, reason FROM payment_refunds
           WHERE order_id = $1 AND status = 'opening' ORDER BY id LIMIT 1"#,
        order.id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(match opening {
        Some(r) => Sending {
            id: r.id,
            amount: r.amount,
            reason: r.reason,
            again: true,
        },
        None => {
            let left = order.amount - order.refunded_amount;
            if left <= 0 {
                return Err(Error::conflict("refunded"));
            }
            let amount = input.amount.unwrap_or(left);
            if amount > left {
                return Err(Error::invalid(
                    "amount",
                    "out_of_range",
                    "At most what is left to refund.",
                ));
            }
            let refund = state.new_id()?;
            let reason = input.reason.map(RefundReason::as_str);
            sqlx::query!(
                "INSERT INTO payment_refunds (id, order_id, provider, amount, currency, status, reason,
                                              by_account)
                 VALUES ($1, $2, 'stripe', $3, $4, 'opening', $5, $6)",
                refund.get(),
                order.id.get(),
                amount,
                order.currency,
                reason,
                by.get(),
            )
            .execute(&mut *conn)
            .await?;
            Sending {
                id: refund,
                amount,
                reason: reason.map(str::to_owned),
                again: false,
            }
        }
    })
}

/// Marks a refund the provider refused or couldn't be asked for as failed.
async fn fail(db: &sqlx::PgPool, refund: Id) -> Result<()> {
    sqlx::query!(
        "UPDATE payment_refunds SET status = 'failed', updated_at = now()
         WHERE id = $1 AND status = 'opening'",
        refund.get(),
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Records what the provider says of a refund of `order` (locked, in the
/// caller's transaction), as `local` if una-rs asked for it. Once what was
/// refunded reaches the order's amount, what the order gave is taken back
/// and its subscription stops, once. A refund that fails afterwards gives
/// nothing back: staff grant it again if they want.
pub(crate) async fn apply(
    state: &AppState,
    tx: &mut PgConnection,
    order: &OrderRow,
    local: Option<Id>,
    remote: &stripe::Refund,
) -> Result<()> {
    if !remote.currency.eq_ignore_ascii_case(&order.currency) {
        tracing::error!(order = %order.id, "a refund in another currency than its order's; not applied");
        return Ok(());
    }
    let went_through = record(state, tx, order, local, remote).await?;
    if let Some(refund) = went_through {
        mails::queue(tx, state, order.account_id, Mail::Refunded { refund }).await?;
    }
    let totals = sqlx::query!(
        "UPDATE payment_orders
         SET refunded_amount = (SELECT COALESCE(sum(amount), 0)::bigint FROM payment_refunds
                                WHERE order_id = $1
                                  AND status IN ('pending', 'requires_action', 'succeeded'))
         WHERE id = $1
         RETURNING refunded_amount, refunded_at",
        order.id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if totals.refunded_amount < order.amount || totals.refunded_at.is_some() {
        return Ok(());
    }
    take_back(state, tx, order).await?;
    Record {
        action: "payments.refunded",
        target: order.id.to_string(),
        details: json!({ "by": "payments", "amount": totals.refunded_amount, "currency": order.currency }),
        subject: Subject {
            account: order.account_id,
            profile: order.profile_id,
            item: None,
        },
        ..Record::default()
    }
    .write_in(tx, state.ids())
    .await?;
    Ok(())
}

/// Saves what the provider says of one refund of `order`. What it says may
/// have been read before something newer was saved (an answer slower than
/// the refund's event, two events at once), so a refund the provider ended
/// stays ended, and one that went through is never on its way again.
/// Answers the refund when this is what says it went through.
async fn record(
    state: &AppState,
    tx: &mut PgConnection,
    order: &OrderRow,
    local: Option<Id>,
    remote: &stripe::Refund,
) -> Result<Option<Id>> {
    let status = RefundStatus::of_remote(remote.status.as_deref());
    let amount = stripe::from_stripe_amount(remote.amount, &remote.currency);
    // The order is locked, so nothing else records a refund of it now.
    let before = succeeded(tx, order.id).await?;
    let known = match local {
        Some(id) => {
            sqlx::query!(
                "UPDATE payment_refunds
                 SET provider_ref = $2, amount = $4, updated_at = now(),
                     status = CASE
                         WHEN provider_ref IS NOT NULL AND status IN ('failed', 'canceled')
                             THEN status
                         WHEN status = 'succeeded' AND $3 IN ('pending', 'requires_action')
                             THEN status
                         ELSE $3 END
                 WHERE id = $1 AND order_id = $5",
                id.get(),
                remote.id,
                status,
                amount,
                order.id.get(),
            )
            .execute(&mut *tx)
            .await?
            .rows_affected()
                == 1
        }
        None => false,
    };
    if !known {
        let reason = remote.reason.as_deref().and_then(RefundReason::parse);
        sqlx::query!(
            "INSERT INTO payment_refunds (id, order_id, provider, provider_ref, amount, currency,
                                          status, reason)
             VALUES ($1, $2, 'stripe', $3, $4, $5, $6, $7)
             ON CONFLICT (provider, provider_ref) WHERE provider_ref IS NOT NULL
             DO UPDATE SET amount = EXCLUDED.amount, updated_at = now(),
                 status = CASE
                     WHEN payment_refunds.status IN ('failed', 'canceled')
                         THEN payment_refunds.status
                     WHEN payment_refunds.status = 'succeeded'
                         AND EXCLUDED.status IN ('pending', 'requires_action')
                         THEN payment_refunds.status
                     ELSE EXCLUDED.status END",
            state.new_id()?.get(),
            order.id.get(),
            remote.id,
            amount,
            order.currency,
            status,
            reason.map(RefundReason::as_str),
        )
        .execute(&mut *tx)
        .await?;
    }
    let after = succeeded(tx, order.id).await?;
    Ok(after.into_iter().find(|refund| !before.contains(refund)))
}

/// The refunds of `order` that went through.
async fn succeeded(conn: &mut PgConnection, order: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM payment_refunds WHERE order_id = $1 AND status = 'succeeded'"#,
        order.get(),
    )
    .fetch_all(conn)
    .await?)
}

/// Takes back what `order`, now refunded in full, gave, and stops its
/// subscription.
async fn take_back(state: &AppState, tx: &mut PgConnection, order: &OrderRow) -> Result<()> {
    if let Ok(seller) = state.ext::<Sellers>().get(&order.item_kind) {
        let refunded = Refunded {
            order: order.id,
            item: order.item_id,
            profile: order.profile_id,
        };
        seller.take_back(state, &mut *tx, &refunded).await?;
    }
    sqlx::query!(
        "UPDATE payment_orders SET refunded_at = now() WHERE id = $1",
        order.id.get()
    )
    .execute(&mut *tx)
    .await?;
    if let Some(subscription) = order.subscription_id {
        let live = sqlx::query_scalar!(
            "SELECT provider_ref FROM payment_subscriptions WHERE id = $1 AND status <> 'ended'",
            subscription.get(),
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(reference) = live {
            subscriptions::cancel_later(tx, state, &reference).await?;
        }
    }
    Ok(())
}

/// Applies a refund the provider told of (`refund.created`,
/// `refund.updated`, `refund.failed`): one una-rs asked for, or one made
/// in the provider's dashboard. A refund of a payment that isn't this
/// site's is left.
pub(crate) async fn sync(state: &AppState, reference: &str) -> Result<()> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let remote = stripe.refund(reference).await?;
    let Some(order) = order_of(state, stripe, &remote).await? else {
        return Ok(());
    };
    let mut tx = state.db().rw().begin().await?;
    let Some(row) = orders::load(&mut tx, order, true).await? else {
        return Ok(());
    };
    // A payment that didn't match its order has a refund too, made in the
    // provider's dashboard.
    if row.status != "paid" && row.failure.as_deref() != Some("paid_mismatch") {
        return Ok(());
    }
    let local = remote
        .metadata
        .get("una_refund")
        .and_then(|r| r.parse::<Id>().ok());
    apply(state, &mut tx, &row, local, &remote).await?;
    tx.commit().await?;
    Ok(())
}

/// The order whose payment `remote` gives back: the one una-rs named when
/// it asked for the refund, or the one with its payment, or with the
/// invoice that payment paid. The provider's events come in any order, so
/// a payment una-rs hasn't been told of is settled first: dropping its
/// refund would give what was bought for nothing.
async fn order_of(
    state: &AppState,
    stripe: &stripe::Stripe,
    remote: &stripe::Refund,
) -> Result<Option<Id>> {
    let db = state.db().rw();
    if let Some(named) = remote
        .metadata
        .get("una_order")
        .and_then(|o| o.parse::<Id>().ok())
    {
        let order = sqlx::query_scalar!(
            r#"SELECT id AS "id: Id" FROM payment_orders
               WHERE id = $1 AND provider = 'stripe' AND status = 'paid'"#,
            named.get(),
        )
        .fetch_optional(db)
        .await?;
        if order.is_some() {
            return Ok(order);
        }
    }
    let Some(payment) = &remote.payment_intent else {
        return Ok(None);
    };
    if let Some(order) = with_payment(db, payment).await? {
        return Ok(Some(order));
    }
    if let Some(invoice) = stripe.invoice_of_payment(payment).await? {
        if let Some(order) = with_invoice(db, &invoice, payment).await? {
            return Ok(Some(order));
        }
        subscriptions::renew(state, &invoice).await?;
        return with_invoice(db, &invoice, payment).await;
    }
    if let Some(order) = stripe.order_of_payment(payment).await? {
        orders::settle(state, order, false).await?;
    }
    with_payment(db, payment).await
}

async fn with_payment(db: &sqlx::PgPool, payment: &str) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM payment_orders
           WHERE provider = 'stripe' AND payment_ref = $1"#,
        payment,
    )
    .fetch_optional(db)
    .await?)
}

/// The order of `invoice`, which keeps the payment that paid it.
async fn with_invoice(db: &sqlx::PgPool, invoice: &str, payment: &str) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"UPDATE payment_orders SET payment_ref = COALESCE(payment_ref, $2)
           WHERE provider = 'stripe' AND invoice_ref = $1
           RETURNING id AS "id: Id""#,
        invoice,
        payment,
    )
    .fetch_optional(db)
    .await?)
}
