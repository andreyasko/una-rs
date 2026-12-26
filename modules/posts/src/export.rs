//! `posts.json` in a member's export: the whole of each post the account's
//! profiles wrote (the card in `content.json` has its summary only), and
//! its earlier versions, which its author can read in the app too.

use futures::TryStreamExt;
use futures::future::BoxFuture;
use una_core::{Id, Result};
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
            let profiles = scope.profile_ids();
            let posts = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', p.id::text, 'title', p.title, 'summary', p.summary,
                       'body_html', p.body_html, 'cover', p.cover_media_id::text,
                       'category', c.name, 'revision', p.revision
                   ) ORDER BY p.id), '[]') AS "rows!"
                   FROM posts p JOIN content i ON i.id = p.id
                   LEFT JOIN post_categories c ON c.id = p.category_id
                   WHERE i.author_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(state.db().rw())
            .await?;
            let (revisions, people) = earlier_versions(state, &profiles).await?;
            Ok(ExportPart {
                data: serde_json::json!({ "posts": posts, "earlier_versions": revisions }),
                people,
                files: Vec::new(),
            })
        })
    }
}

/// Every version of `profiles`' posts but the ones that stand, and who saved
/// them (a moderator may have). Each is a whole body, so the rows are
/// streamed, never gathered into one value in the database.
async fn earlier_versions(
    state: &AppState,
    profiles: &[i64],
) -> Result<(Vec<serde_json::Value>, Vec<Id>)> {
    let mut versions = Vec::new();
    let mut editors = Vec::new();
    let mut rows = sqlx::query!(
        r#"SELECT r.editor_id AS "editor: Id", jsonb_build_object(
                       'post', r.post_id::text, 'revision', r.revision,
                       'editor', r.editor_id::text, 'title', r.title, 'summary', r.summary,
                       'body_html', r.body_html, 'at', r.created_at
                   ) AS "row!"
                   FROM post_revisions r
                   JOIN posts p ON p.id = r.post_id
                   JOIN content i ON i.id = r.post_id
                   WHERE i.author_id = ANY($1) AND r.revision <> p.revision
                   ORDER BY r.post_id, r.revision"#,
        profiles,
    )
    .fetch(state.db().rw());
    while let Some(row) = rows.try_next().await? {
        if let Some(editor) = row.editor
            && !editors.contains(&editor)
        {
            editors.push(editor);
        }
        versions.push(row.row);
    }
    drop(rows);
    Ok((versions, editors))
}
