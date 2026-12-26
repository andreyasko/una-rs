//! Durable workflows (`una_kernel::workflow`) and Studio workflow admin API:
//! deterministic step replay, non-blocking sleeps, event signals & timeouts,
//! digest-bound approvals, cancellation, unique-key deduplication, confirmation,
//! and audit logging.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_util::sync::CancellationToken;
use una_admin::StudioSettings;
use una_core::Id;
use una_kernel::jobs::RetryOne;
use una_kernel::workflow::{
    self, ApprovalDecision, ApprovalOutcome, StartWorkflow, WaitOutcome, Workflow, WorkflowContext,
    WorkflowDetail, WorkflowError, WorkflowResult, WorkflowStatus, WorkflowStepStatus,
};
use una_kernel::{Manifest, Module, Registrar, Roles};
use una_testkit::{Member, Reply, TestApp};

#[derive(Default)]
struct Counters {
    step_a: AtomicU32,
    step_b: AtomicU32,
}

/// Sample workflow: step A -> transient fail once on step B -> durable sleep ->
/// event wait -> digest-bound approval -> final step.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DemoWorkflow {
    topic: String,
    fail_b_once: bool,
    sleep_ms: u64,
    event_key: Option<String>,
    event_timeout_ms: Option<u64>,
    approval_digest: Option<String>,
}

impl Workflow for DemoWorkflow {
    const KIND: &'static str = "demo.pipeline";

    async fn run(self, ctx: &mut WorkflowContext) -> WorkflowResult<Value> {
        let topic = self.topic.clone();
        let first: String = ctx
            .step("fetch", |state| async move {
                state
                    .ext::<Counters>()
                    .step_a
                    .fetch_add(1, Ordering::SeqCst);
                Ok(format!("fetched:{topic}"))
            })
            .await?;

        let fail_once = self.fail_b_once;
        let second: String = ctx
            .step("transform", move |state| async move {
                let n = state
                    .ext::<Counters>()
                    .step_b
                    .fetch_add(1, Ordering::SeqCst);
                if fail_once && n == 0 {
                    anyhow::bail!("transient upstream timeout");
                }
                Ok(format!("{first}->done"))
            })
            .await?;

        if self.sleep_ms > 0 {
            ctx.sleep("cooldown", Duration::from_millis(self.sleep_ms))
                .await?;
        }

        let mut event_note = "none".to_owned();
        if let Some(key) = &self.event_key {
            let timeout = self.event_timeout_ms.map(Duration::from_millis);
            match ctx
                .wait_for_event::<String>("await_signal", key, timeout)
                .await?
            {
                WaitOutcome::Received { payload } => event_note = format!("got:{payload}"),
                WaitOutcome::TimedOut => event_note = "timed_out".to_owned(),
            }
        }

        let mut approval_note = "none".to_owned();
        if let Some(digest) = &self.approval_digest {
            match ctx
                .wait_for_approval(
                    "review",
                    digest,
                    json!({ "summary": format!("Apply {}", self.topic) }),
                    None,
                )
                .await?
            {
                ApprovalOutcome::Approved { note, .. } => {
                    approval_note = format!("approved:{}", note.unwrap_or_default());
                }
                ApprovalOutcome::Rejected { note, .. } => {
                    approval_note = format!("rejected:{}", note.unwrap_or_default());
                }
                ApprovalOutcome::TimedOut => approval_note = "timed_out".to_owned(),
            }
        }

        Ok(json!({
            "result": second,
            "event": event_note,
            "approval": approval_note,
        }))
    }
}

struct DemoModule;

impl Module for DemoModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "demo",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|_| async { Ok(Counters::default()) });
        r.workflow::<DemoWorkflow>();
        r.extension(|_| async { Ok(Script::default()) });
        r.workflow::<Case>();
    }
}

async fn site(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(
        pool,
        vec![Arc::new(una_admin::AdminModule), Arc::new(DemoModule)],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    (app, boss)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn replay_sleep_signal_timeout_and_unique_dedup(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let state = app.state().clone();

    // 1. Start with unique_key and transient failure on step B; duplicate start is a no-op.
    let mut tx = state.db().rw().begin().await.unwrap();
    let wf = DemoWorkflow {
        topic: "launch".into(),
        fail_b_once: true,
        sleep_ms: 60_000,
        event_key: Some("deploy.ready".into()),
        event_timeout_ms: None,
        approval_digest: None,
    };
    let id = StartWorkflow::new(&wf)
        .unwrap()
        .unique_key("launch-1")
        .send(&mut tx, &state)
        .await
        .unwrap()
        .unwrap();
    let dup = StartWorkflow::new(&wf)
        .unwrap()
        .unique_key("launch-1")
        .send(&mut tx, &state)
        .await
        .unwrap();
    assert!(dup.is_none());
    tx.commit().await.unwrap();

    // First turn: step A succeeds (count=1), step B fails once (job backed off).
    app.kernel.run_pending().await.unwrap();
    assert_eq!(state.ext::<Counters>().step_a.load(Ordering::SeqCst), 1);
    assert_eq!(state.ext::<Counters>().step_b.load(Ordering::SeqCst), 1);

    // Move retry run_at to now so the second turn runs immediately.
    sqlx::query!("UPDATE jobs SET run_at = now() WHERE kind = 'kernel.workflow_run'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();

    // Step A replayed from checkpoint (still 1!), step B succeeded (2), now sleeping!
    assert_eq!(state.ext::<Counters>().step_a.load(Ordering::SeqCst), 1);
    assert_eq!(state.ext::<Counters>().step_b.load(Ordering::SeqCst), 2);
    let sleeping = workflow::show(state.db(), id).await.unwrap().unwrap();
    assert_eq!(sleeping.status, WorkflowStatus::Waiting);
    assert_eq!(sleeping.wait_kind.as_deref(), Some("sleep"));

    // Advance the durable sleep deadline in Postgres and resume -> advances to event wait.
    sqlx::query!(
        "UPDATE workflows SET wake_at = now() - interval '1 second' WHERE id = $1",
        id.get(),
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'kernel.workflow_run'"
    )
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    let waiting_event = workflow::show(state.db(), id).await.unwrap().unwrap();
    assert_eq!(waiting_event.status, WorkflowStatus::Waiting);
    assert_eq!(waiting_event.wait_kind.as_deref(), Some("event"));
    assert_eq!(waiting_event.wait_key.as_deref(), Some("deploy.ready"));

    // Deliver the external signal and resume to completion.
    let mut tx = state.db().rw().begin().await.unwrap();
    let resumed = workflow::signal_in(&mut tx, &state, "deploy.ready", json!("green"))
        .await
        .unwrap();
    assert_eq!(resumed, 1);
    tx.commit().await.unwrap();
    app.kernel.run_pending().await.unwrap();

    let done = workflow::show(state.db(), id).await.unwrap().unwrap();
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert_eq!(
        done.output,
        Some(json!({
            "result": "fetched:launch->done",
            "event": "got:green",
            "approval": "none",
        }))
    );

    // 2. Event wait with short timeout resolves to TimedOut cleanly.
    let timed_id = workflow::start(
        &state,
        &DemoWorkflow {
            topic: "timeout-case".into(),
            fail_b_once: false,
            sleep_ms: 0,
            event_key: Some("never.fires".into()),
            event_timeout_ms: Some(60_000),
            approval_digest: None,
        },
    )
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    let waiting = workflow::show(state.db(), timed_id).await.unwrap().unwrap();
    assert_eq!(waiting.status, WorkflowStatus::Waiting);

    sqlx::query!(
        "UPDATE workflows SET wake_at = now() - interval '1 second' WHERE id = $1",
        timed_id.get(),
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'kernel.workflow_run'"
    )
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    let timed_done = workflow::show(state.db(), timed_id).await.unwrap().unwrap();
    assert_eq!(timed_done.status, WorkflowStatus::Completed);
    assert_eq!(timed_done.output.unwrap()["event"], json!("timed_out"));

    // Overview API reflects registered kind and counts.
    let overview = app
        .get("/api/v1/admin/workflows/overview", &boss.auth)
        .await;
    assert_eq!(overview.status, StatusCode::OK, "{}", overview.body);
    assert_eq!(overview.body["completed"], json!(2));
    assert_eq!(
        overview.body["registered_kinds"],
        json!(["demo.case", "demo.pipeline"])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admin_api_digest_bound_approval_and_cancellation(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let state = app.state().clone();

    let digest = "sha256:9f86d081884c7d659a2feaa0c55ad015";
    let wf_id = workflow::start(
        &state,
        &DemoWorkflow {
            topic: "config-v2".into(),
            fail_b_once: false,
            sleep_ms: 0,
            event_key: None,
            event_timeout_ms: None,
            approval_digest: Some(digest.into()),
        },
    )
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();

    // Inspect via list + detail endpoints.
    let listed = app
        .get(
            "/api/v1/admin/workflows?status=waiting&wait_kind=approval",
            &boss.auth,
        )
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(listed.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed.body["items"][0]["wait_digest"], json!(digest));

    let detail = app
        .get(&format!("/api/v1/admin/workflows/{wf_id}"), &boss.auth)
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    assert_eq!(detail.body["wait_step"], json!("review"));
    assert!(
        detail.body["wait_payload_json"]
            .as_str()
            .unwrap()
            .contains("config-v2")
    );
    assert_eq!(detail.body["steps"].as_array().unwrap().len(), 3);

    // Unconfirmed approval is refused.
    let unconfirmed = app
        .post(
            &format!("/api/v1/admin/workflows/{wf_id}/approve"),
            &boss.auth,
            json!({ "step": "review", "digest": digest, "approved": true }),
        )
        .await;
    assert_eq!(
        (unconfirmed.status, unconfirmed.code()),
        (StatusCode::FORBIDDEN, Some("confirmation_required"))
    );

    app.confirm(&boss).await;

    // Wrong digest is refused with 409 approval_digest_mismatch and leaves workflow waiting.
    let mismatch = app
        .post(
            &format!("/api/v1/admin/workflows/{wf_id}/approve"),
            &boss.auth,
            json!({ "step": "review", "digest": "sha256:wrong", "approved": true }),
        )
        .await;
    assert_eq!(
        (mismatch.status, mismatch.code()),
        (StatusCode::CONFLICT, Some("approval_digest_mismatch"))
    );

    // Matching digest approves and resumes workflow.
    let approved = app
        .post(
            &format!("/api/v1/admin/workflows/{wf_id}/approve"),
            &boss.auth,
            json!({
                "step": "review",
                "digest": digest,
                "approved": true,
                "note": "Looks safe",
            }),
        )
        .await;
    assert_eq!(approved.status, StatusCode::NO_CONTENT, "{}", approved.body);

    // Second decision on the same step is refused (single-use).
    let replay_approve = app
        .post(
            &format!("/api/v1/admin/workflows/{wf_id}/approve"),
            &boss.auth,
            json!({ "step": "review", "digest": digest, "approved": true }),
        )
        .await;
    assert_eq!(
        (replay_approve.status, replay_approve.code()),
        (StatusCode::CONFLICT, Some("workflow_not_waiting"))
    );

    app.kernel.run_pending().await.unwrap();
    let done = workflow::show(state.db(), wf_id).await.unwrap().unwrap();
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert_eq!(
        done.output.unwrap()["approval"],
        json!("approved:Looks safe")
    );

    // Cancelling a completed workflow returns 409 workflow_not_active.
    let cancel_done = app
        .post(
            &format!("/api/v1/admin/workflows/{wf_id}/cancel"),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(
        (cancel_done.status, cancel_done.code()),
        (StatusCode::CONFLICT, Some("workflow_not_active"))
    );

    // Start a second waiting workflow and cancel it cleanly.
    let cancel_id = workflow::start(
        &state,
        &DemoWorkflow {
            topic: "cancel-me".into(),
            fail_b_once: false,
            sleep_ms: 0,
            event_key: None,
            event_timeout_ms: None,
            approval_digest: Some("sha256:cancel".into()),
        },
    )
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();

    let cancelled = app
        .post(
            &format!("/api/v1/admin/workflows/{cancel_id}/cancel"),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::NO_CONTENT);
    let after = workflow::show(state.db(), cancel_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.status, WorkflowStatus::Cancelled);

    // Both mutations were audited inside their transactions.
    let actions: Vec<String> = sqlx::query_scalar!(
        "SELECT action FROM admin_audit WHERE action LIKE 'workflow.%' ORDER BY id"
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(actions, ["workflow.approve", "workflow.cancel"]);
}

/// What the [`Case`] workflows share with their test.
#[derive(Default)]
struct Script {
    /// While set, a workflow fails where it is meant to break.
    broken: AtomicBool,
    /// Break with a panic instead of an error.
    panics: AtomicBool,
    /// Runs of the step `kept`.
    kept: AtomicU32,
}

impl Script {
    fn turn(&self) -> anyhow::Result<()> {
        if self.broken.load(Ordering::SeqCst) {
            assert!(!self.panics.load(Ordering::SeqCst), "upstream blew up");
            anyhow::bail!("upstream is gone");
        }
        Ok(())
    }
}

/// Small workflows, each for one thing that can go wrong.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Case {
    /// A step that is kept, then one that breaks.
    Fragile,
    /// Sleeps for an hour, then breaks.
    Nap,
    /// Breaks, or waits up to an hour for an event or an approval.
    Deadline { approval: bool },
    /// While its step runs, another run completes it.
    Raced { fails: bool },
    /// Comes to wait for what another run has seen arrive.
    Late,
    /// Fails for good.
    Refused,
}

impl Workflow for Case {
    const KIND: &'static str = "demo.case";

    async fn run(self, ctx: &mut WorkflowContext) -> WorkflowResult<Value> {
        let state = ctx.state().clone();
        let id = ctx.id();
        match self {
            Self::Fragile => {
                let kept: u32 = ctx
                    .step("kept", |state| async move {
                        Ok(state.ext::<Script>().kept.fetch_add(1, Ordering::SeqCst) + 1)
                    })
                    .await?;
                ctx.step("breaks", |state| async move {
                    state.ext::<Script>().turn()?;
                    Ok(kept)
                })
                .await?;
                Ok(json!(kept))
            }
            Self::Nap => {
                ctx.sleep("nap", HOUR).await?;
                state.ext::<Script>().turn()?;
                Ok(json!("rested"))
            }
            Self::Deadline { approval } => {
                state.ext::<Script>().turn()?;
                let timed_out = if approval {
                    let asked = json!({ "summary": "Go on?" });
                    let decided = ctx
                        .wait_for_approval("answer", "sha256:late", asked, Some(HOUR))
                        .await?;
                    decided == ApprovalOutcome::TimedOut
                } else {
                    let event = ctx
                        .wait_for_event::<String>("answer", "answered", Some(HOUR))
                        .await?;
                    event == WaitOutcome::TimedOut
                };
                Ok(json!({ "timed_out": timed_out }))
            }
            Self::Raced { fails } => {
                let value: String = ctx
                    .step("raced", |state| async move {
                        complete_elsewhere(state.db().rw(), id, "raced", json!("theirs")).await;
                        anyhow::ensure!(!fails, "too late anyway");
                        Ok("ours".to_owned())
                    })
                    .await?;
                Ok(json!(value))
            }
            Self::Late => {
                let _: () = ctx
                    .step("other_run", |state| async move {
                        let arrived = json!({ "outcome": "received", "payload": "green" });
                        complete_elsewhere(state.db().rw(), id, "arrival", arrived).await;
                        Ok(())
                    })
                    .await?;
                ctx.wait_for_event::<String>("arrival", "ready", Some(HOUR))
                    .await?;
                Ok(json!("arrived"))
            }
            Self::Refused => Err(WorkflowError::fail(anyhow::anyhow!("refused for good"))),
        }
    }
}

const HOUR: Duration = Duration::from_hours(1);

/// What another run of the workflow's turn writes when it completes a step.
async fn complete_elsewhere(pool: &PgPool, id: Id, step: &str, output: Value) {
    sqlx::query(
        "INSERT INTO workflow_steps (workflow_id, step_key, status, output, finished_at)
         VALUES ($1, $2, 'completed', $3, now())",
    )
    .bind(id.get())
    .bind(step)
    .bind(output)
    .execute(pool)
    .await
    .unwrap();
}

/// Starts `case`, with a unique key if one is given; `None` when an active
/// workflow has the key.
async fn start_keyed(app: &TestApp, case: &Case, key: Option<&str>) -> Option<Id> {
    let state = app.state();
    let mut tx = state.db().rw().begin().await.unwrap();
    let mut start = StartWorkflow::new(case).unwrap();
    if let Some(key) = key {
        start = start.unique_key(key);
    }
    let id = start.send(&mut tx, state).await.unwrap();
    tx.commit().await.unwrap();
    id
}

async fn shown(app: &TestApp, id: Id) -> WorkflowDetail {
    workflow::show(app.state().db(), id).await.unwrap().unwrap()
}

async fn status(app: &TestApp, id: Id) -> WorkflowStatus {
    shown(app, id).await.status
}

/// The jobs of a workflow: their id, status and what their key says they
/// are for, oldest first.
async fn jobs_of(pool: &PgPool, id: Id) -> Vec<(i64, String, String)> {
    sqlx::query_as(
        "SELECT id, status::text, substr(unique_key, length('wf::' || $1) + 1) FROM jobs
         WHERE unique_key LIKE 'wf:' || $1 || ':%' ORDER BY id",
    )
    .bind(id.to_string())
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Puts one job of a workflow's own on the queue, as a turn left it.
async fn leftover(app: &TestApp, id: Id, made_for: &str, status: &str, due: &str) -> i64 {
    let job = app.state().new_id().unwrap().get();
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, status, max_attempts, unique_key, run_at)
         VALUES ($1, 'kernel.workflow_run', jsonb_build_object('workflow_id', $2::text),
                 $3::job_status, 10, 'wf:' || $2 || ':' || $4, now() + $5::interval)",
    )
    .bind(job)
    .bind(id.to_string())
    .bind(status)
    .bind(made_for)
    .bind(due)
    .execute(app.state().db().rw())
    .await
    .unwrap();
    job
}

/// Makes every queued job due.
async fn due_now(pool: &PgPool) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE status = 'queued'")
        .execute(pool)
        .await
        .unwrap();
}

/// Lets the time a workflow waits until, and its job, come.
async fn time_passes(pool: &PgPool) {
    sqlx::query("UPDATE workflows SET wake_at = now() - interval '1 second' WHERE wake_at > now()")
        .execute(pool)
        .await
        .unwrap();
    due_now(pool).await;
}

/// Runs what is due with one attempt left to each job.
async fn last_attempt(app: &TestApp, pool: &PgPool) {
    sqlx::query("UPDATE jobs SET attempts = max_attempts - 1 WHERE status = 'queued'")
        .execute(pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// Has a worker run what is due, each job once as in production, until
/// `done`. Returns whether it came to that.
async fn worked_until(app: &TestApp, done: impl AsyncFn() -> bool) -> bool {
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: true }, shutdown.clone());
    let mut is_done = false;
    for _ in 0..3_000 {
        is_done = done().await;
        if is_done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    is_done
}

/// The worker that ran `job` for the last time has died.
async fn expired(pool: &PgPool, job: i64) {
    sqlx::query(
        "UPDATE jobs SET status = 'running', attempts = max_attempts, locked_by = 'gone',
                locked_until = now() - interval '1 second'
         WHERE id = $1",
    )
    .bind(job)
    .execute(pool)
    .await
    .unwrap();
}

/// A worker died while it ran `job` for the last time, and another finds
/// it out.
async fn worker_dies_with(app: &TestApp, pool: &PgPool, job: i64) {
    expired(pool, job).await;
    let dead = worked_until(app, async || {
        sqlx::query_scalar("SELECT status = 'dead' FROM jobs WHERE id = $1")
            .bind(job)
            .fetch_one(pool)
            .await
            .unwrap()
    })
    .await;
    assert!(dead, "the job should be dead by now");
}

/// Starts a [`Case::Fragile`] and has its job die. Returns the workflow and
/// the dead job.
async fn failed(app: &TestApp, pool: &PgPool, key: Option<&str>) -> (Id, i64) {
    app.state()
        .ext::<Script>()
        .broken
        .store(true, Ordering::SeqCst);
    let id = start_keyed(app, &Case::Fragile, key).await.unwrap();
    last_attempt(app, pool).await;
    let job = jobs_of(pool, id).await[0].0;
    (id, job)
}

fn mend(app: &TestApp) {
    app.state()
        .ext::<Script>()
        .broken
        .store(false, Ordering::SeqCst);
}

async fn retry(app: &TestApp, by: &Member, job: i64) -> Reply {
    app.post(
        &format!("/api/v1/admin/jobs/{job}/retry"),
        &by.auth,
        json!({}),
    )
    .await
}

/// A workflow whose job is out of retries is over: it says why, and another
/// may start under its key.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn out_of_retries_is_failed_and_frees_its_key(pool: PgPool) {
    let (app, _) = site(&pool).await;
    for (panics, error) in [
        (false, "upstream is gone"),
        (true, "job panicked: upstream blew up"),
    ] {
        app.state()
            .ext::<Script>()
            .panics
            .store(panics, Ordering::SeqCst);
        let (id, _) = failed(&app, &pool, Some("launch-1")).await;

        assert_eq!(jobs_of(&pool, id).await[0].1, "dead");
        let over = shown(&app, id).await;
        assert_eq!(over.status, WorkflowStatus::Failed);
        assert_eq!(over.error.as_deref(), Some(error));
        assert!(over.finished_at.is_some());
        let next = start_keyed(&app, &Case::Nap, Some("launch-1")).await;
        let mut conn = pool.acquire().await.unwrap();
        workflow::cancel_in(&mut conn, next.expect("the key is free"))
            .await
            .unwrap();
        sqlx::query("DELETE FROM jobs")
            .execute(&pool)
            .await
            .unwrap();
    }
}

/// A job that has attempts left leaves its workflow running.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failed_attempt_leaves_a_workflow_running(pool: PgPool) {
    let (app, _) = site(&pool).await;
    app.state()
        .ext::<Script>()
        .broken
        .store(true, Ordering::SeqCst);
    let id = start_keyed(&app, &Case::Fragile, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(jobs_of(&pool, id).await[0].1, "queued");
    assert_eq!(status(&app, id).await, WorkflowStatus::Running);
}

/// The handler hears nothing of a worker that dies: the job is marked dead
/// by whoever finds its lease expired, and the workflow with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_worker_that_dies_on_the_last_attempt_fails_the_workflow(pool: PgPool) {
    let (app, _) = site(&pool).await;
    // A workflow job nobody can read must not keep the others from being
    // taken back.
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, status, attempts, max_attempts, locked_until)
         VALUES (1, 'kernel.workflow_run', '{\"workflow_id\":\"?\"}', 'running', 10, 10, now())",
    )
    .execute(&pool)
    .await
    .unwrap();
    let id = start_keyed(&app, &Case::Fragile, None).await.unwrap();
    let job = jobs_of(&pool, id).await[0].0;
    // One left over from a wait that ended early isn't there to go on.
    complete_elsewhere(&pool, id, "waited", json!(null)).await;
    leftover(&app, id, "wake:waited", "queued", "1 hour").await;
    worker_dies_with(&app, &pool, job).await;
    let over = shown(&app, id).await;
    assert_eq!(over.status, WorkflowStatus::Failed);
    assert_eq!(over.error.as_deref(), Some("lease expired"));
}

/// Only the job that would go on with a workflow ends it. One that waits
/// for an approval has none, and one that another job goes on with has
/// that one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_dead_job_that_isnt_its_own_leaves_a_workflow_alone(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let state = app.state();
    let digest = "sha256:approve";
    let id = workflow::start(
        state,
        &DemoWorkflow {
            topic: "config".into(),
            fail_b_once: false,
            sleep_ms: 0,
            event_key: None,
            event_timeout_ms: None,
            approval_digest: Some(digest.into()),
        },
    )
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    // Not even one that woke it from the same wait, when that had a deadline.
    for made_for in ["start", "wake:review"] {
        let old = leftover(&app, id, made_for, "running", "0").await;
        worker_dies_with(&app, &pool, old).await;
        assert_eq!(status(&app, id).await, WorkflowStatus::Waiting);
    }
    sqlx::query("DELETE FROM jobs")
        .execute(&pool)
        .await
        .unwrap();
    leftover(&app, id, "wake:review", "queued", "0").await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Waiting);
    assert!(jobs_of(&pool, id).await.is_empty());

    // The approval queues the next turn, and an older job dies before it.
    let mut tx = pool.begin().await.unwrap();
    let decision = ApprovalDecision {
        workflow_id: id,
        step_key: "review".into(),
        digest: digest.into(),
        approved: true,
        by: boss.profile_id,
        note: None,
    };
    workflow::decide_approval_in(&mut tx, state, decision)
        .await
        .unwrap()
        .unwrap();
    // Paused, so that the worker below leaves the turn on the queue.
    una_kernel::jobs::pause_kind_in(&mut tx, "kernel.workflow_run")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let old = leftover(&app, id, "wake:review", "running", "0").await;
    worker_dies_with(&app, &pool, old).await;
    assert_eq!(status(&app, id).await, WorkflowStatus::Running);

    sqlx::query("DELETE FROM paused_job_kinds")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Completed);
}

/// The event a workflow waits for arrives as the job of its deadline dies.
/// The workflow isn't failed under the turn the event has queued.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_job_that_dies_as_the_event_arrives_fails_nothing(pool: PgPool) {
    let (app, _) = site(&pool).await;
    let case = Case::Deadline { approval: false };
    let id = start_keyed(&app, &case, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let wake = jobs_of(&pool, id).await[0].0;

    let mut tx = pool.begin().await.unwrap();
    let resumed = workflow::signal_in(&mut tx, app.state(), "answered", json!("yes"))
        .await
        .unwrap();
    assert_eq!(resumed, 1);
    tokio::join!(worker_dies_with(&app, &pool, wake), async {
        una_testkit::blocked(&mut tx, 1).await;
        tx.commit().await.unwrap();
    });
    app.kernel.run_pending().await.unwrap();
    let done = shown(&app, id).await;
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert_eq!(done.output, Some(json!({ "timed_out": false })));
}

/// The same, when the event comes after the job was found dead and before
/// its workflow was looked at.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_event_that_arrives_as_its_job_is_taken_back_is_heard(pool: PgPool) {
    let (app, _) = site(&pool).await;
    // Its job dies with the other's, and as the older one it is looked at
    // first, which here takes a while.
    let slow = start_keyed(&app, &Case::Nap, None).await.unwrap();
    let case = Case::Deadline { approval: false };
    let id = start_keyed(&app, &case, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let wake = jobs_of(&pool, id).await[0].0;
    expired(&pool, jobs_of(&pool, slow).await[0].0).await;

    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM workflows WHERE id = $1 FOR UPDATE")
        .bind(slow.get())
        .execute(&mut *held)
        .await
        .unwrap();
    tokio::join!(worker_dies_with(&app, &pool, wake), async {
        una_testkit::blocked(&mut held, 1).await;
        let mut tx = pool.begin().await.unwrap();
        let resumed = workflow::signal_in(&mut tx, app.state(), "answered", json!("yes"))
            .await
            .unwrap();
        assert_eq!(resumed, 1);
        tx.commit().await.unwrap();
        held.commit().await.unwrap();
    });
    app.kernel.run_pending().await.unwrap();
    let done = shown(&app, id).await;
    assert_eq!(done.status, WorkflowStatus::Completed, "{:?}", done.error);
    assert_eq!(done.output, Some(json!({ "timed_out": false })));
    assert_eq!(status(&app, slow).await, WorkflowStatus::Failed);
}

/// Retrying a failed workflow's dead job goes on where it stopped, by hand
/// and in bulk, for those who may.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retrying_the_dead_job_resumes_the_workflow(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let member = app.member("member").await;
    let kept = || app.state().ext::<Script>().kept.swap(0, Ordering::SeqCst);
    let (id, job) = failed(&app, &pool, None).await;
    assert_eq!(kept(), 1);

    let refused = retry(&app, &member, job).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let unconfirmed = retry(&app, &boss, job).await;
    assert_eq!(
        (unconfirmed.status, unconfirmed.code()),
        (StatusCode::FORBIDDEN, Some("confirmation_required"))
    );
    assert_eq!(status(&app, id).await, WorkflowStatus::Failed);

    app.confirm(&boss).await;
    mend(&app);
    let retried = retry(&app, &boss, job).await;
    assert_eq!(retried.status, StatusCode::NO_CONTENT, "{}", retried.body);
    let again = shown(&app, id).await;
    assert_eq!(again.status, WorkflowStatus::Running);
    assert_eq!((again.error, again.finished_at), (None, None));
    app.kernel.run_pending().await.unwrap();
    let done = shown(&app, id).await;
    assert_eq!(done.status, WorkflowStatus::Completed);
    // The first step's result was kept, not made again.
    assert_eq!((done.output, kept()), (Some(json!(1)), 0));

    let (id, _) = failed(&app, &pool, None).await;
    mend(&app);
    let bulk = app
        .post("/api/v1/admin/jobs/retry-dead", &boss.auth, json!({}))
        .await;
    assert_eq!(bulk.body, json!({ "retried": 1, "skipped_conflict": 0 }));
    assert_eq!(status(&app, id).await, WorkflowStatus::Running);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Completed);
}

/// One workflow per key is active at a time, retried ones among them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_retry_never_makes_two_workflows_of_one_key_active(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let (older, older_job) = failed(&app, &pool, Some("launch-1")).await;
    let (newer, newer_job) = failed(&app, &pool, Some("launch-1")).await;
    let (other, _) = failed(&app, &pool, Some("launch-2")).await;
    // Another dead job of the newer one doesn't stand in its way.
    leftover(&app, newer, "resume:x", "dead", "0").await;
    let retry_dead = || {
        app.post(
            "/api/v1/admin/jobs/retry-dead",
            &boss.auth,
            json!({ "kind": "kernel.workflow_run" }),
        )
    };

    // In bulk, the newer of two has its turn.
    let bulk = retry_dead().await;
    assert_eq!(bulk.status, StatusCode::OK, "{}", bulk.body);
    assert_eq!(bulk.body, json!({ "retried": 3, "skipped_conflict": 1 }));
    assert_eq!(status(&app, older).await, WorkflowStatus::Failed);
    assert_eq!(status(&app, newer).await, WorkflowStatus::Running);
    assert_eq!(status(&app, other).await, WorkflowStatus::Running);
    assert_eq!(jobs_of(&pool, older).await[0].1, "dead");

    // While that one is active the older one stays as it is.
    let bulk = retry_dead().await;
    assert_eq!(bulk.body, json!({ "retried": 0, "skipped_conflict": 1 }));
    let taken = retry(&app, &boss, older_job).await;
    assert_eq!(
        (taken.status, taken.code()),
        (StatusCode::CONFLICT, Some("job_unique_key_taken"))
    );
    // The caller's transaction goes on, without the retry.
    let mut tx = pool.begin().await.unwrap();
    let refused = una_kernel::jobs::retry_one_in(&mut tx, Id::from_raw(older_job))
        .await
        .unwrap();
    assert_eq!(refused, RetryOne::UniqueKeyTaken);
    sqlx::query("DELETE FROM jobs WHERE id = $1")
        .bind(newer_job)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(status(&app, older).await, WorkflowStatus::Failed);
    assert_eq!(jobs_of(&pool, older).await[0].1, "dead");
}

/// A workflow that fails while the dead jobs are being retried is left for
/// the next time, with its job: queued without its workflow, the job would
/// find nothing to do and be gone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_bulk_retry_leaves_what_dies_meanwhile(pool: PgPool) {
    let (app, _) = site(&pool).await;
    let (first, first_job) = failed(&app, &pool, None).await;
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM jobs WHERE id = $1 FOR UPDATE")
        .bind(first_job)
        .execute(&mut *held)
        .await
        .unwrap();
    let (bulk, second) = tokio::join!(
        async {
            let mut tx = pool.begin().await.unwrap();
            let bulk = una_kernel::jobs::retry_dead_in(&mut tx, None)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            bulk
        },
        async {
            una_testkit::blocked(&mut held, 1).await;
            let (second, _) = failed(&app, &pool, None).await;
            held.commit().await.unwrap();
            second
        }
    );
    assert_eq!(bulk.retried, 1);
    assert_eq!(status(&app, first).await, WorkflowStatus::Running);
    assert_eq!(status(&app, second).await, WorkflowStatus::Failed);
    assert_eq!(jobs_of(&pool, second).await[0].1, "dead");
}

/// Another workflow is being started under the key of a failed one while the
/// dead jobs are retried. That one is skipped, and the others go on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_bulk_retry_skips_a_key_taken_meanwhile(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let (keyed, _) = failed(&app, &pool, Some("launch-1")).await;
    let (other, _) = failed(&app, &pool, None).await;

    let mut tx = pool.begin().await.unwrap();
    StartWorkflow::new(&Case::Nap)
        .unwrap()
        .unique_key("launch-1")
        .send(&mut tx, app.state())
        .await
        .unwrap()
        .expect("the key is free");
    let (bulk, ()) = tokio::join!(
        app.post("/api/v1/admin/jobs/retry-dead", &boss.auth, json!({})),
        async {
            una_testkit::blocked(&mut tx, 1).await;
            tx.commit().await.unwrap();
        }
    );
    assert_eq!(bulk.status, StatusCode::OK, "{}", bulk.body);
    assert_eq!(bulk.body, json!({ "retried": 1, "skipped_conflict": 1 }));
    assert_eq!(status(&app, keyed).await, WorkflowStatus::Failed);
    assert_eq!(jobs_of(&pool, keyed).await[0].1, "dead");
    assert_eq!(status(&app, other).await, WorkflowStatus::Running);
}

/// A sleep whose wake job died is over by the time somebody retries it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_dead_wake_job_retried_wakes_the_workflow(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let id = start_keyed(&app, &Case::Nap, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    time_passes(&pool).await;
    let wake = jobs_of(&pool, id).await[0].0;
    worker_dies_with(&app, &pool, wake).await;
    let over = shown(&app, id).await;
    assert_eq!(over.status, WorkflowStatus::Failed);
    assert_eq!(over.wait_step.as_deref(), Some("nap"));

    let retried = retry(&app, &boss, wake).await;
    assert_eq!(retried.status, StatusCode::NO_CONTENT, "{}", retried.body);
    assert_eq!(status(&app, id).await, WorkflowStatus::Waiting);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Completed);
}

/// A sleep lasts as long as it was meant to, also when its queued job is
/// retried by hand.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retrying_a_queued_wake_job_keeps_its_time(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let id = start_keyed(&app, &Case::Nap, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let wake = jobs_of(&pool, id).await[0].0;

    let retried = retry(&app, &boss, wake).await;
    assert_eq!(retried.status, StatusCode::NO_CONTENT, "{}", retried.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Waiting);
    assert_eq!(
        jobs_of(&pool, id).await,
        [(wake, "queued".to_owned(), "wake:nap".to_owned())]
    );

    time_passes(&pool).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Completed);
}

/// What is over for another reason than a dead job stays over.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retrying_a_job_reopens_no_finished_or_cancelled_workflow(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let completed = start_keyed(&app, &Case::Fragile, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let cancelled = start_keyed(&app, &Case::Nap, None).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    workflow::cancel_in(&mut conn, cancelled).await.unwrap();
    drop(conn);
    let refused = start_keyed(&app, &Case::Refused, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    for (id, is) in [
        (completed, WorkflowStatus::Completed),
        (cancelled, WorkflowStatus::Cancelled),
        (refused, WorkflowStatus::Failed),
    ] {
        let job = leftover(&app, id, "start", "dead", "0").await;
        let retried = retry(&app, &boss, job).await;
        assert_eq!(retried.status, StatusCode::NO_CONTENT, "{}", retried.body);
        assert_eq!(status(&app, id).await, is);
        app.kernel.run_pending().await.unwrap();
        assert_eq!(status(&app, id).await, is);
        assert!(jobs_of(&pool, id).await.is_empty());
    }

    // Nor does a job that wasn't dead bring a failed one back.
    let (id, _) = failed(&app, &pool, None).await;
    let job = leftover(&app, id, "wake:waited", "queued", "1 hour").await;
    let retried = retry(&app, &boss, job).await;
    assert_eq!(retried.status, StatusCode::NO_CONTENT, "{}", retried.body);
    assert_eq!(status(&app, id).await, WorkflowStatus::Failed);
}

/// A turn can fail its workflow for good beside a job of an older one that
/// died. Retrying the dead jobs leaves it so, and it doesn't keep its key
/// from one that can go on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_bulk_retry_reopens_only_what_a_dead_job_failed(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let (stopped, _) = failed(&app, &pool, Some("launch-1")).await;
    let refused = start_keyed(&app, &Case::Refused, Some("launch-1"))
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    leftover(&app, refused, "wake:waited", "dead", "0").await;

    let bulk = app
        .post("/api/v1/admin/jobs/retry-dead", &boss.auth, json!({}))
        .await;
    assert_eq!(bulk.body, json!({ "retried": 2, "skipped_conflict": 0 }));
    let over = shown(&app, refused).await;
    assert_eq!(over.status, WorkflowStatus::Failed);
    assert_eq!(over.error.as_deref(), Some("refused for good"));
    assert_eq!(status(&app, stopped).await, WorkflowStatus::Running);
}

/// Forgetting the job a workflow would go on with cancels it, and the
/// record of who did it names the workflow.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn forgetting_a_workflows_job_cancels_it(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let forget = async |job: i64| {
        let gone = app
            .delete(&format!("/api/v1/admin/jobs/{job}"), &boss.auth)
            .await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
        sqlx::query_scalar::<_, Value>(
            "SELECT details FROM admin_audit WHERE action = 'jobs.forget' ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };

    // Waiting out the backoff of a failed step.
    app.state()
        .ext::<Script>()
        .broken
        .store(true, Ordering::SeqCst);
    let backing_off = start_keyed(&app, &Case::Fragile, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    // Asleep.
    let asleep = start_keyed(&app, &Case::Nap, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    for id in [backing_off, asleep] {
        let job = jobs_of(&pool, id).await[0].0;
        let recorded = forget(job).await;
        assert_eq!(recorded["workflow_cancelled"], json!(id));
        let over = shown(&app, id).await;
        assert_eq!(over.status, WorkflowStatus::Cancelled);
        assert!(over.finished_at.is_some());
        assert_eq!((over.wait_step, over.wake_at), (None, None));
    }

    // One left over from a wait that is over, due or not, isn't what a
    // workflow goes on with.
    let id = start_keyed(&app, &Case::Fragile, None).await.unwrap();
    complete_elsewhere(&pool, id, "waited", json!(null)).await;
    for due in ["1 hour", "-1 second"] {
        let job = leftover(&app, id, "wake:waited", "queued", due).await;
        let recorded = forget(job).await;
        assert_eq!(recorded, json!({ "scope": "one" }));
        assert_eq!(status(&app, id).await, WorkflowStatus::Running);
    }

    // A dead one has already failed its workflow.
    let (id, job) = failed(&app, &pool, None).await;
    forget(job).await;
    assert_eq!(status(&app, id).await, WorkflowStatus::Failed);
}

/// Two runs of one step can both finish. The first result stands, also for
/// the run that comes second.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_step_another_run_completed_is_kept(pool: PgPool) {
    let (app, _) = site(&pool).await;
    for fails in [false, true] {
        let id = start_keyed(&app, &Case::Raced { fails }, None)
            .await
            .unwrap();
        app.kernel.run_pending().await.unwrap();
        let step = shown(&app, id).await.steps.remove(0);
        assert_eq!(step.status, WorkflowStepStatus::Completed, "{fails}");
        assert_eq!(step.output, Some(json!("theirs")), "{fails}");
        assert_eq!(step.error, None, "{fails}");
        due_now(&pool).await;
        app.kernel.run_pending().await.unwrap();
        let done = shown(&app, id).await;
        assert_eq!(done.status, WorkflowStatus::Completed, "{fails}");
        assert_eq!(done.output, Some(json!("theirs")), "{fails}");
    }
}

/// A turn that comes to wait for what has arrived meanwhile doesn't take the
/// workflow back to waiting. Its job goes on from there if no other will: the
/// one the arrival queued can have been forgotten while this one ran.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_turn_whose_wait_is_over_goes_on(pool: PgPool) {
    let (app, _) = site(&pool).await;
    let id = start_keyed(&app, &Case::Late, None).await.unwrap();
    worked_until(&app, async || {
        status(&app, id).await == WorkflowStatus::Completed
    })
    .await;
    let done = shown(&app, id).await;
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert_eq!(done.output, Some(json!("arrived")));
    assert!(jobs_of(&pool, id).await.is_empty());
}

/// The same turn while the job the arrival queued is there, waiting to be
/// tried again: it leaves the workflow to that one, which from then on is
/// all the workflow has.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_turn_whose_wait_is_over_leaves_it_to_the_next(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    app.confirm(&boss).await;
    let id = start_keyed(&app, &Case::Late, None).await.unwrap();
    let next = leftover(&app, id, "resume:arrival", "queued", "1 hour").await;
    sqlx::query("UPDATE jobs SET attempts = 1 WHERE id = $1")
        .bind(next)
        .execute(&pool)
        .await
        .unwrap();
    let left = worked_until(&app, async || jobs_of(&pool, id).await.len() == 1).await;
    assert!(left, "{:?}", jobs_of(&pool, id).await);
    assert_eq!(jobs_of(&pool, id).await[0].0, next);
    assert_eq!(status(&app, id).await, WorkflowStatus::Running);

    let gone = app
        .delete(&format!("/api/v1/admin/jobs/{next}"), &boss.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    assert_eq!(status(&app, id).await, WorkflowStatus::Cancelled);
}

/// An older server didn't record that a deadline had passed. The job of a
/// turn it left interrupted finds the wait not over and waits again, for
/// which it needs the key it has itself.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_job_that_waits_again_wakes_the_workflow_again(pool: PgPool) {
    let (app, _) = site(&pool).await;
    let case = Case::Deadline { approval: true };
    let id = start_keyed(&app, &case, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let wake = jobs_of(&pool, id).await[0].0;
    sqlx::query(
        "UPDATE workflows
         SET status = 'running', wait_kind = NULL, wait_step = NULL, wait_digest = NULL,
             wait_payload = NULL, wake_at = NULL",
    )
    .execute(&pool)
    .await
    .unwrap();
    due_now(&pool).await;

    app.kernel.run_pending().await.unwrap();
    assert_eq!(status(&app, id).await, WorkflowStatus::Waiting);
    assert_eq!(
        jobs_of(&pool, id).await,
        [(wake, "queued".to_owned(), "wake:answer".to_owned())]
    );
    let in_time: bool = sqlx::query_scalar(
        "SELECT j.run_at = w.wake_at AND w.wake_at > now() FROM jobs j, workflows w",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(in_time);

    time_passes(&pool).await;
    app.kernel.run_pending().await.unwrap();
    let done = shown(&app, id).await;
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert_eq!(done.output, Some(json!({ "timed_out": true })));
}

/// Asked for the workflows that wait for an approval, the list has none
/// that failed while it did.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_wait_that_failed_is_not_listed_as_waiting(pool: PgPool) {
    let (app, boss) = site(&pool).await;
    let case = Case::Deadline { approval: true };
    let over = start_keyed(&app, &case, None).await.unwrap();
    let waits = start_keyed(&app, &case, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let wake = jobs_of(&pool, over).await[0].0;
    worker_dies_with(&app, &pool, wake).await;
    assert_eq!(status(&app, over).await, WorkflowStatus::Failed);

    let listed = app
        .get("/api/v1/admin/workflows?wait_kind=approval", &boss.auth)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let ids: Vec<&Value> = listed.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["id"])
        .collect();
    assert_eq!(ids, [&json!(waits)]);
}

/// A deadline that has passed stays passed, whatever becomes of the turn
/// that noticed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_timeout_survives_an_interrupted_turn(pool: PgPool) {
    let (app, _) = site(&pool).await;
    for approval in [false, true] {
        let id = start_keyed(&app, &Case::Deadline { approval }, None)
            .await
            .unwrap();
        app.kernel.run_pending().await.unwrap();
        assert_eq!(status(&app, id).await, WorkflowStatus::Waiting);

        time_passes(&pool).await;
        app.state()
            .ext::<Script>()
            .broken
            .store(true, Ordering::SeqCst);
        app.kernel.run_pending().await.unwrap();
        assert_eq!(status(&app, id).await, WorkflowStatus::Running);

        mend(&app);
        due_now(&pool).await;
        app.kernel.run_pending().await.unwrap();
        let done = shown(&app, id).await;
        assert_eq!(done.status, WorkflowStatus::Completed, "{approval}");
        assert_eq!(done.output, Some(json!({ "timed_out": true })));
    }
}
