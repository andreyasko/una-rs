//! `agents.json` in a member's export: the account's conversations with
//! the site's agents, as the chat shows them to the person (`GET
//! /agents/{id}/threads/{thread}`): each thread's agent, title and dates,
//! and its messages' text, theirs and the agent's. What tools were called
//! and what they answered stay out: that is what the agent read as its own
//! profile, never shown in the chat. Nor are the agents' instructions or
//! their runs the person's.
//!
//! The messages are one statement whose rows are streamed, however long
//! the threads.

use futures::TryStreamExt;
use futures::future::BoxFuture;
use serde_json::json;
use una_core::{Id, Result};
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct AgentsExport;

impl ExportSource for AgentsExport {
    fn name(&self) -> &'static str {
        "agents"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let account = scope.account.get();
            let threads = sqlx::query!(
                r#"SELECT t.id AS "id: Id", t.title, t.created_at, t.updated_at,
                          a.id AS "agent_id: Id", a.name AS agent_name, a.profile_id AS "agent_profile: Id"
                   FROM agent_threads t JOIN agents a ON a.id = t.agent_id
                   WHERE t.account_id = $1 ORDER BY t.id"#,
                account,
            )
            .fetch_all(db)
            .await?;
            let mut said: std::collections::HashMap<Id, Vec<serde_json::Value>> =
                std::collections::HashMap::new();
            let mut rows = sqlx::query!(
                r#"SELECT m.thread_id AS "thread_id: Id", m.role, m.content, m.created_at
                   FROM agent_messages m JOIN agent_threads t ON t.id = m.thread_id
                   WHERE t.account_id = $1 ORDER BY m.thread_id, m.id"#,
                account,
            )
            .fetch(db);
            while let Some(row) = rows.try_next().await? {
                if let Some(text) = crate::provider::turn_text(row.content) {
                    said.entry(row.thread_id).or_default().push(json!({
                        "role": row.role,
                        "text": text,
                        "created_at": row.created_at,
                    }));
                }
            }
            drop(rows);
            let people = threads.iter().map(|t| t.agent_profile).collect();
            let threads: Vec<serde_json::Value> = threads
                .into_iter()
                .map(|t| {
                    json!({
                        "id": t.id,
                        "agent": { "id": t.agent_id, "name": t.agent_name, "profile": t.agent_profile },
                        "title": t.title,
                        "created_at": t.created_at,
                        "updated_at": t.updated_at,
                        "messages": said.remove(&t.id).unwrap_or_default(),
                    })
                })
                .collect();
            Ok(ExportPart {
                data: json!({ "threads": threads }),
                people,
                files: Vec::new(),
            })
        })
    }
}
