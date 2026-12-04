//! Paid roles through Stripe Checkout, against a stand-in for Stripe's API
//! on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Months, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_kernel::Enqueue;
use una_testkit::{Auth, Member, TestApp};

const WEBHOOK_SECRET: &str = "whsec_test_secret";

/// Stripe's Checkout Sessions, kept in memory.
#[derive(Default)]
struct Fake {
    sessions: HashMap<String, Value>,
    /// Idempotency keys and the session each made.
    keys: HashMap<String, String>,
    created: usize,
    /// Answer every call with a 503.
    down: bool,
}

type Shared = Arc<Mutex<Fake>>;

async fn create(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let mut fake = fake.lock().unwrap();
    if fake.down {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": { "type": "api_error" } })),
        );
    }
    assert_eq!(
        headers["authorization"].to_str().unwrap(),
        "Bearer sk_test_key"
    );
    assert!(headers.contains_key("stripe-version"));
    let key = headers["idempotency-key"].to_str().unwrap().to_owned();
    if let Some(id) = fake.keys.get(&key) {
        return (StatusCode::OK, Json(fake.sessions[id].clone()));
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
    });
    fake.sessions.insert(id.clone(), session.clone());
    fake.keys.insert(key, id);
    (StatusCode::OK, Json(session))
}

async fn read(State(fake): State<Shared>, Path(id): Path<String>) -> (StatusCode, Json<Value>) {
    let fake = fake.lock().unwrap();
    if fake.down {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": { "type": "api_error" } })),
        );
    }
    match fake.sessions.get(&id) {
        Some(session) => (StatusCode::OK, Json(session.clone())),
        None => (
            StatusCode::NOT_FOUND,
            Json(
                json!({ "error": { "type": "invalid_request_error", "code": "resource_missing" } }),
            ),
        ),
    }
}

/// Serves the fake; answers it and its base URL.
async fn stripe() -> (Shared, String) {
    let fake = Shared::default();
    let router = Router::new()
        .route("/v1/checkout/sessions", post(create))
        .route("/v1/checkout/sessions/{id}", get(read))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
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

fn modules() -> Vec<Arc<dyn una_kernel::Module>> {
    vec![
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
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.code(), Some("role_held"));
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
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.code(), Some("payments_off"));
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
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.code(), Some("payment_provider_unavailable"));
    let failed = sqlx::query_scalar!(
        "SELECT failure FROM payment_orders WHERE account_id = $1",
        ana.account_id.get()
    )
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert_eq!(failed.as_deref(), Some("checkout_not_opened"));
}
