#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use una_db::Db;
use una_kernel::{AppState, Config, Kernel, KernelOptions, Module, Registry};

pub async fn kernel(pool: &PgPool, modules: Vec<Arc<dyn Module>>) -> Kernel {
    kernel_with(Config::for_tests(), pool, modules).await
}

pub async fn kernel_with(config: Config, pool: &PgPool, modules: Vec<Arc<dyn Module>>) -> Kernel {
    let registry = Registry::build(&modules).unwrap();
    Kernel::new(
        config,
        registry,
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
    .unwrap()
}

/// A table jobs and subscribers write to, so tests can observe them.
pub async fn create_log(pool: &PgPool) {
    sqlx::query("CREATE TABLE test_log (id bigserial PRIMARY KEY, entry text NOT NULL)")
        .execute(pool)
        .await
        .unwrap();
}

pub async fn log(state: &AppState, entry: impl Into<String>) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO test_log (entry) VALUES ($1)")
        .bind(entry.into())
        .execute(state.db().rw())
        .await?;
    Ok(())
}

pub async fn entries(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT entry FROM test_log ORDER BY entry")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// Polls `check` until it holds or `timeout` passes.
pub async fn eventually<F, Fut>(timeout: Duration, mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if check().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    check().await
}
