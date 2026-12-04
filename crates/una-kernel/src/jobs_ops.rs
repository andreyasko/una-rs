//! Operator inspection and control over the background job queue.
//!
//! All mutating operations take a `&mut PgConnection` (`*_in`) so callers—both
//! the `una jobs` CLI and future Studio HTTP endpoints—record their audit row
//! in the same transaction as the queue change.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use una_core::Id;
use una_db::Db;

use crate::jobs::JobStatus;

/// Filter for [`list`].
#[derive(Debug, Clone, Default)]
pub struct ListFilter {
    pub status: Option<JobStatus>,
    pub kind: Option<String>,
    pub limit: i64,
}

/// Summary row for one job in the queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSummary {
    pub id: Id,
    pub kind: String,
    pub status: JobStatus,
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_at: DateTime<Utc>,
    pub last_error: Option<String>,
}

/// Full details of one job for inspection (`una jobs show`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobDetail {
    pub id: Id,
    pub kind: String,
    pub status: JobStatus,
    pub payload: Value,
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_at: DateTime<Utc>,
    pub debounce_run_at: Option<DateTime<Utc>>,
    pub unique_key: Option<String>,
    pub locked_by: Option<String>,
    pub locked_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A job kind currently paused by an operator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PausedKind {
    pub kind: String,
    pub paused_at: DateTime<Utc>,
}

/// Outcome of retrying one job by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryOne {
    Retried,
    NotFound,
    Running,
    UniqueKeyTaken,
}

/// Outcome of retrying dead jobs in bulk (by kind or across all kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BulkRetry {
    pub retried: u64,
    pub skipped_conflict: u64,
}

/// Outcome of forgetting one job by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgetOne {
    Deleted,
    NotFound,
    Running,
}

/// Lists jobs matching `filter`, most recently updated first.
pub async fn list(db: &Db, filter: &ListFilter) -> sqlx::Result<Vec<JobSummary>> {
    let limit = filter.limit.clamp(1, 500);
    sqlx::query_as!(
        JobSummary,
        r#"SELECT id AS "id: Id", kind, status AS "status: JobStatus",
                  attempts, max_attempts, run_at, last_error
           FROM jobs
           WHERE ($1::job_status IS NULL OR status = $1)
             AND ($2::text IS NULL OR kind = $2)
           ORDER BY updated_at DESC, id DESC
           LIMIT $3"#,
        filter.status as Option<JobStatus>,
        filter.kind.as_deref(),
        limit,
    )
    .fetch_all(db.ro())
    .await
}

/// Returns full details for one job, or `None` if it does not exist.
pub async fn show(db: &Db, id: Id) -> sqlx::Result<Option<JobDetail>> {
    sqlx::query_as!(
        JobDetail,
        r#"SELECT id AS "id: Id", kind, status AS "status: JobStatus", payload,
                  attempts, max_attempts, run_at, debounce_run_at, unique_key,
                  locked_by, locked_until, last_error, created_at, updated_at
           FROM jobs
           WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(db.ro())
    .await
}

/// Lists every currently paused job kind, ordered alphabetically.
pub async fn paused_kinds(db: &Db) -> sqlx::Result<Vec<PausedKind>> {
    sqlx::query_as!(
        PausedKind,
        "SELECT kind, paused_at FROM paused_job_kinds ORDER BY kind"
    )
    .fetch_all(db.ro())
    .await
}

/// Retries a single `dead` or `queued` job immediately, resetting its attempt
/// count and clearing its error. Refuses a `running` job or a `dead` job whose
/// `unique_key` is already held by a live job.
pub async fn retry_one_in(conn: &mut PgConnection, id: Id) -> sqlx::Result<RetryOne> {
    let row = sqlx::query!(
        r#"SELECT status AS "status: JobStatus", unique_key
           FROM jobs WHERE id = $1 FOR UPDATE"#,
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(RetryOne::NotFound);
    };
    if row.status == JobStatus::Running {
        return Ok(RetryOne::Running);
    }
    if row.status == JobStatus::Dead
        && let Some(key) = row.unique_key.as_deref()
    {
        let taken = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM jobs
                   WHERE unique_key = $1 AND status <> 'dead'
               ) AS "taken!""#,
            key,
        )
        .fetch_one(&mut *conn)
        .await?;
        if taken {
            return Ok(RetryOne::UniqueKeyTaken);
        }
    }
    sqlx::query!(
        "UPDATE jobs
         SET status = 'queued', attempts = 0, run_at = now(), debounce_run_at = NULL,
             last_error = NULL, locked_by = NULL, locked_until = NULL, updated_at = now()
         WHERE id = $1",
        id.get(),
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query("SELECT pg_notify('una_jobs', '')")
        .execute(&mut *conn)
        .await?;
    Ok(RetryOne::Retried)
}

/// Retries every `dead` job (optionally limited to `kind`). When multiple dead
/// jobs share a `unique_key`, only the newest one is retried; dead jobs whose
/// `unique_key` is already held by a live job are skipped and counted in
/// `skipped_conflict`.
pub async fn retry_dead_in(conn: &mut PgConnection, kind: Option<&str>) -> sqlx::Result<BulkRetry> {
    let total_dead = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM jobs
           WHERE status = 'dead' AND ($1::text IS NULL OR kind = $1)"#,
        kind,
    )
    .fetch_one(&mut *conn)
    .await? as u64;
    if total_dead == 0 {
        return Ok(BulkRetry {
            retried: 0,
            skipped_conflict: 0,
        });
    }
    let retried = sqlx::query!(
        "WITH candidates AS (
             SELECT id, unique_key,
                    row_number() OVER (
                        PARTITION BY unique_key
                        ORDER BY id DESC
                    ) AS rn
             FROM jobs
             WHERE status = 'dead'
               AND ($1::text IS NULL OR kind = $1)
               AND (unique_key IS NULL OR NOT EXISTS (
                   SELECT 1 FROM jobs live
                   WHERE live.unique_key = jobs.unique_key
                     AND live.status <> 'dead'
               ))
         )
         UPDATE jobs
         SET status = 'queued', attempts = 0, run_at = now(), debounce_run_at = NULL,
             last_error = NULL, locked_by = NULL, locked_until = NULL, updated_at = now()
         WHERE id IN (
             SELECT id FROM candidates WHERE unique_key IS NULL OR rn = 1
         )",
        kind,
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if retried > 0 {
        sqlx::query("SELECT pg_notify('una_jobs', '')")
            .execute(&mut *conn)
            .await?;
    }
    Ok(BulkRetry {
        retried,
        skipped_conflict: total_dead.saturating_sub(retried),
    })
}

/// Deletes a single `dead` or `queued` job. Refuses a `running` job.
pub async fn forget_one_in(conn: &mut PgConnection, id: Id) -> sqlx::Result<ForgetOne> {
    let status = sqlx::query_scalar!(
        r#"SELECT status AS "status: JobStatus" FROM jobs WHERE id = $1 FOR UPDATE"#,
        id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(status) = status else {
        return Ok(ForgetOne::NotFound);
    };
    if status == JobStatus::Running {
        return Ok(ForgetOne::Running);
    }
    sqlx::query!("DELETE FROM jobs WHERE id = $1", id.get())
        .execute(&mut *conn)
        .await?;
    Ok(ForgetOne::Deleted)
}

/// Deletes every `dead` job (optionally limited to `kind`). Returns the count
/// deleted.
pub async fn forget_dead_in(conn: &mut PgConnection, kind: Option<&str>) -> sqlx::Result<u64> {
    Ok(sqlx::query!(
        "DELETE FROM jobs WHERE status = 'dead' AND ($1::text IS NULL OR kind = $1)",
        kind,
    )
    .execute(&mut *conn)
    .await?
    .rows_affected())
}

/// Pauses `kind` across all workers. Returns `true` if it was newly paused,
/// or `false` if it was already paused.
pub async fn pause_kind_in(conn: &mut PgConnection, kind: &str) -> sqlx::Result<bool> {
    let inserted = sqlx::query!(
        "INSERT INTO paused_job_kinds (kind) VALUES ($1) ON CONFLICT (kind) DO NOTHING",
        kind,
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    Ok(inserted > 0)
}

/// Resumes a paused `kind` and wakes workers to drain any queued jobs of it.
/// Returns `true` if it was paused, or `false` if it was not paused.
pub async fn resume_kind_in(conn: &mut PgConnection, kind: &str) -> sqlx::Result<bool> {
    let removed = sqlx::query!("DELETE FROM paused_job_kinds WHERE kind = $1", kind)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    if removed > 0 {
        sqlx::query("SELECT pg_notify('una_jobs', '')")
            .execute(&mut *conn)
            .await?;
        return Ok(true);
    }
    Ok(false)
}
