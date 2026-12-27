//! `notifications.json` in a member's export: how each of the account's
//! profiles chose to be told, kind by kind and channel by channel, where
//! it changed the site's default (the account's two email switches are in
//! `account.json`), and the notifications each received (`received`): the
//! kind, when, whether it was read, the channels it was for, who it was
//! from, and the item it is about as the notification list shows it to the
//! profile now: null for one the profile may no longer see, with no title
//! (`Notification.item`). A notification's stored data stays out, since a
//! kind may keep words there (a discussion's title) that the item's
//! audience no longer allows.
//!
//! Read a page at a time with the list's own key, each page's items
//! resolved in one go as the list resolves them, whatever the history.

use futures::future::BoxFuture;
use serde_json::{Value, json};
use una_core::{Id, Result};
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

/// Notifications read per page.
const PAGE: i64 = 500;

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
            let mut received = Vec::new();
            let mut people = Vec::new();
            for &profile in &scope.profiles {
                received_by(state, profile, &mut received, &mut people).await?;
            }
            Ok(ExportPart {
                data: json!({ "settings": prefs, "received": received }),
                people,
                files: Vec::new(),
            })
        })
    }
}

/// The notifications `profile` received, newest first, a page at a time.
async fn received_by(
    state: &AppState,
    profile: Id,
    received: &mut Vec<Value>,
    people: &mut Vec<Id>,
) -> Result<()> {
    // What it may see now, by the audience alone, as its notifications are
    // written and mailed.
    let Some(ctx) = crate::recipients::recipient_ctx(state, profile).await? else {
        return Ok(());
    };
    let mut after: Option<(chrono::DateTime<chrono::Utc>, i64)> = None;
    loop {
        let rows = sqlx::query!(
            r#"SELECT id AS "id: Id", kind, actor_id AS "actor_id: Id", actors,
                      object_id AS "object_id: Id", data, read_at, channels, created_at, updated_at
               FROM notifications
               WHERE recipient_id = $1
                 AND (updated_at, id) < (COALESCE($2::timestamptz, 'infinity'), $3)
               ORDER BY updated_at DESC, id DESC LIMIT $4"#,
            profile.get(),
            after.map(|a| a.0),
            after.map_or(i64::MAX, |a| a.1),
            PAGE,
        )
        .fetch_all(state.db().rw())
        .await?;
        let Some(last) = rows.last() else {
            return Ok(());
        };
        after = Some((last.updated_at, last.id.get()));
        let objects: Vec<(Option<Id>, &Value)> =
            rows.iter().map(|r| (r.object_id, &r.data)).collect();
        let items = crate::about::about_for(state, &ctx, &objects).await?;
        let full = rows.len() as i64 == PAGE;
        for (r, item) in rows.iter().zip(items) {
            people.extend(r.actor_id);
            let channels: Vec<&str> = [(1, "app"), (2, "email"), (4, "push")]
                .into_iter()
                .filter(|(bit, _)| r.channels & bit != 0)
                .map(|(_, name)| name)
                .collect();
            received.push(json!({
                "id": r.id,
                "profile": profile,
                "kind": r.kind,
                "from": r.actor_id,
                "actors": r.actors,
                "item": item,
                "read": r.read_at.is_some(),
                "read_at": r.read_at,
                "channels": channels,
                "created_at": r.created_at,
                "updated_at": r.updated_at,
            }));
        }
        if !full {
            return Ok(());
        }
    }
}
