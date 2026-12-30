//! `una jobs`: inspect, retry, forget, pause and resume background jobs.
//!
//! Every mutating command writes an audit record (`una_admin::audit_cli_in`)
//! in the same transaction as the queue change.

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::json;
use una_core::Id;
use una_kernel::Kernel;
use una_kernel::jobs::{self, ForgetOne, JobStatus, ListFilter, RetryOne};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum StatusArg {
    Queued,
    Running,
    Dead,
}

impl From<StatusArg> for JobStatus {
    fn from(value: StatusArg) -> Self {
        match value {
            StatusArg::Queued => Self::Queued,
            StatusArg::Running => Self::Running,
            StatusArg::Dead => Self::Dead,
        }
    }
}

#[derive(Args)]
#[group(required = true, multiple = false)]
pub(crate) struct JobTarget {
    /// One job's id.
    id: Option<String>,
    /// Every dead job of this kind.
    #[arg(long)]
    kind: Option<String>,
    /// Every dead job across all kinds.
    #[arg(long)]
    all_dead: bool,
}

#[derive(Subcommand)]
pub(crate) enum JobsCommand {
    /// List jobs in the queue, most recently updated first.
    List {
        /// Filter by status (`queued`, `running`, `dead`).
        #[arg(long, value_enum)]
        status: Option<StatusArg>,
        /// Filter by job kind (for example `notify.email`).
        #[arg(long)]
        kind: Option<String>,
        /// Maximum number of rows to print (1 to 500).
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// Print one job's full metadata, error and JSON payload.
    Show { id: String },
    /// Requeue a failed/dead job, every dead job of a kind, or every dead job.
    Retry(JobTarget),
    /// Delete a queued or dead job, every dead job of a kind, or every dead job.
    Forget(JobTarget),
    /// Pause a job kind in the database so every worker skips it until resumed.
    Pause { kind: String },
    /// Resume a paused job kind and wake workers to drain its queued jobs.
    Resume { kind: String },
}

pub(crate) async fn run(kernel: &Kernel, command: JobsCommand) -> anyhow::Result<()> {
    match command {
        JobsCommand::List {
            status,
            kind,
            limit,
        } => list(kernel, status, kind, limit).await,
        JobsCommand::Show { id } => show(kernel, &id).await,
        JobsCommand::Retry(target) => retry(kernel, target).await,
        JobsCommand::Forget(target) => forget(kernel, target).await,
        JobsCommand::Pause { kind } => pause(kernel, &kind).await,
        JobsCommand::Resume { kind } => resume(kernel, &kind).await,
    }
}

fn parse_id(raw: &str) -> anyhow::Result<Id> {
    raw.parse::<Id>()
        .with_context(|| format!("invalid job id `{raw}`"))
}

fn one_line(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect();
    if clean.chars().count() <= max {
        clean
    } else {
        let mut out: String = clean.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

async fn list(
    kernel: &Kernel,
    status: Option<StatusArg>,
    kind: Option<String>,
    limit: i64,
) -> anyhow::Result<()> {
    let db = kernel.state().db();
    let rows = jobs::list(
        db,
        &ListFilter {
            status: status.map(JobStatus::from),
            kind,
            limit,
        },
    )
    .await?;
    let paused = jobs::paused_kinds(db).await?;
    if rows.is_empty() {
        println!("no matching jobs");
    } else {
        println!(
            "{:<19}  {:<7}  {:<28}  {:>7}  {:<20}  error",
            "id", "status", "kind", "tries", "run_at"
        );
        for row in &rows {
            let tries = format!("{}/{}", row.attempts, row.max_attempts);
            let run_at = row.run_at.format("%Y-%m-%d %H:%M:%SZ");
            let err = row
                .last_error
                .as_deref()
                .map(|e| one_line(e, 60))
                .unwrap_or_else(|| "-".into());
            println!(
                "{:<19}  {:<7}  {:<28}  {:>7}  {:<20}  {}",
                row.id, row.status, row.kind, tries, run_at, err
            );
        }
    }
    if !paused.is_empty() {
        let names: Vec<&str> = paused.iter().map(|p| p.kind.as_str()).collect();
        println!("paused kinds: {}", names.join(", "));
    }
    Ok(())
}

async fn show(kernel: &Kernel, raw_id: &str) -> anyhow::Result<()> {
    let id = parse_id(raw_id)?;
    let Some(job) = jobs::show(kernel.state().db(), id).await? else {
        bail!("no job {id}");
    };
    println!("id:          {}", job.id);
    println!("kind:        {}", job.kind);
    println!("status:      {}", job.status);
    println!("attempts:    {}/{}", job.attempts, job.max_attempts);
    println!("run_at:      {}", job.run_at.to_rfc3339());
    if let Some(at) = job.debounce_run_at {
        println!("debounce_at: {}", at.to_rfc3339());
    }
    if let Some(key) = &job.unique_key {
        println!("unique_key:  {key}");
    }
    if let Some(by) = &job.locked_by {
        println!("locked_by:   {by}");
    }
    if let Some(until) = job.locked_until {
        println!("locked_until:{}", until.to_rfc3339());
    }
    println!("created_at:  {}", job.created_at.to_rfc3339());
    println!("updated_at:  {}", job.updated_at.to_rfc3339());
    if let Some(err) = &job.last_error {
        println!("last_error:\n{err}");
    }
    println!("payload:\n{}", serde_json::to_string_pretty(&job.payload)?);
    Ok(())
}

async fn retry(kernel: &Kernel, target: JobTarget) -> anyhow::Result<()> {
    let state = kernel.state();
    let mut tx = state.db().rw().begin().await?;
    if let Some(raw_id) = target.id {
        let id = parse_id(&raw_id)?;
        match jobs::retry_one_in(&mut tx, id).await? {
            RetryOne::Retried => {
                una_admin::audit_cli_in(
                    &mut tx,
                    state.ids(),
                    "jobs.retry",
                    &id.to_string(),
                    json!({ "scope": "one" }),
                )
                .await?;
                tx.commit().await?;
                println!("retried job {id}");
                return Ok(());
            }
            RetryOne::NotFound => bail!("no job {id}"),
            RetryOne::Running => bail!("job {id} is currently running"),
            RetryOne::UniqueKeyTaken => {
                bail!(
                    "job {id} cannot be retried: another live job or workflow holds its unique key"
                )
            }
        }
    }

    let kind = target.kind.as_deref();
    let outcome = jobs::retry_dead_in(&mut tx, kind).await?;
    if outcome.retried > 0 {
        let (audit_target, scope) = match kind {
            Some(k) => (k, "kind"),
            None => ("all_dead", "all_dead"),
        };
        una_admin::audit_cli_in(
            &mut tx,
            state.ids(),
            "jobs.retry",
            audit_target,
            json!({
                "scope": scope,
                "retried": outcome.retried,
                "skipped_conflict": outcome.skipped_conflict,
            }),
        )
        .await?;
    }
    tx.commit().await?;
    if outcome.skipped_conflict > 0 {
        println!(
            "retried {} dead job(s) ({} skipped because a live or newer job or workflow holds the same unique key)",
            outcome.retried, outcome.skipped_conflict
        );
    } else {
        println!("retried {} dead job(s)", outcome.retried);
    }
    Ok(())
}

async fn forget(kernel: &Kernel, target: JobTarget) -> anyhow::Result<()> {
    let state = kernel.state();
    let mut tx = state.db().rw().begin().await?;
    if let Some(raw_id) = target.id {
        let id = parse_id(&raw_id)?;
        match jobs::forget_one_in(&mut tx, id).await? {
            ForgetOne::Deleted { cancelled_workflow } => {
                let mut details = json!({ "scope": "one" });
                if let Some(workflow) = cancelled_workflow {
                    details["workflow_cancelled"] = json!(workflow);
                }
                una_admin::audit_cli_in(
                    &mut tx,
                    state.ids(),
                    "jobs.forget",
                    &id.to_string(),
                    details,
                )
                .await?;
                tx.commit().await?;
                println!("forgot job {id}");
                if let Some(workflow) = cancelled_workflow {
                    println!("cancelled workflow {workflow}, which it would have gone on with");
                }
                return Ok(());
            }
            ForgetOne::NotFound => bail!("no job {id}"),
            ForgetOne::Running => bail!("job {id} is currently running and cannot be forgotten"),
        }
    }

    let kind = target.kind.as_deref();
    let deleted = jobs::forget_dead_in(&mut tx, kind).await?;
    if deleted > 0 {
        let (audit_target, scope) = match kind {
            Some(k) => (k, "kind"),
            None => ("all_dead", "all_dead"),
        };
        una_admin::audit_cli_in(
            &mut tx,
            state.ids(),
            "jobs.forget",
            audit_target,
            json!({ "scope": scope, "deleted": deleted }),
        )
        .await?;
    }
    tx.commit().await?;
    println!("forgot {deleted} dead job(s)");
    Ok(())
}

async fn pause(kernel: &Kernel, kind: &str) -> anyhow::Result<()> {
    if !kernel.has_job_kind(kind) {
        bail!(
            "unknown job kind `{kind}`; registered kinds: {}",
            kernel.job_kinds().join(", ")
        );
    }
    let state = kernel.state();
    let mut tx = state.db().rw().begin().await?;
    let added = jobs::pause_kind_in(&mut tx, kind).await?;
    if added {
        una_admin::audit_cli_in(&mut tx, state.ids(), "jobs.pause", kind, json!({})).await?;
    }
    tx.commit().await?;
    if added {
        println!("paused {kind}");
    } else {
        println!("{kind} is already paused");
    }
    Ok(())
}

async fn resume(kernel: &Kernel, kind: &str) -> anyhow::Result<()> {
    let state = kernel.state();
    let mut tx = state.db().rw().begin().await?;
    let removed = jobs::resume_kind_in(&mut tx, kind).await?;
    if removed {
        una_admin::audit_cli_in(&mut tx, state.ids(), "jobs.resume", kind, json!({})).await?;
    }
    tx.commit().await?;
    if removed {
        println!("resumed {kind}");
    } else {
        println!("{kind} is not paused");
    }
    Ok(())
}
