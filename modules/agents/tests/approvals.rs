//! Deciding an agent's tool call: it runs once however many decide it, a
//! change to how the site is run is made as the approver and never as the
//! agent, and a claim whose process died is ended without running again.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::{AdminModule, StudioSettings};
use una_agents::{AgentsModule, AgentsSettings};
use una_kernel::Module;
use una_testkit::{Auth, Member, Reply, TestApp, racing};

async fn boot(pool: &PgPool, more: Vec<Arc<dyn Module>>) -> (TestApp, Member) {
    let mut modules: Vec<Arc<dyn Module>> = vec![Arc::new(AdminModule), Arc::new(AgentsModule)];
    modules.extend(more);
    let app = TestApp::new(pool, modules).await;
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
    let owner = app.member("owner").await;
    app.grant_studio(&owner, "owner").await;
    app.confirm(&owner).await;
    (app, owner)
}

/// An agent that makes the scripted `model`'s call, run once.
async fn run_agent(app: &TestApp, owner: &Member, model: &str, tool: &str) -> String {
    let provider = app
        .post(
            "/api/v1/admin/agents/providers",
            &owner.auth,
            json!({ "name": "Scripted", "kind": "scripted", "model": model }),
        )
        .await;
    let agent = app
        .post(
            "/api/v1/admin/agents",
            &owner.auth,
            json!({
                "name": "Ops",
                "provider_id": provider.body["id"],
                "tools": [tool],
                "active": true,
            }),
        )
        .await;
    assert_eq!(agent.status, StatusCode::CREATED, "{}", agent.body);
    let id = agent.body["id"].as_str().unwrap().to_owned();
    app.post(
        &format!("/api/v1/admin/agents/{id}/run"),
        &owner.auth,
        json!({ "input": "Go" }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    id
}

async fn newest(app: &TestApp, owner: &Member) -> Value {
    let list = app.get("/api/v1/admin/agents/approvals", &owner.auth).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    list.body["items"][0].clone()
}

async fn decide(app: &TestApp, auth: &Auth, approval: &Value, approved: bool) -> Reply {
    app.post(
        &format!(
            "/api/v1/admin/agents/approvals/{}/decide",
            approval["id"].as_str().unwrap()
        ),
        auth,
        json!({ "digest": approval["digest"], "approved": approved }),
    )
    .await
}

fn refused(reply: &Reply) -> (StatusCode, &str) {
    (reply.status, reply.body["code"].as_str().unwrap_or(""))
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// Sends an approval's call in place of the one the agent made.
async fn ask_for(pool: &PgPool, approval: &Value, tool: &str, input: Value) {
    sqlx::query("UPDATE agent_approvals SET tool_name = $2, input_json = $3 WHERE id = $1")
        .bind(approval["id"].as_str().unwrap().parse::<i64>().unwrap())
        .bind(tool)
        .bind(input.to_string())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE agents SET tools = ARRAY[$1]")
        .bind(tool)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_decisions_at_once_run_the_tool_once_as_the_approver(pool: PgPool) {
    let (app, owner) = boot(&racing(&pool), vec![]).await;
    run_agent(&app, &owner, "propose_config", "config_propose").await;
    let approval = newest(&app, &owner).await;

    // Both read the approval as pending, then meet at its row.
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM agent_approvals FOR UPDATE")
        .execute(&mut *held)
        .await
        .unwrap();
    let release = async {
        let mut met = false;
        for _ in 0..500 {
            let waiting = count(
                &pool,
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'
                   AND query LIKE '%UPDATE agent_approvals%'",
            )
            .await;
            if waiting == 2 {
                met = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        held.commit().await.unwrap();
        met
    };
    let (one, two, met) = tokio::join!(
        decide(&app, &owner.auth, &approval, true),
        decide(&app, &owner.auth, &approval, true),
        release,
    );
    assert!(met, "the two decisions never met");
    let (won, lost) = if one.status == StatusCode::OK {
        (one, two)
    } else {
        (two, one)
    };
    assert_eq!(won.status, StatusCode::OK, "{}", won.body);
    assert_eq!(won.body["status"], "approved");
    assert_eq!(won.body["run_error"], Value::Null);
    assert_eq!(
        refused(&lost),
        (StatusCode::CONFLICT, "approval_not_pending")
    );

    let owner_id = owner.account_id.get();
    let made_by: Vec<Option<i64>> = sqlx::query_scalar("SELECT created_by FROM config_revisions")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(made_by, [Some(owner_id)]);
    // The decision and the change it made are both the approver's in the log.
    let logged: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT action, account_id FROM admin_audit
         WHERE action = 'agents.approval.decide' OR action LIKE '%revision%' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert_eq!(logged[0].0, "agents.approval.decide");
    assert!(logged.iter().all(|(_, by)| *by == Some(owner_id)));
    assert_eq!(
        count(
            &pool,
            "SELECT high_severity_actions::bigint FROM agent_budget_usage"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM agent_runs WHERE status = 'done'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_may_not_decide_leaves_the_approval_pending(pool: PgPool) {
    let (app, owner) = boot(&pool, vec![]).await;
    run_agent(&app, &owner, "propose_config", "config_propose").await;
    let approval = newest(&app, &owner).await;
    // Installing a pack takes `studio.apps`, which an operator doesn't hold.
    ask_for(
        &pool,
        &approval,
        "pack_install",
        json!({ "id": "1", "digest": "a".repeat(64) }),
    )
    .await;

    let member = app.member("member").await;
    app.confirm(&member).await;
    let operator = app.member("operator").await;
    app.grant_studio(&operator, "operator").await;
    let unconfirmed = decide(&app, &operator.auth, &approval, true).await;
    app.confirm(&operator).await;
    for (reply, expected) in [
        (
            decide(&app, &Auth::None, &approval, true).await,
            StatusCode::UNAUTHORIZED,
        ),
        (
            decide(&app, &member.auth, &approval, true).await,
            StatusCode::FORBIDDEN,
        ),
        (unconfirmed, StatusCode::FORBIDDEN),
    ] {
        assert_eq!(reply.status, expected, "{}", reply.body);
    }
    let without = decide(&app, &operator.auth, &approval, true).await;
    assert_eq!(
        refused(&without),
        (StatusCode::FORBIDDEN, "permission_denied")
    );

    // Nor does a decision the day's ceiling refuses use the approval up.
    app.state()
        .settings()
        .update(
            app.state().db(),
            AgentsSettings {
                daily_high_severity_limit: 0,
                ..AgentsSettings::default()
            },
        )
        .await
        .unwrap();
    let over = decide(&app, &owner.auth, &approval, true).await;
    assert_eq!(
        refused(&over),
        (StatusCode::CONFLICT, "agent_high_severity_limit")
    );
    assert_eq!(newest(&app, &owner).await["status"], "pending");
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM admin_audit WHERE action = 'agents.approval.decide'"
        )
        .await,
        0
    );
    // An operator may still turn it down.
    let rejected = decide(&app, &operator.auth, &approval, false).await;
    assert_eq!(rejected.body["status"], "rejected", "{}", rejected.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tool_that_fails_says_so_and_is_not_run_again(pool: PgPool) {
    let (app, owner) = boot(&pool, vec![]).await;
    run_agent(&app, &owner, "propose_config", "config_propose").await;
    let approval = newest(&app, &owner).await;
    ask_for(
        &pool,
        &approval,
        "config_propose",
        json!({ "title": "Broken", "operations": [{ "kind": "nothing_like_it" }] }),
    )
    .await;
    let failed = decide(&app, &owner.auth, &approval, true).await;
    assert_eq!(failed.status, StatusCode::OK, "{}", failed.body);
    assert_eq!(failed.body["status"], "approved");
    let why = failed.body["run_error"].as_str().unwrap();
    assert!(why.starts_with("The site refused (4"), "{why}");
    let again = decide(&app, &owner.auth, &approval, true).await;
    assert_eq!(
        refused(&again),
        (StatusCode::CONFLICT, "approval_not_pending")
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_approved_post_is_the_agents_own(pool: PgPool) {
    let (app, owner) = boot(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await;
    let rule = app
        .post(
            "/api/v1/admin/agents/rules",
            &owner.auth,
            json!({
                "name": "Posts wait",
                "mode": "enforced",
                "kind": "require_approval_tool",
                "config_json": "{\"tool\":\"post_to_feed\"}",
            }),
        )
        .await;
    assert_eq!(rule.status, StatusCode::CREATED, "{}", rule.body);
    run_agent(&app, &owner, "post_denied_phrase", "post_to_feed").await;
    let approval = newest(&app, &owner).await;
    let done = decide(&app, &owner.auth, &approval, true).await;
    assert_eq!(done.body["run_error"], Value::Null, "{}", done.body);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM content c JOIN agents a ON a.profile_id = c.author_id"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_claim_left_behind_is_ended_and_never_run(pool: PgPool) {
    let (app, owner) = boot(&pool, vec![]).await;
    run_agent(&app, &owner, "propose_config", "config_propose").await;
    let approval = newest(&app, &owner).await;
    let settle = || async {
        sqlx::query(
            "INSERT INTO jobs (id, kind, payload) VALUES ($1, 'agents.settle_approvals', 'null')",
        )
        .bind(app.state().new_id().unwrap().get())
        .execute(&pool)
        .await
        .unwrap();
        app.kernel.run_pending().await.unwrap();
        newest(&app, &owner).await
    };
    sqlx::query("UPDATE agent_approvals SET status = 'running', decided_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    // One that may still be running is left alone, and can't be decided.
    assert_eq!(settle().await["status"], "running");
    assert_eq!(
        refused(&decide(&app, &owner.auth, &approval, true).await),
        (StatusCode::CONFLICT, "approval_not_pending")
    );
    sqlx::query("UPDATE agent_approvals SET decided_at = now() - interval '16 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    let ended = settle().await;
    assert_eq!(ended["status"], "approved");
    assert!(
        ended["run_error"]
            .as_str()
            .unwrap()
            .contains("Check whether it took effect"),
        "{ended}"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM config_revisions").await,
        0
    );
}

/// The chat a run was for can be erased with its account while the approved
/// tool still runs, or once it was given up on: what the tool answers then
/// isn't kept on the run.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erased_chats_run_keeps_no_late_answer(pool: PgPool) {
    let (app, owner) = boot(&pool, vec![]).await;
    run_agent(&app, &owner, "propose_config", "config_propose").await;
    let approval = newest(&app, &owner).await;
    sqlx::query("UPDATE agent_runs SET trigger = 'chat', thread_id = NULL, output = ''")
        .execute(&pool)
        .await
        .unwrap();
    let decided = decide(&app, &owner.auth, &approval, true).await;
    assert_eq!(decided.status, StatusCode::OK, "{}", decided.body);
    let kept: (String, String, Option<String>) =
        sqlx::query_as("SELECT status::text, output, error FROM agent_runs WHERE id = $1")
            .bind(approval["run_id"].as_str().unwrap().parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept, ("done".into(), String::new(), None));
}
