//! What Stripe said of a subscription can arrive after something newer was
//! recorded: a job's reading is held on its way while the subscription
//! changes, then let go.

use super::*;

/// `ana` subscribed, with the id of the subscription and Stripe's.
async fn subscribed(app: &TestApp, fake: &Shared, boss: &Member) -> (Member, String, String) {
    let price = price_of(app, boss, monthly()).await;
    let ana = app.member("ana").await;
    let (_, session) = checkout(app, &ana, price).await;
    let sub = subscribe(fake, &session);
    event(app, "evt_1", "checkout.session.completed", &session, None).await;
    app.kernel.run_pending().await.unwrap();
    let listed = subscriptions(app, &ana).await;
    let id = listed["items"][0]["id"].as_str().unwrap().to_owned();
    (ana, id, sub)
}

fn hold_next_reading(fake: &Shared) -> Arc<Gate> {
    let gate = Arc::<Gate>::default();
    fake.lock().unwrap().held_reading = Some(gate.clone());
    gate
}

/// Stripe's event about the subscription as it now is.
async fn updated(app: &TestApp, fake: &Shared, event: &str, sub: &str) {
    let object = fake.lock().unwrap().subscriptions[sub].clone();
    object_event(app, event, "customer.subscription.updated", object).await;
}

/// Runs the jobs waiting while `meanwhile` happens between the first
/// reading of a subscription and its arrival.
async fn run_while(app: &TestApp, fake: &Shared, meanwhile: impl Future<Output = ()>) {
    let gate = hold_next_reading(fake);
    let change = async {
        gate.taken.notified().await;
        meanwhile.await;
        gate.let_go.notify_one();
    };
    let (ran, ()) = tokio::join!(app.kernel.run_pending(), change);
    ran.unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reading_older_than_a_cancellation_doesnt_undo_it(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let (ana, id, sub) = subscribed(&app, &fake, &boss).await;
    updated(&app, &fake, "evt_2", &sub).await;
    run_while(&app, &fake, async {
        let uri = format!("/api/v1/payments/subscriptions/{id}/cancel");
        let reply = app.post(&uri, &ana.auth, json!({})).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    })
    .await;
    let found = subscriptions(&app, &ana).await["items"][0].clone();
    assert_eq!(found["cancel_at_period_end"], true, "{found}");
    let mails = payment_mails(&app, "ana").await;
    let subjects: Vec<&str> = mails.iter().map(|m| m.subject.as_str()).collect();
    let told = subjects.iter().filter(|s| s.contains("cancelled"));
    assert_eq!(told.count(), 1, "{subjects:?}");
}

/// A failed charge read before the next try went through.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failed_charge_read_before_a_renewal_isnt_told_after_it(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let (ana, _, sub) = subscribed(&app, &fake, &boss).await;
    fake.lock().unwrap().subscriptions.get_mut(&sub).unwrap()["status"] = json!("past_due");
    updated(&app, &fake, "evt_2", &sub).await;
    run_while(&app, &fake, async {
        // The next try goes through, and is recorded first.
        let invoice = charge(&fake, &sub);
        invoice_paid(&app, &fake, "evt_3", &invoice).await;
        app.kernel.run_pending().await.unwrap();
    })
    .await;
    assert_eq!(notices(&app, &ana, "payments.charge_failed").await.len(), 0);
    let found = subscriptions(&app, &ana).await["items"][0].clone();
    assert_eq!(found["status"], "active", "{found}");
    let end: DateTime<Utc> = serde_json::from_value(found["current_period_end"].clone()).unwrap();
    assert_eq!(end, period_end(&fake, &sub));
}
