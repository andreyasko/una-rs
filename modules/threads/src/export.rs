//! `threads.json` in a member's export: every message the account's profiles
//! wrote, with all it said, and where, what they follow, and how far they
//! read. The item itself (its state, its dates) is in `content.json`, its
//! uploads in `media.json`.

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

pub(crate) struct ThreadsExport;

impl ExportSource for ThreadsExport {
    fn name(&self) -> &'static str {
        "threads"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let messages = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', m.id::text, 'profile', c.author_id::text,
                       'in', ch.context_id::text, 'channel', ch.name,
                       'replies_to', m.parent_id::text, 'thread', m.root_id::text,
                       'revisions', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                         'revision', r.revision, 'body_html', r.body_html,
                                         'media', (SELECT coalesce(jsonb_agg(u.id::text ORDER BY u.n), '[]')
                                                   FROM unnest(r.media_ids) WITH ORDINALITY u (id, n)),
                                         'at', r.created_at) ORDER BY r.revision), '[]')
                                     FROM thread_revisions r WHERE r.message_id = m.id)
                   ) ORDER BY m.id), '[]') AS "rows!"
                   FROM content c
                   JOIN thread_messages m ON m.content_id = c.id
                   JOIN thread_channels ch ON ch.id = m.channel_id
                   WHERE c.author_id = ANY($1)"#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            let follows = sqlx::query_scalar!(
                r#"SELECT jsonb_build_object(
                       'channels', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                        'profile', f.profile_id::text, 'channel', f.channel_id::text,
                                        'at', f.created_at) ORDER BY f.profile_id, f.channel_id), '[]')
                                    FROM thread_channel_follows f WHERE f.profile_id = ANY($1)),
                       'threads', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                       'profile', f.profile_id::text, 'message', f.message_id::text,
                                       'following', f.following, 'at', f.created_at)
                                       ORDER BY f.profile_id, f.message_id), '[]')
                                   FROM thread_follows f WHERE f.profile_id = ANY($1)),
                       'read', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                    'profile', k.profile_id::text, 'thread', k.thread_id::text,
                                    'told', k.last_at, 'to', k.read_at)
                                    ORDER BY k.profile_id, k.thread_id), '[]')
                                FROM thread_marks k WHERE k.profile_id = ANY($1))) AS "rows!""#,
                &scope.profile_ids(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "messages": messages, "follows": follows }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}
