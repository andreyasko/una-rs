//! Scheduled posts: each is published when its time comes, if its author
//! could still publish it then, and goes back to their drafts otherwise.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_content::{Audience, Contexts, ItemPublished};
use una_core::{Error, Id, Result};
use una_kernel::{AppState, Job, publish};

use crate::KIND;

/// Publishes scheduled posts whose time has come. Whoever was banned from
/// the group, may no longer post there, or isn't active any more gets
/// theirs back as a draft: it stops being due, and the text is kept.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PublishDue;

impl Job for PublishDue {
    const KIND: &'static str = "posts.publish_due";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        // Asking the groups takes connections of its own, so it comes before
        // the transaction; what is written there checks the rows again.
        let (allowed, refused) = due(&state).await?;
        if allowed.is_empty() && refused.is_empty() {
            return Ok(());
        }
        let mut tx = state.db().rw().begin().await?;
        publish_posts(&mut tx, &state, &allowed).await?;
        back_to_drafts(&mut tx, &refused).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// The posts that are due: those their authors may still publish, and the
/// rest. Each author is asked about once per group.
async fn due(state: &AppState) -> Result<(Vec<i64>, Vec<i64>)> {
    let posts = sqlx::query!(
        r#"SELECT c.id, c.author_id AS "author_id: Id", c.context_id AS "context_id: Id",
                  c.audience AS "audience: Audience",
                  (p.status = 'active' AND a.status = 'active') AS "active!"
           FROM content c JOIN profiles p ON p.id = c.author_id JOIN accounts a ON a.id = p.account_id
           WHERE c.kind = 'post' AND c.state = 'scheduled' AND c.publish_at <= now()
           ORDER BY c.publish_at LIMIT 500"#
    )
    .fetch_all(state.db().rw())
    .await?;
    let mut answers: HashMap<(Id, Id), bool> = HashMap::new();
    let (mut allowed, mut refused) = (Vec::new(), Vec::new());
    for post in posts {
        let may_publish = match post.context_id {
            _ if !post.active => false,
            None => true,
            Some(context) => {
                let asked = (post.author_id, context);
                if let Some(answer) = answers.get(&asked) {
                    *answer
                } else {
                    let answer = still_posts_in(state, asked, post.audience).await?;
                    answers.insert(asked, answer);
                    answer
                }
            }
        };
        if may_publish {
            allowed.push(post.id);
        } else {
            refused.push(post.id);
        }
    }
    Ok((allowed, refused))
}

/// Whether the group still takes posts by the author. Only its refusal is
/// a no; a check that failed says nothing, and fails the job, which tries
/// again.
async fn still_posts_in(
    state: &AppState,
    (author, context): (Id, Id),
    audience: Audience,
) -> Result<bool> {
    let answer = state
        .ext::<Contexts>()
        .posting_audience(state, author, context, audience)
        .await;
    match answer {
        Ok(_) => Ok(true),
        Err(Error::Forbidden { .. } | Error::NotFound { .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Publishes those of `ids` that are still due and announces them, but for
/// those a moderator hasn't approved. One being edited waits a minute.
async fn publish_posts(conn: &mut PgConnection, state: &AppState, ids: &[i64]) -> Result<()> {
    let published = sqlx::query!(
        r#"UPDATE content SET state = 'published', published_at = publish_at, updated_at = now()
           WHERE id IN (
               SELECT id FROM content
               WHERE id = ANY($1) AND state = 'scheduled' AND publish_at <= now()
               ORDER BY publish_at FOR UPDATE SKIP LOCKED
           )
           RETURNING id, author_id, anonymous, context_id, moderation::text AS "moderation!""#,
        ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    for post in published.iter().filter(|p| p.moderation == "approved") {
        let event = ItemPublished::new(
            KIND,
            Id::from_raw(post.id),
            Id::from_raw(post.author_id),
            post.anonymous,
            post.context_id.map(Id::from_raw),
        );
        publish(&mut *conn, state.ids(), &event).await?;
    }
    Ok(())
}

/// Makes those of `ids` that are still due drafts again.
async fn back_to_drafts(conn: &mut PgConnection, ids: &[i64]) -> Result<()> {
    sqlx::query!(
        "UPDATE content SET state = 'draft', publish_at = NULL, updated_at = now()
         WHERE id IN (
             SELECT id FROM content
             WHERE id = ANY($1) AND state = 'scheduled' AND publish_at <= now()
             ORDER BY publish_at FOR UPDATE SKIP LOCKED
         )",
        ids,
    )
    .execute(conn)
    .await?;
    Ok(())
}
