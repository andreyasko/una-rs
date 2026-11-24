//! `albums.json` in a member's export: the whole text of each album the
//! account's profiles made (the card in `content.json` has an excerpt).
//! What is in an album is in `file_items.json`, by album.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct AlbumsExport;

impl ExportSource for AlbumsExport {
    fn name(&self) -> &'static str {
        "albums"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let albums = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', a.id::text, 'title', a.title, 'text_html', a.text_html
                   ) ORDER BY a.id), '[]') AS "rows!"
                   FROM albums a JOIN content i ON i.id = a.id
                   WHERE i.author_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "albums": albums }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
