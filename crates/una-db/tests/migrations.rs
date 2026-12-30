//! What `una migrate --status` and the refuse-to-start check read, and how
//! a run connects and waits.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use sqlx::migrate::{Migrate, Migration, MigrationType, Migrator};
use sqlx::{ConnectOptions, PgPool, SqlSafeStr};
use una_db::{Db, DbConfig, MIGRATOR, MigrationState, PLATFORM, compose};

fn embedded() -> usize {
    MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .count()
}

/// The database as `CREATE DATABASE` makes it from an untouched template: CI's
/// template1 holds the migrations (scripts/ci-template.sh).
async fn empty(pool: &PgPool) {
    sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
        .execute(pool)
        .await
        .unwrap();
}

async fn last_version(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn an_empty_database_has_everything_pending(pool: PgPool) {
    empty(&pool).await;
    let db = Db::from_pool(pool.clone());
    let status = db.migration_status(&MIGRATOR).await.unwrap();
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
    assert_eq!(
        db.pending_migrations(&MIGRATOR).await.unwrap().len(),
        embedded()
    );

    let table: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!table, "asking creates nothing");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_migrated_database_is_current(pool: PgPool) {
    let db = Db::from_pool(pool);
    let status = db.migration_status(&MIGRATOR).await.unwrap();
    assert_eq!(status.count(MigrationState::Applied), embedded());
    assert!(status.is_current());
    assert!(status.invalid_indexes.is_empty());
    assert!(
        status
            .migrations
            .iter()
            .all(|m| m.installed_on.is_some() && m.execution_time.is_some() && m.no_tx.is_some())
    );
    assert!(db.pending_migrations(&MIGRATOR).await.unwrap().is_empty());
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
    let status = db.migration_status(&MIGRATOR).await.unwrap();
    let pending: Vec<i64> = status
        .in_state(MigrationState::Pending)
        .map(|m| m.version)
        .collect();
    assert_eq!(pending, [last]);
    assert!(!status.is_current());
    assert_eq!(db.pending_migrations(&MIGRATOR).await.unwrap(), [last]);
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
    let status = db.migration_status(&MIGRATOR).await.unwrap();
    let unknown: Vec<_> = status.in_state(MigrationState::Unknown).collect();
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].version, ahead);
    assert_eq!(unknown[0].description, "from a newer release");
    assert_eq!(unknown[0].no_tx, None);
    assert_eq!(status.migrations.last().unwrap().version, ahead);
    // The previous release against the next one's database: it may serve.
    assert!(status.is_current());
    assert!(db.pending_migrations(&MIGRATOR).await.unwrap().is_empty());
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
    let status = db.migration_status(&MIGRATOR).await.unwrap();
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
    let status = db.migration_status(&MIGRATOR).await.unwrap();
    let failed: Vec<_> = status.in_state(MigrationState::Failed).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].version, last);
    assert_eq!(failed[0].execution_time, None);
    assert!(!status.is_current());
    // A server must not start on a half-applied schema.
    assert_eq!(db.pending_migrations(&MIGRATOR).await.unwrap(), [last]);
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
    let status = Db::from_pool(pool)
        .migration_status(&MIGRATOR)
        .await
        .unwrap();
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
    empty(&pool).await;
    let db = Db::connect(&config(&pool), "una-test").await.unwrap();
    let migrator = migrator("concurrent", &[TABLE, CONCURRENT_INDEX]).await;
    assert!(migrator.iter().any(|m| m.no_tx), "the marker is read");

    db.migrate(&migrator).await.unwrap();
    assert_eq!(index_valid(&pool, "probe_n").await, Some(true));
    assert!(recorded(&pool, 2).await);
    let status = db.migration_status(&migrator).await.unwrap();
    assert!(status.is_current());
    assert!(status.invalid_indexes.is_empty());

    db.migrate(&migrator).await.expect("nothing left to do");
}

#[sqlx::test(migrations = false)]
async fn ddl_behind_a_lock_fails_at_the_lock_timeout(pool: PgPool) {
    empty(&pool).await;
    let mut config = config(&pool);
    config.migrate_lock_timeout_ms = 300;
    let db = Db::connect(&config, "una-test").await.unwrap();
    db.migrate(&migrator("lock-before", &[TABLE]).await)
        .await
        .unwrap();

    let mut holder = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE probe IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *holder)
        .await
        .unwrap();

    let alter = ("2_probe_m.sql", "ALTER TABLE probe ADD COLUMN m int;");
    let migrator = migrator("lock", &[TABLE, alter]).await;
    let error = tokio::time::timeout(Duration::from_secs(10), db.migrate(&migrator))
        .await
        .expect("gives up instead of queueing behind the lock")
        .expect_err("the table is locked");
    let error = format!("{error:#}");
    assert!(error.contains("lock timeout"), "{error}");
    assert!(error.contains("migration 2 waited 300 ms"), "{error}");
    assert!(!recorded(&pool, 2).await);

    holder.rollback().await.unwrap();
    db.migrate(&migrator).await.expect("the lock is free now");
    sqlx::query("SELECT m FROM probe")
        .execute(&pool)
        .await
        .expect("the column is there");
}

#[sqlx::test(migrations = false)]
async fn a_migration_may_outlast_the_statement_timeout(pool: PgPool) {
    empty(&pool).await;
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
    db.migrate(&migrator("slow", &[slow]).await)
        .await
        .expect("a migration takes what it needs");
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert!(recorded(&pool, 1).await);
}

/// A lock timeout there would fail the build and leave an invalid index
/// each time a transaction was open for longer than the timeout.
#[sqlx::test(migrations = false)]
async fn a_concurrent_build_waits_out_an_open_transaction(pool: PgPool) {
    empty(&pool).await;
    let mut config = config(&pool);
    config.migrate_lock_timeout_ms = 200;
    let db = Db::connect(&config, "una-test").await.unwrap();
    db.migrate(&migrator("wait-before", &[TABLE]).await)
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
    db.migrate(&migrator("wait", &[TABLE, CONCURRENT_INDEX]).await)
        .await
        .expect("waits for the writer");
    assert!(started.elapsed() >= Duration::from_millis(800));
    commit.await.unwrap();
    assert_eq!(index_valid(&pool, "probe_n").await, Some(true));
}

#[sqlx::test(migrations = false)]
async fn a_second_run_waits_for_the_first(pool: PgPool) {
    empty(&pool).await;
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
    db.migrate(&migrator("second", &[TABLE]).await)
        .await
        .expect("waits its turn, whatever the lock timeout");
    assert!(started.elapsed() >= Duration::from_millis(800));
    finish.await.unwrap();
    assert!(recorded(&pool, 1).await);
}

#[sqlx::test(migrations = false)]
async fn a_failed_concurrent_build_is_not_taken_for_the_index(pool: PgPool) {
    empty(&pool).await;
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

    let error = db.migrate(&migrator).await.expect_err("rows collide");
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
        .migrate(&migrator)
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
    db.migrate(&migrator).await.expect("builds it now");
    assert_eq!(index_valid(&pool, "probe_n").await, Some(true));
    assert!(recorded(&pool, 2).await);
}

/// What a module's `sqlx::migrate!` would embed, built in place.
fn source(files: &[(i64, &'static str)]) -> Migrator {
    Migrator::with_migrations(
        files
            .iter()
            .map(|(version, sql)| {
                Migration::new(
                    *version,
                    format!("probe {version}").into(),
                    MigrationType::Simple,
                    sql.into_sql_str(),
                    false,
                )
            })
            .collect(),
    )
}

#[test]
fn sources_that_share_a_version_are_refused_with_both_owners() {
    let notes = source(&[(1, "SELECT 1"), (2, "SELECT 2")]);
    let polls = source(&[(2, "SELECT 2"), (3, "SELECT 3")]);
    let error = compose([("notes", &notes), ("polls", &polls)]).expect_err("version 2 is in both");
    let error = format!("{error:#}");
    assert!(
        error.contains("migration 2 is in both `notes` and `polls`"),
        "{error}"
    );
    assert!(!error.contains("migration 1"), "{error}");

    let first = MIGRATOR.iter().next().unwrap().version;
    let taken = source(&[(first, "SELECT 1")]);
    let error = compose([(PLATFORM, &MIGRATOR), ("notes", &taken)])
        .expect_err("the platform has that version");
    let error = format!("{error:#}");
    assert!(
        error.contains(&format!(
            "migration {first} is in both `platform` and `notes`"
        )),
        "{error}"
    );
}

#[test]
fn a_reversible_migration_is_one_owner() {
    let reversible = Migrator::with_migrations(vec![
        Migration::new(
            1,
            "probe".into(),
            MigrationType::ReversibleUp,
            "CREATE TABLE probe (n int)".into_sql_str(),
            false,
        ),
        Migration::new(
            1,
            "probe".into(),
            MigrationType::ReversibleDown,
            "DROP TABLE probe".into_sql_str(),
            false,
        ),
    ]);
    let composed = compose([("notes", &reversible)]).expect("one source, one version");
    assert_eq!(composed.iter().count(), 2);
}

#[test]
fn composed_migrations_run_in_version_order_across_sources() {
    let platform = source(&[(1, "SELECT 1"), (3, "SELECT 3")]);
    let module = source(&[(2, "SELECT 2"), (4, "SELECT 4")]);
    let composed = compose([(PLATFORM, &platform), ("notes", &module)]).unwrap();
    let versions: Vec<i64> = composed.iter().map(|m| m.version).collect();
    assert_eq!(versions, [1, 2, 3, 4]);
}

#[sqlx::test(migrations = false)]
async fn a_composed_migrator_applies_every_source_into_one_table(pool: PgPool) {
    empty(&pool).await;
    let db = Db::connect(&config(&pool), "una-test").await.unwrap();
    let platform = source(&[
        (1, "CREATE TABLE probe (n int)"),
        (3, "INSERT INTO probe VALUES (3)"),
    ]);
    // A module's migration may come between two of the platform's.
    let module = source(&[(2, "CREATE TABLE notes (body text)")]);
    let composed = compose([(PLATFORM, &platform), ("notes", &module)]).unwrap();

    db.migrate(&platform).await.unwrap();
    assert_eq!(db.pending_migrations(&composed).await.unwrap(), [2]);
    let status = db.migration_status(&composed).await.unwrap();
    let pending: Vec<i64> = status
        .in_state(MigrationState::Pending)
        .map(|m| m.version)
        .collect();
    assert_eq!(pending, [2]);
    assert!(!status.is_current());

    db.migrate(&composed).await.expect("applies the module's");
    assert!(db.pending_migrations(&composed).await.unwrap().is_empty());
    assert!(db.migration_status(&composed).await.unwrap().is_current());
    sqlx::query("INSERT INTO notes VALUES ('kept')")
        .execute(&pool)
        .await
        .expect("the module's table is there");
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_tables WHERE tablename LIKE '%sqlx_migrations%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tables, 1, "one bookkeeping table for every source");

    // A binary without the module sees its migration as one it lacks.
    let status = db.migration_status(&platform).await.unwrap();
    let unknown: Vec<i64> = status
        .in_state(MigrationState::Unknown)
        .map(|m| m.version)
        .collect();
    assert_eq!(unknown, [2]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_module_migration_is_pending_on_a_platform_database(pool: PgPool) {
    let module = source(&[(20_261_113_123_000, "CREATE TABLE notes (body text)")]);
    let composed = compose([(PLATFORM, &MIGRATOR), ("notes", &module)]).unwrap();
    let db = Db::from_pool(pool);
    assert!(db.pending_migrations(&MIGRATOR).await.unwrap().is_empty());
    assert_eq!(
        db.pending_migrations(&composed).await.unwrap(),
        [20_261_113_123_000]
    );
    let status = db.migration_status(&composed).await.unwrap();
    assert_eq!(status.count(MigrationState::Applied), embedded());
    assert_eq!(status.count(MigrationState::Pending), 1);
}
