//! `posts.json` in a member's export: the whole of each post the account's
//! profiles wrote (the card in `content.json` has its summary only).

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct PostsExport;

impl ExportSource for PostsExport {
    fn name(&self) -> &'static str {
        "posts"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let posts = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', p.id::text, 'title', p.title, 'summary', p.summary,
                       'body_html', p.body_html, 'cover', p.cover_media_id::text,
                       'category', c.name, 'revision', p.revision
                   ) ORDER BY p.id), '[]') AS "rows!"
                   FROM posts p JOIN content i ON i.id = p.id
                   LEFT JOIN post_categories c ON c.id = p.category_id
                   WHERE i.author_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "posts": posts }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
