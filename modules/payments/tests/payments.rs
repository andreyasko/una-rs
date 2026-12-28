//! Paid roles through Stripe Checkout, against a stand-in for Stripe's API
//! on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Months, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::Notify;
use una_core::{Clock, Id};
use una_kernel::Enqueue;
use una_testkit::{Answer, Asked, Auth, FakeHttp, Member, TestApp, fake_http};

#[path = "payments/gone.rs"]
mod gone;
#[path = "payments/mails.rs"]
mod mails;
#[path = "payments/stale.rs"]
mod stale;
#[path = "payments/standing.rs"]
mod standing;

const WEBHOOK_SECRET: &str = "whsec_test_secret";

/// Stripe's Checkout Sessions, kept in memory.
#[derive(Default)]
struct Fake {
    sessions: HashMap<String, Value>,
    /// Subscriptions and invoices, by id.
    subscriptions: HashMap<String, Value>,
    invoices: HashMap<String, Value>,
    /// Idempotency keys and the session each made.
    keys: HashMap<String, String>,
    created: usize,
    /// Answer every call with a 503.
    down: bool,
    /// Refunds by id, and the idempotency key each was made with.
    refunds: HashMap<String, Value>,
    refund_keys: HashMap<String, String>,
    /// Answer refunds with a 503.
    refunds_down: bool,
    /// Make refunds, then answer with a 503, as if the answer was lost.
    refunds_lost: bool,
    /// Make refunds, then answer with something that can't be read.
    refunds_garbled: bool,
    /// Answer refunds as Stripe does while the same key is being worked on.
    refunds_in_use: bool,
    /// Refuse to list refunds, as Stripe does a key without the right.
    refunds_unlisted: bool,
    /// Keep the next reading of a subscription on its way.
    held_reading: Option<Arc<Gate>>,
    /// Keep the next checkout's page on its way.
    held_checkout: Option<Arc<Gate>>,
}

/// An answer of Stripe's that arrives when it is let go.
#[derive(Default)]
struct Gate {
    taken: Notify,
    let_go: Arc<Notify>,
}

type Shared = Arc<Mutex<Fake>>;

fn error(status: StatusCode, error: Value) -> Answer {
    Answer::json(json!({ "error": error })).status(status)
}

fn unavailable() -> Answer {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        json!({ "type": "api_error" }),
    )
}

fn missing() -> Answer {
    error(
        StatusCode::NOT_FOUND,
        json!({ "type": "invalid_request_error", "code": "resource_missing" }),
    )
}

fn open_checkout(fake: &Shared, asked: &Asked) -> Answer {
    let gate = fake.lock().unwrap().held_checkout.take();
    let answer = create(fake, asked);
    match gate {
        Some(gate) => {
            gate.taken.notify_one();
            answer.held(gate.let_go.clone())
        }
        None => answer,
    }
}

fn create(fake: &Shared, asked: &Asked) -> Answer {
    let form = asked.form();
    let mut fake = fake.lock().unwrap();
    if fake.down {
        return unavailable();
    }
    assert_eq!(asked.header("authorization"), Some("Bearer sk_test_key"));
    assert!(asked.header("stripe-version").is_some());
    let key = asked.header("idempotency-key").unwrap().to_owned();
    if let Some(id) = fake.keys.get(&key) {
        return Answer::json(fake.sessions[id].clone());
    }
    fake.created += 1;
    let id = format!("cs_test_{}", fake.created);
    let session = json!({
        "id": id,
        "object": "checkout.session",
        "status": "open",
        "payment_status": "unpaid",
        "amount_total": form["line_items[0][price_data][unit_amount]"].parse::<i64>().unwrap(),
        "currency": form["line_items[0][price_data][currency]"],
        "client_reference_id": form["client_reference_id"],
        "payment_intent": null,
        "livemode": false,
        "url": format!("https://checkout.stripe.test/{id}"),
        "name": form["line_items[0][price_data][product_data][name]"],
        "mode": form["mode"],
        "subscription": null,
        "invoice": null,
        "form": form,
    });
    fake.sessions.insert(id.clone(), session.clone());
    fake.keys.insert(key, id);
    Answer::json(session)
}

fn read(fake: &Shared, asked: &Asked) -> Answer {
    let fake = fake.lock().unwrap();
    if fake.down {
        return unavailable();
    }
    found(&fake.sessions, asked)
}

/// The object the path names.
fn found(objects: &HashMap<String, Value>, asked: &Asked) -> Answer {
    objects
        .get(asked.param("id"))
        .map_or_else(missing, Answer::json)
}

fn read_subscription(fake: &Shared, asked: &Asked) -> Answer {
    let mut fake = fake.lock().unwrap();
    let answer = found(&fake.subscriptions, asked);
    match fake.held_reading.take() {
        Some(gate) => {
            gate.taken.notify_one();
            answer.held(gate.let_go.clone())
        }
        None => answer,
    }
}

fn update_subscription(fake: &Shared, asked: &Asked) -> Answer {
    let mut fake = fake.lock().unwrap();
    let Some(sub) = fake.subscriptions.get_mut(asked.param("id")) else {
        return missing();
    };
    if let Some(cancel) = asked.form().get("cancel_at_period_end") {
        sub["cancel_at_period_end"] = json!(cancel == "true");
    }
    Answer::json(sub.clone())
}

fn delete_subscription(fake: &Shared, asked: &Asked) -> Answer {
    let mut fake = fake.lock().unwrap();
    let Some(sub) = fake.subscriptions.get_mut(asked.param("id")) else {
        return missing();
    };
    sub["status"] = json!("canceled");
    sub["ended_at"] = json!(Utc::now().timestamp());
    sub["cancellation_details"] = json!({ "reason": "cancellation_requested" });
    Answer::json(sub.clone())
}

fn read_invoice(fake: &Shared, asked: &Asked) -> Answer {
    found(&fake.lock().unwrap().invoices, asked)
}

/// The stand-in: what it keeps, and the server that answers from it.
struct Stripe {
    kept: Shared,
    http: FakeHttp,
}

impl Stripe {
    fn on(&self, method: Method, path: &str, answer: fn(&Shared, &Asked) -> Answer) {
        let kept = self.kept.clone();
        self.http
            .stub_with(method, path, move |asked| answer(&kept, asked));
    }
}

impl std::ops::Deref for Stripe {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.kept
    }
}

/// Serves the fake; answers it and its base URL.
async fn stripe() -> (Stripe, String) {
    let fake = Stripe {
        kept: Shared::default(),
        http: fake_http().await,
    };
    let subscription = "/v1/subscriptions/{id}";
    fake.on(Method::POST, "/v1/checkout/sessions", open_checkout);
    fake.on(Method::GET, "/v1/checkout/sessions/{id}", read);
    fake.on(Method::GET, subscription, read_subscription);
    fake.on(Method::POST, subscription, update_subscription);
    fake.on(Method::DELETE, subscription, delete_subscription);
    fake.on(Method::GET, "/v1/invoices/{id}", read_invoice);
    fake.on(Method::POST, "/v1/refunds", create_refund);
    fake.on(Method::GET, "/v1/refunds", list_refunds);
    fake.on(Method::GET, "/v1/refunds/{id}", read_refund);
    fake.on(Method::GET, "/v1/payment_intents/{id}", read_payment);
    fake.on(Method::GET, "/v1/invoice_payments", invoice_payments);
    let base = fake.http.base().to_owned();
    (fake, base)
}

fn change(fake: &Shared, id: &str, f: impl FnOnce(&mut Value)) {
    f(fake.lock().unwrap().sessions.get_mut(id).unwrap());
}

fn pay(fake: &Shared, id: &str) {
    change(fake, id, |s| {
        s["status"] = json!("complete");
        s["payment_status"] = json!("paid");
        s["payment_intent"] = json!(format!("pi_{id}"));
    });
}

/// The days a fake subscription's period runs: a month is 30.
fn period_days(session: &Value) -> i64 {
    let form = &session["form"];
    let count: i64 = form["line_items[0][price_data][recurring][interval_count]"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let unit = match form["line_items[0][price_data][recurring][interval]"]
        .as_str()
        .unwrap()
    {
        "day" => 1,
        "week" => 7,
        "month" => 30,
        _ => 365,
    };
    count * unit
}

fn invoice(fake: &mut Fake, sub: &str, amount: i64, reason: &str, order: &str) -> String {
    let id = format!("in_test_{}", fake.invoices.len() + 1);
    let mut sessions = fake.sessions.values();
    let checkout = sessions.find(|s| s["client_reference_id"] == json!(order));
    let currency = checkout.unwrap()["currency"].clone();
    fake.invoices.insert(
        id.clone(),
        json!({
            "id": id, "object": "invoice", "status": "paid", "amount_paid": amount,
            "currency": currency, "billing_reason": reason, "livemode": false,
            "parent": { "type": "subscription_details", "subscription_details": {
                "subscription": sub, "metadata": { "una_order": order },
            } },
            "payment_intent": if amount > 0 { json!(format!("pi_{id}")) } else { Value::Null },
        }),
    );
    id
}

/// The currency `payment_intent` was paid in.
fn paid_in(fake: &Fake, payment_intent: &str) -> Value {
    let mut paid = fake.sessions.values().chain(fake.invoices.values());
    let paid = paid.find(|p| p["payment_intent"] == json!(payment_intent));
    paid.map_or(json!("eur"), |p| p["currency"].clone())
}

fn create_refund(fake: &Shared, asked: &Asked) -> Answer {
    let form = asked.form();
    let mut fake = fake.lock().unwrap();
    if fake.refunds_down {
        return unavailable();
    }
    if fake.refunds_in_use {
        return error(
            StatusCode::CONFLICT,
            json!({ "type": "idempotency_error", "code": "idempotency_key_in_use" }),
        );
    }
    let key = asked.header("idempotency-key").unwrap().to_owned();
    if let Some(id) = fake.refund_keys.get(&key) {
        return Answer::json(fake.refunds[id].clone());
    }
    let id = format!("re_test_{}", fake.refunds.len() + 1);
    let metadata: HashMap<String, String> = form
        .iter()
        .filter_map(|(k, v)| {
            let k = k.strip_prefix("metadata[")?.strip_suffix(']')?;
            Some((k.to_owned(), v.clone()))
        })
        .collect();
    let refund = json!({
        "id": id, "object": "refund", "status": "succeeded",
        "currency": paid_in(&fake, &form["payment_intent"]),
        "amount": form["amount"].parse::<i64>().unwrap(),
        "payment_intent": form["payment_intent"], "reason": form.get("reason"),
        "metadata": metadata,
    });
    fake.refunds.insert(id.clone(), refund.clone());
    fake.refund_keys.insert(key, id);
    if fake.refunds_lost {
        return unavailable();
    }
    if fake.refunds_garbled {
        return Answer::json(json!("<html>"));
    }
    Answer::json(refund)
}

/// The refunds of a PaymentIntent.
fn list_refunds(fake: &Shared, asked: &Asked) -> Answer {
    let query = asked.query();
    let fake = fake.lock().unwrap();
    if fake.refunds_unlisted {
        return error(
            StatusCode::FORBIDDEN,
            json!({ "type": "invalid_request_error" }),
        );
    }
    let data: Vec<&Value> = fake
        .refunds
        .values()
        .filter(|r| r["payment_intent"] == json!(query["payment_intent"]))
        .collect();
    Answer::json(json!({ "object": "list", "data": data }))
}

/// A checkout's PaymentIntent, with the metadata its checkout gave it.
fn read_payment(fake: &Shared, asked: &Asked) -> Answer {
    let id = asked.param("id");
    let fake = fake.lock().unwrap();
    let paid = fake
        .sessions
        .values()
        .find(|s| s["payment_intent"] == json!(id));
    match paid {
        Some(session) => {
            let order = &session["form"]["payment_intent_data[metadata][una_order]"];
            let payment = json!({
                "id": id, "object": "payment_intent", "metadata": { "una_order": order },
            });
            Answer::json(payment)
        }
        None => missing(),
    }
}

fn read_refund(fake: &Shared, asked: &Asked) -> Answer {
    found(&fake.lock().unwrap().refunds, asked)
}

/// The payments of invoices, found by invoice or by PaymentIntent.
fn invoice_payments(fake: &Shared, asked: &Asked) -> Answer {
    let query = asked.query();
    let fake = fake.lock().unwrap();
    let data: Vec<Value> = fake
        .invoices
        .values()
        .filter(|i| !i["payment_intent"].is_null())
        .filter(|i| query.get("invoice").is_none_or(|q| i["id"] == json!(q)))
        .filter(|i| {
            query
                .get("payment[payment_intent]")
                .is_none_or(|q| i["payment_intent"] == json!(q))
        })
        .map(|i| {
            json!({
                "object": "invoice_payment", "invoice": i["id"], "status": "paid",
                "payment": { "type": "payment_intent", "payment_intent": i["payment_intent"] },
            })
        })
        .collect();
    Answer::json(json!({ "object": "list", "data": data }))
}

/// A refund made in Stripe's dashboard, not by una-rs; answers its id.
fn dashboard_refund(fake: &Shared, payment_intent: &str, amount: i64) -> String {
    let mut fake = fake.lock().unwrap();
    let id = format!("re_dash_{}", fake.refunds.len() + 1);
    let currency = paid_in(&fake, payment_intent);
    fake.refunds.insert(
        id.clone(),
        json!({
            "id": id, "object": "refund", "status": "succeeded",
            "currency": currency, "amount": amount, "payment_intent": payment_intent,
            "reason": "requested_by_customer", "metadata": {},
        }),
    );
    id
}

/// The buyer completes a subscription's checkout: Stripe makes the
/// subscription, in its trial if the checkout had one, and its first
/// invoice. Answers the subscription's id.
fn subscribe(fake: &Shared, session: &str) -> String {
    let mut fake = fake.lock().unwrap();
    let s = fake.sessions[session].clone();
    let order = s["client_reference_id"].as_str().unwrap().to_owned();
    let trial: Option<i64> = s["form"]["subscription_data[trial_period_days]"]
        .as_str()
        .map(|d| d.parse().unwrap());
    // A deferred start is a trial until a moment, in days for the fake.
    let trial = trial.or_else(|| {
        s["form"]["subscription_data[trial_end]"]
            .as_str()
            .map(|t| (t.parse::<i64>().unwrap() - Utc::now().timestamp() + 86_399) / 86_400)
    });
    let id = format!("sub_test_{}", fake.subscriptions.len() + 1);
    let amount = s["amount_total"].as_i64().unwrap();
    let charged = if trial.is_some() { 0 } else { amount };
    let invoice = invoice(&mut fake, &id, charged, "subscription_create", &order);
    let days = trial.unwrap_or_else(|| period_days(&s));
    let end = Utc::now().timestamp() + days * 86_400;
    fake.subscriptions.insert(
        id.clone(),
        json!({
            "id": id, "object": "subscription",
            "status": if trial.is_some() { "trialing" } else { "active" },
            "cancel_at_period_end": false, "livemode": false,
            "trial_end": trial.map(|_| end), "latest_invoice": invoice,
            "items": { "data": [{ "current_period_end": end }] },
            "metadata": { "una_order": order }, "amount": amount,
            "days": period_days(&s),
        }),
    );
    let session = fake.sessions.get_mut(session).unwrap();
    session["status"] = json!("complete");
    session["payment_status"] = json!(if trial.is_some() {
        "no_payment_required"
    } else {
        "paid"
    });
    session["subscription"] = json!(id);
    session["invoice"] = json!(invoice);
    if trial.is_some() {
        session["amount_total"] = json!(0);
    }
    id
}

/// Stripe charges the subscription's next period; answers the invoice.
fn charge(fake: &Shared, sub: &str) -> String {
    let mut fake = fake.lock().unwrap();
    let s = fake.subscriptions[sub].clone();
    let order = s["metadata"]["una_order"].as_str().unwrap().to_owned();
    let invoice = invoice(
        &mut fake,
        sub,
        s["amount"].as_i64().unwrap(),
        "subscription_cycle",
        &order,
    );
    let end = s["items"]["data"][0]["current_period_end"]
        .as_i64()
        .unwrap()
        + s["days"].as_i64().unwrap() * 86_400;
    let s = fake.subscriptions.get_mut(sub).unwrap();
    s["status"] = json!("active");
    s["trial_end"] = Value::Null;
    s["latest_invoice"] = json!(invoice);
    s["items"]["data"][0]["current_period_end"] = json!(end);
    invoice
}

fn period_end(fake: &Shared, sub: &str) -> DateTime<Utc> {
    let end = fake.lock().unwrap().subscriptions[sub]["items"]["data"][0]["current_period_end"]
        .as_i64()
        .unwrap();
    DateTime::from_timestamp(end, 0).unwrap()
}

/// Sends Stripe's event about `object`, signed now.
async fn object_event(app: &TestApp, id: &str, kind: &str, object: Value) -> StatusCode {
    let body = json!({
        "id": id, "object": "event", "type": kind, "livemode": false,
        "data": { "object": object },
    });
    send(app, body, None).await
}

async fn invoice_paid(app: &TestApp, fake: &Shared, event: &str, invoice: &str) -> StatusCode {
    let object = fake.lock().unwrap().invoices[invoice].clone();
    object_event(app, event, "invoice.paid", object).await
}

fn monthly() -> Value {
    json!({ "role": "premium", "amount": 999, "currency": "eur", "period": month(), "recurring": true })
}

/// Puts a role on sale as `body` says; answers the price.
async fn price_of(app: &TestApp, admin: &Member, body: Value) -> Id {
    let reply = app
        .post("/api/v1/admin/role-prices", &admin.auth, body)
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

async fn subscriptions(app: &TestApp, member: &Member) -> Value {
    let reply = app
        .get("/api/v1/payments/subscriptions", &member.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

async fn run_lapse(app: &TestApp) {
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    Enqueue::new(&una_payments::Lapse)
        .unwrap()
        .send(&mut conn, app.state().ids())
        .await
        .unwrap();
    drop(conn);
    app.kernel.run_pending().await.unwrap();
}

async fn orders_of(app: &TestApp, profile: Id) -> i64 {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM payment_orders WHERE profile_id = $1 AND status = 'paid'"#,
        profile.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
}

fn modules() -> Vec<Arc<dyn una_kernel::Module>> {
    vec![
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_admin::AdminModule),
        Arc::new(una_payments::PaymentsModule),
    ]
}

async fn app(pool: &PgPool, base: Option<&str>) -> TestApp {
    let payments = match base {
        Some(base) => json!({
            "provider": "stripe",
            "stripe_secret_key": "sk_test_key",
            "stripe_webhook_secret": WEBHOOK_SECRET,
            "stripe_api_url": base,
        }),
        None => json!({}),
    };
    let app = TestApp::with_config(pool, modules(), |config| {
        config.sections.insert("payments".into(), payments);
    })
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

async fn admin(app: &TestApp) -> Member {
    let admin = app.member("boss").await;
    app.grant_studio(&admin, "owner").await;
    app.confirm(&admin).await;
    admin
}

/// Puts `role` on sale for 9.99 EUR a `period` (`null` for good).
async fn price(app: &TestApp, admin: &Member, role: &str, period: Value) -> Id {
    let reply = app
        .post(
            "/api/v1/admin/role-prices",
            &admin.auth,
            json!({ "role": role, "amount": 999, "currency": "eur", "period": period }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["currency"], "EUR");
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

fn month() -> Value {
    json!({ "unit": "month", "count": 1 })
}

/// Opens a checkout; answers the order's id and the session's.
async fn checkout(app: &TestApp, member: &Member, price: Id) -> (Id, String) {
    let reply = app
        .post(
            "/api/v1/payments/checkout",
            &member.auth,
            json!({ "kind": "roles.price", "id": price }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["order"]["status"], "pending");
    let url = reply.body["url"].as_str().unwrap();
    let session = url.rsplit('/').next().unwrap().to_owned();
    (
        serde_json::from_value(reply.body["order"]["id"].clone()).unwrap(),
        session,
    )
}

/// Sends Stripe's event about `session`, signed now unless `signature`
/// says otherwise; answers the status.
async fn event(
    app: &TestApp,
    id: &str,
    kind: &str,
    session: &str,
    signature: Option<&str>,
) -> StatusCode {
    send(app, event_body(id, kind, session), signature).await
}

/// Sends `body` as Stripe's event, signed now unless `signature` says
/// otherwise; answers the status.
async fn send(app: &TestApp, body: Value, signature: Option<&str>) -> StatusCode {
    let signed = una_payments::stripe_signature(
        WEBHOOK_SECRET,
        body.to_string().as_bytes(),
        Utc::now().timestamp(),
    );
    let header = signature.unwrap_or(&signed);
    app.call_with(
        axum::http::Method::POST,
        "/api/v1/payments/stripe/webhook",
        &Auth::None,
        Some(body),
        &[("stripe-signature", header)],
    )
    .await
    .0
    .status
}

fn event_body(id: &str, kind: &str, session: &str) -> Value {
    json!({
        "id": id,
        "object": "event",
        "type": kind,
        "livemode": false,
        "data": { "object": { "id": session, "object": "checkout.session" } },
    })
}

async fn order(app: &TestApp, member: &Member, order: Id) -> Value {
    let reply = app
        .get(&format!("/api/v1/payments/orders/{order}"), &member.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

/// When the profile's hold on `role` ends: `None` without one, `Some(None)`
/// for good.
async fn held(app: &TestApp, profile: Id, role: &str) -> Option<Option<DateTime<Utc>>> {
    sqlx::query_scalar!(
        "SELECT expires_at FROM profile_roles WHERE profile_id = $1 AND role = $2",
        profile.get(),
        role,
    )
    .fetch_optional(app.state().db().rw())
    .await
    .unwrap()
}

/// Whether the profile holds `role` now, by the database's clock, which set
/// when it ends: this machine's may be behind it.
async fn holds(app: &TestApp, profile: Id, role: &str) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM profile_roles WHERE profile_id = $1 AND role = $2
                          AND (expires_at IS NULL OR expires_at > now()))",
    )
    .bind(profile.get())
    .bind(role)
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
}

async fn terms(app: &TestApp, profile: Id) -> i64 {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM role_terms WHERE profile_id = $1"#,
        profile.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
}

fn near(a: DateTime<Utc>, b: DateTime<Utc>) -> bool {
    (a - b).num_seconds().abs() < 60
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_paid_checkout_gives_the_role_once(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;

    let offers = app.get("/api/v1/payments/role-prices", &Auth::None).await;
    assert_eq!(offers.status, StatusCode::OK);
    assert_eq!(offers.body[0]["role"], "premium");
    assert_eq!(offers.body[0]["amount"], 999);
    assert_eq!(offers.body[0]["period"]["unit"], "month");

    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    assert_eq!(
        fake.lock().unwrap().sessions[&session]["name"],
        "Premium",
        "the checkout is named after the role"
    );

    // Unsigned, badly signed or stale events are refused.
    let completed = "checkout.session.completed";
    assert_eq!(
        event(&app, "evt_1", completed, &session, Some("t=1,v1=00")).await,
        StatusCode::UNAUTHORIZED
    );
    let body = event_body("evt_1", completed, &session).to_string();
    let stale = una_payments::stripe_signature(
        WEBHOOK_SECRET,
        body.as_bytes(),
        Utc::now().timestamp() - 600,
    );
    let other =
        una_payments::stripe_signature("whsec_other", body.as_bytes(), Utc::now().timestamp());
    assert_eq!(
        event(&app, "evt_1", completed, &session, Some(&other)).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        event(&app, "evt_1", completed, &session, Some(&stale)).await,
        StatusCode::UNAUTHORIZED
    );

    pay(&fake, &session);
    assert_eq!(
        event(&app, "evt_1", completed, &session, None).await,
        StatusCode::NO_CONTENT
    );
    // Sent again, and another event about the same checkout.
    assert_eq!(
        event(&app, "evt_1", completed, &session, None).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        event(
            &app,
            "evt_2",
            "checkout.session.async_payment_succeeded",
            &session,
            None
        )
        .await,
        StatusCode::NO_CONTENT
    );
    app.kernel.run_pending().await.unwrap();

    let paid = order(&app, &ana, id).await;
    assert_eq!(paid["status"], "paid", "{paid}");
    assert_eq!(paid["amount"], 999);
    assert_eq!(paid["currency"], "EUR");
    let until = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(
        near(
            until,
            Utc::now().checked_add_months(Months::new(1)).unwrap()
        ),
        "{until}"
    );
    assert_eq!(terms(&app, ana.profile_id).await, 1);

    // The buyer's return asks again and changes nothing.
    let confirmed = app
        .post(
            &format!("/api/v1/payments/orders/{id}/confirm"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(confirmed.body["status"], "paid");
    assert_eq!(terms(&app, ana.profile_id).await, 1);
    let audited = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM admin_audit WHERE action IN ('payments.paid', 'payments.role_delivered')"#
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(audited, 2);

    // The role counts on the member's next request.
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert!(me.body.to_string().contains("premium"), "{}", me.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_term_starts_where_the_first_ends(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;

    let mut ends = Vec::new();
    for _ in 0..2 {
        let (id, session) = checkout(&app, &ana, premium).await;
        pay(&fake, &session);
        // Settled by the buyer's return alone, before any webhook.
        let confirmed = app
            .post(
                &format!("/api/v1/payments/orders/{id}/confirm"),
                &ana.auth,
                json!({}),
            )
            .await;
        assert_eq!(confirmed.body["status"], "paid", "{}", confirmed.body);
        ends.push(
            held(&app, ana.profile_id, "premium")
                .await
                .unwrap()
                .unwrap(),
        );
    }
    let second = ends[0].checked_add_months(Months::new(1)).unwrap();
    assert!(near(ends[1], second), "{ends:?}");
    let starts: Vec<DateTime<Utc>> = sqlx::query_scalar!(
        "SELECT starts_at FROM role_terms WHERE profile_id = $1 ORDER BY starts_at",
        ana.profile_id.get()
    )
    .fetch_all(app.state().db().rw())
    .await
    .unwrap();
    assert!(near(starts[1], ends[0]), "{starts:?}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_lifetime_price_gives_the_role_for_good_and_then_isnt_offered(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let lifetime = price(&app, &boss, "premium", Value::Null).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, lifetime).await;
    pay(&fake, &session);
    app.post(
        &format!("/api/v1/payments/orders/{id}/confirm"),
        &ana.auth,
        json!({}),
    )
    .await;
    assert_eq!(held(&app, ana.profile_id, "premium").await, Some(None));

    let again = app
        .post(
            "/api/v1/payments/checkout",
            &ana.auth,
            json!({ "kind": "roles.price", "id": lifetime }),
        )
        .await;
    again.assert_problem(StatusCode::CONFLICT, "role_held");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_checkout_that_isnt_the_orders_is_never_delivered(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    pay(&fake, &session);
    change(&fake, &session, |s| s["amount_total"] = json!(1));
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(order(&app, &ana, id).await["status"], "failed");
    assert_eq!(held(&app, ana.profile_id, "premium").await, None);
    assert_eq!(terms(&app, ana.profile_id).await, 0);
    // The payment taken is kept for staff to refund.
    let kept = sqlx::query!(
        "SELECT failure, payment_ref FROM payment_orders WHERE id = $1",
        id.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(kept.failure.as_deref(), Some("paid_mismatch"));
    assert_eq!(kept.payment_ref, Some(format!("pi_{session}")));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_paid_order_whose_price_is_gone_stays_paid_and_undelivered(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    // As when the role itself is deleted, which takes its prices along.
    sqlx::query!("DELETE FROM role_prices WHERE id = $1", premium.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
    pay(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(order(&app, &ana, id).await["status"], "paid");
    let failure = sqlx::query_scalar!("SELECT failure FROM payment_orders WHERE id = $1", id.get())
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(failure.as_deref(), Some("undelivered"));
    assert_eq!(order(&app, &ana, id).await["failure"], "undelivered");
    // A code this version doesn't know isn't passed on.
    sqlx::query("UPDATE payment_orders SET failure = 'later_code' WHERE id = $1")
        .bind(id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(order(&app, &ana, id).await["failure"], Value::Null);
    assert_eq!(held(&app, ana.profile_id, "premium").await, None);
    assert_eq!(terms(&app, ana.profile_id).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_about_other_checkouts_and_modes_are_dropped(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    // A live event about this site's own test-mode checkout.
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    pay(&fake, &session);
    app.kernel.run_pending().await.unwrap();
    let mut live = event_body("evt_8", "checkout.session.completed", &session);
    live["livemode"] = json!(true);
    assert_eq!(send(&app, live, None).await, StatusCode::NO_CONTENT);
    // A checkout of another site on the same Stripe account.
    assert_eq!(
        event(
            &app,
            "evt_9",
            "checkout.session.completed",
            "cs_elsewhere",
            None
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let recorded = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM payment_events"#)
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(recorded, 0);
    assert_eq!(app.kernel.run_pending().await.unwrap(), 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unpaid_checkout_expires(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;

    // By Stripe's event.
    let (first, session) = checkout(&app, &ana, premium).await;
    change(&fake, &session, |s| s["status"] = json!("expired"));
    event(&app, "evt_1", "checkout.session.expired", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(order(&app, &ana, first).await["status"], "expired");

    // By the cron, when the event never came.
    let (second, session) = checkout(&app, &ana, premium).await;
    change(&fake, &session, |s| s["status"] = json!("expired"));
    sqlx::query!(
        "UPDATE payment_orders SET expires_at = now() - interval '1 hour' WHERE id = $1",
        second.get()
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    Enqueue::new(&una_payments::Lapse)
        .unwrap()
        .send(&mut conn, app.state().ids())
        .await
        .unwrap();
    drop(conn);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(order(&app, &ana, second).await["status"], "expired");
    assert_eq!(held(&app, ana.profile_id, "premium").await, None);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_the_buyer_sees_and_confirms_an_order(pool: PgPool) {
    let (_fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let (id, _) = checkout(&app, &ana, premium).await;

    let body = json!({ "kind": "roles.price", "id": premium });
    let guest = app
        .post("/api/v1/payments/checkout", &Auth::None, body)
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    for reply in [
        app.get(&format!("/api/v1/payments/orders/{id}"), &bob.auth)
            .await,
        app.post(
            &format!("/api/v1/payments/orders/{id}/confirm"),
            &bob.auth,
            json!({}),
        )
        .await,
        app.get(&format!("/api/v1/payments/orders/{id}"), &Auth::None)
            .await,
    ] {
        assert!(
            matches!(
                reply.status,
                StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED
            ),
            "{reply:?}"
        );
    }
    // Members can't price roles.
    let refused = app
        .post(
            "/api/v1/admin/role-prices",
            &ana.auth,
            json!({ "role": "premium", "amount": 1, "currency": "EUR" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_cant_be_sold_isnt(pool: PgPool) {
    let (_fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    for role in ["admin", "moderator", "member", "account"] {
        let reply = app
            .post(
                "/api/v1/admin/role-prices",
                &boss.auth,
                json!({ "role": role, "amount": 100, "currency": "EUR" }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{role}");
        assert_eq!(
            reply.body["errors"][0]["code"], "role_not_for_sale",
            "{role}"
        );
    }
    let bad = app
        .post(
            "/api/v1/admin/role-prices",
            &boss.auth,
            json!({ "role": "premium", "amount": 0, "currency": "EURO" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        bad.body["errors"].as_array().unwrap().len(),
        2,
        "{}",
        bad.body
    );

    // A price switched off isn't offered or sold; one ordered can't be
    // deleted, one never ordered can.
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    checkout(&app, &ana, premium).await;
    let off = app
        .patch(
            &format!("/api/v1/admin/role-prices/{premium}"),
            &boss.auth,
            json!({ "active": false }),
        )
        .await;
    assert_eq!(off.body["active"], false);
    assert_eq!(off.body["ordered"], true);
    let offers = app.get("/api/v1/payments/role-prices", &Auth::None).await;
    assert_eq!(offers.body, json!([]));
    let refused = app
        .post(
            "/api/v1/payments/checkout",
            &ana.auth,
            json!({ "kind": "roles.price", "id": premium }),
        )
        .await;
    assert_eq!(refused.code(), Some("price_off"));
    let kept = app
        .delete(&format!("/api/v1/admin/role-prices/{premium}"), &boss.auth)
        .await;
    assert_eq!(kept.code(), Some("price_ordered"));
    let unsold = price(&app, &boss, "premium", Value::Null).await;
    let gone = app
        .delete(&format!("/api/v1/admin/role-prices/{unsold}"), &boss.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let listed = app.get("/api/v1/admin/role-prices", &boss.auth).await;
    assert_eq!(listed.body.as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_a_provider_nothing_is_offered(pool: PgPool) {
    let app = app(&pool, None).await;
    let ana = app.member("ana").await;
    let offers = app.get("/api/v1/payments/role-prices", &Auth::None).await;
    assert_eq!(offers.body, json!([]));
    let refused = app
        .post(
            "/api/v1/payments/checkout",
            &ana.auth,
            json!({ "kind": "roles.price", "id": "1" }),
        )
        .await;
    refused.assert_problem(StatusCode::SERVICE_UNAVAILABLE, "payments_off");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_checkout_stripe_wont_open_fails_the_order(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    fake.lock().unwrap().down = true;
    let refused = app
        .post(
            "/api/v1/payments/checkout",
            &ana.auth,
            json!({ "kind": "roles.price", "id": premium }),
        )
        .await;
    refused.assert_problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "payment_provider_unavailable",
    );
    let failed = sqlx::query_scalar!(
        "SELECT failure FROM payment_orders WHERE account_id = $1",
        ana.account_id.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(failed.as_deref(), Some("checkout_not_opened"));
    // The buyer is told why too: nothing was asked of them, let alone charged.
    let mine = app.get("/api/v1/payments/orders", &ana.auth).await;
    assert_eq!(mine.body["items"][0]["status"], "failed", "{}", mine.body);
    assert_eq!(mine.body["items"][0]["failure"], "checkout_not_opened");
}

/// Stripe may take seconds to answer: the app's only connection serves
/// others meanwhile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_checkout_on_its_way_holds_no_connection(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let gate = Arc::new(Gate::default());
    fake.lock().unwrap().held_checkout = Some(gate.clone());
    let meanwhile = async {
        gate.taken.notified().await;
        let me = app.get("/api/v1/me", &ana.auth).await;
        gate.let_go.notify_one();
        me
    };
    let (_, me) = tokio::join!(checkout(&app, &ana, premium), meanwhile);
    me.assert_ok();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_renews_each_period_once(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let offers = app.get("/api/v1/payments/role-prices", &Auth::None).await;
    assert_eq!(offers.body[0]["recurring"], true);

    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    {
        let fake = fake.lock().unwrap();
        let form = &fake.sessions[&session]["form"];
        assert_eq!(form["mode"], "subscription");
        assert_eq!(
            form["line_items[0][price_data][recurring][interval]"],
            "month"
        );
        assert_eq!(
            form["line_items[0][price_data][recurring][interval_count]"],
            "1"
        );
        assert_eq!(
            form["subscription_data[metadata][una_order]"],
            id.to_string()
        );
        assert!(form.get("subscription_data[trial_period_days]").is_none());
    }
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();

    let paid = order(&app, &ana, id).await;
    assert_eq!(paid["status"], "paid", "{paid}");
    assert_eq!(paid["recurring"], true);
    let grace = chrono::Duration::days(3);
    let until = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(near(until, period_end(&fake, &sub) + grace), "{until}");
    let listed = subscriptions(&app, &ana).await;
    assert_eq!(listed["items"][0]["status"], "active", "{listed}");
    assert_eq!(listed["items"][0]["id"], paid["subscription_id"]);
    assert_eq!(listed["items"][0]["cancel_at_period_end"], false);

    // The first invoice came with the checkout.
    let first = fake.lock().unwrap().subscriptions[&sub]["latest_invoice"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        invoice_paid(&app, &fake, "evt_2", &first).await,
        StatusCode::NO_CONTENT
    );
    app.kernel.run_pending().await.unwrap();
    assert_eq!(orders_of(&app, ana.profile_id).await, 1);

    // Each renewal is an order, delivered once, and holds the role until
    // the period it paid for ends.
    let second = charge(&fake, &sub);
    assert_eq!(
        invoice_paid(&app, &fake, "evt_3", &second).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        invoice_paid(&app, &fake, "evt_4", &second).await,
        StatusCode::NO_CONTENT
    );
    app.kernel.run_pending().await.unwrap();
    assert_eq!(orders_of(&app, ana.profile_id).await, 2);
    assert_eq!(terms(&app, ana.profile_id).await, 2);
    let renewed = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(near(renewed, period_end(&fake, &sub) + grace), "{renewed}");

    // A renewal whose event never came is found once the period has
    // passed.
    charge(&fake, &sub);
    sqlx::query!(
        "UPDATE payment_subscriptions
         SET current_period_end = now() - interval '2 hours', updated_at = now() - interval '2 hours'"
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    run_lapse(&app).await;
    assert_eq!(orders_of(&app, ana.profile_id).await, 3);
    let caught = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(near(caught, period_end(&fake, &sub) + grace), "{caught}");
    let listed = subscriptions(&app, &ana).await;
    let end: DateTime<Utc> =
        serde_json::from_value(listed["items"][0]["current_period_end"].clone()).unwrap();
    assert!(near(end, period_end(&fake, &sub)));

    // A second subscription to the same role isn't opened.
    let again = app
        .post(
            "/api/v1/payments/checkout",
            &ana.auth,
            json!({ "kind": "roles.price", "id": premium }),
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.body);
    assert_eq!(again.body["code"], "subscribed");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_left_at_its_checkout_can_still_be_paid_for(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;

    // Back from the provider's page: Stripe makes the subscription only when
    // the checkout completes, so an open one that names none is still open.
    let asked = app
        .post(
            &format!("/api/v1/payments/orders/{id}/confirm"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    assert_eq!(asked.body["status"], "pending", "{}", asked.body);

    // They go on with it in the tab still open, and what they paid for comes.
    subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(order(&app, &ana, id).await["status"], "paid");
    assert!(held(&app, ana.profile_id, "premium").await.is_some());
}

/// Stripe makes the subscription before it takes the money, so a checkout
/// paid for that names none isn't one una-rs can deliver, whatever its
/// status says.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_checkout_paid_with_no_subscription_fails_for_staff(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    for (name, status) in [("ana", "open"), ("bob", "expired"), ("cat", "complete")] {
        let member = app.member(name).await;
        let (id, session) = checkout(&app, &member, premium).await;
        pay(&fake, &session);
        change(&fake, &session, |s| s["status"] = json!(status));
        event(&app, name, "checkout.session.completed", &session, None).await;
        app.kernel.run_pending().await.unwrap();
        assert_eq!(
            order(&app, &member, id).await["status"],
            "failed",
            "{status}"
        );
        assert_eq!(held(&app, member.profile_id, "premium").await, None);
        let kept: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT failure, payment_ref FROM payment_orders WHERE id = $1")
                .bind(id.get())
                .fetch_one(app.state().db().rw())
                .await
                .unwrap();
        let payment = format!("pi_{session}");
        assert_eq!(
            kept,
            (Some("paid_mismatch".into()), Some(payment)),
            "{status}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn cancelling_ends_with_the_paid_period_and_resuming_undoes_it(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let id = subscriptions(&app, &ana).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let until = held(&app, ana.profile_id, "premium").await;

    // Only its buyer may cancel it.
    let ben = app.member("ben").await;
    let cancel = format!("/api/v1/payments/subscriptions/{id}/cancel");
    let resume = format!("/api/v1/payments/subscriptions/{id}/resume");
    assert_eq!(
        app.post(&cancel, &ben.auth, json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.post(&cancel, &Auth::None, json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(
        subscriptions(&app, &ben).await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        !fake.lock().unwrap().subscriptions[&sub]["cancel_at_period_end"]
            .as_bool()
            .unwrap()
    );

    let cancelled = app.post(&cancel, &ana.auth, json!({})).await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);
    assert_eq!(cancelled.body["cancel_at_period_end"], true);
    assert_eq!(cancelled.body["status"], "active");
    assert!(
        fake.lock().unwrap().subscriptions[&sub]["cancel_at_period_end"]
            .as_bool()
            .unwrap()
    );
    assert_eq!(
        held(&app, ana.profile_id, "premium").await,
        until,
        "paid time stays"
    );

    let resumed = app.post(&resume, &ana.auth, json!({})).await;
    assert_eq!(resumed.status, StatusCode::OK, "{}", resumed.body);
    assert_eq!(resumed.body["cancel_at_period_end"], false);

    // Stripe ends it: it renews no more, and resuming it is refused.
    fake.lock().unwrap().subscriptions.get_mut(&sub).unwrap()["status"] = json!("canceled");
    let object = fake.lock().unwrap().subscriptions[&sub].clone();
    object_event(&app, "evt_2", "customer.subscription.deleted", object).await;
    app.kernel.run_pending().await.unwrap();
    let ended = subscriptions(&app, &ana).await;
    assert_eq!(ended["items"][0]["status"], "ended", "{ended}");
    assert!(!ended["items"][0]["ended_at"].is_null());
    let refused = app.post(&resume, &ana.auth, json!({})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "subscription_ended");
    assert_eq!(held(&app, ana.profile_id, "premium").await, until);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_trial_is_free_and_cancelling_it_ends_the_role_now(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let mut body = monthly();
    body["trial_days"] = json!(7);
    let premium = price_of(&app, &boss, body).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    assert_eq!(
        fake.lock().unwrap().sessions[&session]["form"]["subscription_data[trial_period_days]"],
        "7"
    );
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let paid = order(&app, &ana, id).await;
    assert_eq!(paid["status"], "paid", "{paid}");
    assert_eq!(paid["trial_days"], 7);
    let until = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(
        near(until, Utc::now() + chrono::Duration::days(10)),
        "{until}"
    );
    let listed = subscriptions(&app, &ana).await;
    assert_eq!(listed["items"][0]["status"], "trialing");
    let sid = listed["items"][0]["id"].as_str().unwrap().to_owned();

    let cancelled = app
        .post(
            &format!("/api/v1/payments/subscriptions/{sid}/cancel"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);
    assert_eq!(cancelled.body["status"], "ended");
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled"
    );
    let ended = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(near(ended, Utc::now()), "{ended}");
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert!(!me.body.to_string().contains("premium"), "{}", me.body);

    // A trial is given once.
    let (_, again) = checkout(&app, &ana, premium).await;
    let form = fake.lock().unwrap().sessions[&again]["form"].clone();
    assert!(
        form.get("subscription_data[trial_period_days]").is_none(),
        "{form}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failed_charge_keeps_the_role_until_its_grace_ends(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let until = held(&app, ana.profile_id, "premium").await;

    let failed = {
        let mut f = fake.lock().unwrap();
        f.subscriptions.get_mut(&sub).unwrap()["status"] = json!("past_due");
        let mut failed = f.invoices["in_test_1"].clone();
        failed["id"] = json!("in_test_failed");
        failed["status"] = json!("open");
        failed["amount_paid"] = json!(0);
        f.invoices.insert("in_test_failed".into(), failed.clone());
        failed
    };
    object_event(&app, "evt_2", "invoice.payment_failed", failed.clone()).await;
    // A failed invoice told as paid delivers nothing.
    object_event(&app, "evt_3", "invoice.paid", failed).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        subscriptions(&app, &ana).await["items"][0]["status"],
        "past_due"
    );
    assert_eq!(held(&app, ana.profile_id, "premium").await, until);
    assert_eq!(orders_of(&app, ana.profile_id).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_isnt_ours_or_doesnt_match_is_never_delivered(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();

    // Another app's subscription on the same Stripe account.
    let foreign = json!({
        "id": "in_foreign", "object": "invoice", "status": "paid", "amount_paid": 999,
        "currency": "eur", "livemode": false,
        "parent": { "subscription_details": { "subscription": "sub_foreign", "metadata": {} } },
    });
    object_event(&app, "evt_2", "invoice.paid", foreign).await;
    let other = json!({ "id": "sub_foreign", "object": "subscription" });
    object_event(&app, "evt_3", "customer.subscription.updated", other).await;
    assert_eq!(app.kernel.run_pending().await.unwrap(), 0);

    // A renewal charged less than the price.
    let cheap = charge(&fake, &sub);
    fake.lock().unwrap().invoices.get_mut(&cheap).unwrap()["amount_paid"] = json!(1);
    let until = held(&app, ana.profile_id, "premium").await;
    invoice_paid(&app, &fake, "evt_4", &cheap).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(held(&app, ana.profile_id, "premium").await, until);
    let failure = sqlx::query_scalar!(
        "SELECT failure FROM payment_orders WHERE invoice_ref = $1",
        cheap
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(failure.as_deref(), Some("paid_mismatch"));
    // It charges no more for nothing.
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_profiles_subscription_stops(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();

    app.confirm(&ana).await;
    let deleted = app.post("/api/v1/me/delete", &ana.auth, json!({})).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled"
    );
    let status = sqlx::query_scalar!("SELECT status FROM payment_subscriptions")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(status, "ended");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_price_needs_a_period_stripe_renews(pool: PgPool) {
    let (_fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let refused = [
        json!({ "role": "premium", "amount": 999, "currency": "eur", "recurring": true }),
        json!({ "role": "premium", "amount": 999, "currency": "eur", "recurring": true,
                "period": { "unit": "month", "count": 37 } }),
        json!({ "role": "premium", "amount": 999, "currency": "eur", "period": month(),
                "trial_days": 7 }),
        json!({ "role": "premium", "amount": 999, "currency": "eur", "period": month(),
                "recurring": true, "trial_days": 400 }),
    ];
    for body in refused {
        let reply = app
            .post("/api/v1/admin/role-prices", &boss.auth, body.clone())
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {}",
            reply.body
        );
    }
    let created = app
        .post(
            "/api/v1/admin/role-prices",
            &boss.auth,
            json!({ "role": "premium", "amount": 999, "currency": "eur", "recurring": true,
                    "period": { "unit": "year", "count": 3 }, "trial_days": 14 }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["recurring"], true);
    assert_eq!(created.body["trial_days"], 14);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_renewal_that_cant_be_delivered_stops_the_subscription(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let until = held(&app, ana.profile_id, "premium").await;

    // Its price went (by SQL: one that was ordered can't be deleted).
    sqlx::query!("DELETE FROM role_prices WHERE id = $1", premium.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    let second = charge(&fake, &sub);
    invoice_paid(&app, &fake, "evt_2", &second).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(held(&app, ana.profile_id, "premium").await, until);
    let failure = sqlx::query_scalar!(
        "SELECT failure FROM payment_orders WHERE invoice_ref = $1",
        second
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(failure.as_deref(), Some("undelivered"));
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_checkouts_paid_at_once_make_one_subscription(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (first, one) = checkout(&app, &ana, premium).await;
    let (second, two) = checkout(&app, &ana, premium).await;
    let kept = subscribe(&fake, &one);
    let doubled = subscribe(&fake, &two);
    event(&app, "evt_1", "checkout.session.completed", &one, None).await;
    event(&app, "evt_2", "checkout.session.completed", &two, None).await;
    app.kernel.run_pending().await.unwrap();

    let (kept_order, doubled_order) = (
        order(&app, &ana, first).await,
        order(&app, &ana, second).await,
    );
    assert_eq!(kept_order["status"], "paid");
    assert!(kept_order.as_object().unwrap().contains_key("failure"));
    assert_eq!(kept_order["failure"], Value::Null);
    assert_eq!(doubled_order["status"], "paid");
    assert_eq!(doubled_order["failure"], "duplicate_subscription");
    let failure = sqlx::query_scalar!(
        "SELECT failure FROM payment_orders WHERE id = $1",
        second.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(failure.as_deref(), Some("duplicate_subscription"));
    assert_eq!(
        fake.lock().unwrap().subscriptions[&kept]["status"],
        "active"
    );
    assert_eq!(
        fake.lock().unwrap().subscriptions[&doubled]["status"],
        "canceled"
    );
    assert_eq!(
        subscriptions(&app, &ana).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(terms(&app, ana.profile_id).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invoice_before_its_checkout_settles_the_checkout(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    let first = fake.lock().unwrap().subscriptions[&sub]["latest_invoice"]
        .as_str()
        .unwrap()
        .to_owned();
    invoice_paid(&app, &fake, "evt_1", &first).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(order(&app, &ana, id).await["status"], "paid");
    assert_eq!(orders_of(&app, ana.profile_id).await, 1);
    assert!(held(&app, ana.profile_id, "premium").await.is_some());
}

/// Adds a second role members may buy.
async fn gold(app: &TestApp) {
    sqlx::query!("INSERT INTO roles (key, title) VALUES ('gold', 'Gold')")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
}

/// Buys `price` for `member` and settles it; answers the order.
async fn buy(app: &TestApp, fake: &Shared, member: &Member, price: Id, event_id: &str) -> Id {
    let (id, session) = checkout(app, member, price).await;
    pay(fake, &session);
    event(app, event_id, "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    id
}

/// The order's term: whether it waits, and why it ended early.
async fn term_of(app: &TestApp, order: Id) -> (bool, Option<String>) {
    let row = sqlx::query!(
        "SELECT queued, ended_why FROM role_terms WHERE order_id = $1",
        order.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    (row.queued, row.ended_why)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_paid_role_waits_for_the_first(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;

    buy(&app, &fake, &ana, premium, "evt_1").await;
    let premium_end = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    let second = buy(&app, &fake, &ana, gold, "evt_2").await;
    assert_eq!(order(&app, &ana, second).await["status"], "paid");
    assert_eq!(held(&app, ana.profile_id, "gold").await, None, "gold waits");
    assert_eq!(term_of(&app, second).await, (true, None));
    let starts = sqlx::query_scalar!(
        "SELECT starts_at FROM role_terms WHERE order_id = $1",
        second.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert!(near(starts, premium_end), "{starts} {premium_end}");

    // Its time comes: premium has ended and gold starts, once.
    sqlx::query!(
        "UPDATE profile_roles SET expires_at = now() - interval '1 second'
         WHERE profile_id = $1 AND role = 'premium'",
        ana.profile_id.get()
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE role_terms SET starts_at = now() - interval '1 second',
                               ends_at = now() + interval '30 days'
         WHERE order_id = $1",
        second.get()
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    sqlx::query!("UPDATE jobs SET run_at = now() WHERE kind = 'payments.start_term'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    run_lapse(&app).await;
    app.sync().await;
    assert!(holds(&app, ana.profile_id, "gold").await);
    assert!(!holds(&app, ana.profile_id, "premium").await);
    assert_eq!(term_of(&app, second).await, (false, None));
    let started = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM admin_audit WHERE action = 'payments.role_started'"#
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(started, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_immediate_price_replaces_the_paid_role_now(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let gold = price_of(
        &app,
        &boss,
        json!({ "role": "gold", "amount": 1999, "currency": "eur", "period": month(), "immediate": true }),
    )
    .await;
    let offers = app.get("/api/v1/payments/role-prices", &Auth::None).await;
    assert!(
        offers.body.to_string().contains(r#""immediate":true"#),
        "{}",
        offers.body
    );
    let ana = app.member("ana").await;

    let first = buy(&app, &fake, &ana, premium, "evt_1").await;
    buy(&app, &fake, &ana, gold, "evt_2").await;
    app.sync().await;
    assert!(holds(&app, ana.profile_id, "gold").await);
    assert!(
        !holds(&app, ana.profile_id, "premium").await,
        "replaced now"
    );
    assert_eq!(term_of(&app, first).await, (false, Some("replaced".into())));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_bought_while_paid_time_runs_starts_when_it_ends(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let gold = price_of(
        &app,
        &boss,
        json!({ "role": "gold", "amount": 999, "currency": "eur", "period": month(), "recurring": true, "trial_days": 7 }),
    )
    .await;
    let ana = app.member("ana").await;
    buy(&app, &fake, &ana, premium, "evt_1").await;
    let premium_end = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();

    let (id, session) = checkout(&app, &ana, gold).await;
    let form = fake.lock().unwrap().sessions[&session]["form"].clone();
    let deferred: i64 = form["subscription_data[trial_end]"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        deferred,
        premium_end.timestamp(),
        "charged first when premium ends"
    );
    assert!(
        form["subscription_data[trial_period_days]"].is_null(),
        "and no trial"
    );
    let sub = subscribe(&fake, &session);
    event(&app, "evt_2", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let bought = order(&app, &ana, id).await;
    assert_eq!(bought["status"], "paid", "{bought}");
    assert!(!bought["starts_at"].is_null());
    assert_eq!(
        held(&app, ana.profile_id, "gold").await,
        None,
        "nothing yet"
    );
    let listed = subscriptions(&app, &ana).await;
    assert!(!listed["items"][0]["starts_at"].is_null(), "{listed}");

    // A term of a role with a live subscription isn't sold beside it.
    let beside = price(&app, &boss, "gold", month()).await;
    let refused = app
        .post(
            "/api/v1/payments/checkout",
            &ana.auth,
            json!({ "kind": "roles.price", "id": beside }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "subscribed");

    // Its first charge, when premium ends, gives gold.
    let invoice = charge(&fake, &sub);
    invoice_paid(&app, &fake, "evt_3", &invoice).await;
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    assert!(holds(&app, ana.profile_id, "gold").await);

    // Cancelled before it started, it would have ended now and taken nothing.
    let id = listed["items"][0]["id"].as_str().unwrap().to_owned();
    let cancelled = app
        .post(
            &format!("/api/v1/payments/subscriptions/{id}/cancel"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);
    assert!(
        holds(&app, ana.profile_id, "premium").await,
        "premium stays"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_role_bought_while_subscribed_to_another_stops_its_renewals(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();

    let second = buy(&app, &fake, &ana, gold, "evt_2").await;
    assert!(
        term_of(&app, second).await.0,
        "gold waits for premium's period"
    );
    assert!(
        fake.lock().unwrap().subscriptions[&sub]["cancel_at_period_end"]
            .as_bool()
            .unwrap(),
        "premium renews no more"
    );
    let id = subscriptions(&app, &ana).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let resumed = app
        .post(
            &format!("/api/v1/payments/subscriptions/{id}/resume"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(resumed.status, StatusCode::CONFLICT, "{}", resumed.body);
    assert_eq!(resumed.body["code"], "replaced");
}

async fn refund(app: &TestApp, who: &Member, order: Id, body: Value) -> una_testkit::Reply {
    app.post(
        &format!("/api/v1/admin/payment-orders/{order}/refund"),
        &who.auth,
        body,
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_full_refund_takes_back_whats_left_of_the_term(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let first = buy(&app, &fake, &ana, premium, "evt_1").await;
    buy(&app, &fake, &ana, premium, "evt_2").await;
    let two_months = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();

    // Members and guests can't refund; a pending order can't be.
    assert_eq!(
        refund(&app, &ana, first, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    let (pending, _) = checkout(&app, &ana, premium).await;
    let refused = refund(&app, &boss, pending, json!({})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "not_refundable");
    let too_much = refund(&app, &boss, first, json!({ "amount": 5000 })).await;
    assert_eq!(
        too_much.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        too_much.body
    );

    let refunded = refund(
        &app,
        &boss,
        first,
        json!({ "reason": "requested_by_customer" }),
    )
    .await;
    assert_eq!(refunded.status, StatusCode::OK, "{}", refunded.body);
    assert_eq!(refunded.body["order"]["refunded_amount"], 999);
    assert!(!refunded.body["order"]["refunded_at"].is_null());
    assert_eq!(refunded.body["refunds"][0]["status"], "succeeded");
    assert_eq!(
        refunded.body["refunds"][0]["reason"],
        "requested_by_customer"
    );
    let stripe_refund = fake.lock().unwrap().refunds["re_test_1"].clone();
    assert_eq!(stripe_refund["payment_intent"], "pi_cs_test_1");
    assert_eq!(stripe_refund["amount"], 999);
    app.sync().await;
    let one_month = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    let taken = two_months - one_month;
    assert!(
        (taken.num_days() - 30).abs() <= 1,
        "what was left of the first month went: {taken}"
    );
    assert_eq!(term_of(&app, first).await, (false, Some("refunded".into())));

    let again = refund(&app, &boss, first, json!({})).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.body["code"], "refunded");

    // Its own event, told twice, changes nothing more.
    for evt in ["evt_r1", "evt_r1", "evt_r2"] {
        object_event(&app, evt, "refund.updated", stripe_refund.clone()).await;
    }
    app.kernel.run_pending().await.unwrap();
    let view = app
        .get(&format!("/api/v1/admin/payment-orders/{first}"), &boss.auth)
        .await;
    assert_eq!(
        view.body["refunds"].as_array().unwrap().len(),
        1,
        "{}",
        view.body
    );
    assert_eq!(
        held(&app, ana.profile_id, "premium").await,
        Some(Some(one_month))
    );
    let audited = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM admin_audit WHERE action = 'payments.refund'"#
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(audited, 1);
}

/// Days already had aren't taken back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_within_a_term_takes_only_what_is_left_of_it(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let until = async || {
        app.sync().await;
        let held = held(&app, ana.profile_id, "premium").await;
        held.unwrap().unwrap()
    };
    let first = buy(&app, &fake, &ana, premium, "evt_1").await;
    let first_ends = until().await;
    buy(&app, &fake, &ana, premium, "evt_2").await;
    let both_end = until().await;

    app.travel(Duration::from_hours(24 * 10)).await;
    app.confirm(&boss).await;
    let left = first_ends - app.clock.database_now();
    refund(&app, &boss, first, json!({})).await.assert_ok();
    let taken = both_end - until().await;
    assert!(
        (taken - left).abs() < chrono::Duration::minutes(1),
        "{taken} of the {left} left"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_partial_refund_is_money_only(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;
    let until = held(&app, ana.profile_id, "premium").await;

    let part = refund(&app, &boss, id, json!({ "amount": 500 })).await;
    assert_eq!(part.status, StatusCode::OK, "{}", part.body);
    assert_eq!(part.body["order"]["refunded_amount"], 500);
    assert!(part.body["order"]["refunded_at"].is_null());
    assert_eq!(
        held(&app, ana.profile_id, "premium").await,
        until,
        "the role stays"
    );

    let rest = refund(&app, &boss, id, json!({})).await;
    assert_eq!(rest.body["order"]["refunded_amount"], 999, "{}", rest.body);
    assert_eq!(fake.lock().unwrap().refunds["re_test_2"]["amount"], 499);
    app.sync().await;
    assert!(
        !holds(&app, ana.profile_id, "premium").await,
        "then it goes"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_stripe_didnt_answer_is_sent_again_with_its_key(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    fake.lock().unwrap().refunds_down = true;
    let down = refund(&app, &boss, id, json!({ "amount": 300 })).await;
    assert_eq!(
        down.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        down.body
    );
    fake.lock().unwrap().refunds_down = false;
    // Asked again for something else, the unanswered one is sent.
    let sent = refund(&app, &boss, id, json!({ "amount": 700 })).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    assert_eq!(sent.body["order"]["refunded_amount"], 300);
    assert_eq!(sent.body["refunds"].as_array().unwrap().len(), 1);
    assert_eq!(fake.lock().unwrap().refunds.len(), 1);
    // By its key Stripe knows the second for the first, should it have made
    // that one and not list it yet.
    let key = format!(
        "una-refund-{}",
        sent.body["refunds"][0]["id"].as_str().unwrap()
    );
    for asked in fake
        .http
        .assert_called_times(Method::POST, "/v1/refunds", 2)
    {
        assert_eq!(asked.header("idempotency-key"), Some(key.as_str()));
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_made_at_stripe_comes_in_by_its_event(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let invoice = charge(&fake, &sub);
    invoice_paid(&app, &fake, "evt_2", &invoice).await;
    app.kernel.run_pending().await.unwrap();
    let renewal = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM payment_orders WHERE invoice_ref = $1"#,
        invoice
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();

    // Refunded in Stripe's dashboard: its payment leads to the renewal.
    let re = dashboard_refund(&fake, &format!("pi_{invoice}"), 999);
    let object = fake.lock().unwrap().refunds[&re].clone();
    object_event(&app, "evt_3", "refund.created", object.clone()).await;
    object_event(&app, "evt_3", "refund.created", object).await;
    app.kernel.run_pending().await.unwrap();
    let view = app
        .get(
            &format!("/api/v1/admin/payment-orders/{renewal}"),
            &boss.auth,
        )
        .await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.body);
    assert_eq!(view.body["order"]["refunded_amount"], 999, "{}", view.body);
    assert!(view.body["refunds"][0]["by_account"].is_null());
    assert_eq!(view.body["refunds"].as_array().unwrap().len(), 1);
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled",
        "a refunded subscription stops"
    );

    // Refunds of payments that aren't this site's are left.
    let stranger = dashboard_refund(&fake, "pi_elsewhere", 100);
    let object = fake.lock().unwrap().refunds[&stranger].clone();
    assert_eq!(
        object_event(&app, "evt_4", "refund.created", object).await,
        StatusCode::NO_CONTENT
    );
    app.kernel.run_pending().await.unwrap();
    let failed = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM jobs
           WHERE kind = 'payments.sync_refund' AND last_error IS NOT NULL"#
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(failed, 0, "left, not tried again and again");
    let count = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM payment_refunds"#)
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_list_their_orders_and_studio_lists_all(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let ben = app.member("ben").await;
    buy(&app, &fake, &ana, premium, "evt_1").await;
    checkout(&app, &ana, premium).await;
    buy(&app, &fake, &ben, premium, "evt_2").await;

    let mine = app.get("/api/v1/payments/orders", &ana.auth).await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.body);
    assert_eq!(mine.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(mine.body["items"][0]["status"], "pending", "newest first");
    assert_eq!(
        app.get("/api/v1/payments/orders", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );

    assert_eq!(
        app.get("/api/v1/admin/payment-orders", &ana.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let all = app.get("/api/v1/admin/payment-orders", &boss.auth).await;
    assert_eq!(
        all.body["items"].as_array().unwrap().len(),
        3,
        "{}",
        all.body
    );
    let paid = app
        .get(
            &format!(
                "/api/v1/admin/payment-orders?status=paid&profile_id={}",
                ben.profile_id
            ),
            &boss.auth,
        )
        .await;
    assert_eq!(
        paid.body["items"].as_array().unwrap().len(),
        1,
        "{}",
        paid.body
    );
    assert_eq!(
        paid.body["items"][0]["order"]["profile_id"],
        json!(ben.profile_id.to_string())
    );
    // Staff are told whose it is without asking for each profile.
    let (name, handle): (String, Option<String>) =
        sqlx::query_as("SELECT display_name, handle::text FROM profiles WHERE id = $1")
            .bind(ben.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(paid.body["items"][0]["buyer_name"], json!(name));
    assert_eq!(paid.body["items"][0]["buyer_handle"], json!(handle));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_refunds_a_subscriptions_charge_through_its_invoice(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (first, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let invoice = charge(&fake, &sub);
    invoice_paid(&app, &fake, "evt_2", &invoice).await;
    app.kernel.run_pending().await.unwrap();
    let renewal = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM payment_orders WHERE invoice_ref = $1"#,
        invoice
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    let two_periods = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();

    // The renewal: its payment is found through its invoice.
    let refunded = refund(&app, &boss, renewal, json!({})).await;
    assert_eq!(refunded.status, StatusCode::OK, "{}", refunded.body);
    let sent = fake.lock().unwrap().refunds["re_test_1"].clone();
    assert_eq!(sent["payment_intent"], json!(format!("pi_{invoice}")));
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    let one_period = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(
        (one_period - two_periods).num_days().abs() >= 27,
        "the renewal's period went: {two_periods} {one_period}"
    );
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled"
    );

    // The first charge, through the checkout's invoice.
    let first_invoice = sqlx::query_scalar!(
        "SELECT invoice_ref FROM payment_orders WHERE id = $1",
        first.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
    .expect("the checkout's order keeps its first invoice");
    let refunded = refund(&app, &boss, first, json!({})).await;
    assert_eq!(refunded.status, StatusCode::OK, "{}", refunded.body);
    let sent = fake.lock().unwrap().refunds["re_test_2"].clone();
    assert_eq!(sent["payment_intent"], json!(format!("pi_{first_invoice}")));
    app.sync().await;
    assert!(
        !holds(&app, ana.profile_id, "premium").await,
        "nothing paid is left"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_whose_answer_was_lost_is_settled_by_its_event_once(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    // Made at Stripe, its answer lost; asked again, the same one comes back.
    fake.lock().unwrap().refunds_lost = true;
    let lost = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(
        lost.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        lost.body
    );
    fake.lock().unwrap().refunds_lost = false;
    let again = refund(&app, &boss, id, json!({})).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["order"]["refunded_amount"], 400);
    assert_eq!(fake.lock().unwrap().refunds.len(), 1);

    // Lost again, and this time its event comes first.
    fake.lock().unwrap().refunds_lost = true;
    let lost = refund(&app, &boss, id, json!({})).await;
    assert_eq!(lost.status, StatusCode::SERVICE_UNAVAILABLE);
    fake.lock().unwrap().refunds_lost = false;
    let object = fake.lock().unwrap().refunds["re_test_2"].clone();
    object_event(&app, "evt_r", "refund.created", object).await;
    app.kernel.run_pending().await.unwrap();
    let view = app
        .get(&format!("/api/v1/admin/payment-orders/{id}"), &boss.auth)
        .await;
    assert_eq!(view.body["order"]["refunded_amount"], 999, "{}", view.body);
    assert_eq!(view.body["refunds"].as_array().unwrap().len(), 2);
    let done = refund(&app, &boss, id, json!({})).await;
    assert_eq!(done.status, StatusCode::CONFLICT);
    assert_eq!(done.body["code"], "refunded");
    assert_eq!(fake.lock().unwrap().refunds.len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn refunds_need_studio_and_a_recent_confirmation(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    let staff = app.member("cyd").await;
    app.grant_studio(&staff, "owner").await;
    let unconfirmed = refund(&app, &staff, id, json!({})).await;
    assert_eq!(
        unconfirmed.status,
        StatusCode::FORBIDDEN,
        "{}",
        unconfirmed.body
    );
    let reads = app
        .get(&format!("/api/v1/admin/payment-orders/{id}"), &staff.auth)
        .await;
    assert_eq!(
        reads.status,
        StatusCode::OK,
        "reading needs no confirmation"
    );

    let guest = app
        .post(
            &format!("/api/v1/admin/payment-orders/{id}/refund"),
            &Auth::None,
            json!({}),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    for path in [
        "/api/v1/admin/payment-orders".to_owned(),
        format!("/api/v1/admin/payment-orders/{id}"),
    ] {
        assert_eq!(
            app.get(&path, &Auth::None).await.status,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            app.get(&path, &ana.auth).await.status,
            StatusCode::FORBIDDEN
        );
    }
    assert!(fake.lock().unwrap().refunds.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_that_fails_after_a_full_one_gives_nothing_back(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;
    refund(&app, &boss, id, json!({})).await;
    app.sync().await;
    let after = held(&app, ana.profile_id, "premium").await;

    fake.lock().unwrap().refunds.get_mut("re_test_1").unwrap()["status"] = json!("failed");
    let object = fake.lock().unwrap().refunds["re_test_1"].clone();
    object_event(&app, "evt_f", "refund.failed", object).await;
    app.kernel.run_pending().await.unwrap();
    let view = app
        .get(&format!("/api/v1/admin/payment-orders/{id}"), &boss.auth)
        .await;
    assert_eq!(view.body["refunds"][0]["status"], "failed", "{}", view.body);
    assert_eq!(view.body["order"]["refunded_amount"], 0);
    assert!(
        !view.body["order"]["refunded_at"].is_null(),
        "taken back once"
    );
    app.sync().await;
    assert_eq!(held(&app, ana.profile_id, "premium").await, after);
}

/// How many refunds in Studio the audit log names `by` for.
async fn refunds_audited(app: &TestApp, by: &Member) -> i64 {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM admin_audit
           WHERE action = 'payments.refund' AND account_id = $1"#,
        by.account_id.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
}

/// Tells una-rs of `refund` as Stripe has it now.
async fn refund_event(app: &TestApp, fake: &Shared, event: &str, kind: &str, refund: &str) {
    let object = fake.lock().unwrap().refunds[refund].clone();
    let status = object_event(app, event, kind, object).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
}

/// Moves the profile's hold on premium and its terms `days` into the past,
/// as if that time had gone by.
async fn days_pass(app: &TestApp, profile: Id, days: i32) {
    let db = app.state().db().rw();
    sqlx::query!(
        "UPDATE profile_roles SET expires_at = expires_at - make_interval(days => $2)
         WHERE profile_id = $1",
        profile.get(),
        days,
    )
    .execute(db)
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE role_terms SET starts_at = starts_at - make_interval(days => $2),
                               ends_at = ends_at - make_interval(days => $2)
         WHERE profile_id = $1",
        profile.get(),
        days,
    )
    .execute(db)
    .await
    .unwrap();
    app.sync().await;
}

/// An admin's grant of `role` until `days` from now, or for good.
async fn grant(app: &TestApp, admin: &Member, profile: Id, role: &str, days: Option<i32>) {
    sqlx::query!(
        "INSERT INTO profile_roles (profile_id, role, expires_at, granted_by)
         VALUES ($1, $2, now() + make_interval(days => $3), $4)
         ON CONFLICT (profile_id, role) DO UPDATE SET expires_at = EXCLUDED.expires_at",
        profile.get(),
        role,
        days,
        admin.account_id.get(),
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    app.sync().await;
}

/// Days from now the hold on `role` runs.
async fn days_held(app: &TestApp, profile: Id, role: &str) -> i64 {
    let end = held(app, profile, role).await.unwrap().unwrap();
    ((end - Utc::now()).num_minutes() + 720) / 1_440
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_whose_answer_says_nothing_certain_is_never_made_twice(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    // Another request is sending the same refund: this one isn't refused.
    fake.lock().unwrap().refunds_in_use = true;
    let busy = refund(&app, &boss, id, json!({ "amount": 300 })).await;
    assert_eq!(
        busy.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        busy.body
    );
    fake.lock().unwrap().refunds_in_use = false;

    // Made, but the answer can't be read.
    fake.lock().unwrap().refunds_garbled = true;
    let garbled = refund(&app, &boss, id, json!({ "amount": 300 })).await;
    assert_eq!(
        garbled.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        garbled.body
    );
    fake.lock().unwrap().refunds_garbled = false;

    let sent = refund(&app, &boss, id, json!({ "amount": 300 })).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    assert_eq!(sent.body["order"]["refunded_amount"], 300);
    assert_eq!(sent.body["refunds"].as_array().unwrap().len(), 1);
    assert_eq!(fake.lock().unwrap().refunds.len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unanswered_refund_stripe_made_isnt_made_again_once_its_key_is_forgotten(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    fake.lock().unwrap().refunds_lost = true;
    let lost = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(lost.status, StatusCode::SERVICE_UNAVAILABLE);
    fake.lock().unwrap().refunds_lost = false;
    // A day later, Stripe has forgotten the key.
    fake.lock().unwrap().refund_keys.clear();

    // While it can't be looked for, it isn't given up either.
    fake.lock().unwrap().refunds_unlisted = true;
    let unsure = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert!(unsure.status.is_server_error(), "{}", unsure.body);
    fake.lock().unwrap().refunds_unlisted = false;

    let again = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["order"]["refunded_amount"], 400);
    assert_eq!(fake.lock().unwrap().refunds.len(), 1, "refunded once");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_is_audited_when_it_is_asked_for(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    // The answer never comes, and the refund's event settles it.
    fake.lock().unwrap().refunds_lost = true;
    let lost = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(lost.status, StatusCode::SERVICE_UNAVAILABLE);
    refund_event(&app, &fake, "evt_r", "refund.created", "re_test_1").await;
    let view = app
        .get(&format!("/api/v1/admin/payment-orders/{id}"), &boss.auth)
        .await;
    assert_eq!(view.body["order"]["refunded_amount"], 400, "{}", view.body);
    assert_eq!(refunds_audited(&app, &boss).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_that_failed_doesnt_go_back_to_an_older_answer(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;
    refund(&app, &boss, id, json!({ "amount": 400 })).await;

    // What was read of it before the bank refused it is applied last.
    for (event, status, refunded) in [
        ("evt_1r", "pending", 400),
        ("evt_2r", "failed", 0),
        ("evt_3r", "succeeded", 0),
        ("evt_4r", "pending", 0),
    ] {
        fake.lock().unwrap().refunds.get_mut("re_test_1").unwrap()["status"] = json!(status);
        refund_event(&app, &fake, event, "refund.updated", "re_test_1").await;
        let view = app
            .get(&format!("/api/v1/admin/payment-orders/{id}"), &boss.auth)
            .await;
        assert_eq!(
            view.body["order"]["refunded_amount"], refunded,
            "after {status}: {}",
            view.body
        );
        let expected = if refunded > 0 { "succeeded" } else { "failed" };
        assert_eq!(
            view.body["refunds"][0]["status"], expected,
            "after {status}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_told_before_its_checkout_settles_leaves_nothing_given(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    pay(&fake, &session);
    let re = dashboard_refund(&fake, &format!("pi_{session}"), 999);
    refund_event(&app, &fake, "evt_1", "refund.created", &re).await;
    event(&app, "evt_2", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    let order = order(&app, &ana, id).await;
    assert_eq!(order["status"], "paid", "{order}");
    assert_eq!(order["refunded_amount"], 999, "{order}");
    assert!(!holds(&app, ana.profile_id, "premium").await);

    // The same for a subscription, whose payment leads to its invoice.
    let monthly = price_of(&app, &boss, monthly()).await;
    let ben = app.member("ben").await;
    let (id, session) = checkout(&app, &ben, monthly).await;
    let sub = subscribe(&fake, &session);
    let invoice = fake.lock().unwrap().subscriptions[&sub]["latest_invoice"]
        .as_str()
        .unwrap()
        .to_owned();
    let re = dashboard_refund(&fake, &format!("pi_{invoice}"), 999);
    refund_event(&app, &fake, "evt_3", "refund.created", &re).await;
    event(&app, "evt_4", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    let order = self::order(&app, &ben, id).await;
    assert_eq!(order["refunded_amount"], 999, "{order}");
    assert!(!holds(&app, ben.profile_id, "premium").await);
    assert_eq!(
        fake.lock().unwrap().subscriptions[&sub]["status"],
        "canceled"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mismatched_payment_refunded_at_stripe_shows_as_refunded(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    pay(&fake, &session);
    change(&fake, &session, |s| s["amount_total"] = json!(500));
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();

    // What was charged isn't the order's amount, so Studio doesn't guess it.
    let refused = refund(&app, &boss, id, json!({})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_eq!(refused.body["code"], "not_refundable");

    let re = dashboard_refund(&fake, &format!("pi_{session}"), 500);
    refund_event(&app, &fake, "evt_2", "refund.created", &re).await;
    let view = app
        .get(&format!("/api/v1/admin/payment-orders/{id}"), &boss.auth)
        .await;
    assert_eq!(view.body["failure"], "paid_mismatch", "{}", view.body);
    assert_eq!(order(&app, &ana, id).await["failure"], "paid_mismatch");
    assert_eq!(view.body["order"]["refunded_amount"], 500, "{}", view.body);
    assert_eq!(view.body["refunds"].as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn refunding_one_of_two_purchases_for_good_leaves_the_other(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let good = price(&app, &boss, "premium", Value::Null).await;
    let monthly = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    // Three tabs: a month and the role for good, twice, all paid.
    let mut orders = Vec::new();
    for price in [good, good, monthly] {
        orders.push(checkout(&app, &ana, price).await);
    }
    for (n, (_, session)) in orders.iter().enumerate() {
        pay(&fake, session);
        let evt = format!("evt_{n}");
        event(&app, &evt, "checkout.session.completed", session, None).await;
        app.kernel.run_pending().await.unwrap();
    }
    assert_eq!(held(&app, ana.profile_id, "premium").await, Some(None));

    // The month added nothing, and either purchase for good stands alone.
    for (order, _) in [&orders[2], &orders[0]] {
        let refunded = refund(&app, &boss, *order, json!({ "reason": "duplicate" })).await;
        assert_eq!(refunded.status, StatusCode::OK, "{}", refunded.body);
        app.sync().await;
        assert_eq!(held(&app, ana.profile_id, "premium").await, Some(None));
    }
    refund(&app, &boss, orders[1].0, json!({})).await;
    app.sync().await;
    assert!(!holds(&app, ana.profile_id, "premium").await);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_never_takes_what_an_admin_granted(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let monthly = price(&app, &boss, "premium", month()).await;
    let good = price(&app, &boss, "premium", Value::Null).await;

    // Granted for good while the checkout was open: the month adds nothing.
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, monthly).await;
    grant(&app, &boss, ana.profile_id, "premium", None).await;
    pay(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    refund(&app, &boss, id, json!({})).await;
    app.sync().await;
    assert_eq!(held(&app, ana.profile_id, "premium").await, Some(None));

    // Bought for good over a grant with an end: the grant is left.
    let ben = app.member("ben").await;
    grant(&app, &boss, ben.profile_id, "premium", Some(100)).await;
    let id = buy(&app, &fake, &ben, good, "evt_2").await;
    assert_eq!(held(&app, ben.profile_id, "premium").await, Some(None));
    refund(&app, &boss, id, json!({})).await;
    app.sync().await;
    assert_eq!(days_held(&app, ben.profile_id, "premium").await, 100);

    // A waiting term that started under a longer grant gave nothing.
    let cyd = app.member("cyd").await;
    buy(&app, &fake, &cyd, monthly, "evt_3").await;
    let gold = price(&app, &boss, "gold", month()).await;
    let waits = buy(&app, &fake, &cyd, gold, "evt_4").await;
    grant(&app, &boss, cyd.profile_id, "gold", Some(100)).await;
    sqlx::query!(
        "UPDATE role_terms SET starts_at = now() - interval '1 second',
                               ends_at = now() + interval '30 days'
         WHERE order_id = $1",
        waits.get()
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    sqlx::query!("UPDATE jobs SET run_at = now() WHERE kind = 'payments.start_term'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    run_lapse(&app).await;
    assert!(!term_of(&app, waits).await.0, "started");
    refund(&app, &boss, waits, json!({})).await;
    app.sync().await;
    assert_eq!(days_held(&app, cyd.profile_id, "gold").await, 100);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_term_behind_a_refunded_one_of_its_role_moves_up(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price_of(
        &app,
        &boss,
        json!({ "role": "premium", "amount": 999, "currency": "eur",
                "period": { "unit": "day", "count": 30 } }),
    )
    .await;
    let ana = app.member("ana").await;
    let first = buy(&app, &fake, &ana, premium, "evt_1").await;
    let second = buy(&app, &fake, &ana, premium, "evt_2").await;
    // Then an admin adds forty days: a hundred in all.
    grant(&app, &boss, ana.profile_id, "premium", Some(100)).await;

    refund(&app, &boss, first, json!({})).await;
    app.sync().await;
    assert_eq!(days_held(&app, ana.profile_id, "premium").await, 70);

    // The second term runs now. Ten days in, twenty of it are left, and no
    // more than those go.
    days_pass(&app, ana.profile_id, 10).await;
    refund(&app, &boss, second, json!({})).await;
    app.sync().await;
    assert_eq!(days_held(&app, ana.profile_id, "premium").await, 40);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_role_bought_after_a_cancelled_trial_starts_now(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let trial = price_of(
        &app,
        &boss,
        json!({ "role": "premium", "amount": 999, "currency": "eur", "period": month(),
                "recurring": true, "trial_days": 90 }),
    )
    .await;
    let premium = price(&app, &boss, "premium", month()).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, trial).await;
    subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let id = subscriptions(&app, &ana).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cancelled = app
        .post(
            &format!("/api/v1/payments/subscriptions/{id}/cancel"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);

    // A month of premium, then gold: gold waits for the month, not for the
    // ninety days the trial would have run.
    buy(&app, &fake, &ana, premium, "evt_2").await;
    let waits = buy(&app, &fake, &ana, gold, "evt_3").await;
    let starts = sqlx::query_scalar!(
        "SELECT starts_at FROM role_terms WHERE order_id = $1",
        waits.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    let premium_end = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();
    assert!(near(starts, premium_end), "{starts} {premium_end}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_part_refunded_by_its_event_isnt_refunded_again_by_the_retry(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    // Made at Stripe, the answer lost, and its event is in before staff try
    // again, as the 503 tells them to.
    fake.lock().unwrap().refunds_lost = true;
    let lost = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(lost.status, StatusCode::SERVICE_UNAVAILABLE);
    fake.lock().unwrap().refunds_lost = false;
    refund_event(&app, &fake, "evt_r", "refund.created", "re_test_1").await;
    let retried = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.body);
    assert_eq!(
        retried.body["order"]["refunded_amount"], 400,
        "{}",
        retried.body
    );
    assert_eq!(fake.lock().unwrap().refunds.len(), 1, "refunded once");
    assert_eq!(refunds_audited(&app, &boss).await, 1);

    // Staff have been answered now: as much again is another refund.
    let more = refund(&app, &boss, id, json!({ "amount": 400 })).await;
    assert_eq!(more.status, StatusCode::OK, "{}", more.body);
    assert_eq!(more.body["order"]["refunded_amount"], 800);
    assert_eq!(fake.lock().unwrap().refunds.len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_role_doesnt_wait_for_a_grant_a_payment_added_nothing_to(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;
    // A month paid under a grant of a hundred days adds nothing to it.
    grant(&app, &boss, ana.profile_id, "premium", Some(100)).await;
    let (_, session) = checkout(&app, &ana, premium).await;
    subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(days_held(&app, ana.profile_id, "premium").await, 100);

    let bought = buy(&app, &fake, &ana, gold, "evt_2").await;
    app.sync().await;
    assert_eq!(term_of(&app, bought).await, (false, None));
    assert!(holds(&app, ana.profile_id, "gold").await);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn cancelling_a_trial_waits_for_what_else_changes_the_profiles_terms(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let trial = price_of(
        &app,
        &boss,
        json!({ "role": "premium", "amount": 999, "currency": "eur", "period": month(),
                "recurring": true, "trial_days": 7 }),
    )
    .await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, trial).await;
    subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let id = subscriptions(&app, &ana).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // As a delivery does, which then locks terms and holds in another order.
    let mut delivery = app.state().db().rw().begin().await.unwrap();
    sqlx::query("SELECT 1 FROM profiles WHERE id = $1 FOR NO KEY UPDATE")
        .bind(ana.profile_id.get())
        .execute(&mut *delivery)
        .await
        .unwrap();
    let path = format!("/api/v1/payments/subscriptions/{id}/cancel");
    let mut cancel = std::pin::pin!(app.post(&path, &ana.auth, json!({})));
    let wait = std::time::Duration::from_secs(2);
    assert!(
        tokio::time::timeout(wait, &mut cancel).await.is_err(),
        "it waits for the profile"
    );
    delivery.commit().await.unwrap();
    let cancelled = cancel.await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);
    app.sync().await;
    assert!(!holds(&app, ana.profile_id, "premium").await);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_month_recorded_as_for_good_before_refunds_takes_no_grant(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let monthly = price(&app, &boss, "premium", month()).await;
    let good = price(&app, &boss, "premium", Value::Null).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, monthly).await;
    grant(&app, &boss, ana.profile_id, "premium", None).await;
    pay(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let ben = app.member("ben").await;
    let kept = buy(&app, &fake, &ben, good, "evt_2").await;

    // As it was recorded before terms said what they added, then migrated.
    let db = app.state().db().rw();
    sqlx::query("UPDATE role_terms SET ends_at = NULL WHERE order_id = $1")
        .bind(id.get())
        .execute(db)
        .await
        .unwrap();
    let migration =
        include_str!("../../../migrations/20261220000124_payments_terms_added_nothing.sql");
    sqlx::raw_sql(migration).execute(db).await.unwrap();

    refund(&app, &boss, id, json!({})).await;
    app.sync().await;
    assert_eq!(held(&app, ana.profile_id, "premium").await, Some(None));
    // A purchase for good stays one, and is taken back.
    refund(&app, &boss, kept, json!({})).await;
    app.sync().await;
    assert!(!holds(&app, ben.profile_id, "premium").await);
}

/// The mails about payments sent to `name` so far, oldest first.
async fn payment_mails(app: &TestApp, name: &str) -> Vec<una_mail::SentEmail> {
    let to = format!("{name}@example.com");
    let sent = app.emails().await.into_iter();
    sent.filter(|m| m.to == to && m.body.contains("/payments/orders/"))
        .collect()
}

/// `text` with ordinary spaces for the no-break ones amounts have.
fn plain(text: &str) -> String {
    text.replace('\u{a0}', " ")
}

fn date(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d").to_string()
}

async fn sql(app: &TestApp, account: Id, statement: &'static str) {
    sqlx::query(statement)
        .bind(account.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
}

async fn run_remind(app: &TestApp) {
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    Enqueue::new(&una_payments::Remind)
        .unwrap()
        .send(&mut conn, app.state().ids())
        .await
        .unwrap();
    drop(conn);
    app.kernel.run_pending().await.unwrap();
}

/// The member's notifications of `kind`.
async fn notices(app: &TestApp, member: &Member, kind: &str) -> Vec<Value> {
    let reply = app.get("/api/v1/notifications", &member.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["items"].as_array().unwrap().iter();
    items.filter(|n| n["kind"] == kind).cloned().collect()
}

/// Moves a subscription's current period, at Stripe and here, to end in
/// `hours`, as if time had passed since it began `days` ago.
async fn ends_in(app: &TestApp, fake: &Shared, sub: &str, hours: i64, days: i32) {
    let end = Utc::now().timestamp() + hours * 3_600;
    fake.lock().unwrap().subscriptions.get_mut(sub).unwrap()["items"]["data"][0]["current_period_end"] =
        json!(end);
    sqlx::query!(
        "UPDATE payment_subscriptions SET current_period_end = to_timestamp($2::bigint),
                created_at = now() - make_interval(days => $3) WHERE provider_ref = $1",
        sub,
        end,
        days,
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
}

/// Tells of the subscription as it now is at Stripe, twice.
async fn subscription_event(app: &TestApp, fake: &Shared, id: &str, sub: &str, status: &str) {
    let object = {
        let mut fake = fake.lock().unwrap();
        let object = fake.subscriptions.get_mut(sub).unwrap();
        object["status"] = json!(status);
        object.clone()
    };
    let kind = "customer.subscription.updated";
    for event in [id.to_owned(), format!("{id}_again")] {
        object_event(app, &event, kind, object.clone()).await;
        app.kernel.run_pending().await.unwrap();
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_paid_order_is_receipted_once(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (id, session) = checkout(&app, &ana, premium).await;
    assert!(payment_mails(&app, "ana").await.is_empty(), "not paid yet");
    pay(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    event(&app, "evt_2", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();

    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    let body = plain(&mails[0].body);
    let until = held(&app, ana.profile_id, "premium")
        .await
        .flatten()
        .unwrap();
    assert!(plain(&mails[0].subject).contains("9.99 EUR"), "{mails:?}");
    for part in [
        "Paid: 9.99 EUR",
        &format!("Date: {}", date(Utc::now())),
        &format!("Order number: {id}"),
        &format!("until {}", date(until)),
        &format!("/payments/orders/{id}"),
    ] {
        assert!(body.contains(part), "{part} isn't in {body}");
    }
    assert!(!mails[0].body.contains("unsubscribe"), "{body}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn mails_are_in_the_buyers_language_and_currency(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let body = json!({ "role": "premium", "amount": 123_456, "currency": "jpy", "period": null });
    let yen = price_of(&app, &boss, body).await;
    let served = app
        .patch(
            "/api/v1/admin/i18n/languages/ru",
            &boss.auth,
            json!({ "enabled": true }),
        )
        .await;
    assert_eq!(served.status, StatusCode::OK, "{}", served.body);
    let ana = app.member("ana").await;
    sql(
        &app,
        ana.account_id,
        "UPDATE accounts SET locale = 'ru' WHERE id = $1",
    )
    .await;
    buy(&app, &fake, &ana, yen, "evt_1").await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    let text = plain(&mails[0].body);
    assert!(text.contains("Оплачено: 123 456 JPY"), "{text}");
    assert!(text.contains("бессрочно"), "{text}");
    assert!(!text.contains("Order number"), "{text}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn no_mail_goes_to_an_unverified_or_closed_account(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let pay_after = [
        (
            "ana",
            "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
        ),
        (
            "bob",
            "UPDATE accounts SET status = 'deleted' WHERE id = $1",
        ),
        (
            "cat",
            "UPDATE accounts SET status = 'suspended' WHERE id = $1",
        ),
    ];
    for (name, change) in pay_after {
        let member = app.member(name).await;
        let (_, session) = checkout(&app, &member, premium).await;
        sql(&app, member.account_id, change).await;
        pay(&fake, &session);
        event(&app, name, "checkout.session.completed", &session, None).await;
        app.kernel.run_pending().await.unwrap();
        assert_eq!(orders_of(&app, member.profile_id).await, 1);
        assert!(payment_mails(&app, name).await.is_empty(), "{name}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_trial_is_told_what_it_will_charge_and_reminded_once(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let mut body = monthly();
    body["trial_days"] = json!(14);
    let premium = price_of(&app, &boss, body).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert!(mails[0].subject.contains("trial"), "{mails:?}");
    let text = plain(&mails[0].body);
    assert!(text.contains("nothing was charged"), "{text}");
    assert!(text.contains("9.99 EUR"), "{text}");
    assert!(text.contains(&date(period_end(&fake, &sub))), "{text}");
    assert!(!text.contains("0.00"), "{text}");

    // Two weeks ahead is too soon; six days ahead it is told of, once.
    run_remind(&app).await;
    assert_eq!(payment_mails(&app, "ana").await.len(), 1);
    ends_in(&app, &fake, &sub, 6 * 24, 8).await;
    run_remind(&app).await;
    run_remind(&app).await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    let ends = date(period_end(&fake, &sub));
    assert!(mails[1].subject.contains(&ends), "{mails:?}");
    assert!(plain(&mails[1].body).contains("9.99 EUR"), "{mails:?}");
    let told = notices(&app, &ana, "payments.renewal_ahead").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["data"]["amount"], 999);
    assert_eq!(told[0]["data"]["first"], true);
    assert!(told[0]["actor"].is_null(), "{told:?}");

    // The first charge is an order of its own, with its receipt.
    let invoice = charge(&fake, &sub);
    invoice_paid(&app, &fake, "evt_2", &invoice).await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 3, "{mails:?}");
    let text = plain(&mails[2].body);
    assert!(text.contains("Paid: 9.99 EUR"), "{text}");
    let renews = format!("Paid until {}", date(period_end(&fake, &sub)));
    assert!(text.contains(&renews), "{text}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_long_periods_are_reminded_of_a_renewal(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let month = price_of(&app, &boss, monthly()).await;
    let mut body = monthly();
    body["period"] = json!({ "unit": "year", "count": 1 });
    let year = price_of(&app, &boss, body).await;
    let mut subs = HashMap::new();
    for (name, price) in [("ana", month), ("bob", year), ("cat", year)] {
        let member = app.member(name).await;
        let (_, session) = checkout(&app, &member, price).await;
        let sub = subscribe(&fake, &session);
        event(&app, name, "checkout.session.completed", &session, None).await;
        app.kernel.run_pending().await.unwrap();
        ends_in(&app, &fake, &sub, 5 * 24, 25).await;
        subs.insert(name, (member, sub));
    }
    // Cat has cancelled: nothing will be charged.
    let (cat, _) = &subs["cat"];
    let id = subscriptions(&app, cat).await["items"][0]["id"].clone();
    let uri = format!(
        "/api/v1/payments/subscriptions/{}/cancel",
        id.as_str().unwrap()
    );
    let reply = app.post(&uri, &cat.auth, json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let before = payment_mails(&app, "cat").await.len();

    run_remind(&app).await;
    run_remind(&app).await;
    assert_eq!(payment_mails(&app, "ana").await.len(), 1, "a receipt");
    assert_eq!(payment_mails(&app, "cat").await.len(), before);
    let mails = payment_mails(&app, "bob").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    assert!(mails[1].subject.contains("renews on"), "{mails:?}");
    let (bob, _) = &subs["bob"];
    let told = notices(&app, bob, "payments.renewal_ahead").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["data"]["first"], false);
}

/// Studio lists it among the settings, for who may change them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn when_reminders_go_out_is_a_setting(pool: PgPool) {
    const URI: &str = "/api/v1/admin/settings/payments";
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;
    let mut body = monthly();
    body["period"] = json!({ "unit": "year", "count": 1 });
    let year = price_of(&app, &boss, body).await;
    let (_, session) = checkout(&app, &ana, year).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    ends_in(&app, &fake, &sub, 5 * 24, 360).await;

    let days = |n: i64| json!({ "renewal_reminder_days": n });
    let reply = app.put(URI, &ana.auth, days(1)).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    let reply = app.put(URI, &Auth::None, days(1)).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{}", reply.body);
    let reply = app.put(URI, &boss.auth, days(31)).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let listed = app.get("/api/v1/admin/settings", &boss.auth).await;
    let groups = listed.body.as_array().unwrap();
    let group = groups.iter().find(|g| g["key"] == "payments").unwrap();
    assert_eq!(group["value"], days(7), "{group}");

    for (set, mails) in [(0, 1), (4, 1), (6, 2)] {
        let reply = app.put(URI, &boss.auth, days(set)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        app.sync().await;
        run_remind(&app).await;
        assert_eq!(payment_mails(&app, "ana").await.len(), mails, "{set} days");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failed_charge_is_told_once_and_so_is_the_end(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let until = held(&app, ana.profile_id, "premium")
        .await
        .flatten()
        .unwrap();

    // Each of Stripe's tries tells of it again.
    subscription_event(&app, &fake, "evt_2", &sub, "past_due").await;
    subscription_event(&app, &fake, "evt_3", &sub, "past_due").await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    assert!(mails[1].subject.contains("didn't go through"), "{mails:?}");
    let stays = format!("until {}", date(until));
    assert!(mails[1].body.contains(&stays), "{mails:?}");
    let told = notices(&app, &ana, "payments.charge_failed").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["data"]["currency"], "EUR");

    subscription_event(&app, &fake, "evt_4", &sub, "canceled").await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 3, "{mails:?}");
    assert!(mails[2].subject.contains("has ended"), "{mails:?}");
    assert!(mails[2].body.contains("couldn't be charged"), "{mails:?}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mail_that_no_longer_holds_isnt_sent(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    // As if the mail server had been down since the charge failed, the
    // subscription was cancelled, or its charge was coming, and all of it
    // has passed.
    let id = subscriptions(&app, &ana).await["items"][0]["id"].clone();
    let stale = [
        json!({ "about": "charge_failed", "subscription": id }),
        json!({ "about": "cancelled", "subscription": id }),
        json!({ "about": "charge_ahead", "subscription": id, "charges_at": "2026-01-01T00:00:00Z" }),
    ];
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    for data in stale {
        let mail = una_mail::SendEmail {
            to: "ana@example.com".into(),
            locale: "en".into(),
            compose: Some(una_mail::ComposeWith {
                by: "payments".into(),
                data,
            }),
            ..Default::default()
        };
        mail.queue(&mut conn, app.state().ids()).await.unwrap();
    }
    drop(conn);
    assert_eq!(payment_mails(&app, "ana").await.len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn cancelling_is_told_and_its_end_isnt_told_again(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let id = subscriptions(&app, &ana).await["items"][0]["id"].clone();
    let uri = format!(
        "/api/v1/payments/subscriptions/{}/cancel",
        id.as_str().unwrap()
    );
    for _ in 0..2 {
        let reply = app.post(&uri, &ana.auth, json!({})).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    }
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    assert!(mails[1].subject.contains("is cancelled"), "{mails:?}");
    let ends = format!("ends on {}", date(period_end(&fake, &sub)));
    assert!(mails[1].body.contains(&ends), "{mails:?}");

    ends_in(&app, &fake, &sub, 0, 30).await;
    subscription_event(&app, &fake, "evt_2", &sub, "canceled").await;
    assert_eq!(
        subscriptions(&app, &ana).await["items"][0]["status"],
        "ended"
    );
    assert_eq!(payment_mails(&app, "ana").await.len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_is_told_once_and_says_whether_the_role_ends(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;
    let reply = refund(&app, &boss, id, json!({ "amount": 300 })).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    refund_event(&app, &fake, "evt_2", "refund.created", "re_test_1").await;
    refund_event(&app, &fake, "evt_3", "refund.updated", "re_test_1").await;
    app.kernel.run_pending().await.unwrap();
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    let text = plain(&mails[1].body);
    assert!(text.contains("Refunded: 3.00 EUR"), "{text}");
    assert!(text.contains("stays as it is"), "{text}");

    // The rest, in Stripe's dashboard.
    let payment = fake.lock().unwrap().refunds["re_test_1"]["payment_intent"].clone();
    let re = dashboard_refund(&fake, payment.as_str().unwrap(), 699);
    refund_event(&app, &fake, "evt_4", "refund.created", &re).await;
    refund_event(&app, &fake, "evt_5", "refund.updated", &re).await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 3, "{mails:?}");
    let text = plain(&mails[2].body);
    assert!(text.contains("Refunded: 6.99 EUR"), "{text}");
    assert!(text.contains("You no longer have"), "{text}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refund_that_leaves_other_time_says_until_when(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    buy(&app, &fake, &ana, premium, "evt_1").await;
    let second = buy(&app, &fake, &ana, premium, "evt_2").await;
    let reply = refund(&app, &boss, second, json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 3, "{mails:?}");
    let until = held(&app, ana.profile_id, "premium")
        .await
        .flatten()
        .unwrap();
    assert!(
        mails[2].body.contains("this order gave you has ended"),
        "{mails:?}"
    );
    assert!(
        mails[2].body.contains(&format!("until {}", date(until))),
        "{mails:?}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_paid_order_that_gave_nothing_says_so(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    sqlx::query("DELETE FROM role_prices")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    pay(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert!(mails[0].body.contains("couldn't give you"), "{mails:?}");
    assert!(!mails[0].body.contains("until"), "{mails:?}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_waits_for_paid_time_to_end_says_when_it_starts(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    gold(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let golden = price(&app, &boss, "gold", month()).await;
    let mut body = monthly();
    body["role"] = json!("gold");
    let renewing = price_of(&app, &boss, body).await;
    let ana = app.member("ana").await;
    buy(&app, &fake, &ana, premium, "evt_1").await;
    let starts = held(&app, ana.profile_id, "premium")
        .await
        .flatten()
        .unwrap();
    buy(&app, &fake, &ana, golden, "evt_2").await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    let line = format!("starts on {}, when", date(starts));
    assert!(mails[1].body.contains(&line), "{mails:?}");

    // A subscription that waits charges nothing yet: no receipt for 0.
    let bob = app.member("bob").await;
    buy(&app, &fake, &bob, premium, "evt_3").await;
    let (_, session) = checkout(&app, &bob, renewing).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_4", "checkout.session.completed", &session, None).await;
    let mails = payment_mails(&app, "bob").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    let text = plain(&mails[1].body);
    assert!(text.contains("nothing was charged"), "{text}");
    assert!(text.contains("9.99 EUR"), "{text}");
    assert!(text.contains(&date(period_end(&fake, &sub))), "{text}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_members_export_has_their_payments_and_nobody_elses(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let mut ids = Vec::new();
    for name in ["ana", "bob"] {
        let member = app.member(name).await;
        let (id, session) = checkout(&app, &member, premium).await;
        subscribe(&fake, &session);
        event(&app, name, "checkout.session.completed", &session, None).await;
        app.kernel.run_pending().await.unwrap();
        let reply = refund(&app, &boss, id, json!({ "amount": 100 })).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        ids.push((member, id));
    }
    let (ana, order) = &ids[0];
    let scope = una_identity::export::scope(app.state(), ana.account_id)
        .await
        .unwrap();
    let source = app
        .state()
        .ext::<una_identity::export::ExportSources>()
        .all()
        .into_iter()
        .find(|s| s.name() == "payments")
        .unwrap();
    let data = source.export(app.state(), &scope).await.unwrap().data;
    for part in ["orders", "subscriptions", "refunds"] {
        assert_eq!(data[part].as_array().unwrap().len(), 1, "{data}");
    }
    assert_eq!(data["orders"][0]["id"], order.to_string());
    assert_eq!(data["orders"][0]["amount"], 999);
    assert_eq!(data["orders"][0]["role"], "premium");
    assert_eq!(data["orders"][0].get("failure"), Some(&Value::Null));
    assert_eq!(data["refunds"][0]["order"], order.to_string());
    assert_eq!(data["refunds"][0]["amount"], 100);
    let text = data.to_string();
    for hidden in ["sub_test", "cs_test", "pi_", "re_test", "in_test"] {
        assert!(!text.contains(hidden), "{hidden} is in {text}");
    }
    assert!(!text.contains(&boss.account_id.to_string()), "{text}");
}
