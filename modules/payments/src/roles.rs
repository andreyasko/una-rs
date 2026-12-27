//! Paid member roles (docs/payments.md, "Paid roles"): the prices of roles
//! and the seller that gives a paid term.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Duration as TimeDelta, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::{Acl, Record, Subject, Term, check_sellable};
use una_admin::{audit_in, permissions as admin, require_admin, require_admin_change};
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;

use crate::orders::Period;
use crate::stripe;
use crate::terms::{self, Ended, Give};
use crate::{Buyer, Offer, Refunded, Sale, Seller, TrialEnded};

pub(crate) const KIND: &str = "roles.price";

/// Hours of paid time a subscription's first charge is deferred past: Stripe
/// defers one by at least 48, and an hour is kept for the checkout.
pub(crate) const DEFER_AT_LEAST_HOURS: i64 = 49;

/// Audits a term given, or queued to start later.
async fn audit_delivered(
    conn: &mut PgConnection,
    state: &AppState,
    order: Id,
    profile: Id,
    role: &str,
    given: &una_acl::Prolonged,
    queued: bool,
) -> Result<()> {
    Record {
        action: "payments.role_delivered",
        target: order.to_string(),
        details: json!({
            "by": "payments", "role": role, "starts_at": given.starts_at, "ends_at": given.ends_at,
            "queued": queued,
        }),
        subject: Subject::profile(profile),
        ..Record::default()
    }
    .write_in(conn, state.ids())
    .await?;
    Ok(())
}

/// The most prices one role has, on and off.
const PRICES_PER_ROLE: i64 = 20;

/// The most an amount may be, in minor units.
const MAX_AMOUNT: i64 = 9_999_999_999;

/// A role on sale, with one of its prices.
#[derive(Debug, Serialize, ToSchema)]
pub struct RoleOffer {
    /// The price; what `createCheckout` takes with `kind: "roles.price"`.
    pub id: Id,
    pub role: String,
    pub role_title: String,
    pub role_description: String,
    /// In the currency's minor unit.
    pub amount: i64,
    /// ISO 4217.
    pub currency: String,
    /// The term a purchase gives; `null` for good.
    pub period: Option<Period>,
    /// It renews each period until cancelled.
    pub recurring: bool,
    /// Free days before a subscription's first charge, for a profile that
    /// doesn't hold the role already.
    pub trial_days: i32,
    /// It replaces the buyer's other paid role now, rather than starting
    /// when their paid time ends.
    pub immediate: bool,
}

/// The roles on sale and their prices, cheapest first within a role, for
/// guests too. Empty when the site takes no payments.
#[utoipa::path(
    get, path = "/payments/role-prices", tag = "payments", operation_id = "listRoleOffers",
    security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = Vec<RoleOffer>)),
)]
pub(crate) async fn list_offers(
    State(state): State<AppState>,
    Ext(payments): Ext<crate::Payments>,
    Ext(acl): Ext<Acl>,
) -> ApiResult<Json<Vec<RoleOffer>>> {
    if payments.stripe.is_none() {
        return Ok(Json(Vec::new()));
    }
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.role, r.title, r.description, p.amount, p.currency,
                  p.period_unit, p.period_count, p.recurring, p.trial_days, p.immediate
           FROM role_prices p JOIN roles r ON r.key = p.role
           WHERE p.active AND r.active
           ORDER BY r.position, p.role, p.amount, p.id"#,
    )
    .fetch_all(state.db().ro())
    .await?;
    let mut offers = Vec::with_capacity(rows.len());
    for row in rows {
        if check_sellable(&acl, &row.role).is_err() {
            continue;
        }
        let term = Term::from_parts(row.period_unit.as_deref(), row.period_count)?;
        offers.push(RoleOffer {
            id: row.id,
            role: row.role,
            role_title: row.title,
            role_description: row.description,
            amount: row.amount,
            currency: row.currency,
            period: Period::of(term),
            recurring: row.recurring,
            trial_days: row.trial_days,
            immediate: row.immediate,
        });
    }
    Ok(Json(offers))
}

/// A price of a role, as Studio sees it.
#[derive(Debug, Serialize, ToSchema)]
pub struct RolePrice {
    pub id: Id,
    pub role: String,
    pub amount: i64,
    pub currency: String,
    pub period: Option<Period>,
    /// It renews each period until cancelled: a subscription.
    pub recurring: bool,
    /// Free days before a subscription's first charge.
    pub trial_days: i32,
    /// It replaces the buyer's other paid role now.
    pub immediate: bool,
    /// Offered now. A price switched off stays on its orders.
    pub active: bool,
    /// Whether anyone ordered it; such a price can't be deleted.
    pub ordered: bool,
    pub created_at: DateTime<Utc>,
}

async fn price(conn: &mut PgConnection, id: Id) -> Result<RolePrice> {
    let row = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.role, p.amount, p.currency, p.period_unit, p.period_count,
                  p.active, p.created_at, p.recurring, p.trial_days, p.immediate,
                  EXISTS (SELECT 1 FROM payment_orders o
                          WHERE o.item_kind = 'roles.price' AND o.item_id = p.id) AS "ordered!"
           FROM role_prices p WHERE p.id = $1"#,
        id.get(),
    )
    .fetch_optional(conn)
    .await?
    .ok_or(Error::not_found("price"))?;
    Ok(RolePrice {
        id: row.id,
        role: row.role,
        amount: row.amount,
        currency: row.currency,
        period: Period::of(Term::from_parts(
            row.period_unit.as_deref(),
            row.period_count,
        )?),
        recurring: row.recurring,
        trial_days: row.trial_days,
        immediate: row.immediate,
        active: row.active,
        ordered: row.ordered,
        created_at: row.created_at,
    })
}

/// Every price of every role, on and off, by role and amount.
#[utoipa::path(
    get, path = "/admin/role-prices", tag = "admin", operation_id = "listRolePrices",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    responses((status = 200, body = Vec<RolePrice>)),
)]
pub(crate) async fn list_prices(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<RolePrice>>> {
    require_admin(&state, &viewer, admin::CONFIGURATION).await?;
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.role, p.amount, p.currency, p.period_unit, p.period_count,
                  p.active, p.created_at, p.recurring, p.trial_days, p.immediate,
                  EXISTS (SELECT 1 FROM payment_orders o
                          WHERE o.item_kind = 'roles.price' AND o.item_id = p.id) AS "ordered!"
           FROM role_prices p ORDER BY p.role, p.amount, p.id"#,
    )
    .fetch_all(state.db().ro())
    .await?;
    let prices = rows
        .into_iter()
        .map(|row| {
            Ok(RolePrice {
                id: row.id,
                role: row.role,
                amount: row.amount,
                currency: row.currency,
                period: Period::of(Term::from_parts(
                    row.period_unit.as_deref(),
                    row.period_count,
                )?),
                recurring: row.recurring,
                trial_days: row.trial_days,
                immediate: row.immediate,
                active: row.active,
                ordered: row.ordered,
                created_at: row.created_at,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(prices))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewRolePrice {
    #[schema(example = "premium")]
    pub role: String,
    /// In the currency's minor unit, more than 0. In a currency of three
    /// decimals (KWD) the last must be 0.
    #[schema(example = 999)]
    pub amount: i64,
    /// ISO 4217, three letters.
    #[schema(example = "EUR")]
    pub currency: String,
    /// The term a purchase gives; absent or `null` for good.
    #[serde(default)]
    pub period: Option<Period>,
    /// Renew each period until cancelled: a subscription, which needs a
    /// period of at most three years.
    #[serde(default)]
    pub recurring: bool,
    /// Free days, 0 to 365, before a subscription's first charge, for a
    /// profile that doesn't hold the role already.
    #[serde(default)]
    pub trial_days: i32,
    /// Replace the buyer's other paid role at once, rather than start when
    /// their paid time ends (UNA's "immediate").
    #[serde(default)]
    pub immediate: bool,
}

impl Validate for NewRolePrice {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=MAX_AMOUNT).contains(&self.amount) {
            errors.push(FieldError::new(
                "amount",
                "out_of_range",
                "Must be more than 0.",
            ));
        }
        self.currency = self.currency.trim().to_ascii_uppercase();
        if self.currency.len() != 3 || !self.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            errors.push(FieldError::new(
                "currency",
                "invalid_currency",
                "Use the currency's three-letter code.",
            ));
        } else if una_core::money::decimals(&self.currency) == 3 && self.amount % 10 != 0 {
            // Stripe charges such a currency to the hundredth only, and
            // would refuse every checkout at this price.
            errors.push(FieldError::new(
                "amount",
                "invalid",
                "In a currency of three decimals, the last must be 0.",
            ));
        }
        if let Some(period) = self.period
            && !(1..=1_000).contains(&period.count)
        {
            errors.push(FieldError::new(
                "period.count",
                "out_of_range",
                "Must be 1 to 1000.",
            ));
        }
        if self.recurring {
            match self.period {
                None => errors.push(FieldError::new(
                    "period",
                    "required",
                    "A subscription needs a period.",
                )),
                Some(period) if !stripe::renews_at_most_three_years(period.unit, period.count) => {
                    errors.push(FieldError::new(
                        "period.count",
                        "out_of_range",
                        "A subscription renews at most every three years.",
                    ));
                }
                Some(_) => {}
            }
        }
        if !(0..=365).contains(&self.trial_days) {
            errors.push(FieldError::new(
                "trial_days",
                "out_of_range",
                "Must be 0 to 365.",
            ));
        } else if self.trial_days > 0 && !self.recurring {
            errors.push(FieldError::new(
                "trial_days",
                "invalid",
                "Only a subscription has a trial.",
            ));
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

/// Puts a role on sale at a price. A role may have several (a month, a
/// year); staff roles, roles that follow from an account's state and roles
/// holding a sensitive permission can't be sold.
#[utoipa::path(
    post, path = "/admin/role-prices", tag = "admin", operation_id = "createRolePrice",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    request_body = NewRolePrice,
    responses(
        (status = 201, body = RolePrice),
        (status = 404, description = "No such role.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`price_limit`: the role has as many prices as it may.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`role_not_for_sale`, `invalid_currency`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn create_price(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<NewRolePrice>,
) -> ApiResult<(StatusCode, Json<RolePrice>)> {
    let by = require_admin_change(&state, &viewer, admin::CONFIGURATION).await?;
    check_sellable(&acl, &input.role)?;
    let id = state.new_id()?;
    let term = Period::term(input.period);
    let (unit, count) = match term {
        Term::For(unit, count) => (Some(unit.as_str()), Some(count)),
        Term::Lifetime => (None, None),
    };
    let mut tx = state.db().rw().begin().await?;
    // The role's row is locked, so two prices added at once count each other.
    let prices = sqlx::query_scalar!(
        r#"SELECT (SELECT count(*) FROM role_prices WHERE role = r.key) AS "count!"
           FROM roles r WHERE r.key = $1 FOR UPDATE"#,
        input.role,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("role"))?;
    if prices >= PRICES_PER_ROLE {
        return Err(Error::conflict("price_limit").into());
    }
    sqlx::query!(
        "INSERT INTO role_prices
             (id, role, amount, currency, period_unit, period_count, created_by, recurring, trial_days,
              immediate)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        id.get(),
        input.role,
        input.amount,
        input.currency,
        unit,
        count,
        by.get(),
        input.recurring,
        input.trial_days,
        input.immediate,
    )
    .execute(&mut *tx)
    .await?;
    let details = json!({
        "role": input.role, "amount": input.amount, "currency": input.currency, "period": input.period,
        "recurring": input.recurring, "trial_days": input.trial_days, "immediate": input.immediate,
    });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "role_price.create",
        &id.to_string(),
        details,
    )
    .await?;
    let created = price(&mut tx, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(created)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RolePriceChanges {
    /// Offer it, or stop offering it.
    pub active: bool,
}

/// Switches a price on or off. A price's amount and term never change:
/// switch it off and add another.
#[utoipa::path(
    patch, path = "/admin/role-prices/{id}", tag = "admin", operation_id = "updateRolePrice",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)), request_body = RolePriceChanges,
    responses(
        (status = 200, body = RolePrice),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_price(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<RolePriceChanges>,
) -> ApiResult<Json<RolePrice>> {
    let by = require_admin_change(&state, &viewer, admin::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    let changed = sqlx::query!(
        "UPDATE role_prices SET active = $2 WHERE id = $1",
        id.get(),
        changes.active,
    )
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() == 0 {
        return Err(Error::not_found("price").into());
    }
    let details = json!({ "active": changes.active });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "role_price.update",
        &id.to_string(),
        details,
    )
    .await?;
    let updated = price(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(updated))
}

/// Deletes a price nobody ordered; one that was ordered is switched off
/// instead (`409 price_ordered`).
#[utoipa::path(
    delete, path = "/admin/role-prices/{id}", tag = "admin", operation_id = "deleteRolePrice",
    extensions(("x-una-permission" = json!(["studio.configuration"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`price_ordered`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_price(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, admin::CONFIGURATION).await?;
    let mut tx = state.db().rw().begin().await?;
    let found = price(&mut tx, id).await?;
    if found.ordered {
        return Err(Error::conflict("price_ordered").into());
    }
    sqlx::query!("DELETE FROM role_prices WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "role_price.delete",
        &id.to_string(),
        json!({ "role": found.role }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sells terms of member roles: an item is a price.
pub(crate) struct RoleSeller;

impl Seller for RoleSeller {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn offer<'a>(
        &'a self,
        state: &'a AppState,
        item: Id,
        buyer: &'a Buyer,
    ) -> BoxFuture<'a, Result<Offer>> {
        Box::pin(async move {
            let mut conn = state.db().rw().acquire().await?;
            let row = sqlx::query!(
                r#"SELECT p.role, p.amount, p.currency, p.period_unit, p.period_count,
                          p.recurring, p.trial_days, p.immediate,
                          p.active AND r.active AS "on_sale!", r.title
                   FROM role_prices p JOIN roles r ON r.key = p.role
                   WHERE p.id = $1"#,
                item.get(),
            )
            .fetch_optional(&mut *conn)
            .await?
            .ok_or(Error::not_found("price"))?;
            if !row.on_sale {
                return Err(Error::conflict("price_off"));
            }
            check_sellable(&state.ext::<Acl>(), &row.role)?;
            let for_good = sqlx::query_scalar!(
                r#"SELECT EXISTS (
                       SELECT 1 FROM profile_roles
                       WHERE profile_id = $1 AND role = $3 AND expires_at IS NULL
                       UNION ALL
                       SELECT 1 FROM account_roles
                       WHERE account_id = $2 AND role = $3 AND expires_at IS NULL
                   ) AS "held!""#,
                buyer.profile.get(),
                buyer.account.get(),
                row.role,
            )
            .fetch_one(&mut *conn)
            .await?;
            if for_good {
                return Err(Error::conflict("role_held"));
            }
            // A trial is for a first subscription to the role, by a profile
            // that doesn't hold it now: once per profile and account.
            let trial_days = if row.trial_days > 0 {
                let tried = sqlx::query_scalar!(
                    r#"SELECT EXISTS (
                           SELECT 1 FROM profile_roles
                           WHERE profile_id = $1 AND role = $3 AND expires_at > now()
                       ) OR EXISTS (
                           SELECT 1 FROM payment_subscriptions
                           WHERE profile_id = $1 AND item_kind = $4 AND item_group = $3
                       ) OR EXISTS (
                           SELECT 1 FROM payment_subscriptions
                           WHERE account_id = $2 AND item_kind = $4 AND item_group = $3
                       ) AS "tried!""#,
                    buyer.profile.get(),
                    buyer.account.get(),
                    row.role,
                    KIND,
                )
                .fetch_one(&mut *conn)
                .await?;
                if tried { 0 } else { row.trial_days }
            } else {
                0
            };
            // A subscription bought while paid time runs is charged first
            // when that time ends, and starts then; Stripe defers a first
            // charge by at least two days, and less is let overlap.
            let starts_at = if row.recurring && !row.immediate {
                terms::latest(&mut conn, buyer.profile)
                    .await?
                    .and_then(|l| l.ends_at)
                    .filter(|end| {
                        *end > state.clock().database_now() + TimeDelta::hours(DEFER_AT_LEAST_HOURS)
                    })
            } else {
                None
            };
            Ok(Offer {
                title: row.title,
                amount: row.amount,
                currency: row.currency,
                term: Term::from_parts(row.period_unit.as_deref(), row.period_count)?,
                recurring: row.recurring,
                trial_days: if starts_at.is_some() { 0 } else { trial_days },
                group: row.role,
                immediate: row.immediate,
                starts_at,
            })
        })
    }

    fn deliver<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        sale: &'a Sale,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let profile = sale.profile.ok_or(Error::not_found("profile"))?;
            let role = sqlx::query_scalar!(
                "SELECT role FROM role_prices WHERE id = $1",
                sale.item.get()
            )
            .fetch_optional(&mut *conn)
            .await?
            .ok_or(Error::not_found("price"))?;
            check_sellable(&state.ext::<Acl>(), &role)?;
            terms::lock_recipient(conn, profile).await?;
            let order = (sale.order, profile);
            // A subscription that starts when the paid time ends gives
            // nothing now: its first charge, a renewal, does.
            if !sale.renewal
                && sale
                    .starts_at
                    .is_some_and(|s| s > state.clock().database_now())
            {
                terms::stop_renewing_others(conn, state, profile, &role).await?;
                return Ok(());
            }
            let latest = if sale.renewal {
                None
            } else {
                terms::latest(conn, profile).await?
            };
            // UNA starts a level at once over one held for good.
            let replace = !sale.renewal
                && (sale.immediate
                    || latest
                        .as_ref()
                        .is_some_and(|l| l.ends_at.is_none() && l.role != role));
            if replace {
                terms::replace_others(conn, state, order, &role).await?;
            } else if !sale.renewal {
                terms::stop_renewing_others(conn, state, profile, &role).await?;
            }
            let waits_for = match (&latest, sale.until) {
                (Some(l), None) if !replace && (l.role != role || l.queued) => l.ends_at,
                _ => None,
            };
            let what = match (sale.until, waits_for) {
                (Some(until), _) => Give::Until(until),
                (None, Some(starts_at)) => {
                    let given =
                        terms::queue(conn, state, order, &role, sale.term, starts_at).await?;
                    audit_delivered(conn, state, sale.order, profile, &role, &given, true).await?;
                    return Ok(());
                }
                (None, None) => Give::Add(sale.term),
            };
            let given = terms::give(conn, profile, &role, what).await?;
            sqlx::query!(
                "INSERT INTO role_terms (order_id, profile_id, role, starts_at, ends_at)
                 VALUES ($1, $2, $3, $4, $5)",
                sale.order.get(),
                profile.get(),
                role,
                given.starts_at,
                given.ends_at,
            )
            .execute(&mut *conn)
            .await?;
            audit_delivered(conn, state, sale.order, profile, &role, &given, false).await
        })
    }

    fn take_back<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        refunded: &'a Refunded,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(profile) = refunded.profile else {
                return Ok(());
            };
            if terms::lock_profile(conn, profile).await.is_err() {
                return Ok(());
            }
            let ended = terms::end(conn, refunded.order, Ended::Refunded).await?;
            let Some((holder, term)) = ended else {
                return Ok(());
            };
            Record {
                action: "payments.role_taken_back",
                target: refunded.order.to_string(),
                details: json!({ "by": "payments", "role": term.role, "queued": term.queued }),
                subject: Subject::profile(holder),
                ..Record::default()
            }
            .write_in(conn, state.ids())
            .await?;
            Ok(())
        })
    }

    fn end_trial<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        ended: &'a TrialEnded,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            // As deliveries and refunds do, before holds and terms.
            if terms::lock_profile(conn, ended.profile).await.is_err() {
                return Ok(());
            }
            let ended_role = sqlx::query_scalar!(
                "UPDATE profile_roles SET expires_at = now()
                 WHERE profile_id = $1
                   AND role = (SELECT role FROM role_prices WHERE id = $2)
                   AND expires_at > now() AND expires_at <= $3
                 RETURNING role",
                ended.profile.get(),
                ended.item.get(),
                ended.trial_until,
            )
            .fetch_optional(&mut *conn)
            .await?;
            terms::trial_ended(conn, ended.subscription).await?;
            if let Some(role) = ended_role {
                Record {
                    action: "payments.trial_ended",
                    target: ended.subscription.to_string(),
                    details: json!({ "by": "payments", "role": role }),
                    subject: Subject::profile(ended.profile),
                    ..Record::default()
                }
                .write_in(conn, state.ids())
                .await?;
            }
            Ok(())
        })
    }
}
