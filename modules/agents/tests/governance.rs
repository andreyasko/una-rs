#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::{AdminModule, StudioSettings};
use una_agents::{AgentsModule, AgentsSettings};
use una_testkit::TestApp;

async fn boot(pool: &PgPool) -> TestApp {
    let app = TestApp::new(pool, vec![Arc::new(AdminModule), Arc::new(AgentsModule)]).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..StudioSettings::default()
            },
        )
        .await
        .unwrap();
    app
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn scripted_parallel_reads_rules_approvals_budget_and_emergency_stop(pool: PgPool) {
    let app = boot(&pool).await;
    let owner = app.member("owner").await;
    app.grant_studio(&owner, "owner").await;
    app.confirm(&owner).await;

    // 1. Tool catalog exposes fixed severity and personal_data flags.
    let tools_reply = app.get("/api/v1/admin/agents/tools", &owner.auth).await;
    assert_eq!(tools_reply.status, StatusCode::OK);
    let tools = tools_reply.body.as_array().unwrap();
    let propose = tools
        .iter()
        .find(|t| t["name"] == "config_propose")
        .unwrap();
    assert_eq!(propose["severity"], "high");
    assert_eq!(propose["personal_data"], false);

    // 2. Compiled enforced rules refuse uncompilable kinds, accept valid ones.
    let bad_rule = app
        .post(
            "/api/v1/admin/agents/rules",
            &owner.auth,
            json!({
                "name": "Uncompilable rule",
                "mode": "enforced",
                "kind": "please_be_nice",
                "config_json": "{}"
            }),
        )
        .await;
    assert_eq!(
        bad_rule.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        bad_rule.body
    );

    let deny_rule = app
        .post(
            "/api/v1/admin/agents/rules",
            &owner.auth,
            json!({
                "name": "Block secret leaks",
                "mode": "enforced",
                "kind": "deny_pattern",
                "config_json": "{\"substring\":\"secret\"}"
            }),
        )
        .await;
    assert_eq!(deny_rule.status, StatusCode::CREATED, "{}", deny_rule.body);
    let deny_rule_id = deny_rule.body["id"].as_str().unwrap().to_owned();

    let adv_rule = app
        .post(
            "/api/v1/admin/agents/rules",
            &owner.auth,
            json!({
                "name": "Friendly tone",
                "mode": "advisory",
                "kind": "advisory",
                "config_json": "{}",
                "guidance": "Keep responses brief and constructive."
            }),
        )
        .await;
    assert_eq!(adv_rule.status, StatusCode::CREATED, "{}", adv_rule.body);

    // 3. Create Scripted providers (zero network, zero cost).
    let p_reads = app
        .post(
            "/api/v1/admin/agents/providers",
            &owner.auth,
            json!({ "name": "Scripted Reads", "kind": "scripted", "model": "parallel_reads" }),
        )
        .await;
    assert_eq!(p_reads.status, StatusCode::CREATED, "{}", p_reads.body);
    let p_reads_id = p_reads.body["id"].as_str().unwrap().to_owned();

    let p_propose = app
        .post(
            "/api/v1/admin/agents/providers",
            &owner.auth,
            json!({ "name": "Scripted Propose", "kind": "scripted", "model": "propose_config" }),
        )
        .await;
    assert_eq!(p_propose.status, StatusCode::CREATED, "{}", p_propose.body);
    let p_propose_id = p_propose.body["id"].as_str().unwrap().to_owned();

    let p_denied = app
        .post(
            "/api/v1/admin/agents/providers",
            &owner.auth,
            json!({ "name": "Scripted Denied", "kind": "scripted", "model": "post_denied_phrase" }),
        )
        .await;
    assert_eq!(p_denied.status, StatusCode::CREATED, "{}", p_denied.body);
    let p_denied_id = p_denied.body["id"].as_str().unwrap().to_owned();

    // 4. Parallel read-only tool fan-out + budget settlement.
    let a_reads = app
        .post(
            "/api/v1/admin/agents",
            &owner.auth,
            json!({
                "name": "Reader Bot",
                "provider_id": p_reads_id,
                "tools": ["recent_posts", "search"],
                "active": true
            }),
        )
        .await;
    assert_eq!(a_reads.status, StatusCode::CREATED, "{}", a_reads.body);
    let a_reads_id = a_reads.body["id"].as_str().unwrap().to_owned();

    let run_req = app
        .post(
            &format!("/api/v1/admin/agents/{a_reads_id}/run"),
            &owner.auth,
            json!({ "input": "Summarize recent site activity" }),
        )
        .await;
    assert_eq!(run_req.status, StatusCode::ACCEPTED);
    app.kernel.run_pending().await.unwrap();

    let runs = app
        .get(
            &format!("/api/v1/admin/agents/{a_reads_id}/runs"),
            &owner.auth,
        )
        .await;
    assert_eq!(runs.status, StatusCode::OK);
    let last_run = &runs.body["items"][0];
    assert_eq!(last_run["status"], "done");
    let calls = last_run["tool_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["parallel"], true);
    assert_eq!(calls[1]["parallel"], true);

    let ov = app.get("/api/v1/admin/agents/oversight", &owner.auth).await;
    assert_eq!(ov.status, StatusCode::OK);
    assert!(ov.body["used_tokens_today"].as_i64().unwrap() > 0);
    assert_eq!(ov.body["enforced_rules"], 1);
    assert_eq!(ov.body["advisory_rules"], 1);

    // 5. Enforced deny_pattern blocks write tool call before reaching the API.
    let a_denied = app
        .post(
            "/api/v1/admin/agents",
            &owner.auth,
            json!({
                "name": "Leaky Bot",
                "provider_id": p_denied_id,
                "tools": ["post_to_feed"],
                "active": true
            }),
        )
        .await;
    let a_denied_id = a_denied.body["id"].as_str().unwrap().to_owned();
    let _ = app
        .post(
            &format!("/api/v1/admin/agents/{a_denied_id}/run"),
            &owner.auth,
            json!({ "input": "Post now" }),
        )
        .await;
    app.kernel.run_pending().await.unwrap();
    let denied_runs = app
        .get(
            &format!("/api/v1/admin/agents/{a_denied_id}/runs"),
            &owner.auth,
        )
        .await;
    let blocked_call = &denied_runs.body["items"][0]["tool_calls"][0];
    assert_eq!(blocked_call["ok"], false);
    assert!(
        blocked_call["blocked"]
            .as_str()
            .unwrap()
            .contains("Block secret leaks")
    );

    // 6. High-severity `config_propose` pauses for digest-bound approval with dry-run rehearsal.
    let a_propose = app
        .post(
            "/api/v1/admin/agents",
            &owner.auth,
            json!({
                "name": "Ops Agent",
                "provider_id": p_propose_id,
                "tools": ["config_propose"],
                "active": true
            }),
        )
        .await;
    let a_propose_id = a_propose.body["id"].as_str().unwrap().to_owned();
    let _ = app
        .post(
            &format!("/api/v1/admin/agents/{a_propose_id}/run"),
            &owner.auth,
            json!({ "input": "Lock down signup" }),
        )
        .await;
    app.kernel.run_pending().await.unwrap();

    let approvals = app
        .get("/api/v1/admin/agents/approvals?status=pending", &owner.auth)
        .await;
    assert_eq!(approvals.status, StatusCode::OK);
    let pending = &approvals.body["items"][0];
    assert_eq!(pending["tool_name"], "config_propose");
    assert_eq!(pending["severity"], "high");
    assert!(
        pending["rehearsal_summary"]
            .as_str()
            .unwrap()
            .contains("Dry-run valid")
    );
    let approval_id = pending["id"].as_str().unwrap().to_owned();
    let digest = pending["digest"].as_str().unwrap().to_owned();

    // Wrong digest is refused with 409 approval_digest_mismatch.
    let bad_decide = app
        .post(
            &format!("/api/v1/admin/agents/approvals/{approval_id}/decide"),
            &owner.auth,
            json!({ "digest": "e".repeat(64), "approved": false }),
        )
        .await;
    assert_eq!(bad_decide.status, StatusCode::CONFLICT);
    assert_eq!(bad_decide.body["code"], "approval_digest_mismatch");

    // Reject with exact digest succeeds and records audit.
    let rejected = app
        .post(
            &format!("/api/v1/admin/agents/approvals/{approval_id}/decide"),
            &owner.auth,
            json!({ "digest": digest, "approved": false, "note": "Not during beta" }),
        )
        .await;
    assert_eq!(rejected.status, StatusCode::OK, "{}", rejected.body);
    assert_eq!(rejected.body["status"], "rejected");

    // 7. Global Emergency Stop halts pending approvals and blocks new runs.
    let _ = app
        .post(
            &format!("/api/v1/admin/agents/{a_propose_id}/run"),
            &owner.auth,
            json!({ "input": "Lock down again" }),
        )
        .await;
    app.kernel.run_pending().await.unwrap();
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool)
        .await
        .unwrap();
    listener.listen("una_realtime").await.unwrap();
    let stop = app
        .post(
            "/api/v1/admin/agents/emergency-stop",
            &owner.auth,
            json!({ "stopped": true, "reason": "Incident drill" }),
        )
        .await;
    assert_eq!(stop.status, StatusCode::OK, "{}", stop.body);
    assert_eq!(stop.body["emergency_stop"], true);
    assert_eq!(stop.body["pending_approvals"], 0);
    // Clients are told that something changed, and then what holds.
    let hint = async {
        loop {
            let heard = listener.recv().await.unwrap();
            let sent: serde_json::Value = serde_json::from_str(heard.payload()).unwrap();
            if sent["type"] == "config.changed" {
                return sent["broadcast"].clone();
            }
        }
    };
    let hint = tokio::time::timeout(std::time::Duration::from_secs(5), hint).await;
    assert_eq!(hint.expect("no config.changed was sent"), true);
    let told = async || {
        let config = app
            .get("/api/v1/configuration/client", &una_testkit::Auth::None)
            .await;
        config.body["features"]["member_agents_enabled"].clone()
    };
    assert_eq!(told().await, false);

    let blocked_run = app
        .post(
            &format!("/api/v1/admin/agents/{a_reads_id}/run"),
            &owner.auth,
            json!({ "input": "Should be stopped" }),
        )
        .await;
    assert_eq!(blocked_run.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(blocked_run.body["code"], "agent_stopped");

    // Release Emergency Stop and verify rule deletion works.
    let resume = app
        .post(
            "/api/v1/admin/agents/emergency-stop",
            &owner.auth,
            json!({ "stopped": false }),
        )
        .await;
    assert_eq!(resume.status, StatusCode::OK);
    assert_eq!(resume.body["emergency_stop"], false);
    assert_eq!(told().await, true);

    // 8. Daily budget ceiling refuses runs once exhausted.
    app.state()
        .settings()
        .update(
            app.state().db(),
            AgentsSettings {
                daily_token_budget: 1_000,
                ..AgentsSettings::default()
            },
        )
        .await
        .unwrap();
    sqlx::query("UPDATE agent_budget_usage SET reserved_tokens = 1000")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    let _ = app
        .post(
            &format!("/api/v1/admin/agents/{a_reads_id}/run"),
            &owner.auth,
            json!({ "input": "Over budget" }),
        )
        .await;
    // Job catches budget exhaustion cleanly or marks run failed with agent_budget_exceeded.
    let _ = app.kernel.run_pending().await;
    let budget_runs = app
        .get(
            &format!("/api/v1/admin/agents/{a_reads_id}/runs"),
            &owner.auth,
        )
        .await;
    assert_eq!(budget_runs.body["items"][0]["status"], "failed");

    let del = app
        .delete(
            &format!("/api/v1/admin/agents/rules/{deny_rule_id}"),
            &owner.auth,
        )
        .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
}
