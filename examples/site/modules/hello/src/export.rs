//! `hello.json` in a member's export: the greetings their profiles left.
//! What a module keeps of a member goes in the copy they can ask for, or is
//! left out on purpose: the site's `export_is_declared` test says which.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct HelloExport;

impl ExportSource for HelloExport {
    fn name(&self) -> &'static str {
        "hello"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let greetings = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', id::text, 'profile', profile_id::text, 'body', body,
                       'created_at', created_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM hello_greetings WHERE profile_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "greetings": greetings }),
                ..ExportPart::default()
            })
        })
    }
}
