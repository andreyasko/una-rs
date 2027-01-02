//! Who reads what is in a channel: its members' group, or everyone while the
//! channel is open to everyone and its group is public. The rule is one SQL
//! condition over a channel, asked of a channel a viewer opens and, behind
//! the gate `threads`, of every message opened by its id, so a group closed
//! or deleted, or someone leaving it, takes effect at once and rewrites
//! nothing.

use std::sync::Arc;

use futures::future::BoxFuture;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use una_content::{ContentMeta, Contexts, Gate, ViewerValues};
use una_core::{Error, Id, Result};
use una_kernel::AppState;

use crate::channels;

pub(crate) const GATE: &str = "threads";

/// Appends the condition under which the viewer may read the channel in the
/// row of `thread_channels` aliased `channel`.
pub(crate) fn push_readable(
    query: &mut QueryBuilder<Postgres>,
    contexts: &Contexts,
    channel: &str,
    viewer: ViewerValues<'_>,
) {
    // A deleted group still has its members until its removal is done.
    query.push(format!(
        "((EXISTS (SELECT 1 FROM profiles cx WHERE cx.id = {channel}.context_id AND cx.status = 'active') \
           AND {channel}.context_id = ANY("
    ));
    viewer.push_contexts(query);
    // Everyone is everyone in the group's workspace but its guests.
    query.push(format!(
        ")) OR ({channel}.readers = 'everyone' \
           AND (SELECT cw.workspace_id FROM profiles cw WHERE cw.id = {channel}.context_id) = "
    ));
    viewer.push_workspace(query);
    query.push(" AND NOT ");
    viewer.push_guest(query);
    query.push(" AND ");
    contexts.push_open(query, &format!("{channel}.context_id"));
    query.push("))");
}

pub(crate) struct Channels {
    pub(crate) contexts: Arc<Contexts>,
}

impl Gate for Channels {
    fn name(&self) -> &'static str {
        GATE
    }

    fn push_opens(&self, query: &mut QueryBuilder<Postgres>, item: &str, viewer: ViewerValues<'_>) {
        // A value and not an `EXISTS`, which Postgres may answer by reading
        // every message there is into a hash first.
        query.push("(SELECT ");
        push_readable(query, &self.contexts, "gc", viewer);
        query.push(format!(
            " FROM thread_messages gm JOIN thread_channels gc ON gc.id = gm.channel_id WHERE gm.id = {item}.id)"
        ));
    }

    fn context_of<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        item: Id,
    ) -> BoxFuture<'a, Result<Option<Id>>> {
        Box::pin(async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT c.context_id AS "context_id: Id"
                   FROM thread_messages m JOIN thread_channels c ON c.id = m.channel_id
                   WHERE m.id = $1"#,
                item.get(),
            )
            .fetch_optional(conn)
            .await?)
        })
    }

    /// Its author writes in the group still, and the channel isn't archived.
    fn check_author<'a>(
        &'a self,
        state: &'a AppState,
        item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let channel = channels::of_message(state, item.id)
                .await?
                .ok_or(Error::not_found("message"))?;
            channels::check_writes(state, item.author_id, &channel).await
        })
    }
}
