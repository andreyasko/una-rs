//! Fixed-window rate limiting on Postgres, for low-volume sensitive actions
//! such as sign-in attempts. Counters live in an unlogged table and are
//! pruned daily.

use std::time::Duration;

use sqlx::PgExecutor;
use una_core::{Error, Result};
use una_db::Db;

/// Counts one hit for `key` and fails with [`Error::RateLimited`] once
/// `limit` hits fall in the current `window`.
pub async fn hit(db: &Db, key: &str, limit: u32, window: Duration) -> Result<()> {
    hit_in(db.rw(), key, limit, window).await
}

/// [`hit`] in the caller's transaction, for a check made while one is open:
/// a second connection taken then can be one that never comes. The count
/// goes if the transaction rolls back, so this counts what is done, not
/// what is tried.
pub async fn hit_in(
    db: impl PgExecutor<'_>,
    key: &str,
    limit: u32,
    window: Duration,
) -> Result<()> {
    let window_secs = window.as_secs().max(1) as f64;
    let row = sqlx::query!(
        r#"INSERT INTO rate_limits (key, window_start, hits)
           VALUES ($1, date_bin(make_interval(secs => $2), now(), 'epoch'), 1)
           ON CONFLICT (key, window_start) DO UPDATE SET hits = rate_limits.hits + 1
           RETURNING hits,
                     ceil(extract(epoch FROM window_start + make_interval(secs => $2) - now()))::bigint
                         AS "retry_after!""#,
        key,
        window_secs,
    )
    .fetch_one(db)
    .await?;
    if row.hits as u32 > limit {
        return Err(Error::RateLimited {
            retry_after_secs: row.retry_after.max(1) as u64,
        });
    }
    Ok(())
}
