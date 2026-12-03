//! `messages.json` in a member's export: the conversations the account's
//! profiles are or were in (their kind, title and who is in them, and the
//! profile's own place there: since when, read up to, muted, starred, left;
//! a conversation it left only by kind and its own dates, as it no longer
//! sees who is there or what it is called), the messages they wrote, the
//! reactions and saves they made, and the messages others sent them as
//! each profile saw them (`received`): only those sent while it was a
//! member (from when it last joined until it left), none at or before a
//! clear of its history, none in a group conversation from a profile it
//! blocks (the conversation hides them from it), a deleted one as the
//! placeholder it shows, and one edited after the profile left without its
//! words, which it never saw. Others' uploads are named by id, not carried.
//!
//! The received messages are one statement whose rows are streamed, never
//! gathered into one value in the database, however long the history.

use futures::TryStreamExt;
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
            let mut people = Vec::new();
            let listed = conversations(state, &profiles, &mut people).await?;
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
            let received = received(state, &profiles, &mut people).await?;
            Ok(ExportPart {
                data: serde_json::json!({
                    "conversations": listed,
                    "written": written,
                    "received": received,
                    "reactions": marks["reactions"],
                    "saved": marks["saved"],
                }),
                people,
                files: Vec::new(),
            })
        })
    }
}

/// The conversations `profiles` are or were in, each with the profile's own
/// place there; who is in them goes to `people`.
async fn conversations(
    state: &AppState,
    profiles: &[i64],
    people: &mut Vec<una_core::Id>,
) -> Result<Vec<serde_json::Value>> {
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
        profiles,
    )
    .fetch_all(state.db().rw())
    .await?;
    let mut listed = Vec::with_capacity(conversations.len());
    for row in conversations {
        people.extend(row.members.into_iter().map(una_core::Id::from_raw));
        listed.push(row.row);
    }
    Ok(listed)
}

/// What others sent each profile, as it saw them: in its window in the
/// conversation, after its clear, and in a group without those it blocks.
/// Their authors go to `people`.
async fn received(
    state: &AppState,
    profiles: &[i64],
    people: &mut Vec<una_core::Id>,
) -> Result<Vec<serde_json::Value>> {
    let mut received = Vec::new();
    let mut rows = sqlx::query!(
        r#"SELECT jsonb_build_object(
                       'id', x.id::text, 'conversation', x.conversation_id::text,
                       'profile', m.profile_id::text, 'from', x.author_id::text,
                       'reply_to', x.reply_to_id::text, 'created_at', x.created_at,
                       'deleted', x.deleted_at IS NOT NULL,
                       'edited_after_you_left', coalesce(x.deleted_at IS NULL
                                                         AND x.edited_at > m.left_at, false),
                       'edited_at', CASE WHEN x.deleted_at IS NULL
                                          AND NOT coalesce(x.edited_at > m.left_at, false)
                                         THEN x.edited_at END,
                       'body_html', CASE WHEN x.deleted_at IS NULL
                                          AND NOT coalesce(x.edited_at > m.left_at, false)
                                         THEN x.body_html END,
                       'text', CASE WHEN x.deleted_at IS NULL
                                     AND NOT coalesce(x.edited_at > m.left_at, false)
                                    THEN x.body_text END,
                       'media', CASE WHEN x.deleted_at IS NULL THEN
                                    ARRAY(SELECT mm.media_id::text FROM message_media mm
                                          WHERE mm.message_id = x.id ORDER BY mm.position) END
                   ) AS "row!", x.author_id AS "author?: una_core::Id"
                   FROM conversation_members m
                   JOIN conversations c ON c.id = m.conversation_id
                   JOIN messages x ON x.conversation_id = m.conversation_id
                   WHERE m.profile_id = ANY($1)
                     AND x.id > coalesce(m.cleared_message_id, 0)
                     AND x.created_at >= m.joined_at
                     AND (m.left_at IS NULL OR x.created_at <= m.left_at)
                     AND (x.author_id IS NULL OR NOT x.author_id = ANY($1))
                     AND NOT (c.kind = 'group'
                              AND EXISTS (SELECT 1 FROM blocks b
                                          WHERE b.blocker_id = m.profile_id
                                            AND b.blocked_id = x.author_id))
                   ORDER BY x.conversation_id, x.id, m.profile_id"#,
        profiles,
    )
    .fetch(state.db().rw());
    while let Some(row) = rows.try_next().await? {
        people.extend(row.author);
        received.push(row.row);
    }
    drop(rows);
    Ok(received)
}
