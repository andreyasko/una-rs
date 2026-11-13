//! What `una migrate --status` and the refuse-to-start check read, and how
//! a run connects and waits.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use sqlx::migrate::{Migrate, Migrator};
use sqlx::{ConnectOptions, PgPool};
use una_db::{Db, DbConfig, MIGRATOR, MigrationState};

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

/// A migrator over files written for one test, as `una migrate` would read
/// a release's.
async fn migrator(test: &str, files: &[(&str, &str)]) -> Migrator {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("una-db-{test}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, sql) in files {
        std::fs::write(dir.join(name), sql).unwrap();
    }
    Migrator::new(dir.as_path()).await.unwrap()
}

const TABLE: (&str, &str) = (
    "1_probe.sql",
    "CREATE TABLE probe (n int); INSERT INTO probe VALUES (1), (2);",
);
const CONCURRENT_INDEX: (&str, &str) = (
    "2_probe_n.sql",
    "-- no-transaction\nCREATE INDEX CONCURRENTLY IF NOT EXISTS probe_n ON probe (n);\n",
);

fn config(pool: &PgPool) -> DbConfig {
    DbConfig {
        url: pool.connect_options().to_url_lossy().to_string(),
        min_connections: 0,
        ..DbConfig::default()
    }
}

async fn recorded(pool: &PgPool, version: i64) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT FROM _sqlx_migrations WHERE version = $1)")
        .bind(version)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// None when there is no such index.
async fn index_valid(pool: &PgPool, index: &str) -> Option<bool> {
    sqlx::query_scalar(
        "SELECT i.indisvalid FROM pg_index i JOIN pg_class c ON c.oid = i.indexrelid
         WHERE c.relname = $1",
    )
    .bind(index)
    .fetch_optional(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn a_concurrent_index_build_applies_outside_a_transaction(pool: PgPool) {
    let db = Db::connect(&config(&pool), "una-test").await.unwrap();
    let migrator = migrator("concurrent", &[TABLE, CONCURRENT_INDEX]).await;
    assert!(migrator.iter().any(|m| m.no_tx), "the marker is read");

    db.migrate_with(&migrator).await.unwrap();
    assert_eq!(index_valid(&pool, "probe_n").await, Some(true));
    assert!(recorded(&pool, 2).await);
    let status = db.migration_status().await.unwrap();
    assert!(status.invalid_indexes.is_empty());

    db.migrate_with(&migrator)
        .await
        .expect("nothing left to do");
}

#[sqlx::test(migrations = false)]
async fn ddl_behind_a_lock_fails_at_the_lock_timeout(pool: PgPool) {
    let mut config = config(&pool);
    config.migrate_lock_timeout_ms = 300;
    let db = Db::connect(&config, "una-test").await.unwrap();
    db.migrate_with(&migrator("lock-before", &[TABLE]).await)
        .await
        .unwrap();

    let mut holder = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE probe IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *holder)
        .await
        .unwrap();

    let alter = ("2_probe_m.sql", "ALTER TABLE probe ADD COLUMN m int;");
    let migrator = migrator("lock", &[TABLE, alter]).await;
    let error = tokio::time::timeout(Duration::from_secs(10), db.migrate_with(&migrator))
        .await
        .expect("gives up instead of queueing behind the lock")
        .expect_err("the table is locked");
    let error = format!("{error:#}");
    assert!(error.contains("lock timeout"), "{error}");
    assert!(error.contains("migration 2 waited 300 ms"), "{error}");
    assert!(!recorded(&pool, 2).await);

    holder.rollback().await.unwrap();
    db.migrate_with(&migrator)
        .await
        .expect("the lock is free now");
    sqlx::query("SELECT m FROM probe")
        .execute(&pool)
        .await
        .expect("the column is there");
}

#[sqlx::test(migrations = false)]
async fn a_migration_may_outlast_the_statement_timeout(pool: PgPool) {
    let mut config = config(&pool);
    config.statement_timeout_ms = 200;
    let db = Db::connect(&config, "una-test").await.unwrap();
    for requests in [db.rw(), db.direct()] {
        let error = sqlx::query("SELECT pg_sleep(1)")
            .execute(requests)
            .await
            .expect_err("a request's statement is cut off");
        let code = error.as_database_error().and_then(|e| e.code());
        assert_eq!(code.as_deref(), Some("57014"), "{error}");
    }

    let slow = ("1_slow.sql", "SELECT pg_sleep(1);");
    let started = Instant::now();
    db.migrate_with(&migrator("slow", &[slow]).await)
        .await
        .expect("a migration takes what it needs");
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert!(recorded(&pool, 1).await);
}

/// A lock timeout there would fail the build and leave an invalid index
/// each time a transaction was open for longer than the timeout.
#[sqlx::test(migrations = false)]
async fn a_concurrent_build_waits_out_an_open_transaction(pool: PgPool) {
    let mut config = config(&pool);
    config.migrate_lock_timeout_ms = 200;
    let db = Db::connect(&config, "una-test").await.unwrap();
    db.migrate_with(&migrator("wait-before", &[TABLE]).await)
        .await
        .unwrap();

    let mut writer = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO probe VALUES (3)")
        .execute(&mut *writer)
        .await
        .unwrap();
    let commit = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        writer.commit().await.unwrap();
    });

    let started = Instant::now();
    db.migrate_with(&migrator("wait", &[TABLE, CONCURRENT_INDEX]).await)
        .await
        .expect("waits for the writer");
    assert!(started.elapsed() >= Duration::from_millis(800));
    commit.await.unwrap();
    assert_eq!(index_valid(&pool, "probe_n").await, Some(true));
}

#[sqlx::test(migrations = false)]
async fn a_second_run_waits_for_the_first(pool: PgPool) {
    let mut config = config(&pool);
    config.migrate_lock_timeout_ms = 200;
    let db = Db::connect(&config, "una-test").await.unwrap();

    // What a run in another process holds while it works.
    let mut first = pool.acquire().await.unwrap();
    first.lock().await.unwrap();
    let finish = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        first.unlock().await.unwrap();
    });

    let started = Instant::now();
    db.migrate_with(&migrator("second", &[TABLE]).await)
        .await
        .expect("waits its turn, whatever the lock timeout");
    assert!(started.elapsed() >= Duration::from_millis(800));
    finish.await.unwrap();
    assert!(recorded(&pool, 1).await);
}

#[sqlx::test(migrations = false)]
async fn a_failed_concurrent_build_is_not_taken_for_the_index(pool: PgPool) {
    let db = Db::connect(&config(&pool), "una-test").await.unwrap();
    let unique = (
        "2_probe_n.sql",
        "-- no-transaction\nCREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS probe_n ON probe (n);",
    );
    let colliding = (
        "1_probe.sql",
        "CREATE TABLE probe (n int); INSERT INTO probe VALUES (1), (1);",
    );
    let migrator = migrator("invalid", &[colliding, unique]).await;

    let error = db.migrate_with(&migrator).await.expect_err("rows collide");
    let error = format!("{error:#}");
    assert!(error.contains("una migrate --status"), "{error}");
    assert_eq!(index_valid(&pool, "probe_n").await, Some(false));
    assert!(!recorded(&pool, 2).await);

    // With the cause gone, `IF NOT EXISTS` would find the invalid index
    // and build nothing.
    sqlx::query("DELETE FROM probe")
        .execute(&pool)
        .await
        .unwrap();
    let error = db
        .migrate_with(&migrator)
        .await
        .expect_err("the invalid index is still there");
    let error = format!("{error:#}");
    assert!(
        error.contains("`probe_n` on `public.probe` is invalid"),
        "{error}"
    );
    assert!(error.contains("DROP INDEX CONCURRENTLY"), "{error}");
    assert!(!recorded(&pool, 2).await);

    sqlx::query("DROP INDEX CONCURRENTLY IF EXISTS probe_n")
        .execute(&pool)
        .await
        .unwrap();
    db.migrate_with(&migrator).await.expect("builds it now");
    assert_eq!(index_valid(&pool, "probe_n").await, Some(true));
    assert!(recorded(&pool, 2).await);
}
