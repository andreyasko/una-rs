//! Messages as subjects of reports (`una_social::reports`). A member of
//! the conversation reports a message they see (or would but for blocking
//! its author), never their own.
//!
//! What a message says is private to its conversation: moderators are
//! shown that it was reported and who wrote it, and read its words only
//! under an open elevation of the sensitive `messages.moderate`, as they
//! read a conversation they aren't in, each read recorded
//! (`elevation.read`) for every profile that has been a member before it
//! is served. A report opens nothing else: no report access, no bypass.
//! Deleting one (a tombstone stays, as its author's delete leaves) needs
//! no reading.

use std::collections::HashMap;

use futures::future::BoxFuture;
use serde_json::json;
use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_social::kind::excerpt;
use una_social::reports::{Found, Reportable, Resolution, Shown, reader};

use crate::messages::{remove, staff_elevation};
use crate::permissions;

/// The type messages are reported as.
pub const MESSAGE: &str = "message";

/// How much of a message the queue shows.
const SHOWN_TEXT: usize = 500;

pub(crate) struct MessageReports;

impl Reportable for MessageReports {
    fn subject_type(&self) -> &'static str {
        MESSAGE
    }

    fn check<'a>(
        &'a self,
        state: &'a AppState,
        viewer: &'a Viewer,
        id: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let me = viewer.require_profile()?;
            // As `getMessage` finds it for a current member, without its
            // rule for profiles the member blocks: they may still report
            // what was written to them.
            let author = sqlx::query_scalar!(
                r#"SELECT m.author_id AS "author: Id" FROM messages m
                   JOIN conversation_members cm
                     ON cm.conversation_id = m.conversation_id AND cm.profile_id = $2 AND cm.left_at IS NULL
                   WHERE m.id = $1 AND m.deleted_at IS NULL AND m.id > coalesce(cm.cleared_message_id, 0)
                     AND coalesce(messages_context_member(m.conversation_id, $2), false)"#,
                id.get(),
                me.get(),
            )
            .fetch_optional(state.db().ro())
            .await?
            .ok_or(Error::not_found("message"))?;
            Ok(author == Some(me))
        })
    }

    fn show<'a>(
        &'a self,
        state: &'a AppState,
        moderator: &'a Viewer,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Shown>>> {
        Box::pin(async move {
            let elevation = staff_elevation(state, moderator).await?;
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT m.id AS "id: Id", m.conversation_id AS "conversation: Id",
                          m.author_id AS "author: Id", m.deleted_at IS NOT NULL AS "deleted!",
                          CASE WHEN $2 THEN m.body_text END AS "text?"
                   FROM messages m WHERE m.id = ANY($1)"#,
                &raw,
                elevation.is_some(),
            )
            .fetch_all(state.db().rw())
            .await?;
            if let Some(elevation) = &elevation {
                // Recorded for every profile that has been a member of each
                // conversation, as reading the conversation is, naming the
                // messages read.
                let read: Vec<&_> = rows.iter().filter(|r| !r.deleted).collect();
                if !read.is_empty() {
                    let conversations: Vec<i64> =
                        read.iter().map(|r| r.conversation.get()).collect();
                    let messages: Vec<Id> = read.iter().map(|r| r.id).collect();
                    let mut conn = state.db().rw().acquire().await?;
                    let everyone = sqlx::query!(
                        r#"SELECT conversation_id AS "conversation: Id", profile_id AS "profile: Id"
                           FROM conversation_members WHERE conversation_id = ANY($1)
                           ORDER BY conversation_id, profile_id"#,
                        &conversations,
                    )
                    .fetch_all(&mut *conn)
                    .await?;
                    let reads: Vec<(String, una_acl::Subject)> = everyone
                        .into_iter()
                        .map(|m| {
                            (
                                m.conversation.to_string(),
                                una_acl::Subject {
                                    profile: Some(m.profile),
                                    item: Some(m.conversation),
                                    ..una_acl::Subject::default()
                                },
                            )
                        })
                        .collect();
                    una_acl::elevation::record_reads(
                        &mut conn,
                        state.ids(),
                        reader(moderator),
                        elevation,
                        &reads,
                        json!({ "read": "messages", "via": "reports", "messages": messages }),
                    )
                    .await?;
                }
            }
            Ok(rows
                .into_iter()
                .map(|r| {
                    let shown = if r.deleted {
                        Shown {
                            kind: MESSAGE.to_owned(),
                            gone: true,
                            ..Shown::default()
                        }
                    } else {
                        Shown {
                            kind: MESSAGE.to_owned(),
                            author: r.author,
                            text: r.text.map(|t| excerpt(&t, SHOWN_TEXT)),
                            sealed_by: elevation.is_none().then_some(permissions::MODERATE),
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
            let row = sqlx::query!(
                r#"SELECT author_id AS "author: Id" FROM messages WHERE id = $1 AND deleted_at IS NULL"#,
                id.get()
            )
            .fetch_optional(conn)
            .await?;
            Ok(row.map(|r| Found {
                kind: MESSAGE.to_owned(),
                subject: una_acl::Subject::item(id, r.author),
            }))
        })
    }

    /// The conversation's lock, as a member's delete takes, then the
    /// message's: its reports go after it wherever it is removed for good.
    fn hold<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            sqlx::query_scalar!(
                "SELECT c.id FROM conversations c JOIN messages m ON m.conversation_id = c.id
                 WHERE m.id = $1 FOR UPDATE OF c",
                id.get()
            )
            .fetch_optional(&mut *conn)
            .await?;
            sqlx::query_scalar!(
                "SELECT id FROM messages WHERE id = $1 FOR NO KEY UPDATE",
                id.get()
            )
            .fetch_optional(conn)
            .await?;
            Ok(())
        })
    }

    fn act<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
        action: Resolution,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if action != Resolution::Delete {
                return Ok(());
            }
            let row = sqlx::query!(
                r#"SELECT author_id AS "author: Id", conversation_id AS "conversation: Id"
                   FROM messages WHERE id = $1 AND deleted_at IS NULL"#,
                id.get()
            )
            .fetch_optional(&mut *conn)
            .await?;
            if let Some(row) = row {
                remove(conn, id, row.author, row.conversation).await?;
            }
            Ok(())
        })
    }
}
