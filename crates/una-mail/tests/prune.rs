//! Old deliveries are forgotten in statements of a bounded size.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sqlx::PgPool;
use una_kernel::Job;
use una_testkit::TestApp;

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_deliveries_go_in_batches(pool: PgPool) {
    let app = TestApp::new(&pool, vec![]).await;
    sqlx::query(
        "INSERT INTO mail_deliveries (key, sent_at)
         SELECT n, now() - interval '8 days' FROM generate_series(1, 5001) n
         UNION ALL SELECT 0, now()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (pruned, statements) = app
        .statements(|| una_mail::PruneDeliveries.run(app.state().clone()))
        .await;
    pruned.unwrap();
    let deletes: Vec<i64> = statements
        .iter()
        .filter(|(sql, _)| sql.starts_with("DELETE FROM mail_deliveries"))
        .map(|(_, calls)| *calls)
        .collect();
    assert_eq!(deletes, [2], "a full batch of 5,000, then the one row left");
    let kept: Vec<i64> = sqlx::query_scalar("SELECT key FROM mail_deliveries")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(kept, [0]);
}
