//! Groups as subjects of reports (`una_social::reports`): a group's name,
//! handle and description are its people's words. Reported by whoever the
//! group shows itself to (a secret group's members and invitees), never by
//! its owner; a moderator may delete one, with what was posted in it.

use std::collections::HashMap;

use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_core::{Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_social::kind::excerpt;
use una_social::reports::{Found, Reportable, Resolution, Shown, record_report_reads};

use crate::model::{Looker, Role, Visibility, visible_group};

/// The type groups are reported as.
pub const GROUP: &str = "group";

/// How much of a group's description the queue shows.
const SHOWN_TEXT: usize = 500;

pub(crate) struct GroupReports;

impl Reportable for GroupReports {
    fn subject_type(&self) -> &'static str {
        GROUP
    }

    fn check<'a>(
        &'a self,
        state: &'a AppState,
        viewer: &'a Viewer,
        id: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            // As the reporter's own membership shows it: staff's power over
            // any group doesn't open a secret one to a report.
            let looker = Looker {
                workspace: viewer.workspace_id,
                profile: Some(viewer.require_profile()?),
                staff: false,
            };
            let (_, membership) = visible_group(state, looker, id).await?;
            Ok(membership.and_then(|m| m.active_role()) == Some(Role::Owner))
        })
    }

    fn show<'a>(
        &'a self,
        state: &'a AppState,
        moderator: &'a Viewer,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Shown>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT g.id AS "id: Id", p.display_name, p.about, p.status::text AS "status!",
                          g.visibility AS "visibility: Visibility",
                          (SELECT m.profile_id FROM group_members m
                           WHERE m.group_id = g.id AND m.role = 'owner' AND m.status = 'active'
                           ORDER BY m.profile_id LIMIT 1) AS "owner?: Id",
                          EXISTS (SELECT 1 FROM group_members m
                                  WHERE m.group_id = g.id AND m.profile_id = $2
                                    AND m.status IN ('active', 'invited')) AS "insider!"
                   FROM groups g JOIN profiles p ON p.id = g.id
                   WHERE g.id = ANY($1)"#,
                &raw,
                moderator.profile_id.map(Id::get),
            )
            .fetch_all(state.db().rw())
            .await?;
            // A secret group exists only for its members: the moderator who
            // isn't one reads it through the report, recorded.
            let past: Vec<(String, una_acl::Subject)> = rows
                .iter()
                .filter(|r| {
                    r.status != "deleted" && r.visibility == Visibility::Secret && !r.insider
                })
                .map(|r| (r.id.to_string(), una_acl::Subject::profile(r.id)))
                .collect();
            record_report_reads(
                state,
                moderator,
                &past,
                serde_json::json!({ "read": "group" }),
            )
            .await?;
            let profile_types = state.profile_types();
            Ok(rows
                .into_iter()
                .map(|r| {
                    let gone = r.status == "deleted";
                    let shown = if gone {
                        Shown {
                            kind: GROUP.to_owned(),
                            gone,
                            ..Shown::default()
                        }
                    } else {
                        Shown {
                            kind: GROUP.to_owned(),
                            author: r.owner,
                            title: Some(r.display_name),
                            text: Some(excerpt(&r.about, SHOWN_TEXT)).filter(|t| !t.is_empty()),
                            path: Some(profile_types.path(GROUP, r.id)),
                            ..Shown::default()
                        }
                    };
                    (r.id, shown)
                })
                .collect())
        })
    }

    fn actions(&self) -> &'static [Resolution] {
        &[Resolution::Delete]
    }

    fn find<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<Option<Found>>> {
        Box::pin(async move {
            let there = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM profiles
                                  WHERE id = $1 AND kind = 'group' AND status <> 'deleted') AS "there!""#,
                id.get()
            )
            .fetch_one(conn)
            .await?;
            Ok(there.then(|| Found {
                kind: GROUP.to_owned(),
                subject: una_acl::Subject::profile(id),
            }))
        })
    }

    fn hold<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            sqlx::query_scalar!(
                "SELECT id FROM profiles WHERE id = $1 FOR NO KEY UPDATE",
                id.get()
            )
            .fetch_optional(conn)
            .await?;
            Ok(())
        })
    }

    fn act<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
        action: Resolution,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if action == Resolution::Delete {
                crate::api::delete_in(conn, state, id).await?;
            }
            Ok(())
        })
    }
}
