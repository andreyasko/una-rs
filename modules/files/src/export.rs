//! `file_items.json` in a member's export: the whole text of each photo, video
//! and file item the account's profiles posted (the card in `content.json`
//! has an excerpt), with its upload and album. The three kinds share one
//! table, so the files module alone installs it.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct FileItemsExport;

impl ExportSource for FileItemsExport {
    fn name(&self) -> &'static str {
        "file_items"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let items = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', f.id::text, 'kind', i.kind, 'title', f.title, 'text_html', f.text_html,
                       'upload', f.media_id::text, 'embed_url', f.embed_url,
                       'album', f.album_id::text, 'album_position', f.album_position
                   ) ORDER BY f.id), '[]') AS "rows!"
                   FROM file_items f JOIN content i ON i.id = f.id
                   WHERE i.author_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "items": items }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
