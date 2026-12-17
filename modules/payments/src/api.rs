use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, Enqueue};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::jobs::{RenewSubscription, SettleOrder, SyncSubscription};
use crate::orders::{self, Checkout, Order};
use crate::subscriptions::{self, Subscription};
use crate::{Buyer, Payments, permissions, roles};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(roles::list_offers))
        .routes(routes!(create_checkout))
        .routes(routes!(get_order))
        .routes(routes!(confirm_order))
        .routes(routes!(stripe_webhook))
        .routes(routes!(list_subscriptions))
        .routes(routes!(cancel_subscription))
        .routes(routes!(resume_subscription))
        .routes(routes!(roles::list_prices, roles::create_price))
        .routes(routes!(roles::update_price, roles::delete_price))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewCheckout {
    /// What is bought: `roles.price` for a role's price.
    pub kind: String,
    /// The item of that kind: for `roles.price`, the price's id.
    pub id: Id,
}

impl Validate for NewCheckout {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let kind = self.kind.trim();
        if kind.is_empty() || kind.len() > 64 {
            return Err(vec![FieldError::new(
                "kind",
                "invalid_kind",
                "Name what is bought, such as roles.price.",
            )]);
        }
        Ok(self)
    }
}

/// Opens a checkout for an item: answers the pending order and the
/// provider's page to send the buyer to. The buyer is the profile the
/// session acts as.
#[utoipa::path(
    post, path = "/payments/checkout", tag = "payments", operation_id = "createCheckout",
    request_body = NewCheckout,
    responses(
        (status = 201, body = Checkout),
        (status = 403, description = "`profile_required`, `permission_denied`, `quota_used_up`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such item.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`price_off`: no longer offered; `role_held`: the profile holds the role for good; `subscribed`: the profile has a live subscription to it.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`role_not_for_sale`.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`payments_off`: the site takes no payments; `payment_provider_unavailable`: try again.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_checkout(
    State(state): State<AppState>,
    viewer: Viewer,
    Valid(input): Valid<NewCheckout>,
) -> ApiResult<(StatusCode, Json<Checkout>)> {
    let profile = viewer.require_profile()?;
    state.ext::<Payments>().stripe()?;
    state
        .ext::<Acl>()
        .consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::BUY,
        )
        .await?;
    let buyer = Buyer {
        account: viewer.account_id,
        profile,
        roles: viewer.roles.clone(),
    };
    let checkout = orders::checkout(&state, &buyer, input.kind.trim(), input.id).await?;
    Ok((StatusCode::CREATED, Json(checkout)))
}

/// One of the viewer's orders.
#[utoipa::path(
    get, path = "/payments/orders/{id}", tag = "payments", operation_id = "getOrder",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Order),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_order(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Order>> {
    Ok(Json(orders::mine(&state, viewer.account_id, id).await?))
}

/// Asks the provider how a pending order of the viewer's stands and
/// settles it: what a client calls when the buyer comes back from paying,
/// so the order needn't wait for the provider's webhook. Answers the order
/// as it now is.
#[utoipa::path(
    post, path = "/payments/orders/{id}/confirm", tag = "payments", operation_id = "confirmOrder",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Order),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`payments_off`, `payment_provider_unavailable`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn confirm_order(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Order>> {
    let order = orders::mine(&state, viewer.account_id, id).await?;
    if order.status != orders::OrderStatus::Pending {
        return Ok(Json(order));
    }
    let settled = orders::settle(&state, id, false)
        .await?
        .ok_or(Error::not_found("order"))?;
    Ok(Json(settled))
}

/// What a provider's event asks una-rs to do.
enum Act {
    /// Settle a checkout's order; whether a delayed payment failed.
    Settle(bool),
    /// Deliver a subscription's paid renewal.
    Renew,
    /// Read a subscription back.
    Sync,
}

/// The events una-rs acts on, and on what kind of object.
fn act(kind: &str) -> Option<(Act, &'static str)> {
    match kind {
        "checkout.session.completed"
        | "checkout.session.async_payment_succeeded"
        | "checkout.session.expired" => Some((Act::Settle(false), "checkout.session")),
        "checkout.session.async_payment_failed" => Some((Act::Settle(true), "checkout.session")),
        "invoice.paid" => Some((Act::Renew, "invoice")),
        "invoice.payment_failed" => Some((Act::Sync, "invoice")),
        "customer.subscription.updated" | "customer.subscription.deleted" => {
            Some((Act::Sync, "subscription"))
        }
        _ => None,
    }
}

/// Stripe's webhook. The event must be signed with the endpoint's secret
/// (`Stripe-Signature`). A checkout's event queues the settling of its
/// order; a subscription's, or its invoice's, queues reading it back from
/// Stripe, or delivering a paid renewal; each once per event. Events of
/// other kinds, of the other mode, or about what isn't this site's are
/// answered and dropped.
#[utoipa::path(
    post, path = "/payments/stripe/webhook", tag = "payments", operation_id = "receiveStripeEvent",
    security(("stripeSignature" = [])),
    request_body(content = crate::stripe::Event, description = "A Stripe event.", content_type = "application/json"),
    responses(
        (status = 204),
        (status = 401, description = "`signature_invalid`.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`payments_off`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn stripe_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let signature = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or(Error::unauthenticated_because("signature_invalid"))?;
    let payments = state.ext::<Payments>();
    let stripe = payments.stripe()?;
    let event = stripe.verified_event(signature, &body)?;
    if event.livemode != stripe.live {
        tracing::warn!(event = %event.id, "a Stripe event of the other mode was dropped");
        return Ok(StatusCode::NO_CONTENT);
    }
    let Some((act, object)) = act(&event.kind) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let found = &event.data.object;
    if found.object != object {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mut tx = state.db().rw().begin().await?;
    let job = match act {
        Act::Settle(failed) => {
            let order = sqlx::query_scalar!(
                r#"SELECT id AS "id: Id" FROM payment_orders
                   WHERE provider = 'stripe' AND checkout_ref = $1"#,
                found.id,
            )
            .fetch_optional(&mut *tx)
            .await?;
            let Some(order) = order else {
                return Ok(StatusCode::NO_CONTENT);
            };
            Enqueue::new(&SettleOrder { order, failed })?
        }
        Act::Renew | Act::Sync => {
            let subscription = match object {
                "invoice" => found
                    .parent
                    .as_ref()
                    .and_then(|p| p.subscription_details.as_ref())
                    .filter(|d| d.metadata.contains_key("una_order"))
                    .and_then(|d| d.subscription.clone()),
                _ => Some(found.id.clone()),
            };
            let Some(subscription) = subscription else {
                return Ok(StatusCode::NO_CONTENT);
            };
            let ours = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM payment_subscriptions
                                  WHERE provider = 'stripe' AND provider_ref = $1) AS "ours!""#,
                subscription,
            )
            .fetch_one(&mut *tx)
            .await?;
            match act {
                // A renewal may come before its checkout is settled; the
                // invoice's metadata names the checkout's order.
                Act::Renew if object == "invoice" => Enqueue::new(&RenewSubscription {
                    invoice: found.id.clone(),
                })?,
                _ if !ours => return Ok(StatusCode::NO_CONTENT),
                _ => Enqueue::new(&SyncSubscription { subscription })?,
            }
        }
    };
    let fresh = sqlx::query!(
        "INSERT INTO payment_events (provider, event_id, kind) VALUES ('stripe', $1, $2)
         ON CONFLICT DO NOTHING",
        event.id,
        event.kind,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if fresh {
        job.send(&mut tx, state.ids()).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize)]
struct SubscriptionCursor(Id);

/// The viewer's subscriptions, newest first, ended ones too.
#[utoipa::path(
    get, path = "/payments/subscriptions", tag = "payments", operation_id = "listMySubscriptions",
    params(PageRequest),
    responses((status = 200, body = Page<Subscription>)),
)]
async fn list_subscriptions(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Subscription>>> {
    let after: Option<SubscriptionCursor> = request.after()?;
    let rows = sqlx::query_as!(
        subscriptions::SubscriptionRow,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", profile_id AS "profile_id: Id",
                  item_kind, item_id AS "item_id: Id", item_group, title, amount, currency,
                  period_unit, period_count, live, provider_ref, status, cancel_at_period_end,
                  current_period_end, trial_end, created_at, ended_at
           FROM payment_subscriptions
           WHERE account_id = $1 AND id < $2
           ORDER BY id DESC LIMIT $3"#,
        viewer.account_id.get(),
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let items = rows
        .iter()
        .map(subscriptions::SubscriptionRow::view)
        .collect::<una_core::Result<Vec<_>>>()?;
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |s: &Subscription| SubscriptionCursor(s.id),
    )))
}

/// Cancels one of the viewer's subscriptions. In its free trial it ends
/// now, and so does what the trial gave; otherwise it ends with the paid
/// period, and what was paid for stays until then. Answers it as it now
/// is.
#[utoipa::path(
    post, path = "/payments/subscriptions/{id}/cancel", tag = "payments", operation_id = "cancelSubscription",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Subscription),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`payments_off`, `payment_provider_unavailable`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn cancel_subscription(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Subscription>> {
    let profile = viewer.require_profile()?;
    Ok(Json(
        subscriptions::cancel(&state, viewer.account_id, profile, id).await?,
    ))
}

/// Undoes the cancellation of one of the viewer's subscriptions before its
/// period ends: it renews again.
#[utoipa::path(
    post, path = "/payments/subscriptions/{id}/resume", tag = "payments", operation_id = "resumeSubscription",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Subscription),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`subscription_ended`.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`payments_off`, `payment_provider_unavailable`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn resume_subscription(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Subscription>> {
    Ok(Json(
        subscriptions::resume(&state, viewer.account_id, id).await?,
    ))
}
