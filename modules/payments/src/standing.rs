//! What a client says before and after a purchase (docs/payments.md, "What
//! the pages ask"): how the profile stands with the roles on sale, what
//! buying each price would do now, and the term an order gave. It reads the
//! facts [`roles::RoleSeller`](crate::roles::RoleSeller) decides by and
//! changes nothing; checkout and delivery still decide for themselves.

use std::collections::HashMap;

use axum::extract::State;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use una_acl::{Acl, check_sellable};
use una_core::{Error, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem};
use utoipa::ToSchema;

use crate::roles::{DEFER_AT_LEAST_HOURS, KIND};
use crate::terms::{self, Running};
use crate::{Buyer, Payments};

/// How the viewer stands with what the site sells.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct PaymentStanding {
    /// The site takes payments and has a role on sale.
    pub selling: bool,
    /// The account has orders, whatever became of them.
    pub has_orders: bool,
    /// The sellable roles the acting profile holds, and the ones it bought
    /// that start later.
    pub roles: Vec<RoleStanding>,
    /// What buying each price of `listRoleOffers` would do for the acting
    /// profile now; empty without one.
    pub prices: Vec<PriceStanding>,
}

/// A sellable role the profile holds, or bought and waits for.
#[derive(Debug, Serialize, ToSchema)]
pub struct RoleStanding {
    pub role: String,
    pub title: String,
    /// When it starts, for one that waits; `null` for one held now.
    pub starts_at: Option<DateTime<Utc>>,
    /// Until when; `null` for good. A subscription's is its paid period's
    /// end; with `past_due`, the day the role is lost.
    pub until: Option<DateTime<Utc>>,
    /// A subscription gives it and goes on, charged at `until`, or tried
    /// again before then with `past_due`.
    pub renews: bool,
    /// The subscription's last charge failed and is tried again: the role
    /// ends at `until` unless a try goes through.
    pub past_due: bool,
}

/// What buying a price would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Buying {
    /// The role starts at once.
    StartsNow,
    /// Its term is added after the role's current one, at `starts_at`.
    Added,
    /// It waits until the paid time of another role, or of this one before
    /// a subscription's first charge, ends at `starts_at`.
    Waits,
    /// It ends the profile's other paid roles, and starts at once.
    Replaces,
    /// Refused (`role_held`): the profile has the role for good.
    Held,
    /// Refused (`subscribed`): a live subscription renews the role.
    Subscribed,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PriceStanding {
    /// The price's id.
    pub id: Id,
    pub buying: Buying,
    /// When what is bought would start, for `added` and `waits`.
    pub starts_at: Option<DateTime<Utc>>,
    /// The free days this buyer would get: the price's, or 0 for one who
    /// had the role or its trial.
    pub trial_days: i32,
}

/// The term an order gave.
#[derive(Debug, Serialize, ToSchema)]
pub struct OrderTerm {
    /// `null` until the order is paid, for a subscription that starts
    /// later, and when what was bought couldn't be given.
    pub term: Option<RoleTerm>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoleTerm {
    pub role: String,
    pub starts_at: DateTime<Utc>,
    /// `null` for good.
    pub ends_at: Option<DateTime<Utc>>,
    /// It hasn't started: another paid role runs until `starts_at`.
    pub waits: bool,
    /// When it ended before its time: refunded, replaced or cancelled.
    pub ended_at: Option<DateTime<Utc>>,
}

/// A price as far as what buying it does depends on it.
struct Price {
    id: Id,
    role: String,
    recurring: bool,
    trial_days: i32,
    immediate: bool,
}

/// What the profile holds, has bought and has tried, by role.
struct Facts {
    /// Roles held, and until when.
    held: HashMap<String, Option<DateTime<Utc>>>,
    /// Roles with a live subscription.
    subscribed: Vec<String>,
    /// Roles the profile or the account ever subscribed to.
    tried: Vec<String>,
    /// Roles whose paid terms run or wait.
    paid: Vec<String>,
    latest: Option<Running>,
}

impl Facts {
    /// What `RoleSeller::offer` would answer and `deliver` then do.
    fn buying(&self, price: &Price, now: DateTime<Utc>) -> PriceStanding {
        let hold = self.held.get(&price.role);
        let same = |role: &String| *role == price.role;
        let of = |buying, starts_at, trial_days| PriceStanding {
            id: price.id,
            buying,
            starts_at,
            trial_days,
        };
        if hold.is_some_and(Option::is_none) {
            return of(Buying::Held, None, 0);
        }
        if self.subscribed.iter().any(same) {
            return of(Buying::Subscribed, None, 0);
        }
        let latest_end = self.latest.as_ref().and_then(|l| l.ends_at);
        if price.recurring
            && !price.immediate
            && let Some(end) = latest_end
            && end > now + TimeDelta::hours(DEFER_AT_LEAST_HOURS)
        {
            return of(Buying::Waits, Some(end), 0);
        }
        let trial = if price.recurring && hold.is_none() && !self.tried.iter().any(same) {
            price.trial_days
        } else {
            0
        };
        let over_one_for_good = self
            .latest
            .as_ref()
            .is_some_and(|l| l.ends_at.is_none() && l.role != price.role);
        if price.immediate || over_one_for_good {
            let others = self.paid.iter().chain(&self.subscribed).any(|r| !same(r));
            if others {
                return of(Buying::Replaces, None, trial);
            }
        } else if !price.recurring
            && let Some(l) = &self.latest
            && (l.role != price.role || l.queued)
            && l.ends_at.is_some()
        {
            return of(Buying::Waits, l.ends_at, 0);
        }
        match hold {
            Some(until) if !price.recurring => of(Buying::Added, *until, 0),
            _ => of(Buying::StartsNow, None, trial),
        }
    }
}

/// How the acting profile stands with the roles on sale: what it holds,
/// what buying each price would do now, and whether there is anything of
/// payments to show it at all.
#[utoipa::path(
    get, path = "/payments/standing", tag = "payments", operation_id = "getPaymentStanding",
    responses((status = 200, body = PaymentStanding)),
)]
pub(crate) async fn standing(
    State(state): State<AppState>,
    Ext(payments): Ext<Payments>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
) -> ApiResult<Json<PaymentStanding>> {
    let mut conn = state.db().ro().acquire().await?;
    let has_orders = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM payment_orders WHERE account_id = $1) AS "any!""#,
        viewer.account_id.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    let on_sale = if payments.stripe.is_some() {
        on_sale(&mut conn, &acl).await?
    } else {
        Vec::new()
    };
    let mut answer = PaymentStanding {
        selling: !on_sale.is_empty(),
        has_orders,
        ..PaymentStanding::default()
    };
    if let Some(profile) = viewer.profile_id {
        let buyer = Buyer {
            account: viewer.account_id,
            profile,
            roles: viewer.roles.clone(),
        };
        answer.roles = held_and_waiting(&mut conn, &acl, &buyer).await?;
        if answer.selling {
            let facts = facts(&mut conn, &buyer).await?;
            let now = state.clock().database_now();
            answer.prices = on_sale.iter().map(|p| facts.buying(p, now)).collect();
        }
    }
    Ok(Json(answer))
}

/// The term one of the viewer's orders gave: from when, until when, and
/// whether it waits for another paid role to end.
#[utoipa::path(
    get, path = "/payments/orders/{id}/term", tag = "payments", operation_id = "getOrderTerm",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = OrderTerm),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn order_term(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<OrderTerm>> {
    let mut conn = state.db().ro().acquire().await?;
    let mine = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM payment_orders
                          WHERE id = $1 AND account_id = $2) AS "mine!""#,
        id.get(),
        viewer.account_id.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    if !mine {
        return Err(Error::not_found("order").into());
    }
    let term = sqlx::query_as!(
        RoleTerm,
        "SELECT role, starts_at, ends_at, queued AS waits, ended_at
         FROM role_terms WHERE order_id = $1",
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(Json(OrderTerm { term }))
}

/// The prices `listRoleOffers` lists.
async fn on_sale(conn: &mut PgConnection, acl: &Acl) -> Result<Vec<Price>> {
    let mut prices = sqlx::query_as!(
        Price,
        r#"SELECT p.id AS "id: Id", p.role, p.recurring, p.trial_days, p.immediate
           FROM role_prices p JOIN roles r ON r.key = p.role
           WHERE p.active AND r.active
           ORDER BY r.position, p.role, p.amount, p.id"#,
    )
    .fetch_all(conn)
    .await?;
    prices.retain(|p| check_sellable(acl, &p.role).is_ok());
    Ok(prices)
}

async fn facts(conn: &mut PgConnection, buyer: &Buyer) -> Result<Facts> {
    let (profile, account) = (buyer.profile.get(), buyer.account.get());
    // A hold for good is the profile's or the account's; one until a date
    // that a term is added to is the profile's own.
    let held = sqlx::query!(
        r#"SELECT role AS "role!", expires_at FROM profile_roles
           WHERE profile_id = $1 AND (expires_at IS NULL OR expires_at > now())
           UNION ALL
           SELECT role, expires_at FROM account_roles
           WHERE account_id = $2 AND expires_at IS NULL"#,
        profile,
        account,
    )
    .fetch_all(&mut *conn)
    .await?;
    let subscriptions = sqlx::query!(
        r#"SELECT item_group AS role,
                  COALESCE(bool_or(profile_id = $1 AND status <> 'ended'), false) AS "live!"
           FROM payment_subscriptions
           WHERE (profile_id = $1 OR account_id = $2) AND item_kind = $3
           GROUP BY item_group"#,
        profile,
        account,
        KIND,
    )
    .fetch_all(&mut *conn)
    .await?;
    let paid = sqlx::query_scalar!(
        "SELECT DISTINCT role FROM role_terms
         WHERE profile_id = $1 AND ended_at IS NULL AND (ends_at IS NULL OR ends_at > now())",
        profile,
    )
    .fetch_all(&mut *conn)
    .await?;
    let latest = terms::latest(conn, buyer.profile).await?;
    let mut by_role: HashMap<String, Option<DateTime<Utc>>> = HashMap::new();
    for row in held {
        let until = by_role.entry(row.role).or_insert(row.expires_at);
        if row.expires_at.is_none() {
            *until = None;
        }
    }
    Ok(Facts {
        held: by_role,
        subscribed: subscriptions
            .iter()
            .filter(|s| s.live)
            .map(|s| s.role.clone())
            .collect(),
        tried: subscriptions.into_iter().map(|s| s.role).collect(),
        paid,
        latest,
    })
}

/// The sellable roles the buyer holds now, then the ones that wait: queued
/// terms, and subscriptions whose first charge is still to come. A failed
/// charge's period is one the provider moved on to and nobody paid for.
async fn held_and_waiting(
    conn: &mut PgConnection,
    acl: &Acl,
    buyer: &Buyer,
) -> Result<Vec<RoleStanding>> {
    let mut roles = sqlx::query_as!(
        RoleStanding,
        r#"SELECT r.key AS "role!", r.title AS "title!", NULL::timestamptz AS starts_at,
                  CASE WHEN h.for_good THEN NULL
                       WHEN s.status = 'past_due' THEN h.until
                       ELSE COALESCE(s.current_period_end, h.until) END AS until,
                  NOT h.for_good AND COALESCE(NOT s.cancel_at_period_end, false) AS "renews!",
                  NOT h.for_good AND COALESCE(s.status = 'past_due', false) AS "past_due!"
           FROM (SELECT role, bool_or(expires_at IS NULL) AS for_good, max(expires_at) AS until
                 FROM (SELECT role, expires_at FROM profile_roles WHERE profile_id = $1
                       UNION ALL
                       SELECT role, expires_at FROM account_roles WHERE account_id = $2) every
                 WHERE expires_at IS NULL OR expires_at > now()
                 GROUP BY role) h
           JOIN roles r ON r.key = h.role
           LEFT JOIN LATERAL (
               SELECT status, current_period_end, cancel_at_period_end FROM payment_subscriptions
               WHERE profile_id = $1 AND item_kind = $3 AND item_group = h.role
                 AND status <> 'ended' AND (starts_at IS NULL OR starts_at <= now())
               ORDER BY id DESC LIMIT 1) s ON true
           ORDER BY r.position, r.key"#,
        buyer.profile.get(),
        buyer.account.get(),
        KIND,
    )
    .fetch_all(&mut *conn)
    .await?;
    let waiting = sqlx::query_as!(
        RoleStanding,
        r#"SELECT w.role AS "role!", r.title AS "title!", w.starts_at, w.until,
                  w.renews AS "renews!", false AS "past_due!"
           FROM (SELECT role, min(starts_at) AS starts_at,
                        CASE WHEN bool_or(ends_at IS NULL) THEN NULL ELSE max(ends_at) END AS until,
                        false AS renews
                 FROM role_terms
                 WHERE profile_id = $1 AND queued AND ended_at IS NULL
                 GROUP BY role
                 UNION ALL
                 SELECT item_group, starts_at, NULL, true
                 FROM payment_subscriptions
                 WHERE profile_id = $1 AND item_kind = $2 AND status <> 'ended'
                   AND NOT cancel_at_period_end AND starts_at > now()) w
           JOIN roles r ON r.key = w.role
           ORDER BY w.starts_at, w.role"#,
        buyer.profile.get(),
        KIND,
    )
    .fetch_all(conn)
    .await?;
    roles.extend(waiting);
    roles.retain(|r| check_sellable(acl, &r.role).is_ok());
    Ok(roles)
}
