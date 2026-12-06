//! Durable workflows (`una_kernel::workflow`) and Studio workflow admin API:
//! deterministic step replay, non-blocking sleeps, event signals & timeouts,
//! digest-bound approvals, cancellation, unique-key deduplication, confirmation,
//! and audit logging.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_kernel::workflow::{
    self, ApprovalOutcome, StartWorkflow, WaitOutcome, Workflow, WorkflowContext, WorkflowResult,
    WorkflowStatus,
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
    assert_eq!(overview.body["registered_kinds"], json!(["demo.pipeline"]));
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
