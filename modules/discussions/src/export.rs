//! `discussions.json` in a member's export: the whole of each discussion
//! the account's profiles started (their replies are comments, in
//! `content.json`), the discussions they follow, and how far they have read
//! in each they opened.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct DiscussionsExport;

impl ExportSource for DiscussionsExport {
    fn name(&self) -> &'static str {
        "discussions"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let profiles = scope.profile_ids();
            let started = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', d.id::text, 'title', d.title, 'body_html', d.body_html,
                       'category', c.name, 'pinned_at', d.pinned_at, 'locked_at', d.locked_at,
                       'resolved_at', d.resolved_at, 'answer', d.answer_id::text
                   ) ORDER BY d.id), '[]') AS "rows!"
                   FROM discussions d JOIN content i ON i.id = d.id
                   LEFT JOIN discussion_categories c ON c.id = d.category_id
                   WHERE i.author_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let following = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'discussion', discussion_id::text, 'since', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM discussion_subscriptions WHERE profile_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            // As their conversations say what they have read up to.
            let read = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'discussion', discussion_id::text,
                       'up_to', nullif(last_read_id, 0)::text, 'at', read_at
                   ) ORDER BY read_at), '[]') AS "rows!"
                   FROM discussion_reads WHERE profile_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({
                    "discussions": started,
                    "following": following,
                    "read": read,
                }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
