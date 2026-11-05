//! Postgres connectivity: a read/write pool, an optional read-replica pool and
//! the embedded migrations.
//!
//! Migrations are a release step (`una migrate`), never something a request
//! or a booting server does implicitly.

use std::collections::{BTreeMap, HashSet};
use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

pub use sqlx;

/// Every migration of every module, in one ordered directory.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DbConfig {
    pub url: String,
    /// Read replica for read-heavy queries; the primary is used when absent.
    pub read_url: Option<String>,
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout_ms: u64,
    /// Server-side cap on any single statement.
    pub statement_timeout_ms: u64,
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
            max_connections: 20,
            min_connections: 2,
            acquire_timeout_ms: 3_000,
            statement_timeout_ms: 15_000,
            pgbouncer: false,
            session: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Db {
    rw: PgPool,
    ro: PgPool,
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
        Ok(Self { rw, ro })
    }

    /// Uses one pool for reads and writes; for tests and tools.
    pub fn from_pool(pool: PgPool) -> Self {
        Self {
            rw: pool.clone(),
            ro: pool,
        }
    }

    /// The primary. Use for writes and for reads that must see them.
    pub fn rw(&self) -> &PgPool {
        &self.rw
    }

    /// The replica when configured, else the primary. May lag behind writes.
    pub fn ro(&self) -> &PgPool {
        &self.ro
    }

    pub async fn migrate(&self) -> anyhow::Result<()> {
        MIGRATOR.run(&self.rw).await.context("applying migrations")
    }

    /// Versions of embedded migrations not yet applied to the primary.
    pub async fn pending_migrations(&self) -> anyhow::Result<Vec<i64>> {
        let table_exists: bool =
            sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
                .fetch_one(&self.rw)
                .await?;
        let applied: HashSet<i64> = if table_exists {
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
                .fetch_all(&self.rw)
                .await?
                .into_iter()
                .collect()
        } else {
            HashSet::new()
        };
        Ok(MIGRATOR
            .iter()
            .filter(|m| !m.migration_type.is_down_migration() && !applied.contains(&m.version))
            .map(|m| m.version)
            .collect())
    }

    /// A pool of one connection to the primary for a `LISTEN`er, apart
    /// from the shared pools: a listener holds its connection for good, so
    /// taking it from the shared pool would leave requests one short.
    pub fn listener_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(1)
            .connect_lazy_with((*self.rw.connect_options()).clone())
    }

    pub async fn ping(&self) -> Result<(), sqlx::Error> {
        sqlx::query("SELECT 1").execute(&self.rw).await.map(|_| ())
    }
}

async fn pool(config: &DbConfig, url: &str, application_name: &str) -> anyhow::Result<PgPool> {
    let mut options = PgConnectOptions::from_str(url)?.application_name(application_name);
    if config.pgbouncer {
        options = options.statement_cache_capacity(0);
    } else {
        options = options
            .options([("statement_timeout", config.statement_timeout_ms.to_string())])
            .options(config.session.iter().map(|(k, v)| (k.as_str(), v.as_str())));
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
