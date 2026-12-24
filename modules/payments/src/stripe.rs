//! Stripe: Checkout Sessions on Stripe's hosted page and signed webhooks.
//! The few calls una-rs makes, over Stripe's form-encoded API, with the
//! API version pinned so the objects read back keep their shape whatever
//! the account's default version is.

use std::time::Duration;

use anyhow::Context;
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;
use una_acl::{PeriodUnit, Term};
use una_core::{Error, Id, Result};
use utoipa::ToSchema;

use crate::PaymentsConfig;

const API: &str = "https://api.stripe.com";
/// The API version every call names (`Stripe-Version`).
const VERSION: &str = "2026-11-18.endive";
/// How far a webhook's timestamp may be from now, as Stripe's libraries
/// allow by default.
const TOLERANCE_SECS: i64 = 300;

/// A secret given inline or as a file, inline first.
fn secret(inline: &Option<String>, path: &Option<String>, what: &str) -> anyhow::Result<String> {
    let value = match (inline, path) {
        (Some(value), _) if !value.trim().is_empty() => value.clone(),
        (_, Some(path)) if !path.trim().is_empty() => std::fs::read_to_string(path)
            .with_context(|| format!("payments.stripe_{what}_path couldn't be read"))?,
        _ => anyhow::bail!(
            "payments.stripe_{what} or payments.stripe_{what}_path is required to take payments through Stripe"
        ),
    };
    Ok(value.trim().to_owned())
}

/// The address of a stand-in for Stripe's API, for tests. Every call carries
/// the secret key, so a mistyped or injected address must not get a real
/// one: only a test key goes to it, and only on this machine.
fn stand_in(url: &str, live: bool) -> anyhow::Result<String> {
    let host = reqwest::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .and_then(|u| u.host_str().map(|h| h.trim_matches(['[', ']']).to_owned()));
    let here = host.is_some_and(|host| {
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    anyhow::ensure!(
        here && !live,
        "payments.stripe_api_url is for tests: it takes a test key (sk_test_… or rk_test_…) and an \
         http address on this machine (127.0.0.1, ::1 or localhost); leave it out to use Stripe"
    );
    Ok(url.trim_end_matches('/').to_owned())
}

pub(crate) struct Stripe {
    client: reqwest::Client,
    api: String,
    key: String,
    webhook_secret: String,
    /// Whether the key is a live one.
    pub(crate) live: bool,
}

/// What una-rs reads of a Checkout Session.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Session {
    pub(crate) id: String,
    /// `open`, `complete` or `expired`.
    pub(crate) status: Option<String>,
    /// `paid`, `unpaid` or `no_payment_required`.
    pub(crate) payment_status: String,
    pub(crate) amount_total: Option<i64>,
    pub(crate) currency: Option<String>,
    pub(crate) payment_intent: Option<String>,
    pub(crate) client_reference_id: Option<String>,
    pub(crate) livemode: bool,
    pub(crate) url: Option<String>,
    /// `payment` or `subscription`.
    #[serde(default)]
    pub(crate) mode: Option<String>,
    /// The subscription a subscription's checkout made (`sub_…`).
    #[serde(default)]
    pub(crate) subscription: Option<String>,
    /// Its first invoice (`in_…`).
    #[serde(default)]
    pub(crate) invoice: Option<String>,
}

/// What una-rs reads of a Subscription.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Subscription {
    pub(crate) id: String,
    /// `incomplete`, `incomplete_expired`, `trialing`, `active`,
    /// `past_due`, `canceled`, `unpaid` or `paused`.
    pub(crate) status: String,
    pub(crate) cancel_at_period_end: bool,
    pub(crate) trial_end: Option<i64>,
    pub(crate) livemode: bool,
    /// The newest invoice (`in_…`).
    pub(crate) latest_invoice: Option<String>,
    pub(crate) items: List<SubscriptionItem>,
    #[serde(default)]
    pub(crate) cancellation_details: Option<CancellationDetails>,
}

impl Subscription {
    /// When the paid (or trial) period ends: the latest of its items'.
    pub(crate) fn period_end(&self) -> Option<DateTime<Utc>> {
        self.items
            .data
            .iter()
            .map(|item| item.current_period_end)
            .max()
            .and_then(|t| DateTime::from_timestamp(t, 0))
    }

    pub(crate) fn trial_end(&self) -> Option<DateTime<Utc>> {
        self.trial_end.and_then(|t| DateTime::from_timestamp(t, 0))
    }

    /// Whether the buyer, staff or una-rs ended it, rather than Stripe for
    /// want of payment.
    pub(crate) fn ended_on_request(&self) -> bool {
        let details = self.cancellation_details.as_ref();
        details.and_then(|d| d.reason.as_deref()) == Some("cancellation_requested")
    }
}

/// Why Stripe says a subscription was cancelled.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct CancellationDetails {
    /// `cancellation_requested`, `payment_failed` or `payment_disputed`.
    pub(crate) reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct List<T> {
    pub(crate) data: Vec<T>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SubscriptionItem {
    pub(crate) current_period_end: i64,
}

/// What una-rs reads of an Invoice.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Invoice {
    pub(crate) id: String,
    /// `draft`, `open`, `paid`, `uncollectible` or `void`.
    pub(crate) status: Option<String>,
    pub(crate) amount_paid: i64,
    pub(crate) currency: String,
    /// `subscription_create` for a subscription's first invoice,
    /// `subscription_cycle` for a renewal.
    pub(crate) billing_reason: Option<String>,
    pub(crate) livemode: bool,
    pub(crate) parent: Option<InvoiceParent>,
}

impl Invoice {
    /// The checkout's order that started the subscription it bills.
    pub(crate) fn una_order(&self) -> Option<&str> {
        self.parent
            .as_ref()?
            .subscription_details
            .as_ref()?
            .metadata
            .get("una_order")
            .map(String::as_str)
    }

    /// The subscription it bills, if any.
    pub(crate) fn subscription(&self) -> Option<&str> {
        self.parent
            .as_ref()?
            .subscription_details
            .as_ref()?
            .subscription
            .as_deref()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct InvoiceParent {
    pub(crate) subscription_details: Option<SubscriptionDetails>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SubscriptionDetails {
    pub(crate) subscription: Option<String>,
    /// The subscription's metadata when the invoice was made: `una_order`
    /// names the checkout that started it.
    #[serde(default)]
    pub(crate) metadata: std::collections::HashMap<String, String>,
}

/// What una-rs reads of a Refund.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Refund {
    pub(crate) id: String,
    /// In Stripe's units of `currency`.
    pub(crate) amount: i64,
    pub(crate) currency: String,
    /// `pending`, `requires_action`, `succeeded`, `failed` or `canceled`.
    pub(crate) status: Option<String>,
    pub(crate) payment_intent: Option<String>,
    /// `duplicate`, `fraudulent`, `requested_by_customer` or
    /// `expired_uncaptured_charge`.
    pub(crate) reason: Option<String>,
    /// `una_order` and `una_refund` when una-rs made it.
    #[serde(default)]
    pub(crate) metadata: std::collections::HashMap<String, String>,
}

/// What una-rs reads of an InvoicePayment: which payment paid an invoice.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct InvoicePayment {
    /// The invoice it paid (`in_…`).
    pub(crate) invoice: Option<String>,
    /// `open`, `paid` or `canceled`.
    pub(crate) status: Option<String>,
    pub(crate) payment: InvoicePaymentRef,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct InvoicePaymentRef {
    /// `payment_intent` or `charge`.
    #[serde(rename = "type")]
    pub(crate) kind: Option<String>,
    pub(crate) payment_intent: Option<String>,
}

/// What una-rs reads of a PaymentIntent.
#[derive(Debug, Clone, Deserialize)]
struct Payment {
    /// `una_order` when a checkout of una-rs's made it.
    #[serde(default)]
    metadata: std::collections::HashMap<String, String>,
}

/// A refund to ask Stripe for.
pub(crate) struct NewRefund<'a> {
    /// The refund's id here: its idempotency key and metadata.
    pub(crate) refund: Id,
    pub(crate) order: Id,
    pub(crate) payment_intent: &'a str,
    /// In the order's minor units.
    pub(crate) amount: i64,
    pub(crate) currency: &'a str,
    pub(crate) reason: Option<&'a str>,
}

/// What a checkout is made of.
pub(crate) struct NewSession<'a> {
    pub(crate) order: Id,
    pub(crate) title: &'a str,
    pub(crate) amount: i64,
    pub(crate) currency: &'a str,
    pub(crate) success_url: &'a str,
    pub(crate) cancel_url: &'a str,
    pub(crate) expires_at: DateTime<Utc>,
    /// A subscription renewing each `term`, after `trial_days` free; a
    /// one-off payment otherwise.
    pub(crate) renews: Option<Renewal>,
}

/// How a subscription's checkout renews.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Renewal {
    pub(crate) term: Term,
    pub(crate) trial_days: i32,
    /// The first charge waits until then (the buyer's paid time ends), in
    /// place of a trial.
    pub(crate) starts_at: Option<DateTime<Utc>>,
}

/// A webhook's event, as far as una-rs reads one. Stripe sends more.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = StripeEvent)]
pub(crate) struct Event {
    /// `evt_…`.
    pub(crate) id: String,
    /// `checkout.session.completed` and the like.
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) livemode: bool,
    pub(crate) data: EventData,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = StripeEventData)]
pub(crate) struct EventData {
    pub(crate) object: EventObject,
}

/// What the event is about.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = StripeEventObject)]
pub(crate) struct EventObject {
    /// `cs_…` for a Checkout Session, `in_…` for an invoice, `sub_…` for
    /// a subscription, `re_…` for a refund.
    pub(crate) id: String,
    /// `checkout.session`, `invoice`, `subscription` or `refund`.
    pub(crate) object: String,
    /// An invoice's parent, read only to tell whether the invoice could be
    /// this site's: what it says is fetched from Stripe before acting.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub(crate) parent: Option<InvoiceParent>,
}

#[derive(Deserialize)]
struct StripeError {
    error: StripeErrorBody,
}

#[derive(Deserialize)]
struct StripeErrorBody {
    #[serde(rename = "type")]
    kind: Option<String>,
    code: Option<String>,
}

impl Stripe {
    pub(crate) fn new(config: &PaymentsConfig) -> anyhow::Result<Self> {
        let key = secret(
            &config.stripe_secret_key,
            &config.stripe_secret_key_path,
            "secret_key",
        )?;
        let webhook_secret = secret(
            &config.stripe_webhook_secret,
            &config.stripe_webhook_secret_path,
            "webhook_secret",
        )?;
        let live = key.starts_with("sk_live_") || key.starts_with("rk_live_");
        anyhow::ensure!(
            live || key.starts_with("sk_test_") || key.starts_with("rk_test_"),
            "payments.stripe_secret_key isn't a Stripe secret key (sk_… or rk_…)"
        );
        let api = match &config.stripe_api_url {
            None => API.to_owned(),
            Some(url) => stand_in(url, live)?,
        };
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("una-rs/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            client,
            api,
            key,
            webhook_secret,
            live,
        })
    }

    /// Opens a checkout for a one-off payment. The order's id is the
    /// request's idempotency key, so a call made again can't open a second.
    pub(crate) async fn create_session(&self, new: &NewSession<'_>) -> Result<Session> {
        let order = new.order.to_string();
        let amount = to_stripe_amount(new.amount, new.currency).to_string();
        let currency = new.currency.to_ascii_lowercase();
        // Stripe refuses a session closing sooner than 30 minutes after it
        // opens, which an order made a moment ago for 30 minutes would.
        let soonest = Utc::now() + chrono::Duration::seconds(30 * 60 + 30);
        let expires_at = new.expires_at.max(soonest).timestamp().to_string();
        let mut form: Vec<(&str, String)> = vec![
            ("line_items[0][quantity]", "1".into()),
            ("line_items[0][price_data][currency]", currency),
            ("line_items[0][price_data][unit_amount]", amount),
            (
                "line_items[0][price_data][product_data][name]",
                new.title.into(),
            ),
            ("client_reference_id", order.clone()),
            ("metadata[una_order]", order.clone()),
            ("success_url", new.success_url.into()),
            ("cancel_url", new.cancel_url.into()),
            ("expires_at", expires_at),
        ];
        match new.renews {
            None => {
                form.push(("mode", "payment".into()));
                form.push(("payment_intent_data[metadata][una_order]", order.clone()));
            }
            Some(renewal) => {
                let Term::For(unit, count) = renewal.term else {
                    return Err(Error::Internal(anyhow::anyhow!(
                        "a subscription needs a period"
                    )));
                };
                form.push(("mode", "subscription".into()));
                form.push((
                    "line_items[0][price_data][recurring][interval]",
                    unit.as_str().into(),
                ));
                form.push((
                    "line_items[0][price_data][recurring][interval_count]",
                    count.to_string(),
                ));
                form.push(("subscription_data[metadata][una_order]", order.clone()));
                if let Some(starts_at) = renewal.starts_at {
                    form.push((
                        "subscription_data[trial_end]",
                        starts_at.timestamp().to_string(),
                    ));
                } else if renewal.trial_days > 0 {
                    form.push((
                        "subscription_data[trial_period_days]",
                        renewal.trial_days.to_string(),
                    ));
                }
            }
        }
        let request = self
            .client
            .post(format!("{}/v1/checkout/sessions", self.api))
            .header("Idempotency-Key", format!("una-order-{order}"))
            .form(&form);
        self.send(request).await
    }

    /// The session as Stripe has it now.
    pub(crate) async fn session(&self, id: &str) -> Result<Session> {
        let request = self.client.get(format!(
            "{}/v1/checkout/sessions/{}",
            self.api,
            path_id(id)?
        ));
        self.send(request).await
    }

    /// The subscription as Stripe has it now.
    pub(crate) async fn subscription(&self, id: &str) -> Result<Subscription> {
        let request = self
            .client
            .get(format!("{}/v1/subscriptions/{}", self.api, path_id(id)?));
        self.send(request).await
    }

    /// The invoice as Stripe has it now.
    pub(crate) async fn invoice(&self, id: &str) -> Result<Invoice> {
        let request = self
            .client
            .get(format!("{}/v1/invoices/{}", self.api, path_id(id)?));
        self.send(request).await
    }

    /// Makes a subscription end with its paid period (`true`), or renew
    /// again (`false`).
    pub(crate) async fn cancel_at_period_end(
        &self,
        id: &str,
        cancel: bool,
    ) -> Result<Subscription> {
        let request = self
            .client
            .post(format!("{}/v1/subscriptions/{}", self.api, path_id(id)?))
            .form(&[(
                "cancel_at_period_end",
                if cancel { "true" } else { "false" },
            )]);
        self.send(request).await
    }

    /// Ends a subscription now, charging and crediting nothing more.
    pub(crate) async fn cancel_now(&self, id: &str) -> Result<Subscription> {
        let request = self
            .client
            .delete(format!("{}/v1/subscriptions/{}", self.api, path_id(id)?));
        self.send(request).await
    }

    /// Gives back `amount` of a payment. The refund's id here is the
    /// request's idempotency key, so a refund sent again after an answer
    /// that never came can't refund twice.
    pub(crate) async fn create_refund(&self, new: &NewRefund<'_>) -> Result<Refund> {
        let mut form: Vec<(&str, String)> = vec![
            ("payment_intent", new.payment_intent.into()),
            (
                "amount",
                to_stripe_amount(new.amount, new.currency).to_string(),
            ),
            ("metadata[una_order]", new.order.to_string()),
            ("metadata[una_refund]", new.refund.to_string()),
        ];
        if let Some(reason) = new.reason {
            form.push(("reason", reason.into()));
        }
        let request = self
            .client
            .post(format!("{}/v1/refunds", self.api))
            .header("Idempotency-Key", format!("una-refund-{}", new.refund))
            .form(&form);
        self.send(request).await
    }

    /// The refund as Stripe has it now.
    pub(crate) async fn refund(&self, id: &str) -> Result<Refund> {
        let request = self
            .client
            .get(format!("{}/v1/refunds/{}", self.api, path_id(id)?));
        self.send(request).await
    }

    /// The refund of `payment_intent` that was made for `refund` here, if
    /// Stripe made one: a payment has few refunds, all in one page.
    pub(crate) async fn refund_made(
        &self,
        payment_intent: &str,
        refund: Id,
    ) -> Result<Option<Refund>> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/v1/refunds", self.api),
            [
                ("payment_intent", path_id(payment_intent)?),
                ("limit", "100"),
            ],
        )
        .map_err(|e| Error::Internal(e.into()))?;
        let made: List<Refund> = self.send(self.client.get(url)).await?;
        let refund = refund.to_string();
        Ok(made
            .data
            .into_iter()
            .find(|r| r.metadata.get("una_refund") == Some(&refund)))
    }

    /// The order whose checkout made a one-off payment, if una-rs's did.
    /// A payment Stripe doesn't know isn't this site's.
    pub(crate) async fn order_of_payment(&self, payment_intent: &str) -> Result<Option<Id>> {
        let request = self.client.get(format!(
            "{}/v1/payment_intents/{}",
            self.api,
            path_id(payment_intent)?
        ));
        let payment: Option<Payment> = self.find(request).await?;
        Ok(payment.and_then(|p| p.metadata.get("una_order")?.parse().ok()))
    }

    /// The PaymentIntent that paid `invoice`: an invoice carries none of
    /// its own since API version 2025-03-31, and may be paid in parts, of
    /// which this is the first that was paid.
    pub(crate) async fn invoice_payment_intent(&self, invoice: &str) -> Result<Option<String>> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/v1/invoice_payments", self.api),
            [("invoice", path_id(invoice)?), ("status", "paid")],
        )
        .map_err(|e| Error::Internal(e.into()))?;
        let request = self.client.get(url);
        let payments: List<InvoicePayment> = self.send(request).await?;
        Ok(payments
            .data
            .into_iter()
            .filter(|p| p.payment.kind.as_deref() == Some("payment_intent"))
            .find_map(|p| p.payment.payment_intent))
    }

    /// The invoice a PaymentIntent paid, if it paid one.
    pub(crate) async fn invoice_of_payment(&self, payment_intent: &str) -> Result<Option<String>> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/v1/invoice_payments", self.api),
            [
                ("payment[type]", "payment_intent"),
                ("payment[payment_intent]", path_id(payment_intent)?),
            ],
        )
        .map_err(|e| Error::Internal(e.into()))?;
        let request = self.client.get(url);
        let payments: List<InvoicePayment> = self.send(request).await?;
        Ok(payments
            .data
            .into_iter()
            .filter(|p| p.status.as_deref() != Some("canceled"))
            .find_map(|p| p.invoice))
    }

    /// Sends a call. `payment_provider_unavailable` means Stripe may have
    /// done what it was asked: it never answered, its answer couldn't be
    /// read, or it is still working on a call with the same key. Any other
    /// error means it refused.
    async fn send<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T> {
        self.find(request)
            .await?
            .ok_or_else(|| Error::Internal(anyhow::anyhow!("Stripe refused a call (404)")))
    }

    /// Sends a call as `send` does, and answers `None` for something Stripe
    /// doesn't have.
    async fn find<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<Option<T>> {
        let request = request
            .bearer_auth(&self.key)
            .header("Stripe-Version", VERSION);
        let response = una_kernel::outbound::send(request).await.map_err(|e| {
            tracing::warn!(error = %e.without_url(), "Stripe couldn't be reached");
            unavailable()
        })?;
        let status = response.status();
        if status.is_success() {
            return response.json().await.map(Some).map_err(|e| {
                tracing::error!(error = %e.without_url(), "Stripe's answer couldn't be read");
                unavailable()
            });
        }
        let error = response.json::<StripeError>().await.ok().map(|e| e.error);
        let (kind, code) = error.map(|e| (e.kind, e.code)).unwrap_or_default();
        tracing::error!(
            status = status.as_u16(),
            kind = kind.as_deref().unwrap_or(""),
            code = code.as_deref().unwrap_or(""),
            "Stripe refused a call"
        );
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if status.is_server_error()
            || status == reqwest::StatusCode::TOO_MANY_REQUESTS
            || status == reqwest::StatusCode::CONFLICT
        {
            Err(unavailable())
        } else {
            Err(Error::Internal(anyhow::anyhow!(
                "Stripe refused a call ({})",
                status.as_u16()
            )))
        }
    }

    /// The event in a webhook's body, if `header` (`Stripe-Signature`)
    /// signs it with the endpoint's secret within the tolerance.
    pub(crate) fn verified_event(&self, header: &str, body: &[u8]) -> Result<Event> {
        if !verify(
            self.webhook_secret.as_bytes(),
            header,
            body,
            Utc::now().timestamp(),
        ) {
            return Err(Error::unauthenticated_because("signature_invalid"));
        }
        serde_json::from_slice(body)
            .map_err(|_| Error::invalid("body", "malformed_json", "The event couldn't be read."))
    }
}

/// An object's id as a path segment: Stripe's ids are letters, digits and
/// underscores, and anything else (from a stored row gone wrong) is refused
/// rather than put in a URL.
fn path_id(id: &str) -> Result<&str> {
    if !id.is_empty()
        && id.len() <= 255
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        Ok(id)
    } else {
        Err(Error::Internal(anyhow::anyhow!("not a Stripe id")))
    }
}

/// The longest period Stripe renews: three years, 36 months or 156 weeks.
pub(crate) fn renews_at_most_three_years(unit: PeriodUnit, count: i32) -> bool {
    let limit = match unit {
        PeriodUnit::Day => 3 * 365,
        PeriodUnit::Week => 156,
        PeriodUnit::Month => 36,
        PeriodUnit::Year => 3,
    };
    count <= limit
}

fn unavailable() -> Error {
    Error::Unavailable {
        reason: "payment_provider_unavailable",
    }
}

/// Whether `header` holds a `v1` signature of `t.body` under `secret`,
/// with `t` within the tolerance of `now`. Other schemes are ignored, and
/// any one of several `v1` signatures will do (a secret being rolled).
pub(crate) fn verify(secret: &[u8], header: &str, body: &[u8], now: i64) -> bool {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", t)) => timestamp = t.parse::<i64>().ok(),
            Some(("v1", hex)) => {
                if let Ok(bytes) = data_encoding::HEXLOWER_PERMISSIVE.decode(hex.as_bytes()) {
                    signatures.push(bytes);
                }
            }
            _ => {}
        }
    }
    let Some(timestamp) = timestamp else {
        return false;
    };
    if (now - timestamp).abs() > TOLERANCE_SECS {
        return false;
    }
    signatures.iter().any(|signature| {
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(secret) else {
            return false;
        };
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        mac.verify_slice(signature).is_ok()
    })
}

/// A signature header for `body`, as Stripe would send it. For tests.
#[doc(hidden)]
pub fn sign(secret: &str, body: &[u8], timestamp: i64) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .unwrap_or_else(|_| unreachable!());
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    let signature = data_encoding::HEXLOWER.encode(&mac.finalize().into_bytes());
    format!("t={timestamp},v1={signature}")
}

/// The amount Stripe expects for `amount` minor units of `currency`: the
/// same but for the two currencies Stripe counts in hundredths though they
/// have none (ISK, UGX), where 5 is sent as 500.
pub(crate) fn to_stripe_amount(amount: i64, currency: &str) -> i64 {
    if matches!(currency, "ISK" | "UGX") {
        amount.saturating_mul(100)
    } else {
        amount
    }
}

/// [`to_stripe_amount`] the other way: what `amount` of Stripe's units of
/// `currency` is in its minor units.
pub(crate) fn from_stripe_amount(amount: i64, currency: &str) -> i64 {
    if currency.eq_ignore_ascii_case("ISK") || currency.eq_ignore_ascii_case("UGX") {
        amount / 100
    } else {
        amount
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "whsec_test";

    #[test]
    fn a_signature_is_checked_with_its_timestamp() {
        let body = br#"{"id":"evt_1"}"#;
        let header = sign(SECRET, body, 1_000);
        assert!(verify(SECRET.as_bytes(), &header, body, 1_000));
        assert!(verify(SECRET.as_bytes(), &header, body, 1_299));
        assert!(!verify(SECRET.as_bytes(), &header, body, 1_301), "stale");
        assert!(
            !verify(SECRET.as_bytes(), &header, body, 699),
            "from the future"
        );
        assert!(
            !verify(b"whsec_other", &header, body, 1_000),
            "other secret"
        );
        assert!(
            !verify(SECRET.as_bytes(), &header, b"{}", 1_000),
            "other body"
        );
    }

    #[test]
    fn any_v1_signature_will_do_and_others_dont_count() {
        let body = b"{}";
        let good = sign(SECRET, body, 50);
        let signature = good.split_once(",v1=").map(|(_, s)| s).unwrap();
        let header = format!("t=50,v1=00ff,v1={signature},v0=abc");
        assert!(verify(SECRET.as_bytes(), &header, body, 50));
        let only_v0 = format!("t=50,v0={signature}");
        assert!(!verify(SECRET.as_bytes(), &only_v0, body, 50));
        assert!(!verify(
            SECRET.as_bytes(),
            &format!("v1={signature}"),
            body,
            50
        ));
    }

    fn started(key: &str, api: Option<&str>) -> anyhow::Result<Stripe> {
        Stripe::new(&PaymentsConfig {
            stripe_secret_key: Some(key.into()),
            stripe_webhook_secret: Some(SECRET.into()),
            stripe_api_url: api.map(Into::into),
            ..PaymentsConfig::default()
        })
    }

    #[test]
    fn a_key_goes_only_to_stripe_or_a_stand_in_on_this_machine() {
        for key in ["sk_test_a", "rk_test_a", "sk_live_a", "rk_live_a"] {
            assert_eq!(started(key, None).unwrap().api, API, "{key}");
        }
        for url in [
            "http://127.0.0.1:12111/",
            "http://localhost:12111",
            "http://[::1]:12111",
        ] {
            assert!(started("sk_test_a", Some(url)).is_ok(), "{url}");
            assert!(started("sk_live_a", Some(url)).is_err(), "live to {url}");
            assert!(started("rk_live_a", Some(url)).is_err(), "live to {url}");
        }
        for url in [
            "https://api.stripe.com.example.test",
            "http://localhost.example.test",
            "http://127.0.0.1@example.test",
            "http://10.0.0.1",
            "file:///tmp/stripe",
            "stripe",
            "",
        ] {
            assert!(started("sk_test_a", Some(url)).is_err(), "test to {url:?}");
        }
    }

    #[test]
    fn stripe_counts_isk_and_ugx_in_hundredths() {
        assert_eq!(to_stripe_amount(1999, "EUR"), 1999);
        assert_eq!(to_stripe_amount(500, "JPY"), 500);
        assert_eq!(to_stripe_amount(5, "ISK"), 500);
        assert_eq!(from_stripe_amount(500, "isk"), 5);
        assert_eq!(from_stripe_amount(1999, "eur"), 1999);
    }
}
