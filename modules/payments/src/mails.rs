//! What a buyer is mailed about their payments (docs/payments.md,
//! "Mails"). Each mail is queued in the transaction of the change it tells
//! of, which happens once, and worded when it is sent, from the rows as
//! they are then: a job holds ids only, a mail that no longer holds isn't
//! sent, and one is never sent to an account that is gone or an address
//! that isn't verified. They are all `system` mail, which has no
//! unsubscribe link: they say what was, or is about to be, charged.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use una_core::{Id, format_money};
use una_kernel::AppState;
use una_mail::{ComposeWith, Composed, Composer, EmailClass, EmailItem, SendEmail};

use crate::orders::{self, OrderRow};
use crate::subscriptions::{self, SubscriptionRow};

/// A mail, by what it is about.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub(crate) enum Mail {
    /// An order was paid, or a trial began.
    Paid {
        order: Id,
    },
    /// A refund went through.
    Refunded {
        refund: Id,
    },
    /// A charge is coming at `charges_at`.
    ChargeAhead {
        subscription: Id,
        charges_at: DateTime<Utc>,
    },
    ChargeFailed {
        subscription: Id,
    },
    /// It will end with its paid period.
    Cancelled {
        subscription: Id,
    },
    /// It ended; `unpaid` after a charge that kept failing.
    Ended {
        subscription: Id,
        unpaid: bool,
    },
}

/// Queues `mail` to the buyer's `account` on the transaction that makes
/// the change it tells of.
pub(crate) async fn queue(
    conn: &mut PgConnection,
    state: &AppState,
    account: Option<Id>,
    mail: Mail,
) -> una_core::Result<()> {
    let Some(account) = account else {
        return Ok(());
    };
    let Some((to, locale)) = address(conn, account).await? else {
        return Ok(());
    };
    let email = SendEmail {
        to,
        locale,
        class: EmailClass::System,
        account: Some(account),
        compose: Some(ComposeWith {
            by: Compose::NAME.to_owned(),
            data: serde_json::to_value(mail).map_err(anyhow::Error::from)?,
        }),
        ..SendEmail::default()
    };
    email.queue(conn, state.ids()).await?;
    Ok(())
}

/// Where an account may be mailed, and its language.
async fn address(
    conn: &mut PgConnection,
    account: Id,
) -> una_core::Result<Option<(String, String)>> {
    let row = sqlx::query!(
        r#"SELECT email::text AS "email!", locale FROM accounts
           WHERE id = $1 AND status = 'active' AND email_verified_at IS NOT NULL"#,
        account.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| (r.email, r.locale)))
}

/// Words the module's mails when they are sent.
pub(crate) struct Compose;

impl Compose {
    const NAME: &'static str = "payments";
}

impl Composer for Compose {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn compose<'a>(
        &'a self,
        state: &'a AppState,
        data: &'a Value,
        locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Composed>>> {
        Box::pin(async move {
            let mail = serde_json::from_value(data.clone())?;
            let mut conn = state.db().rw().acquire().await?;
            Ok(word(&mut conn, state, mail, locale).await?)
        })
    }
}

async fn word(
    conn: &mut PgConnection,
    state: &AppState,
    mail: Mail,
    locale: &str,
) -> una_core::Result<Option<Composed>> {
    let letter = match mail {
        Mail::Paid { order } => paid(conn, order, locale).await?,
        Mail::Refunded { refund } => refunded(conn, refund, locale).await?,
        Mail::ChargeAhead {
            subscription,
            charges_at,
        } => {
            let now = state.clock().database_now();
            charge_ahead(conn, subscription, charges_at, now, locale).await?
        }
        Mail::ChargeFailed { subscription } => charge_failed(conn, subscription, locale).await?,
        Mail::Cancelled { subscription } => cancelled(conn, subscription, locale).await?,
        Mail::Ended {
            subscription,
            unpaid,
        } => ended(conn, subscription, unpaid, locale).await?,
    };
    let Some(letter) = letter else {
        return Ok(None);
    };
    // Suspended, deleted or no longer verified while the mail waited.
    let Some(account) = letter.account else {
        return Ok(None);
    };
    if address(conn, account).await?.is_none() {
        return Ok(None);
    }
    Ok(Some(letter.composed(state)))
}

/// A mail being worded: a template, what its words are given, and a list
/// of lines.
struct Letter {
    account: Option<Id>,
    /// The order whose page its button opens.
    order: Id,
    template: &'static str,
    args: BTreeMap<String, String>,
    lines: Vec<&'static str>,
}

impl Letter {
    fn of_order(order: &OrderRow, template: &'static str, locale: &str) -> Self {
        let args = [
            ("item", order.title.clone()),
            (
                "amount",
                format_money(order.amount, &order.currency, locale),
            ),
            ("order", order.id.to_string()),
        ];
        Self {
            account: order.account_id,
            order: order.id,
            template,
            args: args.map(|(k, v)| (k.to_owned(), v)).into(),
            lines: Vec::new(),
        }
    }

    fn of_subscription(row: &SubscriptionRow, template: &'static str, locale: &str) -> Self {
        let args = [
            ("item", row.title.clone()),
            ("amount", format_money(row.amount, &row.currency, locale)),
        ];
        Self {
            account: row.account_id,
            order: row.order_id,
            template,
            args: args.map(|(k, v)| (k.to_owned(), v)).into(),
            lines: Vec::new(),
        }
    }

    fn with(mut self, name: &str, value: String) -> Self {
        self.args.insert(name.to_owned(), value);
        self
    }

    /// Adds the list's lines: catalog keys, given the letter's arguments.
    fn lines(mut self, lines: &[&'static str]) -> Self {
        self.lines.extend(lines);
        self
    }

    /// Adds what the buyer still holds of the item.
    fn held(self, held: &Held) -> Self {
        match held {
            Held::Never => self,
            Held::Gone => self.lines(&["payments.email.line.gone"]),
            Held::ForGood => self.lines(&["payments.email.line.stays"]),
            Held::Until(until) => self
                .with("until", day(*until))
                .lines(&["payments.email.line.stays_until"]),
        }
    }

    fn composed(self, state: &AppState) -> Composed {
        let app = state.config().http.app_url();
        let items = self.lines.iter().map(|line| EmailItem {
            template: (*line).to_owned(),
            args: self.args.clone(),
            link: None,
        });
        let items = items.collect();
        let mut args = self.args;
        args.insert(
            "link".into(),
            format!("{app}/payments/orders/{}", self.order),
        );
        Composed {
            template: self.template.to_owned(),
            args,
            items,
            action: Some("payments.email.action".into()),
            ..Composed::default()
        }
    }
}

/// A date as the site's other mails write it.
fn day(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d").to_string()
}

/// Whether the role an order gave a term of was still waiting for other
/// paid time to end when the term was: the buyer never had it from this.
async fn never_started(conn: &mut PgConnection, order: Id) -> una_core::Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM role_terms
                          WHERE order_id = $1 AND queued AND ended_at IS NOT NULL) AS "never!""#,
        order.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// What a buyer holds of what an order or a subscription gave.
enum Held {
    /// It gave nothing that runs for a time.
    Never,
    Gone,
    Until(DateTime<Utc>),
    ForGood,
}

/// What the profile holds now of the role that `id`, an order or a
/// subscription, gave a term of, whatever else gives it too.
/// A hold a refund just ended runs out as the clocks of the server and the
/// database agree: one with less than a minute left is gone.
async fn held(conn: &mut PgConnection, id: Id) -> una_core::Result<Held> {
    let row = sqlx::query!(
        r#"SELECT r.profile_id IS NOT NULL AS "holds!", r.expires_at AS "until?"
           FROM payment_orders o
           JOIN role_terms t ON t.order_id = o.id
           LEFT JOIN profile_roles r ON r.profile_id = t.profile_id AND r.role = t.role
                AND (r.expires_at IS NULL OR r.expires_at > now() + interval '1 minute')
           WHERE o.id = $1 OR o.subscription_id = $1
           LIMIT 1"#,
        id.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(match row {
        None => Held::Never,
        Some(row) if !row.holds => Held::Gone,
        Some(row) => row.until.map_or(Held::ForGood, Held::Until),
    })
}

const ORDER_LINES: [&str; 4] = [
    "payments.email.line.item",
    "payments.email.line.amount",
    "payments.email.line.date",
    "payments.email.line.order",
];

/// The receipt of a paid order, or for a checkout that charged nothing,
/// what will be charged and when.
async fn paid(conn: &mut PgConnection, id: Id, locale: &str) -> una_core::Result<Option<Letter>> {
    let Some(order) = orders::load(conn, id, false).await? else {
        return Ok(None);
    };
    let subscription = match order.subscription_id {
        Some(id) => subscriptions::load(conn, Some(id), None, false).await?,
        None => None,
    };
    if order.charged_nothing() {
        // One refused or cancelled since has a mail of its own.
        return Ok(subscription
            .filter(|row| {
                order.failure.is_none() && row.status == "trialing" && !row.cancel_at_period_end
            })
            .map(|row| {
                let template = if row.starts_at.is_some() {
                    "payments.email.starts_later"
                } else {
                    "payments.email.trial"
                };
                Letter::of_order(&order, template, locale)
                    .with("date", day(row.current_period_end))
                    .lines(&["payments.email.line.item", "payments.email.line.order"])
            }));
    }
    let at = order.paid_at.unwrap_or(order.created_at);
    let letter = Letter::of_order(&order, "payments.email.receipt", locale)
        .with("date", day(at))
        .lines(&ORDER_LINES);
    if order.failure.is_some() {
        return Ok(Some(letter.lines(&["payments.email.line.undelivered"])));
    }
    // Refunded in full since: it runs no more, as the refund's mail says.
    if order.refunded_at.is_some() {
        return Ok(Some(letter));
    }
    if let Some(row) = subscription {
        // The period it runs in now isn't paid.
        if row.status == "past_due" {
            return Ok(Some(letter));
        }
        let line = if row.status == "ended" || row.cancel_at_period_end {
            "payments.email.line.paid_until"
        } else {
            "payments.email.line.renews"
        };
        return Ok(Some(
            letter
                .with("until", day(row.current_period_end))
                .lines(&[line]),
        ));
    }
    let term = sqlx::query!(
        "SELECT starts_at, ends_at, queued FROM role_terms WHERE order_id = $1 AND ended_at IS NULL",
        id.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(Some(match term {
        None => letter,
        Some(term) => {
            let line = match (term.queued, term.ends_at) {
                (true, Some(_)) => "payments.email.line.starts",
                (true, None) => "payments.email.line.starts_for_good",
                // Bought over a longer hold, it added nothing.
                (false, Some(end)) if end <= term.starts_at => return Ok(Some(letter)),
                (false, Some(_)) => "payments.email.line.runs_until",
                (false, None) => "payments.email.line.for_good",
            };
            letter
                .with("starts", day(term.starts_at))
                .with("until", term.ends_at.map(day).unwrap_or_default())
                .lines(&[line])
        }
    }))
}

async fn refunded(
    conn: &mut PgConnection,
    id: Id,
    locale: &str,
) -> una_core::Result<Option<Letter>> {
    let Some(refund) = sqlx::query!(
        r#"SELECT order_id AS "order_id: Id", amount, currency FROM payment_refunds
           WHERE id = $1 AND status = 'succeeded'"#,
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let Some(order) = orders::load(conn, refund.order_id, false).await? else {
        return Ok(None);
    };
    let letter = Letter::of_order(&order, "payments.email.refund", locale)
        .with(
            "amount",
            format_money(refund.amount, &refund.currency, locale),
        )
        .lines(&[
            "payments.email.line.item",
            "payments.email.line.refunded",
            "payments.email.line.order",
        ]);
    let held = held(conn, order.id).await?;
    if order.refunded_at.is_some() && never_started(conn, order.id).await? {
        let letter = letter.lines(&["payments.email.line.never_started"]);
        // "No longer" is said of what they had.
        return Ok(Some(match held {
            Held::Gone => letter,
            other => letter.held(&other),
        }));
    }
    Ok(Some(match (order.refunded_at, &held) {
        (_, Held::Never) => letter,
        (None, _) => letter.lines(&["payments.email.line.partial"]),
        (Some(_), Held::Gone) => letter.held(&held),
        // What the order gave is gone, and something else still gives it.
        (Some(_), _) => letter
            .lines(&["payments.email.line.taken_back"])
            .held(&held),
    }))
}

async fn charge_ahead(
    conn: &mut PgConnection,
    id: Id,
    charges_at: DateTime<Utc>,
    now: DateTime<Utc>,
    locale: &str,
) -> una_core::Result<Option<Letter>> {
    let row = subscriptions::load(conn, Some(id), None, false).await?;
    Ok(row
        .filter(|row| {
            matches!(row.status.as_str(), "trialing" | "active")
                && !row.cancel_at_period_end
                && row.current_period_end == charges_at
                && charges_at > now
        })
        .map(|row| {
            let template = match (row.status.as_str(), row.starts_at) {
                ("trialing", Some(_)) => "payments.email.start_ahead",
                ("trialing", None) => "payments.email.trial_ending",
                _ => "payments.email.renewal_ahead",
            };
            Letter::of_subscription(&row, template, locale).with("date", day(charges_at))
        }))
}

async fn charge_failed(
    conn: &mut PgConnection,
    id: Id,
    locale: &str,
) -> una_core::Result<Option<Letter>> {
    // Paid meanwhile, or ended, which has a mail of its own.
    let row = subscriptions::load(conn, Some(id), None, false).await?;
    let Some(row) = row.filter(|row| row.status == "past_due") else {
        return Ok(None);
    };
    let held = held(conn, id).await?;
    let letter = Letter::of_subscription(&row, "payments.email.charge_failed", locale);
    Ok(Some(letter.held(&held)))
}

async fn cancelled(
    conn: &mut PgConnection,
    id: Id,
    locale: &str,
) -> una_core::Result<Option<Letter>> {
    // Resumed meanwhile, or ended.
    let row = subscriptions::load(conn, Some(id), None, false).await?;
    let Some(row) = row.filter(|row| row.status != "ended" && row.cancel_at_period_end) else {
        return Ok(None);
    };
    let held = held(conn, id).await?;
    // Its period runs on unpaid, and the charge that failed is still tried.
    let template = if row.status == "past_due" {
        "payments.email.cancelled_unpaid"
    } else {
        "payments.email.cancelled"
    };
    let letter =
        Letter::of_subscription(&row, template, locale).with("date", day(row.current_period_end));
    Ok(Some(letter.held(&held)))
}

async fn ended(
    conn: &mut PgConnection,
    id: Id,
    unpaid: bool,
    locale: &str,
) -> una_core::Result<Option<Letter>> {
    let Some(row) = subscriptions::load(conn, Some(id), None, false).await? else {
        return Ok(None);
    };
    let template = if unpaid {
        "payments.email.ended_unpaid"
    } else {
        "payments.email.ended"
    };
    let held = held(conn, id).await?;
    Ok(Some(
        Letter::of_subscription(&row, template, locale).held(&held),
    ))
}
