//! The discussion as clients see it, loaded for many discussions in a
//! fixed number of queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_acl::Acl;
use una_content::{Audience, Contexts, ViewerCtx};
use una_core::{Id, Result};
use una_identity::{MaybeViewer, Profile};
use una_kernel::AppState;
use una_social::{ItemViewer, ViewerMarks};
use utoipa::ToSchema;

use crate::categories::Tree;
use crate::permissions;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CategoryRef {
    pub id: Id,
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscussionStats {
    /// Replies at every depth.
    pub replies: i32,
    pub reactions: i32,
    pub views: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LastReply {
    pub id: Id,
    pub author: Option<Profile>,
}

/// What the signed-in viewer has to do with a discussion: what every item
/// says (`ItemViewer`), and reading state. `can_comment` is whether they may
/// reply.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ViewerState {
    #[serde(flatten)]
    pub item: ItemViewer,
    pub subscribed: bool,
    /// The viewer has opened it before.
    pub seen: bool,
    /// Replies since the viewer last read it, up to 1000; 0 when unseen.
    pub unread_replies: i64,
    /// Lock, pin and delete: staff, or a moderator of its group.
    pub can_moderate: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Discussion {
    pub id: Id,
    pub title: String,
    /// Plain text from the start of the body.
    pub excerpt: String,
    /// Sanitized HTML. Only on single-discussion responses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_html: Option<String>,
    pub author: Option<Profile>,
    pub audience: Audience,
    /// The group it was started in.
    pub context_id: Option<Id>,
    pub category: Option<CategoryRef>,
    pub pinned: bool,
    pub locked: bool,
    pub resolvable: bool,
    pub resolved: bool,
    /// The reply that resolved it, if one was chosen.
    pub answer_id: Option<Id>,
    pub featured: bool,
    pub stats: DiscussionStats,
    pub poll: Option<una_social::Poll>,
    /// Previews of links in the text.
    pub links: Vec<una_social::LinkPreview>,
    pub last_reply: Option<LastReply>,
    /// When it was started, or last replied to.
    pub last_activity_at: DateTime<Utc>,
    /// Absent for guests.
    pub viewer: Option<ViewerState>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) struct Row {
    pub(crate) id: Id,
    pub(crate) title: String,
    pub(crate) excerpt: String,
    pub(crate) body_html: String,
    pub(crate) category_id: Option<Id>,
    pub(crate) pinned: bool,
    pub(crate) locked: bool,
    pub(crate) resolvable: bool,
    pub(crate) resolved: bool,
    pub(crate) answer_id: Option<Id>,
    pub(crate) last_reply_id: Option<Id>,
    pub(crate) last_reply_by: Option<Id>,
    pub(crate) last_activity_at: DateTime<Utc>,
    pub(crate) author_id: Id,
    pub(crate) audience: Audience,
    pub(crate) context_id: Option<Id>,
    pub(crate) featured: bool,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
    pub(crate) comments: i32,
    pub(crate) reactions: i32,
    pub(crate) views: i64,
}

/// Rows for `ids`, in the order given; ids that don't exist are skipped.
/// Callers have already checked visibility.
pub(crate) async fn rows(state: &AppState, ids: &[Id]) -> Result<Vec<Row>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        Row,
        r#"SELECT d.id AS "id: Id", d.title, left(d.body_text, 280) AS "excerpt!", d.body_html,
                  d.category_id AS "category_id: Id", d.pinned_at IS NOT NULL AS "pinned!",
                  d.locked_at IS NOT NULL AS "locked!", d.resolvable, d.resolved_at IS NOT NULL AS "resolved!",
                  d.answer_id AS "answer_id: Id", d.last_reply_id AS "last_reply_id: Id",
                  d.last_reply_by AS "last_reply_by: Id", d.last_activity_at,
                  c.author_id AS "author_id: Id", c.audience AS "audience: Audience",
                  c.context_id AS "context_id: Id", c.featured_at IS NOT NULL AS "featured!",
                  c.created_at, c.updated_at, s.comments, s.reactions, s.views
           FROM discussions d JOIN content c ON c.id = d.id JOIN content_stats s ON s.content_id = d.id
           WHERE d.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?;
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
    Ok(rows)
}

struct Personal {
    subscribed: bool,
    seen: bool,
    unread: i64,
}

async fn personal(state: &AppState, profile: Id, ids: &[i64]) -> Result<HashMap<Id, Personal>> {
    let rows = sqlx::query!(
        r#"SELECT d.id AS "id: Id",
                  EXISTS (SELECT 1 FROM discussion_subscriptions s
                          WHERE s.discussion_id = d.id AND s.profile_id = $2) AS "subscribed!",
                  r.last_read_id IS NOT NULL AS "seen!",
                  CASE WHEN r.last_read_id IS NULL THEN 0 ELSE (
                      SELECT count(*) FROM (
                          SELECT 1 FROM comments cm JOIN content cc ON cc.id = cm.id
                          WHERE cm.target_id = d.id AND cm.id > r.last_read_id AND cc.state = 'published'
                          LIMIT 1000
                      ) unread
                  ) END AS "unread!"
           FROM discussions d
           LEFT JOIN discussion_reads r ON r.discussion_id = d.id AND r.profile_id = $2
           WHERE d.id = ANY($1)"#,
        ids,
        profile.get(),
    )
    .fetch_all(state.db().rw())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.id,
                Personal {
                    subscribed: r.subscribed,
                    seen: r.seen,
                    unread: r.unread,
                },
            )
        })
        .collect())
}

/// Turns rows into discussions with authors, categories and the viewer's
/// state, in four queries plus one per group the page touches.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    viewer: &MaybeViewer,
    rows: Vec<Row>,
    with_body: bool,
) -> Result<Vec<Discussion>> {
    let profile_ids: Vec<Id> = rows
        .iter()
        .flat_map(|r| [Some(r.author_id), r.last_reply_by])
        .flatten()
        .collect();
    let profiles: HashMap<Id, Profile> =
        una_identity::load_profiles_by_ids(state.db(), &profile_ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let mut conn = state.db().ro().acquire().await?;
    let tree = Tree::load(&mut conn).await?;
    drop(conn);

    let signed_in = viewer.0.as_ref().and_then(|v| v.profile_id.map(|p| (v, p)));
    let item_ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let (marks, mut polls, mut links) = futures::try_join!(
        ViewerMarks::load(state, ctx, &item_ids),
        una_social::polls_for(state, ctx, &item_ids),
        una_social::links_for(state, &item_ids),
    )?;
    let mut personal_state = HashMap::new();
    let mut moderated: HashMap<Id, bool> = HashMap::new();
    let mut staff = false;
    if let Some((viewer, profile)) = signed_in {
        let ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
        personal_state = personal(state, profile, &ids).await?;
        staff = state
            .ext::<Acl>()
            .allows(&viewer.roles, permissions::MODERATE);
        if !staff {
            for context in rows.iter().filter_map(|r| r.context_id) {
                if let std::collections::hash_map::Entry::Vacant(slot) = moderated.entry(context) {
                    slot.insert(
                        state
                            .ext::<Contexts>()
                            .moderates(state, profile, context)
                            .await?,
                    );
                }
            }
        }
    }

    Ok(rows
        .into_iter()
        .map(|r| {
            let can_moderate = staff
                || r.context_id
                    .is_some_and(|c| moderated.get(&c) == Some(&true));
            let own = ctx.owns(r.author_id);
            let viewer_state = signed_in
                .zip(marks.viewer(r.id, !r.locked, own || staff, own || can_moderate))
                .map(|(_, item)| {
                    let mine = personal_state.remove(&r.id);
                    ViewerState {
                        item,
                        subscribed: mine.as_ref().is_some_and(|m| m.subscribed),
                        seen: mine.as_ref().is_some_and(|m| m.seen),
                        unread_replies: mine.map_or(0, |m| m.unread),
                        can_moderate,
                    }
                });
            Discussion {
                id: r.id,
                title: r.title,
                excerpt: r.excerpt,
                body_html: with_body.then_some(r.body_html),
                author: profiles.get(&r.author_id).cloned(),
                audience: r.audience,
                context_id: r.context_id,
                category: r
                    .category_id
                    .and_then(|c| tree.get(c))
                    .map(|c| CategoryRef {
                        id: c.id,
                        slug: c.slug.clone(),
                        name: c.name.clone(),
                    }),
                pinned: r.pinned,
                locked: r.locked,
                resolvable: r.resolvable,
                resolved: r.resolved,
                answer_id: r.answer_id,
                featured: r.featured,
                stats: DiscussionStats {
                    replies: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                poll: polls.remove(&r.id),
                links: links.remove(&r.id).unwrap_or_default(),
                last_reply: r.last_reply_id.map(|id| LastReply {
                    id,
                    author: r.last_reply_by.and_then(|p| profiles.get(&p).cloned()),
                }),
                last_activity_at: r.last_activity_at,
                viewer: viewer_state,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
