//! `groups.json` in a member's export: the groups the account's profiles
//! are in, asked to join, were invited to or banned from, with their role
//! and since when. Who else is in a group is the group's, and stays out.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource, ids_at};
use una_kernel::AppState;

pub(crate) struct GroupsExport;

impl ExportSource for GroupsExport {
    fn name(&self) -> &'static str {
        "groups"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let memberships = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', m.profile_id::text, 'group', m.group_id::text, 'role', m.role,
                       'status', m.status, 'invited_by', m.invited_by::text,
                       'joined_at', m.joined_at, 'since', m.created_at, 'updated_at', m.updated_at
                   ) ORDER BY m.created_at), '[]') AS "rows!"
                   FROM group_members m WHERE m.profile_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            let mut people = ids_at(&memberships, "group");
            people.extend(ids_at(&memberships, "invited_by"));
            Ok(ExportPart {
                data: serde_json::json!({ "memberships": memberships }),
                people,
                files: Vec::new(),
            })
        })
    }
}
