//! `type_items.json` in a member's export: the whole of each item of a
//! custom type the account's profiles made. The card in `content.json` has
//! its title and summary; what they filled in is the type's own fields.

use futures::future::BoxFuture;
use una_core::{Id, Result};
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct TypeItemsExport;

impl ExportSource for TypeItemsExport {
    fn name(&self) -> &'static str {
        "type_items"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let profiles = scope.profile_ids();
            // A type may be switched off, or have lost a field since the
            // item was saved: what they filled in is still theirs.
            let items = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', t.id::text, 'type', t.type_key, 'type_version', t.manifest_version,
                       'title', t.title, 'summary', t.summary, 'fields', t.data
                   ) ORDER BY t.id), '[]') AS "rows!"
                   FROM type_items t JOIN content i ON i.id = t.id
                   WHERE i.author_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            // The profiles a field names, by the version each item was
            // saved under, which says which of its fields name one.
            let people = sqlx::query_scalar!(
                r#"SELECT DISTINCT t.data ->> (f.spec ->> 'name') AS "id!"
                   FROM type_items t
                   JOIN content i ON i.id = t.id
                   JOIN type_manifests m ON m.type_key = t.type_key AND m.version = t.manifest_version
                   CROSS JOIN LATERAL jsonb_array_elements(m.fields) AS f (spec)
                   WHERE i.author_id = ANY($1) AND f.spec ->> 'kind' = 'profile_ref'
                     AND t.data ->> (f.spec ->> 'name') IS NOT NULL"#,
                &profiles,
            )
            .fetch_all(db)
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "items": items }),
                people: people
                    .iter()
                    .filter_map(|id| id.parse::<Id>().ok())
                    .collect(),
                files: Vec::new(),
            })
        })
    }
}
