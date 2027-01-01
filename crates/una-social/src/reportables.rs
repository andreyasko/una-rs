//! The reportable types this crate keeps: items and comments (`content`),
//! and people and organizations (`profile`).

use std::collections::{HashMap, HashSet};

use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_content::{Cards, ContentState, Moderation, ViewerCtx};
use una_core::{Error, Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;

use crate::kind::{Paths, excerpt};
use crate::reports::{CONTENT, Found, PROFILE, Reportable, Resolution, Shown, record_report_reads};
use crate::{ModerationRegistry, item_to_take_part};

/// How much of a subject's words the queue shows.
pub(crate) const SHOWN_TEXT: usize = 500;

/// An item or a comment the queue shows, and the item the comment is on.
struct Read {
    id: Id,
    author_id: Id,
    target_id: Option<Id>,
}

/// Records which of them, or of the items the comments are on, the
/// moderator's own audience wouldn't show: those are read through the
/// reports.
async fn record_reads(
    state: &AppState,
    moderator: &Viewer,
    ctx: &ViewerCtx,
    read: &[Read],
) -> Result<()> {
    let mut asked: Vec<Id> = read
        .iter()
        .flat_map(|r| std::iter::once(r.id).chain(r.target_id))
        .collect();
    asked.sort_unstable();
    asked.dedup();
    let seen: HashSet<Id> = una_content::audience_shows(state, ctx, &asked)
        .await?
        .into_iter()
        .collect();
    let past: Vec<(String, una_acl::Subject)> = read
        .iter()
        .filter(|r| !seen.contains(&r.id) || r.target_id.is_some_and(|t| !seen.contains(&t)))
        .map(|r| {
            (
                r.id.to_string(),
                una_acl::Subject::item(r.id, Some(r.author_id)),
            )
        })
        .collect();
    record_report_reads(state, moderator, &past, serde_json::json!({})).await
}

/// Items and comments: every row of `content`.
pub(crate) struct ContentReports;

impl Reportable for ContentReports {
    fn subject_type(&self) -> &'static str {
        CONTENT
    }

    fn check<'a>(
        &'a self,
        state: &'a AppState,
        viewer: &'a Viewer,
        id: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let ctx = ViewerCtx::load(state, &MaybeViewer(Some(viewer.clone()))).await?;
            // Only what the reporter's audience shows them (or would, but
            // for their own block): an item read through report access or
            // an elevation can't be reported, or a moderator's report would
            // open it to every moderator, with no reason, for as long as it
            // stays open.
            let item = match item_to_take_part(state, &ctx, id).await {
                Err(Error::NotFound { .. }) => hidden_by_own_block(state, &ctx, id).await?,
                found => found?,
            };
            // A placeholder says nothing to report, nor who wrote it.
            if item.kind == "comment" {
                let mut conn = state.db().rw().acquire().await?;
                if crate::comments::is_placeholder(&mut conn, id).await? {
                    return Err(Error::not_found("content"));
                }
            }
            Ok(ctx.owns(item.author_id))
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
                r#"SELECT c.id AS "id!: Id", c.kind AS "kind!", c.author_id AS "author_id!: Id",
                          c.anonymous AS "anonymous!", c.state AS "state!: ContentState",
                          cm.target_id AS "target_id?: Id", t.kind AS "target_kind?", cm.body AS "body?",
                          cm.erased_at IS NOT NULL AS "erased!"
                   FROM content c
                   LEFT JOIN comments cm ON cm.id = c.id
                   LEFT JOIN content t ON t.id = cm.target_id
                   WHERE c.id = ANY($1)"#,
                &raw,
            )
            .fetch_all(state.db().rw())
            .await?;
            let ctx = ViewerCtx::load(state, &MaybeViewer(Some(moderator.clone()))).await?;
            let read: Vec<Read> = rows
                .iter()
                .filter(|r| r.state != ContentState::Deleted)
                .map(|r| Read {
                    id: r.id,
                    author_id: r.author_id,
                    target_id: r.target_id,
                })
                .collect();
            record_reads(state, moderator, &ctx, &read).await?;

            let items: Vec<(Id, String)> = rows
                .iter()
                .filter(|r| r.state != ContentState::Deleted && r.target_id.is_none())
                .map(|r| (r.id, r.kind.clone()))
                .collect();
            let cards = state.ext::<Cards>().load(state, &items).await?;
            let paths = state.ext::<Paths>();
            Ok(rows
                .into_iter()
                .map(|r| {
                    // A comment kept as a placeholder is as gone as one that
                    // isn't: no words left, and no author to name.
                    let gone = r.state == ContentState::Deleted || r.erased;
                    let author = (!r.anonymous || ctx.reveal_anonymous || ctx.owns(r.author_id))
                        .then_some(r.author_id);
                    let shown = if gone {
                        Shown {
                            kind: r.kind,
                            gone,
                            ..Shown::default()
                        }
                    } else if let (Some(target), Some(target_kind)) = (r.target_id, &r.target_kind)
                    {
                        Shown {
                            path: paths
                                .item(target_kind, target)
                                .map(|p| format!("{p}#comment-{}", r.id)),
                            text: r.body.as_deref().map(|b| excerpt(b, SHOWN_TEXT)),
                            kind: r.kind,
                            author,
                            ..Shown::default()
                        }
                    } else {
                        let card = cards.get(&r.id);
                        Shown {
                            path: paths.item(&r.kind, r.id),
                            title: card
                                .and_then(|c| c.title.clone())
                                .filter(|t| !t.trim().is_empty()),
                            text: card
                                .map(|c| excerpt(&c.text, SHOWN_TEXT))
                                .filter(|t| !t.is_empty()),
                            kind: r.kind,
                            author,
                            ..Shown::default()
                        }
                    };
                    (r.id, shown)
                })
                .collect())
        })
    }

    fn actions(&self) -> &'static [Resolution] {
        &[Resolution::Reject, Resolution::Delete]
    }

    fn find<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<Option<Found>>> {
        Box::pin(async move {
            if crate::comments::is_placeholder(&mut *conn, id).await? {
                return Ok(None);
            }
            Ok(una_content::load(conn, id)
                .await?
                .filter(|item| item.state != ContentState::Deleted)
                .map(|item| Found {
                    subject: una_acl::Subject::item(item.id, Some(item.author_id)),
                    kind: item.kind,
                }))
        })
    }

    fn hold<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(hold(state, conn, id))
    }

    fn act<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
        action: Resolution,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let item = una_content::load(&mut *conn, id)
                .await?
                .ok_or(Error::not_found("content"))?;
            let hooks = state.ext::<ModerationRegistry>().hooks(&item.kind);
            match action {
                Resolution::Dismiss => {}
                Resolution::Reject => {
                    sqlx::query!(
                        "UPDATE content SET moderation = $2, updated_at = now() WHERE id = $1",
                        id.get(),
                        Moderation::Rejected as Moderation
                    )
                    .execute(&mut *conn)
                    .await?;
                    if let Some(hooks) = hooks {
                        hooks.rejected(state, conn, &item).await?;
                    }
                }
                Resolution::Delete if item.kind == "comment" => {
                    // One its author deletes at the same moment is gone, as
                    // asked.
                    crate::comments::mark_deleted(conn, state, id).await?;
                }
                Resolution::Delete => {
                    una_content::set_state(&mut *conn, id, ContentState::Deleted).await?;
                    if let Some(hooks) = hooks {
                        hooks.deleted(state, conn, &item).await?;
                    }
                }
            }
            Ok(())
        })
    }
}

/// Locks item or comment `id` for a moderator's decision, after what other
/// changes lock before it. Does nothing when it is gone.
pub(crate) async fn hold(state: &AppState, conn: &mut PgConnection, id: Id) -> Result<()> {
    let Some(kind) = sqlx::query_scalar!("SELECT kind FROM content WHERE id = $1", id.get())
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(());
    };
    if kind == "comment" {
        // Its own row, and the placeholders above it that may go with it.
        crate::comments::lock_up(&mut *conn, id).await?;
    }
    if let Some(hooks) = state.ext::<ModerationRegistry>().hooks(&kind) {
        hooks.hold(&mut *conn, id).await?;
    }
    sqlx::query_scalar!(
        "SELECT id FROM content WHERE id = $1 FOR NO KEY UPDATE",
        id.get()
    )
    .fetch_optional(conn)
    .await?;
    Ok(())
}

/// An item the viewer may report though it can't see it: one it would see
/// but for blocking its author, so someone who blocked a harasser can still
/// report what they wrote. `404 content` for anything else, as before.
async fn hidden_by_own_block(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    let hidden = Error::not_found("content");
    let Some(me) = ctx.acting else {
        return Err(hidden);
    };
    let mut conn = state.db().ro().acquire().await?;
    let Some(item) = una_content::load(&mut conn, id)
        .await?
        .filter(|item| ctx.workspace == Some(item.workspace_id))
    else {
        return Err(hidden);
    };
    // Read without the pair's lock: an unblock meanwhile makes the item
    // visible, and a report of it is as it would be then.
    if !una_graph::blocking_now(&mut conn, me, item.author_id)
        .await?
        .blocks
    {
        return Err(hidden);
    }
    let ties = una_identity::ties(&mut *conn, me, &[item.author_id])
        .await?
        .remove(&item.author_id)
        .unwrap_or_default();
    let picked = item.audience == una_content::Audience::Selected
        && una_content::picked(&mut conn, item.id, me).await?;
    let gate = item.gate.is_some()
        && state
            .ext::<una_content::Gates>()
            .opens(&mut conn, ctx, &item)
            .await?;
    let seen = una_content::can_view(
        ctx,
        &item,
        &una_content::Ties {
            follows_author: ties.follows,
            friends_with_author: ties.friends,
            blocked: false,
            picked,
            gate,
        },
    );
    if !seen {
        return Err(hidden);
    }
    drop(conn);
    // A comment is reported only where its item can be seen.
    if item.kind == "comment" {
        let target = sqlx::query_scalar!(
            r#"SELECT target_id AS "id: Id" FROM comments WHERE id = $1"#,
            id.get()
        )
        .fetch_optional(state.db().ro())
        .await?
        .ok_or(Error::not_found("content"))?;
        una_content::visible_to_take_part(state, ctx, target).await?;
    }
    Ok(item)
}

/// People and organizations. A group is a profile too, reported as a
/// `group` (`una-groups`), whose audience is its own.
pub(crate) struct ProfileReports;

impl Reportable for ProfileReports {
    fn subject_type(&self) -> &'static str {
        PROFILE
    }

    /// Whoever is shown the profile reports it: an active person or
    /// organization. Its name and picture are shown to everyone signed
    /// in, across a block and whatever its `visible_to`, so they may be
    /// reported by anyone who sees them.
    fn check<'a>(
        &'a self,
        state: &'a AppState,
        viewer: &'a Viewer,
        id: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let profile = sqlx::query!(
                r#"SELECT account_id AS "account: Id" FROM profiles
                   WHERE id = $1 AND kind IN ('person', 'organization') AND status = 'active'
                     AND workspace_id = $2 AND ($3::bigint IS NULL OR workspace_guest_sees($3, id))"#,
                id.get(),
                viewer.workspace_id.get(),
                viewer.place().guest.map(Id::get),
            )
            .fetch_optional(state.db().ro())
            .await?
            .ok_or(Error::not_found("profile"))?;
            Ok(profile.account == viewer.account_id)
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
                r#"SELECT id AS "id: Id", account_id AS "account: Id", kind::text AS "kind!",
                          display_name, about, status::text AS "status!",
                          visible_to::text AS "visible_to!"
                   FROM profiles WHERE id = ANY($1) AND kind IN ('person', 'organization')"#,
                &raw,
            )
            .fetch_all(state.db().rw())
            .await?;
            // What a profile shows only to some (`visible_to`) is read
            // through the report, and recorded; its name and picture are
            // everyone's.
            let past: Vec<(String, una_acl::Subject)> = rows
                .iter()
                .filter(|r| {
                    r.status != "deleted"
                        && r.visible_to != "public"
                        && r.account != moderator.account_id
                        && !r.about.is_empty()
                })
                .map(|r| (r.id.to_string(), una_acl::Subject::profile(r.id)))
                .collect();
            record_report_reads(
                state,
                moderator,
                &past,
                serde_json::json!({ "read": "profile" }),
            )
            .await?;
            let profile_types = state.profile_types();
            Ok(rows
                .into_iter()
                .map(|r| {
                    let gone = r.status == "deleted";
                    let shown = if gone {
                        Shown {
                            kind: r.kind,
                            gone,
                            ..Shown::default()
                        }
                    } else {
                        Shown {
                            path: Some(profile_types.path(&r.kind, r.id)),
                            author: Some(r.id),
                            title: Some(r.display_name),
                            text: Some(excerpt(&r.about, SHOWN_TEXT)).filter(|t| !t.is_empty()),
                            kind: r.kind,
                            ..Shown::default()
                        }
                    };
                    (r.id, shown)
                })
                .collect())
        })
    }

    /// Dismissed only, for now: una-rs has no suspension of a profile a
    /// moderator could reach (`docs/api-shared.md`, "Reports").
    fn actions(&self) -> &'static [Resolution] {
        &[]
    }

    fn find<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<Option<Found>>> {
        Box::pin(async move {
            let kind = sqlx::query_scalar!(
                r#"SELECT kind::text AS "kind!" FROM profiles
                   WHERE id = $1 AND kind IN ('person', 'organization') AND status <> 'deleted'"#,
                id.get()
            )
            .fetch_optional(conn)
            .await?;
            Ok(kind.map(|kind| Found {
                kind,
                subject: una_acl::Subject::profile(id),
            }))
        })
    }

    fn act<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _id: Id,
        _action: Resolution,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async {
            Err(Error::invalid(
                "action",
                "not_available",
                "This can't be done to what was reported.",
            ))
        })
    }
}
