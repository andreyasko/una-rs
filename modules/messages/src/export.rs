//! `messages.json` in a member's export: the conversations the account's
//! profiles are or were in (their kind, title and who is in them, and the
//! profile's own place there: since when, read up to, muted, starred, left;
//! a conversation it left only by kind and its own dates, as it no longer
//! sees who is there or what it is called),
//! the messages they wrote, and the reactions and saves they made. Other
//! members' messages stay out: they are theirs (an open question in
//! docs/web-member-settings.md, S3).

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct MessagesExport;

impl ExportSource for MessagesExport {
    fn name(&self) -> &'static str {
        "messages"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let profiles = scope.profile_ids();
            let conversations = sqlx::query!(
                r#"SELECT jsonb_build_object(
                       'id', c.id::text, 'kind', c.kind,
                       'title', CASE WHEN m.left_at IS NULL THEN c.title END,
                       'group', c.group_id::text,
                       'event', c.event_id::text, 'created_at', c.created_at,
                       'profile', m.profile_id::text, 'role', m.role, 'joined_at', m.joined_at,
                       'left_at', m.left_at, 'muted', m.muted, 'starred', m.starred,
                       'hidden_at', m.hidden_at, 'read_up_to', m.last_read_message_id::text,
                       'members', (SELECT coalesce(jsonb_agg(o.profile_id::text ORDER BY o.joined_at), '[]')
                                   FROM conversation_members o
                                   WHERE o.conversation_id = c.id AND o.left_at IS NULL
                                     AND m.left_at IS NULL)
                   ) AS "row!",
                   ARRAY(SELECT o.profile_id FROM conversation_members o
                         WHERE o.conversation_id = c.id AND o.left_at IS NULL
                           AND m.left_at IS NULL) AS "members!"
                   FROM conversation_members m JOIN conversations c ON c.id = m.conversation_id
                   WHERE m.profile_id = ANY($1)
                   ORDER BY c.id, m.profile_id"#,
                &profiles,
            )
            .fetch_all(db)
            .await?;
            let mut people = Vec::new();
            let mut listed = Vec::with_capacity(conversations.len());
            for row in conversations {
                people.extend(row.members.into_iter().map(una_core::Id::from_raw));
                listed.push(row.row);
            }
            let written = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', id::text, 'conversation', conversation_id::text,
                       'profile', author_id::text, 'reply_to', reply_to_id::text,
                       'body_html', body_html, 'text', body_text,
                       'created_at', created_at, 'edited_at', edited_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM messages WHERE author_id = ANY($1) AND deleted_at IS NULL"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let marks = sqlx::query_scalar!(
                r#"SELECT jsonb_build_object(
                       'reactions', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                         'profile', profile_id::text, 'message', message_id::text,
                                         'emoji', emoji, 'at', created_at
                                     ) ORDER BY created_at), '[]')
                                     FROM message_reactions WHERE profile_id = ANY($1)),
                       'saved', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                     'profile', profile_id::text, 'message', message_id::text,
                                     'conversation', conversation_id::text, 'at', saved_at
                                 ) ORDER BY saved_at), '[]')
                                 FROM message_saves WHERE profile_id = ANY($1))
                   ) AS "marks!""#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({
                    "conversations": listed,
                    "written": written,
                    "reactions": marks["reactions"],
                    "saved": marks["saved"],
                }),
                people,
                files: Vec::new(),
            })
        })
    }
}
