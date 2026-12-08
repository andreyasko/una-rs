use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use una_acl::Acl;
use una_core::{Error, FieldError, Id, Validate};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, Json, Path, Problem, Valid};
use una_kernel::{AppState, Enqueue};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::jobs::SettleOrder;
use crate::orders::{self, Checkout, Order};
use crate::{Buyer, Payments, permissions, roles};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(roles::list_offers))
        .routes(routes!(create_checkout))
        .routes(routes!(get_order))
        .routes(routes!(confirm_order))
        .routes(routes!(stripe_webhook))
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
        (status = 409, description = "`price_off`: no longer offered; `role_held`: the profile holds the role for good.", body = Problem, content_type = "application/problem+json"),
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

/// The checkout events una-rs acts on, and whether each says a delayed
/// payment failed.
fn checkout_event(kind: &str) -> Option<bool> {
    match kind {
        "checkout.session.completed"
        | "checkout.session.async_payment_succeeded"
        | "checkout.session.expired" => Some(false),
        "checkout.session.async_payment_failed" => Some(true),
        _ => None,
    }
}

/// Stripe's webhook. The event must be signed with the endpoint's secret
/// (`Stripe-Signature`); a checkout's event queues the settling of its
/// order, once per event. Events of other kinds, of the other mode, or of
/// checkouts that aren't this site's are answered and dropped.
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
    let Some(failed) = checkout_event(&event.kind) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if event.data.object.object != "checkout.session" {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mut tx = state.db().rw().begin().await?;
    let order = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM payment_orders
           WHERE provider = 'stripe' AND checkout_ref = $1"#,
        event.data.object.id,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(order) = order else {
        return Ok(StatusCode::NO_CONTENT);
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
        Enqueue::new(&SettleOrder { order, failed })?
            .send(&mut tx, state.ids())
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
