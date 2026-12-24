//! Agent chats go with the account that held them: the threads, their
//! messages and the logs of their runs. What staff decided stays.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::AdminModule;
use una_agents::AgentsModule;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![Arc::new(AdminModule), Arc::new(AgentsModule)]).await
}

async fn run(pool: &PgPool, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// An agent and, for each of `who` in turn, two chats of theirs: runs
/// `n1` (no approval) and `n2`, whose tool waits for a decision (`n` the
/// person's number). And run 99, nobody's.
async fn chats(pool: &PgPool, agent: &Member, who: &[&Member]) {
    run(
        pool,
        &format!(
            "INSERT INTO agent_providers (id, name, kind, model) VALUES (1, 'None', 'scripted', 'none');
             INSERT INTO agents (id, name, profile_id, session_token, provider_id)
             VALUES (2, 'Helper', {}, 'x', 1);
             INSERT INTO agent_threads (id, agent_id, title) VALUES (99, 2, 'An event');
             INSERT INTO agent_runs (id, agent_id, trigger, thread_id, input) VALUES (99, 2, 'event', 99, 'Event')",
            agent.profile_id
        ),
    )
    .await;
    for (n, member) in (1..).zip(who) {
        for id in [n * 10 + 1, n * 10 + 2] {
            run(
                pool,
                &format!(
                    "INSERT INTO agent_threads (id, agent_id, account_id, title)
                     VALUES ({id}, 2, {}, 'My health');
                     INSERT INTO agent_messages (id, thread_id, role, content)
                     VALUES ({id}, {id}, 'user', '{{\"text\": \"My health\"}}');
                     INSERT INTO agent_runs (id, agent_id, trigger, thread_id, status, input, output, tool_calls, error)
                     VALUES ({id}, 2, 'chat', {id}, 'done', 'My health', 'I see', '[{{\"tool\": \"x\"}}]', 'why')",
                    member.account_id
                ),
            )
            .await;
        }
        run(
            pool,
            &format!(
                "INSERT INTO agent_approvals (id, run_id, agent_id, tool_name, severity, input_json, digest)
                 VALUES ({0}, {0}, 2, 'config_propose', 'high', '{{}}', repeat('a', 64))",
                n * 10 + 2
            ),
        )
        .await;
    }
}

async fn ids(pool: &PgPool, table: &str) -> Vec<i64> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} ORDER BY id"
    )))
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn delete(app: &TestApp, who: &Member) {
    app.post(
        "/api/v1/me/delete",
        &who.auth,
        json!({ "current_password": "a long passphrase" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn chats_go_with_the_account(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, helper) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("helper").await,
    );
    chats(&pool, &helper, &[&ana, &bob]).await;
    delete(&app, &ana).await;
    // What nobody decided goes with its run; Bob's and the event's stay.
    for table in ["agent_threads", "agent_messages", "agent_runs"] {
        let kept = ids(&pool, table).await;
        let expected: &[i64] = match table {
            "agent_messages" => &[21, 22],
            _ => &[21, 22, 99],
        };
        assert_eq!(kept, expected, "{table}");
    }
    assert_eq!(ids(&pool, "agent_approvals").await, [22]);
}

/// A decision is staff's record: it stays with what was decided, and its
/// run with nothing the person said. A tool that is still running is let
/// end first.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_decision_stays_without_the_chat(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, helper) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("helper").await,
    );
    chats(&pool, &helper, &[&ana, &bob]).await;
    run(
        &pool,
        "UPDATE agent_approvals SET status = 'rejected', decision_note = 'No', decided_at = now() WHERE id = 12;
         UPDATE agent_approvals SET status = 'running', decided_at = now() WHERE id = 22",
    )
    .await;
    delete(&app, &ana).await;
    delete(&app, &bob).await;

    assert_eq!(ids(&pool, "agent_messages").await, Vec::<i64>::new());
    assert_eq!(ids(&pool, "agent_approvals").await, [12, 22]);
    assert_eq!(ids(&pool, "agent_runs").await, [12, 22, 99]);
    let said = async |id: i64| -> (Option<i64>, String, String, String, Option<String>) {
        sqlx::query_as(
            "SELECT thread_id, input, output, tool_calls::text, error FROM agent_runs WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let nothing = (None, String::new(), String::new(), "[]".to_owned(), None);
    assert_eq!(said(12).await, nothing);
    let decision: (String, String, String) = sqlx::query_as(
        "SELECT status::text, decision_note, digest FROM agent_approvals WHERE id = 12",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(decision, ("rejected".into(), "No".into(), "a".repeat(64)));

    // The tool ends and writes what it answered; the run is blanked after.
    run(
        &pool,
        "UPDATE agent_approvals SET status = 'approved' WHERE id = 22;
         UPDATE agent_runs SET output = 'What the tool said' WHERE id = 22;
         UPDATE jobs SET run_at = now() WHERE kind = 'agents.erase_account'",
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(said(22).await, nothing);
    assert_eq!(ids(&pool, "agent_threads").await, [99]);
}
