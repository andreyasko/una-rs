//! `notifications.json` in a member's export: how each of the account's
//! profiles chose to be told, kind by kind and channel by channel, where
//! it changed the site's default. (The account's two email switches are in
//! `account.json`.)

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct NotificationsExport;

impl ExportSource for NotificationsExport {
    fn name(&self) -> &'static str {
        "notifications"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let prefs = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'kind', kind, 'channel', channel, 'on', enabled
                   ) ORDER BY profile_id, kind, channel), '[]') AS "rows!"
                   FROM notification_prefs WHERE profile_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "settings": prefs }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
