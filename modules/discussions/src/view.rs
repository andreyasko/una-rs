//! The discussion as clients see it, loaded for many discussions in a
//! fixed number of queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_identity::row_actions::{DISCUSSION_ROW, RowAction, RowActions, RowSubject, lists};
use una_kernel::AppState;
use una_media::Media;
use una_social::ItemViewer;
use una_social::kind::{self, Needs, Subject};
use utoipa::ToSchema;

use crate::categories::Tree;
use crate::rows::Facts;
use crate::{SPEC, permissions};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CategoryRef {
    pub id: Id,
    pub slug: String,
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscussionStats {
    /// Replies at every depth.
    pub replies: i32,
    pub reactions: i32,
    pub views: i64,
    pub score: i32,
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
    pub body_html: Option<String>,
    pub author: Option<Profile>,
    pub audience: Audience,
    /// With the audience `selected`, who it is shown to: for its author
    /// and staff alone, `null` for everyone else.
    pub selected: Option<una_social::kind::Selected>,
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
    /// Files attached to it, in order: the ones an imported discussion
    /// came with. Only on single-discussion responses; empty in lists.
    pub media: Vec<Media>,
    pub last_reply: Option<LastReply>,
    /// When it was started, or last replied to.
    pub last_activity_at: DateTime<Utc>,
    /// Absent for guests.
    pub viewer: Option<ViewerState>,
    /// What the row's menu (`discussion_row`, which Studio edits) offers the
    /// viewer, in its order: none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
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
    pub(crate) score: i32,
}

impl Row {
    fn subject(&self) -> Subject {
        Subject {
            id: self.id,
            author_id: self.author_id,
            context_id: self.context_id,
            audience: self.audience,
        }
    }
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
                  c.created_at, c.updated_at, s.comments, s.reactions, s.views,
                  (s.score_up - s.score_down) AS "score!"
           FROM discussions d JOIN content c ON c.id = d.id JOIN content_stats s ON s.content_id = d.id
           WHERE d.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?;
    kind::in_order(&mut rows, ids, |r| r.id);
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

/// What the rows' menu (`discussion_row`) offers the viewer, and what
/// decides it on a row beyond the row and the viewer's state. Reads nothing.
struct Menu {
    offered: Vec<&'static str>,
    staff: bool,
    may_report: bool,
}

impl Menu {
    fn new(state: &AppState, ctx: &ViewerCtx, loaded: &kind::Loaded<'_>) -> Self {
        let offered = match ctx.acting {
            Some(_) => state.ext::<RowActions>().offered(
                state,
                &ctx.roles,
                DISCUSSION_ROW,
                lists::DISCUSSIONS,
            ),
            None => Vec::new(),
        };
        Self {
            offered,
            staff: loaded.allows(permissions::MODERATE),
            may_report: loaded.allows(una_social::permissions::REPORT),
        }
    }

    fn decide(&self, r: &Row, v: &ViewerState, own: bool) -> Vec<RowAction> {
        let facts = Facts {
            viewer: &v.item,
            own,
            may_report: self.may_report,
            moderates: v.can_moderate,
            pinned: r.pinned,
            locked: r.locked,
            resolvable: r.resolvable,
            resolved: r.resolved,
            subscribed: v.subscribed,
            seen: v.seen,
            unread: v.unread_replies,
        };
        RowActions::decide(&self.offered, &facts, &RowSubject { id: r.id, own })
    }
}

/// Turns rows into discussions with authors, categories and the viewer's
/// state, in a fixed number of queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_body: bool,
) -> Result<Vec<Discussion>> {
    let subjects: Vec<Subject> = rows.iter().map(Row::subject).collect();
    let repliers: Vec<Id> = rows.iter().filter_map(|r| r.last_reply_by).collect();
    let needs = Needs {
        media: with_body,
        polls: true,
        links: true,
    };
    let mut loaded = kind::load(state, ctx, &subjects, &repliers, needs).await?;
    let mut conn = state.db().ro().acquire().await?;
    let tree = Tree::load(&mut conn).await?;
    drop(conn);
    let mut personal_state = match ctx.acting {
        Some(profile) => {
            let ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
            personal(state, profile, &ids).await?
        }
        None => HashMap::new(),
    };
    let menu = Menu::new(state, ctx, &loaded);
    let staff = menu.staff;

    Ok(rows
        .into_iter()
        .map(|r| {
            let subject = r.subject();
            let can_moderate = loaded.moderates(&SPEC, &subject);
            let viewer_state = loaded.viewer(&SPEC, &subject, !r.locked).map(|mut item| {
                // A locked discussion is edited by staff alone, as `PATCH` decides.
                item.can_edit &= staff || !r.locked;
                let mine = personal_state.remove(&r.id);
                ViewerState {
                    item,
                    subscribed: mine.as_ref().is_some_and(|m| m.subscribed),
                    seen: mine.as_ref().is_some_and(|m| m.seen),
                    unread_replies: mine.map_or(0, |m| m.unread),
                    can_moderate,
                }
            });
            let own = loaded.owns(&subject);
            let actions = viewer_state
                .as_ref()
                .map(|v| menu.decide(&r, v, own))
                .unwrap_or_default();
            Discussion {
                id: r.id,
                title: r.title,
                excerpt: r.excerpt,
                body_html: with_body.then_some(r.body_html),
                author: loaded.profile(r.author_id),
                audience: r.audience,
                selected: loaded.selected(r.id),
                context_id: r.context_id,
                category: r
                    .category_id
                    .and_then(|c| tree.get(c))
                    .map(|c| CategoryRef {
                        id: c.id,
                        slug: c.slug.clone(),
                        name: c.name.clone(),
                        icon: c.icon.clone(),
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
                    score: r.score,
                },
                poll: loaded.poll(r.id),
                links: loaded.links(r.id),
                media: loaded.media(r.id),
                last_reply: r.last_reply_id.map(|id| LastReply {
                    id,
                    author: r.last_reply_by.and_then(|p| loaded.profile(p)),
                }),
                last_activity_at: r.last_activity_at,
                viewer: viewer_state,
                actions,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
