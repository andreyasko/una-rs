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
use una_admin::StudioSettings;
use una_core::Id;
use una_kernel::workflow::{
    self, ApprovalOutcome, StartWorkflow, WaitOutcome, Workflow, WorkflowContext, WorkflowDetail,
    WorkflowResult, WorkflowStatus, WorkflowStepStatus,
};
use una_kernel::{Manifest, Module, Registrar};
use una_testkit::{Member, TestApp};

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

fn mend(app: &TestApp) {
    app.state()
        .ext::<Script>()
        .broken
        .store(false, Ordering::SeqCst);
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
/// workflow back to waiting, so that the next turn goes on. Here that is
/// the job's second delivery.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_late_suspension_changes_nothing(pool: PgPool) {
    let (app, _) = site(&pool).await;
    let id = start_keyed(&app, &Case::Late, None).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let done = shown(&app, id).await;
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert_eq!(done.output, Some(json!("arrived")));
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
