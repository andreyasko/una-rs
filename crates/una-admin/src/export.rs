//! `studio.json` in a member's export: the Studio apps the account keeps at
//! hand. What it did in Studio is in `audit.json`.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct StudioExport;

impl ExportSource for StudioExport {
    fn name(&self) -> &'static str {
        "studio"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let bookmarks = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'app', app, 'since', created_at
                   ) ORDER BY created_at, app), '[]') AS "rows!"
                   FROM studio_bookmarks WHERE account_id = $1"#,
                scope.account.get(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "bookmarks": bookmarks }),
                ..ExportPart::default()
            })
        })
    }
}
