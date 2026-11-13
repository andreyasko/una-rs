//! What `una migrate --status` and the refuse-to-start check read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sqlx::PgPool;
use una_db::{Db, MIGRATOR, MigrationState};

fn embedded() -> usize {
    MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .count()
}

async fn last_version(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn an_empty_database_has_everything_pending(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let status = db.migration_status().await.unwrap();
    assert_eq!(status.migrations.len(), embedded());
    assert_eq!(status.count(MigrationState::Pending), embedded());
    assert!(!status.is_current());
    assert!(status.migrations.iter().all(|m| m.installed_on.is_none()));
    assert!(
        status
            .migrations
            .windows(2)
            .all(|pair| pair[0].version < pair[1].version),
        "in the order a run applies them"
    );
    assert_eq!(db.pending_migrations().await.unwrap().len(), embedded());

    let table: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!table, "asking creates nothing");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_migrated_database_is_current(pool: PgPool) {
    let db = Db::from_pool(pool);
    let status = db.migration_status().await.unwrap();
    assert_eq!(status.count(MigrationState::Applied), embedded());
    assert!(status.is_current());
    assert!(status.invalid_indexes.is_empty());
    assert!(
        status
            .migrations
            .iter()
            .all(|m| m.installed_on.is_some() && m.execution_time.is_some() && m.no_tx.is_some())
    );
    assert!(db.pending_migrations().await.unwrap().is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_migration_without_its_row_is_pending(pool: PgPool) {
    let last = last_version(&pool).await;
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = $1")
        .bind(last)
        .execute(&pool)
        .await
        .unwrap();
    let db = Db::from_pool(pool);
    let status = db.migration_status().await.unwrap();
    let pending: Vec<i64> = status
        .in_state(MigrationState::Pending)
        .map(|m| m.version)
        .collect();
    assert_eq!(pending, [last]);
    assert!(!status.is_current());
    assert_eq!(db.pending_migrations().await.unwrap(), [last]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_version_this_binary_lacks_is_reported_as_ahead(pool: PgPool) {
    let ahead = last_version(&pool).await + 1;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES ($1, 'from a newer release', true, '\\x00', 1000000)",
    )
    .bind(ahead)
    .execute(&pool)
    .await
    .unwrap();
    let db = Db::from_pool(pool);
    let status = db.migration_status().await.unwrap();
    let unknown: Vec<_> = status.in_state(MigrationState::Unknown).collect();
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].version, ahead);
    assert_eq!(unknown[0].description, "from a newer release");
    assert_eq!(unknown[0].no_tx, None);
    assert_eq!(status.migrations.last().unwrap().version, ahead);
    // The previous release against the next one's database: it may serve.
    assert!(status.is_current());
    assert!(db.pending_migrations().await.unwrap().is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_changed_file_is_reported_as_a_mismatch(pool: PgPool) {
    let last = last_version(&pool).await;
    sqlx::query("UPDATE _sqlx_migrations SET checksum = '\\x00' WHERE version = $1")
        .bind(last)
        .execute(&pool)
        .await
        .unwrap();
    let db = Db::from_pool(pool);
    let status = db.migration_status().await.unwrap();
    let changed: Vec<i64> = status
        .in_state(MigrationState::ChecksumMismatch)
        .map(|m| m.version)
        .collect();
    assert_eq!(changed, [last]);
    assert_eq!(status.count(MigrationState::Pending), 0);
    assert!(!status.is_current());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unfinished_run_is_reported_as_failed(pool: PgPool) {
    let last = last_version(&pool).await;
    sqlx::query(
        "UPDATE _sqlx_migrations SET success = false, execution_time = -1 WHERE version = $1",
    )
    .bind(last)
    .execute(&pool)
    .await
    .unwrap();
    let db = Db::from_pool(pool);
    let status = db.migration_status().await.unwrap();
    let failed: Vec<_> = status.in_state(MigrationState::Failed).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].version, last);
    assert_eq!(failed[0].execution_time, None);
    assert!(!status.is_current());
    // A server must not start on a half-applied schema.
    assert_eq!(db.pending_migrations().await.unwrap(), [last]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invalid_index_is_listed(pool: PgPool) {
    sqlx::query("CREATE TABLE status_probe (n int)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO status_probe VALUES (1), (1)")
        .execute(&pool)
        .await
        .unwrap();
    // A concurrent build that fails leaves its index behind, invalid.
    sqlx::query("CREATE UNIQUE INDEX CONCURRENTLY status_probe_n ON status_probe (n)")
        .execute(&pool)
        .await
        .expect_err("the rows collide");
    let status = Db::from_pool(pool).migration_status().await.unwrap();
    let names: Vec<(&str, &str)> = status
        .invalid_indexes
        .iter()
        .map(|i| (i.table.as_str(), i.index.as_str()))
        .collect();
    assert_eq!(names, [("status_probe", "status_probe_n")]);
}
