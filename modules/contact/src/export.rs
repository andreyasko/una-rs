//! `contact.json` in a member's export: what the account wrote to the site
//! while signed in, for as long as it is kept.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct ContactExport;

impl ExportSource for ContactExport {
    fn name(&self) -> &'static str {
        "contact"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let messages = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', id::text, 'name', name, 'email', email, 'subject', subject,
                       'body', body, 'created_at', created_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM contact_messages WHERE account_id = $1"#,
                scope.account.get(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "messages": messages }),
                ..ExportPart::default()
            })
        })
    }
}
