//! What the buyer is mailed when things come out of order, and in the
//! currencies and names that go wrong.

use super::*;

/// `name` with a subscription to a price like [`monthly`] with `changes`,
/// its checkout settled; answers the member, the order and Stripe's
/// subscription.
async fn subscribed(
    app: &TestApp,
    fake: &Shared,
    boss: &Member,
    name: &str,
    changes: Value,
) -> (Member, Id, String) {
    let mut body = monthly();
    for (key, value) in changes.as_object().unwrap() {
        body[key] = value.clone();
    }
    let price = price_of(app, boss, body).await;
    let member = app.member(name).await;
    let (order, session) = checkout(app, &member, price).await;
    let sub = subscribe(fake, &session);
    event(app, name, "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    (member, order, sub)
}

/// Queues the mail `data` stands for to `name`, as one that waited for a
/// mail server that was down.
async fn queue(app: &TestApp, name: &str, data: Value) {
    let mail = una_mail::SendEmail {
        to: format!("{name}@example.com"),
        locale: "en".into(),
        compose: Some(una_mail::ComposeWith {
            by: "payments".into(),
            data,
        }),
        ..Default::default()
    };
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    mail.queue(&mut conn, app.state().ids()).await.unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_receipt_sent_after_its_refund_promises_nothing(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price_of(&app, &boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(&app, &ana, premium).await;
    let sub = subscribe(&fake, &session);
    let invoice = fake.lock().unwrap().subscriptions[&sub]["latest_invoice"].clone();
    // Stripe's dashboard refunds it before una-rs is told of the checkout:
    // the refund's event settles the order and takes back what it gave.
    let payment = format!("pi_{}", invoice.as_str().unwrap());
    let re = dashboard_refund(&fake, &payment, 999);
    refund_event(&app, &fake, "evt_1", "refund.created", &re).await;
    run_remind(&app).await;

    let mails = payment_mails(&app, "ana").await;
    let count = |of: &str| mails.iter().filter(|m| m.subject.contains(of)).count();
    assert_eq!(mails.len(), 3, "{mails:?}");
    assert_eq!(count("Receipt"), 1, "{mails:?}");
    assert_eq!(count("Refund"), 1, "{mails:?}");
    assert_eq!(count("has ended"), 1, "{mails:?}");
    for mail in &mails {
        assert!(!mail.body.contains("renews"), "{}", mail.body);
        assert!(!mail.body.contains("until"), "{}", mail.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_replaced_while_past_due_isnt_said_to_end_unpaid(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    gold(&app).await;
    let (ana, _, sub) = subscribed(&app, &fake, &boss, "ana", json!({})).await;
    subscription_event(&app, &fake, "evt_1", &sub, "past_due").await;
    let now = json!({
        "role": "gold", "amount": 999, "currency": "eur", "period": month(), "immediate": true,
    });
    let golden = price_of(&app, &boss, now).await;
    buy(&app, &fake, &ana, golden, "evt_2").await;
    let mails = payment_mails(&app, "ana").await;
    let ended = mails.last().unwrap();
    assert!(ended.subject.contains("has ended"), "{mails:?}");
    assert!(!ended.body.contains("couldn't be charged"), "{mails:?}");
}

/// Closed or changed after the mail was queued, not before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mail_that_waited_isnt_sent_to_an_account_closed_since(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let changes = [
        (
            "ana",
            "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
        ),
        (
            "bob",
            "UPDATE accounts SET status = 'deleted' WHERE id = $1",
        ),
    ];
    for (name, change) in changes {
        let (member, order, _) = subscribed(&app, &fake, &boss, name, json!({})).await;
        assert_eq!(payment_mails(&app, name).await.len(), 1);
        queue(&app, name, json!({ "about": "paid", "order": order })).await;
        sql(&app, member.account_id, change).await;
        assert_eq!(payment_mails(&app, name).await.len(), 1, "{name}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reminder_that_waited_past_its_charge_or_its_subscription_isnt_sent(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let year = json!({ "period": { "unit": "year", "count": 1 } });
    for (name, hours, status, sent) in [
        ("ana", 5 * 24, "active", 1),
        ("bob", -1, "active", 0),
        ("cat", 5 * 24, "past_due", 0),
    ] {
        let (member, _, sub) = subscribed(&app, &fake, &boss, name, year.clone()).await;
        ends_in(&app, &fake, &sub, hours, 360).await;
        subscription_event(&app, &fake, name, &sub, status).await;
        let found = subscriptions(&app, &member).await["items"][0].clone();
        let mail = json!({
            "about": "charge_ahead", "subscription": found["id"],
            "charges_at": found["current_period_end"],
        });
        queue(&app, name, mail).await;
        let mails = payment_mails(&app, name).await;
        let ahead = mails.iter().filter(|m| m.subject.contains("renews on"));
        assert_eq!(ahead.count(), sent, "{name}: {mails:?}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_cancelled_trial_is_told_of_once_and_has_nothing_left(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let trial = json!({ "trial_days": 5 });
    let (ana, _, _) = subscribed(&app, &fake, &boss, "ana", trial).await;
    let id = subscriptions(&app, &ana).await["items"][0]["id"].clone();
    let uri = format!(
        "/api/v1/payments/subscriptions/{}/cancel",
        id.as_str().unwrap()
    );
    let reply = app.post(&uri, &ana.auth, json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    run_remind(&app).await;
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    assert!(mails[1].subject.contains("has ended"), "{mails:?}");
    assert!(mails[1].body.contains("You no longer have"), "{mails:?}");
}

/// Stripe counts krónur in hundredths; prices, orders and mails don't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn kronur_are_charged_refunded_and_told_whole(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let krona = json!({ "amount": 500, "currency": "isk" });
    let (_, order, _) = subscribed(&app, &fake, &boss, "ana", krona).await;
    let reply = refund(&app, &boss, order, json!({ "amount": 200 })).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["order"]["refunded_amount"], 200);
    {
        let fake = fake.lock().unwrap();
        assert_eq!(fake.sessions["cs_test_1"]["amount_total"], 50_000);
        assert_eq!(fake.refunds["re_test_1"]["amount"], 20_000);
    }
    let mails = payment_mails(&app, "ana").await;
    assert_eq!(mails.len(), 2, "{mails:?}");
    assert!(plain(&mails[0].body).contains("Paid: 500 ISK"), "{mails:?}");
    let refunded = plain(&mails[1].body);
    assert!(refunded.contains("Refunded: 200 ISK"), "{refunded}");
}

/// Stripe refuses a checkout for an amount in thousandths.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_price_of_three_decimals_ends_in_0(pool: PgPool) {
    let app = app(&pool, None).await;
    let boss = admin(&app).await;
    for (amount, status) in [
        (1_505, StatusCode::UNPROCESSABLE_ENTITY),
        (1_500, StatusCode::CREATED),
    ] {
        let price =
            json!({ "role": "premium", "amount": amount, "currency": "kwd", "period": null });
        let reply = app
            .post("/api/v1/admin/role-prices", &boss.auth, price)
            .await;
        assert_eq!(reply.status, status, "{}", reply.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_name_with_html_is_text_in_a_mail(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    sqlx::query("UPDATE roles SET title = $1 WHERE key = 'premium'")
        .bind("<img src=x> {link} {amount}")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    subscribed(&app, &fake, &boss, "ana", json!({})).await;
    let mails = payment_mails(&app, "ana").await;
    let html = &mails[0].html;
    assert!(!html.contains("<img"), "{html}");
    assert!(html.contains("&lt;img src=x&gt; {link} {amount}"), "{html}");
}

/// Halfway through a short trial, never for one of two days, and before a
/// subscription that waits for paid time to end.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_first_charge_is_reminded_of_by_how_long_it_waits(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let ahead = async |name: &str| {
        let mails = payment_mails(&app, name).await.into_iter();
        let ahead = mails.filter(|m| m.body.contains("To go on, you don't have to do anything"));
        ahead.map(|m| m.subject).collect::<Vec<_>>()
    };
    let (_, _, two) = subscribed(&app, &fake, &boss, "ana", json!({ "trial_days": 2 })).await;
    let (_, _, four) = subscribed(&app, &fake, &boss, "bob", json!({ "trial_days": 4 })).await;
    ends_in(&app, &fake, &two, 12, 1).await;
    ends_in(&app, &fake, &four, 60, 1).await;
    run_remind(&app).await;
    assert!(ahead("ana").await.is_empty(), "two days");
    assert!(ahead("bob").await.is_empty(), "before the half");
    ends_in(&app, &fake, &four, 36, 3).await;
    run_remind(&app).await;
    assert_eq!(ahead("bob").await.len(), 1);

    gold(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let golden = price_of(&app, &boss, {
        let mut body = monthly();
        body["role"] = json!("gold");
        body
    })
    .await;
    let cat = app.member("cat").await;
    buy(&app, &fake, &cat, premium, "evt_1").await;
    let (_, session) = checkout(&app, &cat, golden).await;
    let waits = subscribe(&fake, &session);
    event(&app, "evt_2", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    ends_in(&app, &fake, &waits, 5 * 24, 25).await;
    run_remind(&app).await;
    let told = ahead("cat").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("starts on"), "{told:?}");
}

/// Of a role that waited its turn the buyer had nothing to lose.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn refunding_what_never_started_doesnt_say_it_was_lost(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    gold(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let golden = price(&app, &boss, "gold", month()).await;
    let ana = app.member("ana").await;
    buy(&app, &fake, &ana, premium, "evt_1").await;
    let waiting = buy(&app, &fake, &ana, golden, "evt_2").await;
    refund(&app, &boss, waiting, json!({})).await;
    app.sync().await;
    let mails = payment_mails(&app, "ana").await;
    let told = &mails.last().unwrap().body;
    assert!(told.contains("hadn't started"), "{told}");
    assert!(!told.contains("no longer have"), "{told}");

    // The same role given otherwise is still said to be held.
    let again = buy(&app, &fake, &ana, golden, "evt_3").await;
    grant(&app, &boss, ana.profile_id, "gold", None).await;
    refund(&app, &boss, again, json!({})).await;
    app.sync().await;
    let mails = payment_mails(&app, "ana").await;
    let told = &mails.last().unwrap().body;
    assert!(told.contains("hadn't started"), "{told}");
    assert!(told.contains("You still have Gold"), "{told}");
}

/// The buyer confirmed another address while the mail waited.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mail_that_waited_goes_to_the_address_confirmed_since(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let (ana, _, _) = subscribed(&app, &fake, &boss, "ana", json!({})).await;
    let id = subscriptions(&app, &ana).await["items"][0]["id"].clone();
    let uri = format!(
        "/api/v1/payments/subscriptions/{}/cancel",
        id.as_str().unwrap()
    );
    let reply = app.post(&uri, &ana.auth, json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let moved = "UPDATE accounts SET email = 'moved@example.com' WHERE id = $1";
    sql(&app, ana.account_id, moved).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(payment_mails(&app, "ana").await.len(), 1, "the receipt");
    let mails = payment_mails(&app, "moved").await;
    assert_eq!(mails.len(), 1);
    assert!(mails[0].subject.contains("is cancelled"));
}

/// The hourly reminder may come before their subscription is cancelled.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_buyer_is_reminded_of_nothing(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let trial = json!({ "trial_days": 14 });
    let (ana, _, sub) = subscribed(&app, &fake, &boss, "ana", trial).await;
    ends_in(&app, &fake, &sub, 6 * 24, 8).await;
    let before = payment_mails(&app, "ana").await.len();
    sql(
        &app,
        ana.account_id,
        "UPDATE accounts SET status = 'deleted' WHERE id = $1",
    )
    .await;
    run_remind(&app).await;

    assert_eq!(payment_mails(&app, "ana").await.len(), before);
    let told: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE recipient_id = $1")
            .bind(ana.profile_id.get())
            .fetch_one(app.state().db().rw())
            .await
            .unwrap();
    assert_eq!(told, 0);
}

/// The provider has moved its period on, unpaid, and may still try the
/// charge that failed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_cancelled_while_past_due_isnt_said_to_charge_nothing_more(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let (ana, order, sub) = subscribed(&app, &fake, &boss, "ana", json!({})).await;
    let paid_until = held(&app, ana.profile_id, "premium").await;
    ends_in(&app, &fake, &sub, 60 * 24, 30).await;
    subscription_event(&app, &fake, "evt_1", &sub, "past_due").await;
    let found = subscriptions(&app, &ana).await["items"][0].clone();
    let id = found["id"].as_str().unwrap();
    let uri = format!("/api/v1/payments/subscriptions/{id}/cancel");
    let reply = app.post(&uri, &ana.auth, json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["status"], "past_due", "{}", reply.body);
    app.kernel.run_pending().await.unwrap();

    let mails = payment_mails(&app, "ana").await;
    let told = mails.last().unwrap();
    assert!(told.subject.contains("is cancelled"), "{mails:?}");
    let unpaid: DateTime<Utc> =
        serde_json::from_value(found["current_period_end"].clone()).unwrap();
    assert!(!told.body.contains(&date(unpaid)), "{}", told.body);
    assert!(!told.body.contains("nothing more"), "{}", told.body);
    assert!(told.body.contains("may still be tried"), "{}", told.body);
    let until = date(paid_until.unwrap().unwrap());
    assert!(told.body.contains(&until), "{until}: {}", told.body);

    // Nor does a receipt that waited say it is paid until then.
    queue(&app, "ana", json!({ "about": "paid", "order": order })).await;
    let mails = payment_mails(&app, "ana").await;
    let receipt = mails.last().unwrap();
    assert!(receipt.subject.contains("Receipt"), "{mails:?}");
    assert!(!receipt.body.contains(&date(unpaid)), "{}", receipt.body);
}
