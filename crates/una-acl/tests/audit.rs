//! The audit log is append-only at the database, whoever asks: a row is
//! never changed, and only rows past `audit.retention_days` are removed,
//! by the retention job, in batches, a second run removing nothing
//! (docs/access-model.md, "The audit log").

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sqlx::PgPool;
use una_acl::ElevationSettings;
use una_acl::audit::prune_audit as prune;
use una_acl::elevation::check_reason;
use una_db::Db;

async fn row(pool: &PgPool, id: i64, days_old: i32) {
    sqlx::query(
        "INSERT INTO admin_audit (id, action, target, created_at)
         VALUES ($1, 'test.row', 'x', now() - make_interval(days => $2))",
    )
    .bind(id)
    .bind(days_old)
    .execute(pool)
    .await
    .unwrap();
}

async fn ids(pool: &PgPool) -> Vec<i64> {
    sqlx::query_scalar("SELECT id FROM admin_audit WHERE action = 'test.row' ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

fn refused(result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>) -> String {
    let error = result.expect_err("the database refuses it");
    let db = error.as_database_error().expect("a database error");
    assert_eq!(db.code().as_deref(), Some("42501"), "{db}");
    db.message().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_are_never_changed_and_young_ones_never_removed(pool: PgPool) {
    row(&pool, 1, 1).await;
    row(&pool, 2, 500).await;

    let message = refused(
        sqlx::query("UPDATE admin_audit SET target = 'rewritten' WHERE id = 1")
            .execute(&pool)
            .await,
    );
    assert!(message.contains("append-only"), "{message}");
    // Old rows can't be rewritten either: retention removes, never edits.
    refused(
        sqlx::query("UPDATE admin_audit SET details = '{}' WHERE id = 2")
            .execute(&pool)
            .await,
    );
    refused(
        sqlx::query("DELETE FROM admin_audit WHERE id = 1")
            .execute(&pool)
            .await,
    );
    refused(sqlx::query("DELETE FROM admin_audit").execute(&pool).await);
    refused(sqlx::query("TRUNCATE admin_audit").execute(&pool).await);
    assert_eq!(ids(&pool).await, [1, 2]);

    // A row past the retention may go, which is all retention does.
    sqlx::query("DELETE FROM admin_audit WHERE id = 2")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ids(&pool).await, [1]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retention_removes_old_rows_in_batches_and_twice_is_once(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    sqlx::query(
        "INSERT INTO admin_audit (id, action, target, created_at)
         SELECT g, 'test.row', 'x', now() - interval '401 days' FROM generate_series(1, 2500) g",
    )
    .execute(&pool)
    .await
    .unwrap();
    row(&pool, 10_000, 399).await;
    row(&pool, 10_001, 0).await;

    assert_eq!(prune(&db).await.unwrap(), 2500);
    assert_eq!(ids(&pool).await, [10_000, 10_001]);
    // Delivered again, the job finds nothing more to do.
    assert_eq!(prune(&db).await.unwrap(), 0);
    assert_eq!(ids(&pool).await, [10_000, 10_001]);
}

/// Moves every recorded change of the retention `days` into the past, as
/// if that much time had gone by since.
async fn age_retention_log(pool: &PgPool, days: i32) {
    sqlx::query(
        "UPDATE audit_retention_log SET set_at = set_at - make_interval(days => $1)
         WHERE set_at <> '-infinity'",
    )
    .bind(days)
    .execute(pool)
    .await
    .unwrap();
}

async fn retention(pool: &PgPool) -> i32 {
    sqlx::query_scalar("SELECT audit_retention_days()")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_database_reads_the_retention_setting_within_its_bounds(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let set = |days: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT INTO settings (key, value) VALUES ('audit', jsonb_build_object('retention_days', $1::bigint))
                 ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
            )
            .bind(days)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    assert_eq!(retention(&pool).await, 400);
    row(&pool, 1, 100).await;
    row(&pool, 2, 40).await;

    // Shortened, the retention keeps what the longer one promised until
    // that has had its time: lowering it erases nothing recorded before.
    set(60).await;
    assert_eq!(retention(&pool).await, 400);
    assert_eq!(prune(&db).await.unwrap(), 0);
    refused(
        sqlx::query("DELETE FROM admin_audit WHERE id = 1")
            .execute(&pool)
            .await,
    );
    age_retention_log(&pool, 401).await;
    assert_eq!(retention(&pool).await, 60);
    assert_eq!(prune(&db).await.unwrap(), 1);
    assert_eq!(ids(&pool).await, [2]);

    // Less than 30 days, as only SQL could store it, still keeps 30, once
    // 60 has had its time.
    set(1).await;
    assert_eq!(retention(&pool).await, 60);
    age_retention_log(&pool, 61).await;
    assert_eq!(retention(&pool).await, 30);
    row(&pool, 3, 31).await;
    row(&pool, 4, 29).await;
    assert_eq!(
        prune(&db).await.unwrap(),
        2,
        "rows 2 and 3 are past 30 days"
    );
    assert_eq!(ids(&pool).await, [4]);
    refused(
        sqlx::query("DELETE FROM admin_audit WHERE id = 4")
            .execute(&pool)
            .await,
    );

    // Lengthened, at once; and the log of changes records each once.
    set(1000).await;
    set(1000).await;
    assert_eq!(retention(&pool).await, 1000);
    let changes: Vec<i32> =
        sqlx::query_scalar("SELECT days FROM audit_retention_log ORDER BY set_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(changes, [400, 60, 30, 1000]);
}

/// Retention reads the primary key's range up to the cutoff, not the
/// table: ids are time-ordered, so the cutoff bounds them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retention_reads_only_ids_older_than_the_cutoff(pool: PgPool) {
    let recent = una_core::Id::min_at(chrono::Utc::now().timestamp_millis()).get();
    sqlx::query(
        "INSERT INTO admin_audit (id, action, target)
         SELECT $1 + g, 'test.row', 'x' FROM generate_series(1, 2000) g",
    )
    .bind(recent)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("ANALYZE admin_audit")
        .execute(&pool)
        .await
        .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT id FROM admin_audit
         WHERE id < ((floor(extract(epoch FROM now() - interval '400 days') * 1000)::bigint - 946684800000) << 21)
           AND created_at < now() - interval '400 days'
         ORDER BY id LIMIT 1000",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        plan.iter().any(|l| l.contains("Index Cond: (id <")),
        "{plan:#?}"
    );
    assert_eq!(prune(&Db::from_pool(pool.clone())).await.unwrap(), 0);
}

#[test]
fn reasons_are_written_and_chosen_from_the_site_s_list() {
    let free = ElevationSettings::default();
    assert_eq!(free.minutes, 15);
    let (reason, choice) = check_reason(&free, "  Report 42 names this thread  ", None).unwrap();
    assert_eq!(
        (reason.as_str(), choice),
        ("Report 42 names this thread", None)
    );
    assert!(check_reason(&free, "too short", None).is_err());
    assert!(check_reason(&free, &"x".repeat(501), None).is_err());
    assert!(
        check_reason(&free, "Report 42 names this thread", Some("Legal request")).is_err(),
        "no list, no choice"
    );

    let listed = ElevationSettings {
        reasons: vec!["Legal request".into(), "Abuse report".into()],
        ..ElevationSettings::default()
    };
    assert!(check_reason(&listed, "Report 42 names this thread", None).is_err());
    assert!(check_reason(&listed, "Report 42 names this thread", Some("Curiosity")).is_err());
    let (_, choice) = check_reason(
        &listed,
        "Report 42 names this thread",
        Some(" Abuse report "),
    )
    .unwrap();
    assert_eq!(choice.as_deref(), Some("Abuse report"));
}
