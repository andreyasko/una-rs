//! The jobs that drop old view marks and the spam check's old rows.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use sqlx::PgPool;
use una_testkit::TestApp;

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
        ],
    )
    .await
}

/// Runs the job `kind` as its cron entry does (tests deliver it twice),
/// and answers how many times it deleted from `table`.
async fn deletes(app: &TestApp, pool: &PgPool, kind: &str, table: &str) -> i64 {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, $1, 'null')")
        .bind(kind)
        .execute(pool)
        .await
        .unwrap();
    let (ran, statements) = app.statements(|| app.kernel.run_pending()).await;
    ran.unwrap();
    let failed: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE last_error IS NOT NULL")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(failed, 0);
    let delete = format!("DELETE FROM {table} ");
    statements
        .iter()
        .filter(|(sql, _)| sql.starts_with(&delete))
        .map(|(_, calls)| calls)
        .sum()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_view_marks_go_a_batch_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO view_marks (content_id, viewer, day)
         SELECT g, 'account:1', current_date - 2 FROM generate_series(1, 12000) g",
    )
    .execute(&pool)
    .await
    .unwrap();
    // Today's and yesterday's still keep a viewer from counting twice.
    sqlx::query(
        "INSERT INTO view_marks (content_id, viewer, day)
         SELECT 1, 'account:1', current_date - g FROM generate_series(0, 1) g",
    )
    .execute(&pool)
    .await
    .unwrap();
    let deletes = deletes(&app, &pool, "social.prune_view_marks", "view_marks").await;
    assert_eq!(deletes, 4, "three batches, and one that found nothing");
    let kept: Vec<i32> =
        sqlx::query_scalar("SELECT current_date - day FROM view_marks ORDER BY day DESC")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(kept, [0, 1]);
}

/// The marks to keep, which are nearly all of the table on a busy site, are
/// not read to find the few to drop: the key leads with the day.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_marks_to_keep_arent_read_to_find_the_old_ones(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO view_marks (content_id, viewer, day)
         SELECT g, 'account:1', current_date - CASE WHEN g > 100 THEN 0 ELSE 2 END
         FROM generate_series(1, 100000) g",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("ANALYZE view_marks")
        .execute(&pool)
        .await
        .unwrap();
    // What the deletes read is counted from here.
    sqlx::query("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")
        .execute(&pool)
        .await
        .expect("pg_stat_statements must be preloaded (see docker-compose.yml)");
    let deletes = deletes(&app, &pool, "social.prune_view_marks", "view_marks").await;
    assert_eq!(deletes, 2, "one batch, and the repeat that found nothing");
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM view_marks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 99_900);
    let pages: i64 = sqlx::query_scalar(
        "SELECT sum(shared_blks_hit + shared_blks_read)::bigint FROM pg_stat_statements
         WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database())
           AND query LIKE 'DELETE FROM view_marks %'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    // The table alone is over 600 pages; the 100 dropped are looked up one
    // by one.
    assert!(pages < 400, "read {pages} pages");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_spam_checks_old_rows_go_a_batch_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO spam_fingerprints (author_id, hash, content_id, created_at)
         SELECT 1, '\\x01', g, now() - CASE WHEN g > 12000 THEN interval '23 hours' ELSE interval '25 hours' END
         FROM generate_series(1, 12001) g",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO spam_log (id, verdict, rule, created_at)
         SELECT g, 'refused', 'test', now() - CASE WHEN g > 12000 THEN interval '89 days' ELSE interval '91 days' END
         FROM generate_series(1, 12001) g",
    )
    .execute(&pool)
    .await
    .unwrap();
    let log = deletes(&app, &pool, "social.prune_spam_fingerprints", "spam_log").await;
    assert_eq!(log, 4, "three batches, and one that found nothing");
    let kept: Vec<i64> = sqlx::query_scalar(
        "SELECT content_id FROM spam_fingerprints UNION ALL SELECT id FROM spam_log",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(kept, [12_001, 12_001]);
}
