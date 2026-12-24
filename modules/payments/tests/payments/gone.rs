//! What a buyer who deleted their account or profile leaves in payments:
//! the orders stay, with no name, and nothing they bought is given to them.

use super::*;

async fn delete_account(app: &TestApp, member: &Member) {
    app.confirm(member).await;
    let deleted = app.post("/api/v1/me/delete", &member.auth, json!({})).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
}

/// Studio's view of `order`, from the list and on its own.
async fn studio(app: &TestApp, boss: &Member, order: Id) -> Value {
    let one = format!("/api/v1/admin/payment-orders/{order}");
    let one = app.get(&one, &boss.auth).await.body;
    let list = app.get("/api/v1/admin/payment-orders", &boss.auth).await;
    let listed = list.body["items"].as_array().unwrap().clone();
    let mut listed = listed
        .into_iter()
        .filter(|o| o["order"]["id"] == json!(order));
    assert_eq!(listed.next().unwrap(), one);
    one
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_buyers_orders_stay_with_no_name(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let order = buy(&app, &fake, &ana, premium, "evt_1").await;
    let bobs = buy(&app, &fake, &bob, premium, "evt_2").await;
    assert_eq!(studio(&app, &boss, order).await["buyer_name"], "ana");

    delete_account(&app, &ana).await;
    // Before its name is erased, and after.
    for _ in 0..2 {
        let seen = studio(&app, &boss, order).await;
        assert!(seen["buyer_name"].is_null(), "{seen}");
        assert!(seen["buyer_handle"].is_null(), "{seen}");
        assert_eq!(seen["account_id"], json!(ana.account_id));
        assert_eq!(seen["order"]["profile_id"], json!(ana.profile_id));
        app.kernel.run_pending().await.unwrap();
        app.sync().await;
    }

    // A profile deleted alone, its account left.
    sqlx::query("UPDATE profiles SET status = 'deleted' WHERE id = $1")
        .bind(bob.profile_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    let seen = studio(&app, &boss, bobs).await;
    assert!(seen["buyer_name"].is_null(), "{seen}");
}

/// A role that waited its turn, and one paid for as the account went: a
/// deleted profile's roles are erased, and neither brings one back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nothing_is_given_to_a_deleted_buyer(pool: PgPool) {
    let (fake, base) = stripe().await;
    let app = app(&pool, Some(&base)).await;
    let boss = admin(&app).await;
    gold(&app).await;
    let premium = price(&app, &boss, "premium", month()).await;
    let golden = price(&app, &boss, "gold", month()).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    buy(&app, &fake, &ana, premium, "evt_1").await;
    let waiting = buy(&app, &fake, &ana, golden, "evt_2").await;
    let (late, session) = checkout(&app, &bob, premium).await;
    for buyer in [&ana, &bob] {
        delete_account(&app, buyer).await;
    }
    app.kernel.run_pending().await.unwrap();

    pay(&fake, &session);
    event(&app, "evt_3", "checkout.session.completed", &session, None).await;
    days_pass(&app, ana.profile_id, 40).await;
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'payments.start_term'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    run_lapse(&app).await;
    for buyer in [&ana, &bob] {
        let roles: i64 =
            sqlx::query_scalar("SELECT count(*) FROM profile_roles WHERE profile_id = $1")
                .bind(buyer.profile_id.get())
                .fetch_one(app.state().db().rw())
                .await
                .unwrap();
        assert_eq!(roles, 0);
    }
    assert_eq!(term_of(&app, waiting).await, (true, Some("refused".into())));
    // Staff see what was paid and given to nobody.
    let seen = studio(&app, &boss, late).await;
    assert_eq!(seen["order"]["status"], "paid", "{seen}");
    assert_eq!(seen["failure"], "undelivered", "{seen}");
}
