//! Subscriptions (docs/payments.md, PAY2): an item bought to renew each
//! period at the provider until cancelled. A paid period holds the item
//! until the period's end and a grace; each renewal the provider charges
//! is an order of its own, delivered once for its invoice. What the
//! provider says is always read back from it before anything changes.

use chrono::{DateTime, Duration as TimeDelta, Utc};
use serde::Serialize;
use serde_json::json;
use sqlx::PgConnection;
use una_acl::{Record, Subject, Term};
use una_core::{Error, Id, Result};
use una_kernel::{AppState, Enqueue};
use utoipa::ToSchema;

use crate::events::{ChargeFailed, ChargeFailedNotice};
use crate::jobs::CancelSubscription;
use crate::mails::{self, Mail};
use crate::orders::{self, Delivery, OrderRow, Period};
use crate::stripe::{self, Session};
use crate::{Payments, Sellers, TrialEnded};

/// Where a subscription stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    /// In its free trial.
    Trialing,
    Active,
    /// A renewal's charge failed; the provider tries again, and the item
    /// stays until the paid period and its grace end.
    PastDue,
    /// Cancelled, or given up after failed charges. It renews no more.
    Ended,
}

impl SubscriptionStatus {
    fn parse(status: &str) -> Self {
        match status {
            "trialing" => Self::Trialing,
            "active" => Self::Active,
            "past_due" => Self::PastDue,
            _ => Self::Ended,
        }
    }
}

/// A subscription, as its buyer sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Subscription {
    pub id: Id,
    pub status: SubscriptionStatus,
    /// The kind of item (`roles.price`) and the item.
    pub item_kind: String,
    pub item_id: Id,
    /// What it was sold as.
    pub title: String,
    /// Each period, in the currency's minor unit.
    pub amount: i64,
    /// ISO 4217.
    pub currency: String,
    pub period: Period,
    /// It ends with the paid period rather than renewing.
    pub cancel_at_period_end: bool,
    /// Paid, or free on trial, until.
    pub current_period_end: DateTime<Utc>,
    pub trial_end: Option<DateTime<Utc>>,
    /// Bought while paid time ran: its first charge, and what it gives,
    /// start then. Until then Stripe calls it a trial, but it gives
    /// nothing free.
    pub starts_at: Option<DateTime<Utc>>,
    /// The profile it holds the item for, kept when that profile is
    /// deleted.
    pub profile_id: Option<Id>,
    pub created_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

pub(crate) struct SubscriptionRow {
    pub(crate) id: Id,
    /// The checkout's.
    pub(crate) order_id: Id,
    pub(crate) account_id: Option<Id>,
    pub(crate) profile_id: Option<Id>,
    pub(crate) item_kind: String,
    pub(crate) item_id: Id,
    pub(crate) item_group: String,
    pub(crate) title: String,
    pub(crate) amount: i64,
    pub(crate) currency: String,
    pub(crate) period_unit: String,
    pub(crate) period_count: i32,
    pub(crate) live: bool,
    pub(crate) provider_ref: String,
    pub(crate) status: String,
    pub(crate) cancel_at_period_end: bool,
    pub(crate) current_period_end: DateTime<Utc>,
    pub(crate) trial_end: Option<DateTime<Utc>>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) ended_at: Option<DateTime<Utc>>,
    pub(crate) starts_at: Option<DateTime<Utc>>,
    /// Changes with every reading from the provider recorded here, which is
    /// how [`lock_current`] tells that one is out of date.
    pub(crate) updated_at: DateTime<Utc>,
}

impl SubscriptionRow {
    pub(crate) fn view(&self) -> Result<Subscription> {
        let term = Term::from_parts(Some(&self.period_unit), Some(self.period_count))?;
        Ok(Subscription {
            id: self.id,
            status: SubscriptionStatus::parse(&self.status),
            item_kind: self.item_kind.clone(),
            item_id: self.item_id,
            title: self.title.clone(),
            amount: self.amount,
            currency: self.currency.clone(),
            period: Period::of(term).ok_or_else(|| {
                Error::Internal(anyhow::anyhow!("a subscription without a period"))
            })?,
            cancel_at_period_end: self.cancel_at_period_end,
            current_period_end: self.current_period_end,
            trial_end: self.trial_end,
            starts_at: self.starts_at,
            profile_id: self.profile_id,
            created_at: self.created_at,
            ended_at: self.ended_at,
        })
    }
}

/// The subscription with `id`, or the one the provider calls `reference`;
/// locked for the caller's transaction when `lock`.
pub(crate) async fn load(
    conn: &mut PgConnection,
    id: Option<Id>,
    reference: Option<&str>,
    lock: bool,
) -> Result<Option<SubscriptionRow>> {
    let id = id.map(Id::get);
    let row = if lock {
        sqlx::query_as!(
            SubscriptionRow,
            r#"SELECT id AS "id: Id", order_id AS "order_id: Id", account_id AS "account_id: Id",
                      profile_id AS "profile_id: Id",
                      item_kind, item_id AS "item_id: Id", item_group, title, amount, currency,
                      period_unit, period_count, live, provider_ref, status, cancel_at_period_end,
                      current_period_end, trial_end, created_at, ended_at, starts_at,
                      updated_at
               FROM payment_subscriptions
               WHERE provider = 'stripe' AND (id = $1 OR provider_ref = $2)
               FOR UPDATE"#,
            id,
            reference,
        )
        .fetch_optional(conn)
        .await?
    } else {
        sqlx::query_as!(
            SubscriptionRow,
            r#"SELECT id AS "id: Id", order_id AS "order_id: Id", account_id AS "account_id: Id",
                      profile_id AS "profile_id: Id",
                      item_kind, item_id AS "item_id: Id", item_group, title, amount, currency,
                      period_unit, period_count, live, provider_ref, status, cancel_at_period_end,
                      current_period_end, trial_end, created_at, ended_at, starts_at,
                      updated_at
               FROM payment_subscriptions
               WHERE provider = 'stripe' AND (id = $1 OR provider_ref = $2)"#,
            id,
            reference,
        )
        .fetch_optional(conn)
        .await?
    };
    Ok(row)
}

/// The days a subscription's item is held past its paid period.
fn grace(state: &AppState) -> TimeDelta {
    TimeDelta::days(i64::from(
        state.ext::<Payments>().config.subscription_grace_days,
    ))
}

/// What una-rs calls the provider's status; `None` for one that isn't
/// settled yet (`incomplete`).
fn local_status(remote: &str) -> Option<&'static str> {
    match remote {
        "trialing" => Some("trialing"),
        "active" => Some("active"),
        "past_due" | "unpaid" | "paused" => Some("past_due"),
        "canceled" | "incomplete_expired" => Some("ended"),
        _ => None,
    }
}

/// What settling a subscription's checkout found.
enum Started {
    /// Recorded; the item is held until `until`.
    Recorded { until: DateTime<Utc> },
    /// The provider hasn't settled it yet; the order stays pending.
    NotYet,
    /// The profile already has a live subscription to the same thing: two
    /// checkouts paid at once. This one is cancelled at the provider.
    Duplicate,
}

/// Records the subscription a checkout made, in the transaction that
/// settles the checkout's order (locked, still pending).
async fn start(
    state: &AppState,
    tx: &mut PgConnection,
    order: &OrderRow,
    session: &Session,
    remote: &stripe::Subscription,
) -> Result<Started> {
    if remote.livemode != order.live {
        tracing::error!(order = %order.id, "a subscription of the other mode; not delivered");
        return Ok(Started::NotYet);
    }
    let (Some(status), Some(period_end)) = (local_status(&remote.status), remote.period_end())
    else {
        return Ok(Started::NotYet);
    };
    let group = order
        .item_group
        .as_deref()
        .ok_or_else(|| Error::Internal(anyhow::anyhow!("a recurring order without a group")))?;
    let (unit, count) = match order.term()? {
        Term::For(unit, count) => (unit.as_str(), count),
        Term::Lifetime => {
            return Err(Error::Internal(anyhow::anyhow!(
                "a recurring order without a period"
            )));
        }
    };
    let id = state.new_id()?;
    let recorded = sqlx::query!(
        "INSERT INTO payment_subscriptions
             (id, order_id, account_id, profile_id, item_kind, item_id, item_group, title, amount,
              currency, period_unit, period_count, provider, live, provider_ref, status,
              cancel_at_period_end, current_period_end, trial_end,
              ended_at, starts_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, 'stripe', $13, $14, $15, $16,
                 $17, $18, CASE WHEN $15 = 'ended' THEN now() END, $19)
         ON CONFLICT DO NOTHING",
        id.get(),
        order.id.get(),
        order.account_id.map(Id::get),
        order.profile_id.map(Id::get),
        order.item_kind,
        order.item_id.get(),
        group,
        order.title,
        order.amount,
        order.currency,
        unit,
        count,
        order.live,
        remote.id,
        status,
        remote.cancel_at_period_end,
        period_end,
        remote.trial_end(),
        order.starts_at,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !recorded {
        return Ok(Started::Duplicate);
    }
    sqlx::query!(
        "UPDATE payment_orders SET subscription_id = $2, invoice_ref = $3 WHERE id = $1",
        order.id.get(),
        id.get(),
        session.invoice,
    )
    .execute(&mut *tx)
    .await?;
    Ok(Started::Recorded {
        until: period_end + grace(state),
    })
}

/// Settles a paid subscription checkout's order, locked and pending, on
/// the caller's transaction: records the subscription and delivers the
/// order until its first period ends. A refused delivery or a duplicate
/// subscription is cancelled at the provider; a duplicate's order stays
/// paid and undelivered, for a refund.
pub(crate) async fn settle_checkout(
    state: &AppState,
    tx: &mut PgConnection,
    order: &OrderRow,
    session: &Session,
    remote: &stripe::Subscription,
) -> Result<()> {
    match start(state, tx, order, session, remote).await? {
        Started::Recorded { until } => {
            let payment = session.payment_intent.clone();
            if orders::paid(state, tx, order, payment, Some(until)).await? == Delivery::Refused {
                cancel_later(tx, state, &remote.id).await?;
            }
        }
        Started::NotYet => {}
        Started::Duplicate => {
            tracing::error!(order = %order.id, "a second subscription to the same thing; cancelled");
            sqlx::query!(
                "UPDATE payment_orders
                 SET status = 'paid', paid_at = now(), failure = 'duplicate_subscription',
                     invoice_ref = $2
                 WHERE id = $1",
                order.id.get(),
                session.invoice,
            )
            .execute(&mut *tx)
            .await?;
            mails::queue(tx, state, order.account_id, Mail::Paid { order: order.id }).await?;
            cancel_later(tx, state, &remote.id).await?;
        }
    }
    Ok(())
}

/// A subscription's row, locked in a transaction, and what the provider
/// says of it, read since the row last changed.
struct Current {
    tx: sqlx::Transaction<'static, sqlx::Postgres>,
    row: SubscriptionRow,
    remote: stripe::Subscription,
}

/// How often a subscription that keeps changing is read again.
const READINGS: usize = 5;

/// Locks the subscription `seen` to record what the provider said of it
/// after that: `remote`. No transaction waits for the provider, so another
/// reading, perhaps a newer one, may have been recorded meanwhile; then the
/// provider is asked again, since nothing says which of the two is newer.
async fn lock_current(
    state: &AppState,
    mut seen: SubscriptionRow,
    mut remote: stripe::Subscription,
) -> Result<Current> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    for _ in 0..READINGS {
        let mut tx = state.db().rw().begin().await?;
        let row = load(&mut tx, Some(seen.id), None, true)
            .await?
            .ok_or(Error::not_found("subscription"))?;
        if row.updated_at == seen.updated_at {
            return Ok(Current { tx, row, remote });
        }
        tx.rollback().await?;
        remote = stripe.subscription(&row.provider_ref).await?;
        seen = row;
    }
    tracing::warn!(subscription = %seen.id, "a subscription changed each time it was read");
    Err(Error::Unavailable {
        reason: "payment_provider_unavailable",
    })
}

/// Copies what the provider says of a subscription onto its row `before`,
/// which [`lock_current`] locked, and tells the buyer what that changed. An
/// ended subscription stays ended.
async fn apply(
    state: &AppState,
    tx: &mut PgConnection,
    before: &SubscriptionRow,
    remote: &stripe::Subscription,
) -> Result<()> {
    let Some(status) = local_status(&remote.status) else {
        return Ok(());
    };
    if before.status == "ended" {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE payment_subscriptions
         SET status = $2, cancel_at_period_end = $3,
             current_period_end = COALESCE($4, current_period_end), trial_end = $5,
             updated_at = now(),
             ended_at = CASE WHEN $2 = 'ended' THEN COALESCE(ended_at, now()) END
         WHERE id = $1",
        before.id.get(),
        status,
        remote.cancel_at_period_end,
        remote.period_end(),
        remote.trial_end(),
    )
    .execute(&mut *tx)
    .await?;
    tell(state, tx, before, status, remote).await
}

/// Tells the buyer of what just became of the subscription `before`: its
/// charge failed (once, not for each try), it was cancelled, or it ended.
/// One that ends when its cancellation said it would has been told of.
async fn tell(
    state: &AppState,
    tx: &mut PgConnection,
    before: &SubscriptionRow,
    status: &str,
    remote: &stripe::Subscription,
) -> Result<()> {
    let subscription = before.id;
    if status == "ended" {
        // Stripe may end it a moment before una-rs's clock says so.
        let as_told = before.cancel_at_period_end
            && before.current_period_end <= state.clock().database_now() + TimeDelta::hours(1);
        if !as_told {
            let unpaid = before.status == "past_due" && !remote.ended_on_request();
            let mail = Mail::Ended {
                subscription,
                unpaid,
            };
            mails::queue(tx, state, before.account_id, mail).await?;
        }
        return Ok(());
    }
    if remote.cancel_at_period_end && !before.cancel_at_period_end {
        let mail = Mail::Cancelled { subscription };
        mails::queue(tx, state, before.account_id, mail).await?;
    }
    if status == "past_due" && before.status != "past_due" {
        let mail = Mail::ChargeFailed { subscription };
        mails::queue(tx, state, before.account_id, mail).await?;
        if let Some(profile_id) = before.profile_id {
            let event = ChargeFailed {
                profile_id,
                notice: ChargeFailedNotice {
                    subscription_id: subscription,
                    title: before.title.clone(),
                    amount: before.amount,
                    currency: before.currency.clone(),
                },
            };
            una_kernel::publish(tx, state.ids(), &event).await?;
        }
    }
    Ok(())
}

/// Delivers a renewal the provider charged: `invoice` is told by
/// `invoice.paid`, or found by [`sync`]. Each invoice is an order of its
/// own, delivered once; the subscription's first invoice came with its
/// checkout. The item is held until the period the invoice paid for ends,
/// and its grace.
pub(crate) async fn renew(state: &AppState, invoice: &str) -> Result<()> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let invoice = stripe.invoice(invoice).await?;
    if invoice.status.as_deref() != Some("paid") {
        return Ok(());
    }
    let Some(reference) = invoice.subscription().map(str::to_owned) else {
        return Ok(());
    };
    let mut row = seen(state, &reference).await?;
    if row.is_none() {
        // The renewal came before its checkout was settled.
        if let Some(order) = invoice.una_order().and_then(|o| o.parse::<Id>().ok()) {
            orders::settle(state, order, false).await?;
            row = seen(state, &reference).await?;
        }
    }
    let Some(row) = row else {
        return Ok(());
    };
    if invoice.livemode != row.live {
        tracing::warn!(subscription = %row.id, "an invoice of the other mode was dropped");
        return Ok(());
    }
    let remote = stripe.subscription(&reference).await?;
    let Current {
        mut tx,
        row,
        remote,
    } = lock_current(state, row, remote).await?;
    let period_end = remote
        .period_end()
        .ok_or_else(|| Error::Internal(anyhow::anyhow!("a subscription without a period")))?;
    apply(state, &mut tx, &row, &remote).await?;
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM payment_orders
                          WHERE provider = 'stripe' AND invoice_ref = $1) AS "known!""#,
        invoice.id,
    )
    .fetch_one(&mut *tx)
    .await?;
    if known || invoice.billing_reason.as_deref() == Some("subscription_create") {
        tx.commit().await?;
        return Ok(());
    }
    if row.profile_id.is_none() {
        cancel_later(&mut tx, state, &row.provider_ref).await?;
    } else {
        record_renewal(state, &mut tx, &row, &invoice, period_end).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Records a renewal's invoice as an order on the caller's transaction and
/// delivers it. One the seller refuses, or that charged other than the
/// price (a coupon or a price changed at Stripe, which una-rs doesn't
/// offer), stops the subscription, so it charges no more for nothing.
async fn record_renewal(
    state: &AppState,
    tx: &mut PgConnection,
    row: &SubscriptionRow,
    invoice: &stripe::Invoice,
    period_end: DateTime<Utc>,
) -> Result<()> {
    let expected = stripe::to_stripe_amount(row.amount, &row.currency);
    let matches =
        invoice.amount_paid == expected && invoice.currency.eq_ignore_ascii_case(&row.currency);
    let id = state.new_id()?;
    sqlx::query!(
        "INSERT INTO payment_orders
             (id, account_id, profile_id, item_kind, item_id, title, amount, currency,
              period_unit, period_count, provider, live, expires_at, recurring, item_group,
              subscription_id, invoice_ref)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'stripe', $11, now(), true, $12, $13, $14)",
        id.get(),
        row.account_id.map(Id::get),
        row.profile_id.map(Id::get),
        row.item_kind,
        row.item_id.get(),
        row.title,
        row.amount,
        row.currency,
        row.period_unit,
        row.period_count,
        row.live,
        row.item_group,
        row.id.get(),
        invoice.id,
    )
    .execute(&mut *tx)
    .await?;
    if matches {
        let order = orders::load(tx, id, true)
            .await?
            .ok_or(Error::not_found("order"))?;
        let until = Some(period_end + grace(state));
        if orders::paid(state, tx, &order, None, until).await? == Delivery::Delivered {
            return Ok(());
        }
    } else {
        tracing::error!(subscription = %row.id, "a renewal's invoice didn't match its subscription; not delivered");
        sqlx::query!(
            "UPDATE payment_orders SET status = 'failed', failure = 'paid_mismatch' WHERE id = $1",
            id.get(),
        )
        .execute(&mut *tx)
        .await?;
    }
    cancel_later(tx, state, &row.provider_ref).await
}

/// Reads a subscription back from the provider: told by its events, a
/// failed charge, and the cron for one past its period. A renewal whose
/// event never came is delivered here.
pub(crate) async fn sync(state: &AppState, reference: &str) -> Result<()> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let Some(row) = seen(state, reference).await? else {
        return Ok(());
    };
    let remote = stripe.subscription(reference).await?;
    let mut current = lock_current(state, row, remote).await?;
    let remote = current.remote;
    apply(state, &mut current.tx, &current.row, &remote).await?;
    current.tx.commit().await?;
    if let Some(invoice) = &remote.latest_invoice {
        renew(state, invoice).await?;
    }
    Ok(())
}

/// The subscription the provider calls `reference`, as it is before the
/// provider is asked about it.
async fn seen(state: &AppState, reference: &str) -> Result<Option<SubscriptionRow>> {
    let mut conn = state.db().rw().acquire().await?;
    load(&mut conn, None, Some(reference), false).await
}

/// Records what the provider answered about `row`, loaded before it was
/// asked.
async fn record(
    state: &AppState,
    row: SubscriptionRow,
    remote: stripe::Subscription,
) -> Result<()> {
    let mut current = lock_current(state, row, remote).await?;
    apply(state, &mut current.tx, &current.row, &current.remote).await?;
    current.tx.commit().await?;
    Ok(())
}

/// Queues ending a subscription at the provider now, on the caller's
/// transaction: what it holds the item for is gone or refused it.
pub(crate) async fn cancel_later(
    conn: &mut PgConnection,
    state: &AppState,
    reference: &str,
) -> Result<()> {
    Enqueue::new(&CancelSubscription {
        subscription: reference.to_owned(),
    })?
    .unique_key(format!("payments.cancel_subscription:{reference}"))
    .send(conn, state.ids())
    .await?;
    Ok(())
}

/// Ends a subscription at the provider now; ending one already ended
/// changes nothing.
pub(crate) async fn cancel_now(state: &AppState, reference: &str) -> Result<()> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    // A duplicate has no row.
    let row = seen(state, reference).await?;
    let mut remote = stripe.subscription(reference).await?;
    if local_status(&remote.status) != Some("ended") {
        remote = stripe.cancel_now(reference).await?;
    }
    match row {
        Some(row) => record(state, row, remote).await,
        None => Ok(()),
    }
}

/// Makes a subscription end with its paid period: what the buyer bought
/// since starts then. One already ending or ended is left.
pub(crate) async fn stop_renewing(state: &AppState, reference: &str) -> Result<()> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let row = seen(state, reference).await?;
    let remote = stripe.subscription(reference).await?;
    if remote.cancel_at_period_end || local_status(&remote.status) == Some("ended") {
        return Ok(());
    }
    let remote = stripe.cancel_at_period_end(reference, true).await?;
    match row {
        Some(row) => record(state, row, remote).await,
        None => Ok(()),
    }
}

/// A deleted profile's subscriptions stop renewing.
pub(crate) async fn profile_deleted(state: &AppState, profile: Id) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let references = sqlx::query_scalar!(
        "SELECT provider_ref FROM payment_subscriptions
         WHERE profile_id = $1 AND status <> 'ended'",
        profile.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    for reference in references {
        cancel_later(&mut tx, state, &reference).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The viewer's subscription `id`, or `404`.
async fn mine(state: &AppState, account: Id, id: Id) -> Result<SubscriptionRow> {
    let mut conn = state.db().rw().acquire().await?;
    load(&mut conn, Some(id), None, false)
        .await?
        .filter(|row| row.account_id == Some(account))
        .ok_or(Error::not_found("subscription"))
}

/// Cancels the viewer's subscription. In its trial it ends now and takes
/// back what the trial gave, as UNA does; otherwise it ends with the paid
/// period. Cancelling one already ending or ended changes nothing.
pub(crate) async fn cancel(
    state: &AppState,
    account: Id,
    profile: Id,
    id: Id,
) -> Result<Subscription> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let row = mine(state, account, id).await?;
    if row.status == "ended" {
        return row.view();
    }
    // Whether it is still in its trial is Stripe's to say: one charged a
    // moment ago ends with its paid period. One waiting for the buyer's
    // paid time to end is a trial at Stripe, and ends now too, but gave
    // nothing to take back.
    let remote = stripe.subscription(&row.provider_ref).await?;
    let trial = remote.status == "trialing";
    let deferred = trial && row.starts_at.is_some();
    if remote.cancel_at_period_end && !trial {
        return row.view();
    }
    let remote = if trial {
        stripe.cancel_now(&row.provider_ref).await?
    } else {
        stripe.cancel_at_period_end(&row.provider_ref, true).await?
    };
    let Current {
        mut tx,
        row,
        remote,
    } = lock_current(state, row, remote).await?;
    apply(state, &mut tx, &row, &remote).await?;
    if trial
        && !deferred
        && let Some(holder) = row.profile_id
    {
        let ended = TrialEnded {
            subscription: row.id,
            item: row.item_id,
            profile: holder,
            trial_until: row.current_period_end + grace(state),
        };
        let seller = state.ext::<Sellers>().get(&row.item_kind)?;
        seller.end_trial(state, &mut tx, &ended).await?;
    }
    Record {
        action: "payments.subscription_cancelled",
        target: row.id.to_string(),
        details: json!({ "in_trial": trial && !deferred, "before_start": deferred }),
        account: Some(account),
        profile: Some(profile),
        subject: Subject {
            account: row.account_id,
            profile: row.profile_id,
            item: None,
        },
        ..Record::default()
    }
    .write_in(&mut tx, state.ids())
    .await?;
    let view = load(&mut tx, Some(id), None, false)
        .await?
        .ok_or(Error::not_found("subscription"))?
        .view()?;
    tx.commit().await?;
    Ok(view)
}

/// Undoes a cancellation that hasn't taken effect: the subscription renews
/// again. `409 subscription_ended` for one that has ended.
pub(crate) async fn resume(state: &AppState, account: Id, id: Id) -> Result<Subscription> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let row = mine(state, account, id).await?;
    if row.status == "ended" {
        return Err(Error::conflict("subscription_ended"));
    }
    if !row.cancel_at_period_end {
        return row.view();
    }
    // A role bought since waits for this one's end, which renewing would
    // put off for ever.
    if let Some(profile) = row.profile_id {
        let waiting = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM role_terms
                              WHERE profile_id = $1 AND queued AND ended_at IS NULL) OR EXISTS (
                       SELECT 1 FROM payment_subscriptions
                       WHERE profile_id = $1 AND id <> $2 AND status <> 'ended'
                         AND starts_at > now()) AS "waiting!""#,
            profile.get(),
            row.id.get(),
        )
        .fetch_one(state.db().rw())
        .await?;
        if waiting {
            return Err(Error::conflict("replaced"));
        }
    }
    let remote = stripe
        .cancel_at_period_end(&row.provider_ref, false)
        .await?;
    let Current {
        mut tx,
        row,
        remote,
    } = lock_current(state, row, remote).await?;
    apply(state, &mut tx, &row, &remote).await?;
    let view = load(&mut tx, Some(id), None, false)
        .await?
        .ok_or(Error::not_found("subscription"))?
        .view()?;
    tx.commit().await?;
    Ok(view)
}

/// Whether the profile has a live subscription to `group` of `kind`: a
/// second checkout for it is refused (`409 subscribed`).
pub(crate) async fn subscribed(
    conn: &mut PgConnection,
    profile: Id,
    kind: &str,
    group: &str,
) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM payment_subscriptions
                          WHERE profile_id = $1 AND item_kind = $2 AND item_group = $3
                            AND status <> 'ended') AS "live!""#,
        profile.get(),
        kind,
        group,
    )
    .fetch_one(conn)
    .await?)
}
