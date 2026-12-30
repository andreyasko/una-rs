//! Postgres connectivity: a read/write pool, an optional read-replica pool,
//! a direct pool for what needs a session of its own, and the platform's
//! embedded migrations, which modules outside the tree add theirs to with
//! [`compose`].
//!
//! Migrations are a release step (`una migrate`), never something a request
//! or a booting server does implicitly.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::migrate::{Migrate, MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, Connection, PgConnection, PgExecutor, PgPool};

pub use sqlx;

/// The platform's migrations: every module in this repository's, in one
/// ordered directory. They can't be split by module, since many of them
/// add triggers, indexes and pages to other modules' tables.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Whose migrations [`MIGRATOR`] holds, in errors that name owners.
pub const PLATFORM: &str = "platform";

/// One migrator of every source's migrations, in version order, recorded
/// in the one `_sqlx_migrations` table: a module outside the tree brings
/// its own directory and `una migrate` applies the union. Fails when two
/// sources have a migration of the same version, naming both, since the
/// table would take one for the other.
pub fn compose<'a>(
    sources: impl IntoIterator<Item = (&'a str, &'a Migrator)>,
) -> anyhow::Result<Migrator> {
    let mut owners: BTreeMap<i64, Vec<(usize, &str)>> = BTreeMap::new();
    let mut migrations = Vec::new();
    for (source, (owner, migrator)) in sources.into_iter().enumerate() {
        for migration in migrator.iter() {
            let seen = owners.entry(migration.version).or_default();
            // A reversible migration's up and down share a version.
            if seen.last().is_none_or(|(last, _)| *last != source) {
                seen.push((source, owner));
            }
            migrations.push(migration.clone());
        }
    }
    let clashes: Vec<String> = owners
        .iter()
        .filter(|(_, owners)| owners.len() > 1)
        .map(|(version, owners)| {
            let names: Vec<String> = owners.iter().map(|(_, name)| format!("`{name}`")).collect();
            format!("migration {version} is in both {}", names.join(" and "))
        })
        .collect();
    if !clashes.is_empty() {
        bail!(
            "{}; a module names its migrations with a version no other source uses",
            clashes.join("; ")
        );
    }
    Ok(Migrator::with_migrations(migrations))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DbConfig {
    pub url: String,
    /// Read replica for read-heavy queries; the primary is used when absent.
    pub read_url: Option<String>,
    /// The primary itself, past any pooler, for what needs a session of its
    /// own: `LISTEN`, the cron leader's lock and migrations. `url` is used
    /// when absent; required with `pgbouncer`.
    pub direct_url: Option<String>,
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout_ms: u64,
    /// Server-side cap on any single statement.
    pub statement_timeout_ms: u64,
    /// How long a migration waits for a lock before it fails, so that DDL
    /// never queues behind traffic with every later query queueing behind
    /// it. Not applied to `-- no-transaction` files.
    pub migrate_lock_timeout_ms: u64,
    /// How old an acknowledged write must be before the database is trusted
    /// to still have it after a crash or a failover. A process stamps ids
    /// only inside a reservation older than this.
    pub lost_write_margin_ms: u64,
    /// Behind PgBouncer in transaction mode: no prepared-statement cache and
    /// no session parameters, which that mode can't carry.
    pub pgbouncer: bool,
    /// Settings every connection starts with, such as `una.realtime`
    /// (set by the server, not configured). Ignored behind PgBouncer.
    #[serde(skip)]
    pub session: BTreeMap<String, String>,
}

impl Default for DbConfig {
    fn default() -> Self {
        Self {
            url: "postgres://una:una@localhost:55432/una".into(),
            read_url: None,
            direct_url: None,
            max_connections: 20,
            min_connections: 2,
            acquire_timeout_ms: 3_000,
            statement_timeout_ms: 15_000,
            migrate_lock_timeout_ms: 5_000,
            lost_write_margin_ms: 1_000,
            pgbouncer: false,
            session: BTreeMap::new(),
        }
    }
}

impl DbConfig {
    /// The direct URL when one is set. An empty value counts as unset, so a
    /// deployment can pass the variable through whether or not it has one.
    pub fn direct_url(&self) -> Option<&str> {
        self.direct_url.as_deref().filter(|url| !url.is_empty())
    }
}

/// Connections open at once on the direct pool outside listeners: the cron
/// leader's session, one for the next holder or a read of migration status,
/// and one so that renewing the node id's reservation never waits for them.
const DIRECT_CONNECTIONS: u32 = 3;

/// Postgres's `lock_not_available`: a wait ended by `lock_timeout`.
const LOCK_NOT_AVAILABLE: &str = "55P03";

#[derive(Debug, Clone)]
pub struct Db {
    rw: PgPool,
    ro: PgPool,
    direct: PgPool,
    /// Connections to where `rw` connects, which requests never take: one
    /// for the node id's read-back and one for readiness, so neither waits
    /// for the other.
    aside: PgPool,
    /// How a migration run connects: as the direct pool does, without the
    /// cap on a statement.
    migrate: PgConnectOptions,
    migrate_lock_timeout: Duration,
    /// Whether `ro` and `direct` are pools of their own rather than `rw`
    /// again, so each pool is reported once.
    replica: bool,
    own_direct: bool,
}

/// How full a pool is, for the gauges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolUse {
    /// `rw`, `ro` or `direct`.
    pub pool: &'static str,
    pub max: u32,
    pub idle: u32,
    pub in_use: u32,
}

impl PoolUse {
    fn of(pool: &'static str, from: &PgPool) -> Self {
        let idle = u32::try_from(from.num_idle()).unwrap_or(u32::MAX);
        Self {
            pool,
            max: from.options().get_max_connections(),
            idle,
            // The two are read one after the other, so they may disagree.
            in_use: from.size().saturating_sub(idle),
        }
    }
}

impl Db {
    pub async fn connect(config: &DbConfig, application_name: &str) -> anyhow::Result<Self> {
        let rw = pool(config, &config.url, application_name)
            .await
            .context("connecting to the primary database")?;
        let ro = match &config.read_url {
            Some(url) => pool(config, url, application_name)
                .await
                .context("connecting to the read replica")?,
            None => rw.clone(),
        };
        let direct = PgPoolOptions::new()
            .max_connections(DIRECT_CONNECTIONS)
            .min_connections(0)
            .acquire_timeout(Duration::from_millis(config.acquire_timeout_ms))
            .connect_lazy_with(direct_options(config, application_name)?);
        let aside = PgPoolOptions::new()
            .max_connections(2)
            .min_connections(0)
            .acquire_timeout(Duration::from_millis(config.acquire_timeout_ms))
            .connect_lazy_with((*rw.connect_options()).clone());
        let db = Self {
            rw,
            aside,
            ro,
            migrate: migrate_options(direct_options(config, application_name)?),
            migrate_lock_timeout: Duration::from_millis(config.migrate_lock_timeout_ms),
            direct,
            replica: config.read_url.is_some(),
            own_direct: true,
        };
        if config.direct_url().is_some() {
            db.check_direct().await?;
        }
        Ok(db)
    }

    /// A direct URL that names a replica would only fail later, at the cron
    /// leader's first insert or a migration, and one that names another
    /// database would never fail: migrations, the pending-migrations check,
    /// cron and listeners would all work on a database requests don't use.
    /// Say so at startup instead.
    async fn check_direct(&self) -> anyhow::Result<()> {
        let direct = identity(&self.direct)
            .await
            .context("connecting to database.direct_url")?;
        if direct.replica {
            bail!("database.direct_url must name the primary, but it answers as a replica");
        }
        let shared = identity(&self.rw)
            .await
            .context("identifying the primary database")?;
        if (direct.started, direct.oid) != (shared.started, shared.oid) {
            bail!(
                "database.direct_url must name the database that database.url does, \
                 but it reaches `{}` on another server or another database (database.url reaches `{}`)",
                direct.name,
                shared.name
            );
        }
        Ok(())
    }

    /// Uses one pool for reads and writes; for tests and tools.
    pub fn from_pool(pool: PgPool) -> Self {
        Self::from_pools(pool.clone(), pool)
    }

    /// As [`from_pool`](Self::from_pool), with sessions and migrations going
    /// to `direct`: for tests of what happens when the two disagree.
    pub fn from_pools(rw: PgPool, direct: PgPool) -> Self {
        Self {
            ro: rw.clone(),
            aside: rw.clone(),
            rw,
            migrate: migrate_options((*direct.connect_options()).clone()),
            migrate_lock_timeout: Duration::from_millis(
                DbConfig::default().migrate_lock_timeout_ms,
            ),
            direct,
            replica: false,
            own_direct: false,
        }
    }

    /// The same, with reads through [`ro`](Self::ro) going to `ro`: for
    /// tests of what a reader sees while a replica is behind the primary.
    pub fn with_read_pool(mut self, ro: PgPool) -> Self {
        self.ro = ro;
        self.replica = true;
        self
    }

    /// Each pool this process holds and how much of it is taken.
    pub fn pool_use(&self) -> Vec<PoolUse> {
        let mut pools = vec![PoolUse::of("rw", &self.rw)];
        if self.replica {
            pools.push(PoolUse::of("ro", &self.ro));
        }
        if self.own_direct {
            pools.push(PoolUse::of("direct", &self.direct));
        }
        pools
    }

    /// The primary. Use for writes and for reads that must see them.
    pub fn rw(&self) -> &PgPool {
        &self.rw
    }

    /// The replica when configured, else the primary. May lag behind writes.
    pub fn ro(&self) -> &PgPool {
        &self.ro
    }

    /// The same database with reads through [`ro`](Self::ro) going to the
    /// primary: for requests that write and for jobs, which have to check
    /// and build on what the primary has and answer with what they
    /// committed, and can't wait for a replica to replay it. The pools are
    /// shared, not opened again.
    pub fn reading_primary(&self) -> Self {
        Self {
            ro: self.rw.clone(),
            replica: false,
            ..self.clone()
        }
    }

    /// The primary past any pooler, a couple of connections for whoever
    /// holds a session: a session advisory lock, or anything else a pooler
    /// in transaction mode can't carry. Not for requests.
    pub fn direct(&self) -> &PgPool {
        &self.direct
    }

    /// The database requests write to, over a connection they never
    /// queue for: for the checks that must see what they see and can't
    /// wait behind them. Through the pooler, when there is one.
    pub fn aside(&self) -> &PgPool {
        &self.aside
    }

    /// How to open a session of a tool's own to where the direct pool
    /// connects, without the cap on a statement: for long statements and
    /// the session state they rely on, which a pooler in transaction mode
    /// would not keep (`una seed`).
    pub fn long_session_options(&self) -> PgConnectOptions {
        self.migrate.clone()
    }

    /// Applies `migrator`'s pending migrations over a connection of the
    /// run's own, to where the direct pool connects: the migrator holds a
    /// session advisory lock, and an index build outlasts what a request's
    /// statement may take. A server's migrator is the platform's composed
    /// with its modules' (`una_kernel::Registry::migrator`).
    pub async fn migrate(&self, migrator: &Migrator) -> anyhow::Result<()> {
        let mut conn = self
            .migrate
            .connect()
            .await
            .context("connecting to apply migrations")?;
        let result = self.apply(migrator, &mut conn).await;
        // The end of the session releases the lock a failed run still holds.
        conn.close().await.ok();
        result
    }

    async fn apply(&self, migrator: &Migrator, conn: &mut PgConnection) -> anyhow::Result<()> {
        // Taken before any lock timeout is set: a run that finds another
        // one working waits for it and then has nothing left to do. The
        // migrator takes the same lock again for each call below, which a
        // session may.
        conn.lock()
            .await
            .context("locking the database to migrate")?;

        let applied = applied_versions(conn).await?;
        let pending: Vec<_> = migrator
            .iter()
            .filter(|m| !m.migration_type.is_down_migration() && !applied.contains(&m.version))
            .collect();
        if pending.is_empty() {
            // Still checks what was applied against what this binary has.
            return migrator
                .run_direct(None, conn, false)
                .await
                .context("applying migrations");
        }

        for group in pending.chunk_by(|a, b| a.no_tx == b.no_tx) {
            let (no_tx, target) = (group[0].no_tx, group[group.len() - 1].version);
            if no_tx {
                // `CREATE INDEX CONCURRENTLY IF NOT EXISTS` takes what a
                // failed build left behind for the index and would be
                // recorded as applied with nothing answering queries.
                let invalid = invalid_indexes(&mut *conn).await?;
                if let Some(index) = invalid.first() {
                    bail!(
                        "index `{}` on `{}.{}` is invalid, as a failed concurrent build leaves one \
                         ({} in all; `una migrate --status` lists them). Drop it with \
                         `DROP INDEX CONCURRENTLY IF EXISTS`, then run `una migrate` again",
                        index.index,
                        index.schema,
                        index.table,
                        invalid.len()
                    );
                }
            }
            // A concurrent build takes no lock that stops traffic, and it
            // waits out every transaction that was open when it began: a
            // timeout there only fails the build and leaves an invalid
            // index. Elsewhere a waiting `ALTER TABLE` stops every query
            // that comes after it, so it gives up instead.
            let lock_timeout = if no_tx {
                Duration::ZERO
            } else {
                self.migrate_lock_timeout
            };
            sqlx::query_scalar!(
                "SELECT set_config('lock_timeout', $1, false)",
                lock_timeout.as_millis().to_string()
            )
            .fetch_one(&mut *conn)
            .await
            .context("setting the lock timeout")?;
            migrator
                .run_direct(Some(target), conn, false)
                .await
                .map_err(|error| migrate_error(error, no_tx, lock_timeout))?;
        }
        Ok(())
    }

    /// What `una migrate` would have to do with `migrator`, and what it
    /// has done. Reads only: a database that was never migrated gets no
    /// bookkeeping table from asking. Runs on the direct pool, where
    /// migrations run.
    pub async fn migration_status(&self, migrator: &Migrator) -> anyhow::Result<MigrationStatus> {
        let migrations = self.migrations(migrator).await?;
        let invalid_indexes = invalid_indexes(&self.direct).await?;
        Ok(MigrationStatus {
            migrations,
            invalid_indexes,
        })
    }

    /// Versions of `migrator`'s migrations the database doesn't have
    /// applied: those never run and those whose run failed.
    pub async fn pending_migrations(&self, migrator: &Migrator) -> anyhow::Result<Vec<i64>> {
        Ok(self
            .migrations(migrator)
            .await?
            .into_iter()
            .filter(|m| matches!(m.state, MigrationState::Pending | MigrationState::Failed))
            .map(|m| m.version)
            .collect())
    }

    async fn migrations(&self, migrator: &Migrator) -> anyhow::Result<Vec<MigrationInfo>> {
        let table_exists = sqlx::query_scalar!(
            r#"SELECT to_regclass('_sqlx_migrations') IS NOT NULL AS "exists!""#
        )
        .fetch_one(&self.direct)
        .await?;
        let rows = if table_exists {
            sqlx::query_as!(
                AppliedRow,
                "SELECT version, description, installed_on, success, checksum, execution_time
                 FROM _sqlx_migrations",
            )
            .fetch_all(&self.direct)
            .await
            .context("reading applied migrations")?
        } else {
            Vec::new()
        };
        let mut applied: BTreeMap<i64, AppliedRow> =
            rows.into_iter().map(|row| (row.version, row)).collect();

        let mut out: Vec<MigrationInfo> = migrator
            .iter()
            .filter(|m| !m.migration_type.is_down_migration())
            .map(|m| {
                let row = applied.remove(&m.version);
                let state = match &row {
                    None => MigrationState::Pending,
                    Some(row) if !row.success => MigrationState::Failed,
                    Some(row) if row.checksum != *m.checksum => MigrationState::ChecksumMismatch,
                    Some(_) => MigrationState::Applied,
                };
                MigrationInfo {
                    version: m.version,
                    description: m.description.to_string(),
                    state,
                    no_tx: Some(m.no_tx),
                    installed_on: row.as_ref().map(|row| row.installed_on),
                    execution_time: row.as_ref().and_then(AppliedRow::took),
                }
            })
            .collect();
        // What is left was applied by a binary that had migrations this one
        // lacks: a newer release, or another branch.
        out.extend(applied.into_values().map(|row| MigrationInfo {
            version: row.version,
            state: if row.success {
                MigrationState::Unknown
            } else {
                MigrationState::Failed
            },
            no_tx: None,
            installed_on: Some(row.installed_on),
            execution_time: row.took(),
            description: row.description,
        }));
        out.sort_by_key(|m| m.version);
        Ok(out)
    }

    /// A pool of one connection to the primary for a `LISTEN`er, apart
    /// from the shared pools: a listener holds its connection for good, so
    /// taking it from the shared pool would leave requests one short. It
    /// connects as the direct pool does, since a pooler in transaction mode
    /// delivers no notifications.
    pub fn listener_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(1)
            .connect_lazy_with((*self.direct.connect_options()).clone())
    }

    /// Estimated row counts and on-disk sizes for existing tables in the
    /// current schema, read from `pg_class` and `pg_stat_user_tables` without
    /// scanning the tables.
    pub async fn table_stats(&self, tables: &[String]) -> Result<Vec<TableStats>, sqlx::Error> {
        if tables.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query_as!(
            TableStats,
            r#"SELECT c.relname::text AS "table!",
                      GREATEST(
                          COALESCE(s.n_live_tup, 0),
                          CASE WHEN c.reltuples >= 0 THEN c.reltuples::bigint ELSE 0 END
                      )::bigint AS "estimated_rows!",
                      COALESCE(pg_total_relation_size(c.oid), 0)::bigint AS "total_bytes!"
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
               LEFT JOIN pg_stat_user_tables s ON s.relid = c.oid
               WHERE n.nspname = current_schema()
                 AND c.relkind IN ('r', 'p')
                 AND c.relname = ANY($1)
               ORDER BY c.relname"#,
            tables,
        )
        .fetch_all(&self.direct)
        .await
    }

    /// Live-database preflight checks for pending migrations that can fail or
    /// require manual operator follow-up (see `docs/upgrade.md`).
    pub async fn upgrade_preflight_steps(
        &self,
        pending: &[i64],
    ) -> Result<Vec<String>, sqlx::Error> {
        let mut steps = Vec::new();
        if pending.contains(&20261121000320) && self.table_exists("roles").await? {
            let taken = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM roles WHERE key = 'account') AS "taken!""#
            )
            .fetch_one(&self.direct)
            .await?;
            if taken {
                steps.push(
                    "Migration 20261121000320 adds the standing role `account`, which already exists as a custom role; rename that role before migrating."
                        .into(),
                );
            }
            if self.table_exists("import_ids").await? {
                let imported = sqlx::query_scalar!(
                    r#"SELECT EXISTS (SELECT 1 FROM import_ids LIMIT 1) AS "imported!""#
                )
                .fetch_one(&self.direct)
                .await?;
                if imported {
                    steps.push(
                        "This is an imported site crossing 20261121000320 (member roles per profile): run `una import --full` once after upgrading so each profile holds only the roles UNA assigns to it."
                            .into(),
                    );
                }
            }
        }
        if pending.contains(&20261121000375) {
            steps.push(
                "Migration 20261121000375 splits `content.view_any` and clears default grants on sensitive permissions (`messages.moderate`, `fields.view_hidden`, `content.view_picks`, `content.view_private`, `identity.accounts.view_email`, `identity.profiles.view_restricted`); grant them on purpose after upgrading."
                    .into(),
            );
        }
        if pending.contains(&20261122000412) && self.table_exists("external_identities").await? {
            let dupes = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM (
                       SELECT 1 FROM external_identities
                       GROUP BY account_id, provider
                       HAVING count(*) > 1
                   ) d"#
            )
            .fetch_one(&self.direct)
            .await?;
            if dupes > 0 {
                steps.push(format!(
                    "Migration 20261122000412 builds a unique index on `external_identities (account_id, provider)`, but {dupes} account/provider pair(s) have duplicate links; deduplicate them first (docs/upgrade.md, \"From 0.6: one link to a sign-in provider\")."
                ));
            }
        }
        Ok(steps)
    }

    async fn table_exists(&self, table: &str) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar!(r#"SELECT to_regclass($1) IS NOT NULL AS "exists!""#, table)
            .fetch_one(&self.direct)
            .await
    }

    /// Whether the database requests write to answers. Asked aside from
    /// them: a pool with every connection taken means a busy process, and
    /// readiness that queued behind requests would take it out of rotation
    /// for being busy.
    pub async fn ping(&self) -> Result<(), sqlx::Error> {
        sqlx::query("SELECT 1")
            .execute(&self.aside)
            .await
            .map(|_| ())
    }
}

/// Where one migration stands between this binary and the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationState {
    Applied,
    /// In this binary, not in the database.
    Pending,
    /// In the database, not in this binary: the database is ahead of it.
    Unknown,
    /// Applied from a file that has since changed.
    ChecksumMismatch,
    /// Recorded as started and never finished.
    Failed,
}

impl fmt::Display for MigrationState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Applied => "applied",
            Self::Pending => "pending",
            Self::Unknown => "not in this binary",
            Self::ChecksumMismatch => "checksum mismatch",
            Self::Failed => "failed",
        })
    }
}

#[derive(Debug, Clone)]
pub struct MigrationInfo {
    pub version: i64,
    pub description: String,
    pub state: MigrationState,
    /// Whether the file runs outside a transaction (`-- no-transaction`);
    /// unknown for a migration this binary doesn't have.
    pub no_tx: Option<bool>,
    pub installed_on: Option<DateTime<Utc>>,
    pub execution_time: Option<Duration>,
}

/// Estimated size of an existing table in Postgres (`Db::table_stats`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableStats {
    pub table: String,
    pub estimated_rows: i64,
    pub total_bytes: i64,
}

/// An index a failed `CREATE INDEX CONCURRENTLY` left behind, or one still
/// being built: it takes writes and answers no queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidIndex {
    pub schema: String,
    pub table: String,
    pub index: String,
}

#[derive(Debug, Clone)]
pub struct MigrationStatus {
    /// Every migration either side knows, by version.
    pub migrations: Vec<MigrationInfo>,
    pub invalid_indexes: Vec<InvalidIndex>,
}

impl MigrationStatus {
    pub fn in_state(&self, state: MigrationState) -> impl Iterator<Item = &MigrationInfo> {
        self.migrations.iter().filter(move |m| m.state == state)
    }

    pub fn count(&self, state: MigrationState) -> usize {
        self.in_state(state).count()
    }

    /// Nothing to apply and nothing wrong with what was applied. A database
    /// ahead of the binary is current: that is what a rollback looks like.
    pub fn is_current(&self) -> bool {
        self.migrations
            .iter()
            .all(|m| matches!(m.state, MigrationState::Applied | MigrationState::Unknown))
    }
}

struct AppliedRow {
    version: i64,
    description: String,
    installed_on: DateTime<Utc>,
    success: bool,
    checksum: Vec<u8>,
    execution_time: i64,
}

impl AppliedRow {
    /// Nanoseconds in the table; negative while a run hasn't recorded one.
    fn took(&self) -> Option<Duration> {
        u64::try_from(self.execution_time)
            .ok()
            .map(Duration::from_nanos)
    }
}

/// Which database a pool reaches. A server's start time tells it from every
/// other server, a restored copy of itself included, and the oid tells its
/// databases apart whatever name a pooler gives them.
struct Identity {
    started: DateTime<Utc>,
    oid: sqlx::postgres::types::Oid,
    name: String,
    replica: bool,
}

async fn identity(pool: &PgPool) -> Result<Identity, sqlx::Error> {
    sqlx::query_as!(
        Identity,
        r#"SELECT pg_postmaster_start_time() AS "started!", oid, datname::text AS "name!",
                  pg_is_in_recovery() AS "replica!"
           FROM pg_database
           WHERE datname = current_database()"#
    )
    .fetch_one(pool)
    .await
}

async fn invalid_indexes(db: impl PgExecutor<'_>) -> anyhow::Result<Vec<InvalidIndex>> {
    sqlx::query_as!(
        InvalidIndex,
        r#"SELECT n.nspname::text AS "schema!", t.relname::text AS "table!",
                  c.relname::text AS "index!"
           FROM pg_index i
           JOIN pg_class c ON c.oid = i.indexrelid
           JOIN pg_class t ON t.oid = i.indrelid
           JOIN pg_namespace n ON n.oid = c.relnamespace
           WHERE NOT i.indisvalid
           ORDER BY 1, 2, 3"#,
    )
    .fetch_all(db)
    .await
    .context("reading invalid indexes")
}

/// Versions with a row in the bookkeeping table, finished or not; none in
/// a database that was never migrated.
async fn applied_versions(conn: &mut PgConnection) -> anyhow::Result<HashSet<i64>> {
    let table_exists =
        sqlx::query_scalar!(r#"SELECT to_regclass('_sqlx_migrations') IS NOT NULL AS "exists!""#)
            .fetch_one(&mut *conn)
            .await?;
    if !table_exists {
        return Ok(HashSet::new());
    }
    let versions = sqlx::query_scalar!("SELECT version FROM _sqlx_migrations")
        .fetch_all(conn)
        .await
        .context("reading applied migrations")?;
    Ok(versions.into_iter().collect())
}

fn migrate_error(error: MigrateError, no_tx: bool, lock_timeout: Duration) -> anyhow::Error {
    let hint = match &error {
        MigrateError::ExecuteMigration(cause, version) => {
            let timed_out = cause
                .as_database_error()
                .is_some_and(|e| e.code().as_deref() == Some(LOCK_NOT_AVAILABLE));
            if no_tx {
                Some(format!(
                    "migration {version} runs outside a transaction, so what it did before \
                     failing stays: `una migrate --status` lists an invalid index it left"
                ))
            } else if timed_out {
                Some(format!(
                    "migration {version} waited {} ms (database.migrate_lock_timeout_ms) for a \
                     lock that another session holds and was rolled back; run `una migrate` again",
                    lock_timeout.as_millis()
                ))
            } else {
                None
            }
        }
        _ => None,
    };
    let error = anyhow::Error::new(error);
    match hint {
        Some(hint) => error.context(hint),
        None => error,
    }
    .context("applying migrations")
}

/// A statement of a migration may take as long as it needs; the lock
/// timeout is set as the run goes, by the kind of each file.
fn migrate_options(direct: PgConnectOptions) -> PgConnectOptions {
    direct.options([("statement_timeout", "0")])
}

fn session_options(config: &DbConfig, options: PgConnectOptions) -> PgConnectOptions {
    options
        .options([("statement_timeout", config.statement_timeout_ms.to_string())])
        // Compiling a feed's query takes longer than any plan of it runs.
        .options([("jit", "off")])
        .options(config.session.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}

/// How the direct pool and listeners connect: to `direct_url`, else `url`,
/// as a plain session whatever `pgbouncer` says of the shared pools.
fn direct_options(config: &DbConfig, application_name: &str) -> anyhow::Result<PgConnectOptions> {
    let url = config.direct_url().unwrap_or(&config.url);
    let options = PgConnectOptions::from_str(url)
        .context("parsing the direct database URL")?
        .application_name(application_name);
    Ok(session_options(config, options))
}

async fn pool(config: &DbConfig, url: &str, application_name: &str) -> anyhow::Result<PgPool> {
    let mut options = PgConnectOptions::from_str(url)?.application_name(application_name);
    if config.pgbouncer {
        options = options.statement_cache_capacity(0);
    } else {
        options = session_options(config, options);
    }
    let pool = PgPoolOptions::new()
        .max_connections(config.max_connections)
        .min_connections(config.min_connections)
        .acquire_timeout(Duration::from_millis(config.acquire_timeout_ms))
        .connect_with(options)
        .await?;
    tracing::debug!(application_name, "database pool ready");
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use sqlx::ConnectOptions;

    use super::*;

    fn config(pool: &PgPool) -> DbConfig {
        DbConfig {
            url: pool.connect_options().to_url_lossy().to_string(),
            min_connections: 0,
            ..DbConfig::default()
        }
    }

    /// The same server under another name, so the two URLs can be told apart.
    fn other_host(url: &str) -> (String, &'static str) {
        if url.contains("@localhost") {
            (url.replacen("@localhost", "@127.0.0.1", 1), "127.0.0.1")
        } else {
            (url.replacen("@127.0.0.1", "@localhost", 1), "localhost")
        }
    }

    #[sqlx::test]
    async fn sessions_go_to_the_direct_url(pool: PgPool) {
        let mut config = config(&pool);
        let (direct_url, direct_host) = other_host(&config.url);
        assert_ne!(direct_url, config.url, "the test database is local");
        config.direct_url = Some(direct_url);
        // What a pooler would need; the direct connections stay plain sessions.
        config.pgbouncer = true;
        config
            .session
            .insert("una.realtime".into(), "outbox".into());

        let db = Db::connect(&config, "una-test").await.expect("connects");
        assert_ne!(db.rw().connect_options().get_host(), direct_host);
        assert_eq!(db.direct().connect_options().get_host(), direct_host);
        assert_eq!(db.listener_pool().connect_options().get_host(), direct_host);

        let shared: Option<String> =
            sqlx::query_scalar("SELECT current_setting('una.realtime', true)")
                .fetch_one(db.rw())
                .await
                .expect("reads the setting");
        assert_eq!(shared, None, "no session parameters through a pooler");
        for pool in [db.direct().clone(), db.listener_pool()] {
            let direct: String = sqlx::query_scalar("SELECT current_setting('una.realtime')")
                .fetch_one(&pool)
                .await
                .expect("reads the setting");
            assert_eq!(direct, "outbox");
            let jit: String = sqlx::query_scalar("SHOW jit")
                .fetch_one(&pool)
                .await
                .expect("reads the setting");
            assert_eq!(jit, "off");
        }

        db.migrate(&MIGRATOR)
            .await
            .expect("migrates over the direct pool");
        assert!(
            db.pending_migrations(&MIGRATOR)
                .await
                .expect("reads")
                .is_empty()
        );
    }

    /// With the shared pool's only connection taken, anything that asked it
    /// for one would time out.
    #[sqlx::test(migrations = false)]
    async fn migrations_never_take_a_shared_connection(pool: PgPool) {
        // CI's template1 holds the migrations (scripts/ci-template.sh).
        sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
            .execute(&pool)
            .await
            .expect("empties the database");
        let mut config = config(&pool);
        config.max_connections = 1;
        config.acquire_timeout_ms = 500;
        let db = Db::connect(&config, "una-test").await.expect("connects");
        let held = db.rw().acquire().await.expect("the only shared connection");

        assert!(
            !db.pending_migrations(&MIGRATOR)
                .await
                .expect("reads")
                .is_empty()
        );
        db.migrate(&MIGRATOR)
            .await
            .expect("migrates over the direct pool");
        let status = db.migration_status(&MIGRATOR).await.expect("reads");
        assert!(status.is_current());
        assert!(db.rw().try_acquire().is_none(), "still the only one");
        drop(held);
    }

    #[sqlx::test]
    async fn a_direct_url_to_another_database_fails_at_startup(pool: PgPool) {
        let mut config = config(&pool);
        let other = (*pool.connect_options()).clone().database("postgres");
        config.direct_url = Some(other.to_url_lossy().to_string());
        let error = Db::connect(&config, "una-test")
            .await
            .expect_err("the same server, another database");
        let error = format!("{error:#}");
        assert!(error.contains("database.direct_url"), "{error}");
        assert!(error.contains("`postgres`"), "{error}");
    }

    #[sqlx::test]
    async fn without_a_direct_url_sessions_go_to_the_primary(pool: PgPool) {
        let mut config = config(&pool);
        // An empty variable is no direct URL.
        config.direct_url = Some(String::new());
        let db = Db::connect(&config, "una-test").await.expect("connects");
        let host = db.rw().connect_options().get_host().to_owned();
        assert_eq!(db.direct().connect_options().get_host(), host);
        assert_eq!(db.listener_pool().connect_options().get_host(), host);
        assert!(db.direct().options().get_max_connections() <= DIRECT_CONNECTIONS);
        let jit: String = sqlx::query_scalar("SHOW jit")
            .fetch_one(db.rw())
            .await
            .expect("reads the setting");
        assert_eq!(jit, "off", "what requests use too");
    }

    #[sqlx::test]
    async fn an_unreachable_direct_url_fails_at_startup(pool: PgPool) {
        let mut config = config(&pool);
        config.acquire_timeout_ms = 500;
        // Port 1 on this machine: refused at once.
        config.direct_url = Some("postgres://una:una@127.0.0.1:1/una".into());
        let error = Db::connect(&config, "una-test")
            .await
            .expect_err("nothing listens there");
        assert!(format!("{error:#}").contains("database.direct_url"));
    }
}
