//! Orders: opening a checkout, and settling an order with what the
//! provider says of it.

use chrono::{DateTime, Duration as TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::{PeriodUnit, Record, Subject, Term};
use una_core::{Error, Id, Result};
use una_kernel::AppState;
use utoipa::ToSchema;

use crate::stripe::{self, NewSession, Session};
use crate::{Buyer, Payments, Sale, Sellers};

/// Where an order stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum OrderStatus {
    /// Waiting for the buyer to pay at the provider.
    Pending,
    Paid,
    /// The checkout closed unpaid.
    Expired,
    /// The provider refused the payment, or what it said didn't match the
    /// order.
    Failed,
}

impl OrderStatus {
    fn parse(status: &str) -> Self {
        match status {
            "paid" => Self::Paid,
            "expired" => Self::Expired,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

/// A term: `count` days, weeks, months or years.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Period {
    pub unit: PeriodUnit,
    pub count: i32,
}

impl Period {
    pub(crate) fn term(period: Option<Self>) -> Term {
        period.map_or(Term::Lifetime, |p| Term::For(p.unit, p.count))
    }

    pub(crate) fn of(term: Term) -> Option<Self> {
        match term {
            Term::For(unit, count) => Some(Self { unit, count }),
            Term::Lifetime => None,
        }
    }
}

/// One purchase, as the buyer sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Order {
    pub id: Id,
    pub status: OrderStatus,
    /// The kind of item (`roles.price`) and the item.
    pub item_kind: String,
    pub item_id: Id,
    /// What it was sold as.
    pub title: String,
    /// In the currency's minor unit.
    pub amount: i64,
    /// ISO 4217.
    pub currency: String,
    /// The term it gives; `null` for good.
    pub period: Option<Period>,
    /// The profile it was bought for; `null` once that profile is gone.
    pub profile_id: Option<Id>,
    pub created_at: DateTime<Utc>,
    /// When the checkout closes if unpaid.
    pub expires_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
}

struct OrderRow {
    id: Id,
    account_id: Option<Id>,
    profile_id: Option<Id>,
    item_kind: String,
    item_id: Id,
    title: String,
    amount: i64,
    currency: String,
    period_unit: Option<String>,
    period_count: Option<i32>,
    live: bool,
    status: String,
    checkout_ref: Option<String>,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    paid_at: Option<DateTime<Utc>>,
}

impl OrderRow {
    fn term(&self) -> Result<Term> {
        Term::from_parts(self.period_unit.as_deref(), self.period_count)
    }

    fn view(&self) -> Result<Order> {
        Ok(Order {
            id: self.id,
            status: OrderStatus::parse(&self.status),
            item_kind: self.item_kind.clone(),
            item_id: self.item_id,
            title: self.title.clone(),
            amount: self.amount,
            currency: self.currency.clone(),
            period: Period::of(self.term()?),
            profile_id: self.profile_id,
            created_at: self.created_at,
            expires_at: self.expires_at,
            paid_at: self.paid_at,
        })
    }
}

async fn load(conn: &mut PgConnection, id: Id, lock: bool) -> Result<Option<OrderRow>> {
    // Two statements rather than a built one: the lock is the difference.
    let row = if lock {
        sqlx::query_as!(
            OrderRow,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", profile_id AS "profile_id: Id",
                      item_kind, item_id AS "item_id: Id", title, amount, currency, period_unit,
                      period_count, live, status, checkout_ref, created_at, expires_at, paid_at
               FROM payment_orders WHERE id = $1 FOR UPDATE"#,
            id.get(),
        )
        .fetch_optional(conn)
        .await?
    } else {
        sqlx::query_as!(
            OrderRow,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", profile_id AS "profile_id: Id",
                      item_kind, item_id AS "item_id: Id", title, amount, currency, period_unit,
                      period_count, live, status, checkout_ref, created_at, expires_at, paid_at
               FROM payment_orders WHERE id = $1"#,
            id.get(),
        )
        .fetch_optional(conn)
        .await?
    };
    Ok(row)
}

/// The viewer's order; `404 order` for anyone else's.
pub(crate) async fn mine(state: &AppState, account: Id, id: Id) -> Result<Order> {
    let mut conn = state.db().ro().acquire().await?;
    match load(&mut conn, id, false).await? {
        Some(row) if row.account_id == Some(account) => row.view(),
        _ => Err(Error::not_found("order")),
    }
}

/// What a checkout answers: the order and where the buyer pays it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Checkout {
    pub order: Order,
    /// The provider's page to send the buyer to.
    pub url: String,
}

/// Opens a checkout of `item` of `kind` for `buyer`: prices it, keeps a
/// pending order with what was offered, and opens the provider's page.
/// Nothing is held open across the call to the provider.
pub(crate) async fn checkout(
    state: &AppState,
    buyer: &Buyer,
    kind: &str,
    item: Id,
) -> Result<Checkout> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let seller = state.ext::<Sellers>().get(kind)?;
    let offer = seller.offer(state, item, buyer).await?;
    let (unit, count) = match offer.term {
        Term::For(unit, count) => (Some(unit.as_str()), Some(count)),
        Term::Lifetime => (None, None),
    };
    let id = state.new_id()?;
    let expires_at = Utc::now() + TimeDelta::minutes(i64::from(payments.config.checkout_minutes));
    let mut conn = state.db().rw().acquire().await?;
    sqlx::query!(
        "INSERT INTO payment_orders
             (id, account_id, profile_id, item_kind, item_id, title, amount, currency,
              period_unit, period_count, provider, live, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'stripe', $11, $12)",
        id.get(),
        buyer.account.get(),
        buyer.profile.get(),
        seller.kind(),
        item.get(),
        offer.title,
        offer.amount,
        offer.currency,
        unit,
        count,
        stripe.live,
        expires_at,
    )
    .execute(&mut *conn)
    .await?;
    let return_url = format!("{}/payments/orders/{id}", state.config().http.app_url());
    let cancel_url = format!("{return_url}?cancelled=1");
    let opened = stripe
        .create_session(&NewSession {
            order: id,
            title: &offer.title,
            amount: offer.amount,
            currency: &offer.currency,
            success_url: &return_url,
            cancel_url: &cancel_url,
            expires_at,
        })
        .await;
    let session = match opened {
        Ok(session) => session,
        Err(e) => {
            sqlx::query!(
                "UPDATE payment_orders SET status = 'failed', failure = 'checkout_not_opened'
                 WHERE id = $1 AND status = 'pending'",
                id.get(),
            )
            .execute(&mut *conn)
            .await?;
            return Err(e);
        }
    };
    let url = session.url.clone().ok_or_else(|| {
        Error::Internal(anyhow::anyhow!("Stripe opened a checkout without a page"))
    })?;
    sqlx::query!(
        "UPDATE payment_orders SET checkout_ref = $2 WHERE id = $1",
        id.get(),
        session.id,
    )
    .execute(&mut *conn)
    .await?;
    let order = load(&mut conn, id, false)
        .await?
        .ok_or(Error::not_found("order"))?
        .view()?;
    Ok(Checkout { order, url })
}

/// How an order stands once the provider's session is read.
enum Outcome {
    /// Still being paid: nothing changes.
    Open,
    Paid {
        payment: Option<String>,
    },
    Expired,
    /// `payment` is kept when the provider took one, so staff can refund it.
    Failed {
        why: &'static str,
        payment: Option<String>,
    },
}

/// What `session` says of `order`. A session that isn't the order's, in
/// amount, currency, mode or reference, fails the order and is never
/// delivered; if it was paid, the order keeps the payment and fails as
/// `paid_mismatch`. Under Adaptive Pricing the session's amount and
/// currency stay the price's own, so a buyer paying in theirs still matches.
fn outcome(order: &OrderRow, session: &Session, failed: bool) -> Outcome {
    let currency = session.currency.as_deref().map(str::to_ascii_uppercase);
    let reference = order.id.to_string();
    let matches = session.client_reference_id.as_deref() == Some(reference.as_str())
        && order.checkout_ref.as_deref() == Some(session.id.as_str())
        && session.livemode == order.live
        && session.amount_total == Some(stripe::to_stripe_amount(order.amount, &order.currency))
        && currency.as_deref() == Some(order.currency.as_str());
    if !matches {
        return if session.payment_status == "paid" {
            Outcome::Failed {
                why: "paid_mismatch",
                payment: session.payment_intent.clone(),
            }
        } else {
            Outcome::Failed {
                why: "mismatch",
                payment: None,
            }
        };
    }
    match (session.status.as_deref(), session.payment_status.as_str()) {
        (_, "paid") => Outcome::Paid {
            payment: session.payment_intent.clone(),
        },
        (Some("expired"), _) => Outcome::Expired,
        (Some("complete"), _) if failed => Outcome::Failed {
            why: "payment_failed",
            payment: None,
        },
        _ => Outcome::Open,
    }
}

/// Settles an order with what the provider says of its checkout: marks it
/// paid and delivers it, or expired, or failed. Every path that learns of
/// a payment comes here, and an order no longer pending is left as it is,
/// so whatever arrives twice or late changes nothing. `failed` says the
/// provider reported a delayed payment failed.
pub(crate) async fn settle(state: &AppState, id: Id, failed: bool) -> Result<Option<Order>> {
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let mut conn = state.db().rw().acquire().await?;
    let Some(order) = load(&mut conn, id, false).await? else {
        return Ok(None);
    };
    let pending = order.status == "pending";
    let Some(checkout) = order.checkout_ref.clone().filter(|_| pending) else {
        return Ok(Some(order.view()?));
    };
    drop(conn);
    let session = stripe.session(&checkout).await?;
    let mut tx = state.db().rw().begin().await?;
    let Some(order) = load(&mut tx, id, true).await? else {
        return Ok(None);
    };
    if order.status != "pending" {
        return Ok(Some(order.view()?));
    }
    match outcome(&order, &session, failed) {
        Outcome::Open => {}
        Outcome::Expired => {
            sqlx::query!(
                "UPDATE payment_orders SET status = 'expired' WHERE id = $1",
                id.get()
            )
            .execute(&mut *tx)
            .await?;
        }
        Outcome::Failed { why, payment } => {
            if why != "payment_failed" {
                tracing::error!(order = %id, why, "a checkout didn't match its order; not delivered");
            }
            sqlx::query!(
                "UPDATE payment_orders SET status = 'failed', failure = $2, payment_ref = $3
                 WHERE id = $1",
                id.get(),
                why,
                payment,
            )
            .execute(&mut *tx)
            .await?;
        }
        Outcome::Paid { payment } => paid(state, &mut tx, &order, payment).await?,
    }
    let view = load(&mut tx, id, false)
        .await?
        .ok_or(Error::not_found("order"))?
        .view()?;
    tx.commit().await?;
    Ok(Some(view))
}

/// Marks `order` paid and delivers it, in the caller's transaction. A
/// delivery the seller refuses (what was bought or whom for is gone, or no
/// longer fits) leaves the order paid with `failure = 'undelivered'` for
/// staff. One that may succeed in a moment (the database, ids) rolls the
/// whole settling back, and the job or the buyer's return tries again.
async fn paid(
    state: &AppState,
    tx: &mut PgConnection,
    order: &OrderRow,
    payment: Option<String>,
) -> Result<()> {
    let id = order.id;
    sqlx::query!(
        "UPDATE payment_orders SET status = 'paid', paid_at = now(), payment_ref = $2
         WHERE id = $1",
        id.get(),
        payment,
    )
    .execute(&mut *tx)
    .await?;
    let sale = Sale {
        order: id,
        item: order.item_id,
        account: order.account_id,
        profile: order.profile_id,
        term: order.term()?,
    };
    let delivered = match state.ext::<Sellers>().get(&order.item_kind) {
        Ok(seller) => {
            sqlx::raw_sql("SAVEPOINT deliver").execute(&mut *tx).await?;
            let result = seller.deliver(state, &mut *tx, &sale).await;
            let undo = if result.is_ok() {
                "RELEASE SAVEPOINT deliver"
            } else {
                "ROLLBACK TO SAVEPOINT deliver"
            };
            sqlx::raw_sql(undo).execute(&mut *tx).await?;
            result
        }
        Err(e) => Err(e),
    };
    if let Err(e) = delivered {
        if !refused(&e) {
            return Err(e);
        }
        tracing::error!(order = %id, error = %e, "a paid order couldn't be delivered");
        sqlx::query!(
            "UPDATE payment_orders SET failure = 'undelivered' WHERE id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    Record {
        action: "payments.paid",
        target: id.to_string(),
        details: json!({
            "by": "payments", "item_kind": order.item_kind, "item": order.item_id,
            "amount": order.amount, "currency": order.currency,
        }),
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

/// Whether a delivery's error is the seller's answer rather than a fault
/// that may pass.
fn refused(e: &Error) -> bool {
    matches!(
        e,
        Error::NotFound { .. }
            | Error::Conflict { .. }
            | Error::Invalid(_)
            | Error::Forbidden { .. }
    )
}
