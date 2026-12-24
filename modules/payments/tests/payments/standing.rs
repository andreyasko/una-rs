//! What `getPaymentStanding` foretells is what checkout and delivery then
//! do, and `getOrderTerm` says what an order gave.

use super::*;

async fn standing(app: &TestApp, member: &Member) -> Value {
    let reply = app.get("/api/v1/payments/standing", &member.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

/// What buying `price` would do, as the standing says.
async fn foretold(app: &TestApp, member: &Member, price: Id) -> Value {
    let all = standing(app, member).await;
    let prices = all["prices"].as_array().unwrap();
    prices
        .iter()
        .find(|p| p["id"] == json!(price))
        .unwrap_or_else(|| panic!("no {price} in {all}"))
        .clone()
}

async fn term(app: &TestApp, member: &Member, order: Id) -> Value {
    let path = format!("/api/v1/payments/orders/{order}/term");
    let reply = app.get(&path, &member.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["term"].clone()
}

fn at(value: &Value) -> DateTime<Utc> {
    serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{value}: {e}"))
}

fn role<'a>(standing: &'a Value, role: &str) -> &'a Value {
    let roles = standing["roles"].as_array().unwrap();
    roles
        .iter()
        .find(|r| r["role"] == role)
        .unwrap_or_else(|| panic!("no {role} in {standing}"))
}

/// Subscribes through `price`; answers the order.
async fn subscribed(app: &TestApp, fake: &Shared, who: &Member, price: Id, event_id: &str) -> Id {
    let (id, session) = checkout(app, who, price).await;
    subscribe(fake, &session);
    event(app, event_id, "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    id
}

async fn refused(app: &TestApp, who: &Member, price: Id, code: &str) {
    let body = json!({ "kind": "roles.price", "id": price });
    app.post("/api/v1/payments/checkout", &who.auth, body)
        .await
        .assert_problem(StatusCode::CONFLICT, code);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_term_starts_now_is_added_or_waits_as_foretold(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;

    let before = standing(&app, &ana).await;
    assert_eq!(before["selling"], true);
    assert_eq!(before["has_orders"], false);
    assert_eq!(before["roles"], json!([]));
    assert_eq!(foretold(&app, &ana, premium).await["buying"], "starts_now");
    let first = buy(&app, &fake, &ana, premium, "evt_1").await;
    let given = term(&app, &ana, first).await;
    assert_eq!(given["waits"], false);
    assert!(near(at(&given["starts_at"]), Utc::now()), "{given}");

    let after = standing(&app, &ana).await;
    assert_eq!(after["has_orders"], true);
    let held = role(&after, "premium");
    assert_eq!(held["title"], "Premium");
    assert_eq!(held["until"], given["ends_at"]);
    assert_eq!(held["renews"], false);
    assert!(held["starts_at"].is_null());

    let again = foretold(&app, &ana, premium).await;
    assert_eq!(again["buying"], "added", "{again}");
    let second = buy(&app, &fake, &ana, premium, "evt_2").await;
    let given = term(&app, &ana, second).await;
    assert!(near(at(&again["starts_at"]), at(&given["starts_at"])));
    let premium_end = at(&given["ends_at"]);

    let other = foretold(&app, &ana, gold).await;
    assert_eq!(other["buying"], "waits", "{other}");
    assert!(near(at(&other["starts_at"]), premium_end));
    let third = buy(&app, &fake, &ana, gold, "evt_3").await;
    let given = term(&app, &ana, third).await;
    assert_eq!(given["waits"], true);
    assert_eq!(given["role"], "gold");
    assert!(near(at(&given["starts_at"]), premium_end));
    let waiting = standing(&app, &ana).await;
    assert!(near(at(&role(&waiting, "gold")["starts_at"]), premium_end));

    // Behind a term that waits, the first role waits too.
    let behind = foretold(&app, &ana, premium).await;
    assert_eq!(behind["buying"], "waits");
    assert!(near(at(&behind["starts_at"]), at(&given["ends_at"])));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_grant_is_added_to_and_one_for_good_refuses(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let forever = price(&app, &boss, "premium", Value::Null).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;

    // An admin's grant until a day: the term is added after it, and
    // another role doesn't wait for it.
    grant(&app, &boss, ana.profile_id, "premium", Some(10)).await;
    let added = foretold(&app, &ana, premium).await;
    assert_eq!(added["buying"], "added");
    assert_eq!(foretold(&app, &ana, gold).await["buying"], "starts_now");
    let order = buy(&app, &fake, &ana, premium, "evt_1").await;
    let given = term(&app, &ana, order).await;
    assert!(near(at(&added["starts_at"]), at(&given["starts_at"])));

    // Bought for good: refused again, and another role replaces it.
    buy(&app, &fake, &ana, forever, "evt_2").await;
    assert_eq!(foretold(&app, &ana, premium).await["buying"], "held");
    refused(&app, &ana, premium, "role_held").await;
    let all = standing(&app, &ana).await;
    assert!(role(&all, "premium")["until"].is_null(), "{all}");
    assert_eq!(foretold(&app, &ana, gold).await["buying"], "replaces");
    let order = buy(&app, &fake, &ana, gold, "evt_3").await;
    assert_eq!(term(&app, &ana, order).await["waits"], false);
    app.sync().await;
    let left = held(&app, ana.profile_id, "premium").await;
    assert_ne!(left, Some(None), "only the grant's days are left");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_immediate_price_replaces_as_foretold(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let now = json!({ "role": "gold", "amount": 1999, "currency": "eur", "period": month(), "immediate": true });
    let gold = price_of(&app, &boss, now).await;
    let ana = app.member("ana").await;

    // With nothing to replace it just starts.
    assert_eq!(foretold(&app, &ana, gold).await["buying"], "starts_now");
    let first = buy(&app, &fake, &ana, premium, "evt_1").await;
    assert_eq!(foretold(&app, &ana, gold).await["buying"], "replaces");
    let second = buy(&app, &fake, &ana, gold, "evt_2").await;
    assert!(!term(&app, &ana, first).await["ended_at"].is_null());
    let given = term(&app, &ana, second).await;
    assert_eq!(given["waits"], false);
    assert!(given["ended_at"].is_null());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_tries_waits_and_renews_as_foretold(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let recurring = |role: &str| {
        json!({ "role": role, "amount": 999, "currency": "eur", "period": month(),
                "recurring": true, "trial_days": 7 })
    };
    let premium = price_of(&app, &boss, recurring("premium")).await;
    let gold = price_of(&app, &boss, recurring("gold")).await;
    let ana = app.member("ana").await;

    let first = foretold(&app, &ana, premium).await;
    assert_eq!(first["buying"], "starts_now");
    assert_eq!(first["trial_days"], 7);
    let tried = subscribed(&app, &fake, &ana, premium, "evt_1").await;
    assert_eq!(term(&app, &ana, tried).await["role"], "premium");
    let all = standing(&app, &ana).await;
    let listed = subscriptions(&app, &ana).await["items"][0].clone();
    assert_eq!(role(&all, "premium")["renews"], true);
    assert_eq!(
        at(&role(&all, "premium")["until"]),
        at(&listed["current_period_end"]),
        "its paid period, without the grace"
    );
    assert_eq!(foretold(&app, &ana, premium).await["buying"], "subscribed");
    refused(&app, &ana, premium, "subscribed").await;

    // Another role's subscription waits for the paid time, with no trial.
    let later = foretold(&app, &ana, gold).await;
    assert_eq!(later["buying"], "waits", "{later}");
    assert_eq!(later["trial_days"], 0);
    let deferred = subscribed(&app, &fake, &ana, gold, "evt_2").await;
    let bought = order(&app, &ana, deferred).await;
    assert!(near(at(&bought["starts_at"]), at(&later["starts_at"])));
    assert!(term(&app, &ana, deferred).await.is_null(), "nothing yet");
    let all = standing(&app, &ana).await;
    let waits = role(&all, "gold");
    assert!(near(at(&waits["starts_at"]), at(&later["starts_at"])));
    assert_eq!(waits["renews"], true);

    // Under two days left can't be waited for, and a trial is had once.
    let bob = app.member("bob").await;
    let once = price(&app, &boss, "gold", json!({ "unit": "day", "count": 1 })).await;
    buy(&app, &fake, &bob, once, "evt_3").await;
    let soon = foretold(&app, &bob, premium).await;
    assert_eq!(soon["buying"], "starts_now", "{soon}");
    let own = foretold(&app, &bob, gold).await;
    assert_eq!(own["trial_days"], 0, "bob holds gold: {own}");
    let (_, session) = checkout(&app, &bob, premium).await;
    let form = fake.lock().unwrap().sessions[&session]["form"].clone();
    assert!(form["subscription_data[trial_end]"].is_null());
    assert_eq!(form["subscription_data[trial_period_days]"], "7");
    assert_eq!(soon["trial_days"], 7);
}

/// The provider moves a subscription's period on when it starts to charge
/// for it, paid or not, and only the time that was paid for is held.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unpaid_period_isnt_shown_as_held(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    event(&app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let paid_until = held(&app, ana.profile_id, "premium")
        .await
        .unwrap()
        .unwrap();

    let next = (Utc::now() + chrono::TimeDelta::days(60)).timestamp();
    fake.lock().unwrap().subscriptions.get_mut(&sub).unwrap()["items"]["data"][0]["current_period_end"] =
        json!(next);
    subscription_event(&app, &fake, "evt_2", &sub, "past_due").await;
    let listed = subscriptions(&app, &ana).await["items"][0].clone();
    assert_eq!(listed["status"], "past_due", "{listed}");
    assert_eq!(at(&listed["current_period_end"]).timestamp(), next);
    let all = standing(&app, &ana).await;
    let premium = role(&all, "premium");
    let until = at(&premium["until"]);
    assert!(near(until, paid_until), "{until} for {paid_until}");
    // The date is when it is lost, unless a try goes through.
    assert_eq!(premium["past_due"], true, "{premium}");

    let invoice = charge(&fake, &sub);
    invoice_paid(&app, &fake, "evt_3", &invoice).await;
    app.kernel.run_pending().await.unwrap();
    let paid = standing(&app, &ana).await;
    let premium = role(&paid, "premium");
    assert_eq!(premium["past_due"], false, "{premium}");
    assert_eq!(premium["renews"], true, "{premium}");
}

/// Held for good besides, or waiting: no failed charge ends those.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failed_charge_says_nothing_of_a_role_it_doesnt_end(pool: PgPool) {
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
    buy(&app, &fake, &ana, gold, "evt_2").await;
    grant(&app, &boss, ana.profile_id, "premium", None).await;
    subscription_event(&app, &fake, "evt_3", &sub, "past_due").await;
    let all = standing(&app, &ana).await;
    let premium = role(&all, "premium");
    assert!(premium["until"].is_null(), "{premium}");
    assert_eq!(premium["past_due"], false, "{premium}");
    assert_eq!(role(&all, "gold")["past_due"], false, "{all}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscription_stopped_before_it_starts_isnt_awaited(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    gold(&app).await;
    let boss = admin(&app).await;
    let month_of = price(&app, &boss, "premium", month()).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let gold = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;
    buy(&app, &fake, &ana, month_of, "evt_1").await;
    subscribed(&app, &fake, &ana, premium, "evt_2").await;
    let waits = |all: &Value| {
        let roles = all["roles"].as_array().unwrap().clone();
        roles
            .iter()
            .filter(|r| r["role"] == "premium" && !r["starts_at"].is_null())
            .count()
    };
    assert_eq!(waits(&standing(&app, &ana).await), 1);

    // Another role bought meanwhile stops it, and it never starts.
    buy(&app, &fake, &ana, gold, "evt_3").await;
    app.sync().await;
    let listed = subscriptions(&app, &ana).await["items"][0].clone();
    assert_eq!(listed["cancel_at_period_end"], true, "{listed}");
    let all = standing(&app, &ana).await;
    assert_eq!(waits(&all), 0, "{all}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_standing_is_the_viewers_own(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let id = buy(&app, &fake, &ana, premium, "evt_1").await;

    let bobs = standing(&app, &bob).await;
    assert_eq!(bobs["has_orders"], false);
    assert_eq!(bobs["roles"], json!([]));
    let path = format!("/api/v1/payments/orders/{id}/term");
    for auth in [&bob.auth, &boss.auth] {
        app.get(&path, auth)
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
    for path in [path.as_str(), "/api/v1/payments/standing"] {
        let guest = app.get(path, &Auth::None).await;
        assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "{path}");
    }

    // A pending order gave nothing.
    let (pending, _) = checkout(&app, &bob, premium).await;
    assert!(term(&app, &bob, pending).await.is_null());

    // The last price switched off: nothing is sold, and ana's orders stay.
    let off = json!({ "active": false });
    app.patch(
        &format!("/api/v1/admin/role-prices/{premium}"),
        &boss.auth,
        off,
    )
    .await;
    let after = standing(&app, &ana).await;
    assert_eq!(after["selling"], false);
    assert_eq!(after["has_orders"], true);
    assert_eq!(after["prices"], json!([]));
    assert_eq!(role(&after, "premium")["renews"], false);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_a_provider_there_is_nothing_to_show(pool: PgPool) {
    let app = app(&pool, None).await;
    let boss = admin(&app).await;
    price(&app, &boss, "premium", month()).await;
    let ana = app.member("ana").await;
    assert_eq!(
        standing(&app, &ana).await,
        json!({ "selling": false, "has_orders": false, "roles": [], "prices": [] })
    );
}

/// How `member` is notified: the kinds of payments among their settings,
/// and among the site's defaults in Studio.
async fn notices(app: &TestApp, member: &Member, boss: &Member) -> (usize, usize) {
    let of = async |path: &str, auth: &Auth| {
        let reply = app.get(path, auth).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let kinds = reply.body.as_array().unwrap().clone();
        assert!(!kinds.is_empty());
        let ours = |k: &&Value| k["kind"].as_str().unwrap().starts_with("payments.");
        kinds.iter().filter(ours).count()
    };
    (
        of("/api/v1/me/notification-settings", &member.auth).await,
        of("/api/v1/admin/notifications/defaults", &boss.auth).await,
    )
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notices_of_payments_are_set_only_where_they_are_taken(pool: PgPool) {
    let (_fake, base) = stripe().await;
    let without = app(&pool, None).await;
    let boss = admin(&without).await;
    let ana = without.member("ana").await;
    assert_eq!(notices(&without, &ana, &boss).await, (0, 0));
    // The same site, once it has a provider.
    let with = app(&pool, Some(&base)).await;
    assert_eq!(notices(&with, &ana, &boss).await, (2, 2));
}

/// Its cron jobs and an account deleted find nothing to do.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_a_provider_nothing_fails_in_the_background(pool: PgPool) {
    let app = app(&pool, None).await;
    let ana = app.member("ana").await;
    run_remind(&app).await;
    run_lapse(&app).await;
    app.confirm(&ana).await;
    let deleted = app.post("/api/v1/me/delete", &ana.auth, json!({})).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    let failed = "SELECT count(*) FROM jobs WHERE last_error IS NOT NULL";
    let failed: i64 = sqlx::query_scalar(failed)
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(failed, 0);
}
