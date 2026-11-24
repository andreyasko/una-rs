//! `events.json` in a member's export: the whole of each event the
//! account's profiles made, and their answers to events (going, maybe),
//! whoever made them.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct EventsExport;

impl ExportSource for EventsExport {
    fn name(&self) -> &'static str {
        "events"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let profiles = scope.profile_ids();
            let made = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', e.id::text, 'title', e.title, 'summary', e.summary,
                       'body_html', e.body_html, 'cover', e.cover_media_id::text,
                       'starts_at', e.starts_at, 'ends_at', e.ends_at, 'all_day', e.all_day,
                       'timezone', e.timezone, 'location', e.location, 'online_url', e.online_url,
                       'capacity', e.capacity, 'going', e.going_count
                   ) ORDER BY e.id), '[]') AS "rows!"
                   FROM events e JOIN content i ON i.id = e.id
                   WHERE i.author_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let answers = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'event', event_id::text, 'answer', status,
                       'at', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM event_attendees WHERE profile_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "events": made, "answers": answers }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
