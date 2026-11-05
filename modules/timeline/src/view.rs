//! Activities as clients see them, rendered from a page's rows, its items'
//! prebuilt documents and one query for what's live, whatever kinds of
//! content the page mixes.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, Card, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_kernel::AppState;
use una_media::Media;
use una_social::{ItemViewer, PollCounts, ViewerMarks};

use crate::docs;
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "activity_verb", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Posted,
    Reposted,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ItemStats {
    pub comments: i32,
    pub reactions: i32,
    pub reposts: i32,
    pub views: i64,
}

/// The posted or reposted item.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Item {
    pub id: Id,
    /// `post`, `discussion`, `feed_post`, …
    pub kind: String,
    /// Absent for anonymous items, except to their author and staff.
    pub author: Option<Profile>,
    pub anonymous: bool,
    pub audience: Audience,
    pub context_id: Option<Id>,
    pub card: Card,
    pub media: Vec<Media>,
    pub poll: Option<una_social::Poll>,
    /// Previews of links in the item's text.
    pub links: Vec<una_social::LinkPreview>,
    pub stats: ItemStats,
    pub published_at: Option<DateTime<Utc>>,
    /// What the viewer did with the item and may do; absent for guests.
    /// Editing here is for feed posts; other kinds are edited in their module.
    pub viewer: Option<ItemViewer>,
}

/// What the signed-in viewer did with the activity. Their reaction is the
/// item's: `object.viewer`.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ActivityViewer {
    pub reposted: bool,
    /// Public and members-only items can be reposted.
    pub can_repost: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Activity {
    pub id: Id,
    pub verb: Verb,
    /// Who posted or reposted it; absent when it was posted anonymously.
    pub actor: Option<Profile>,
    /// The timeline it belongs to: a profile or a group.
    pub owner_id: Option<Id>,
    pub object: Item,
    pub pinned: bool,
    pub sticky: bool,
    pub promoted: bool,
    /// Absent for guests.
    pub viewer: Option<ActivityViewer>,
    pub created_at: DateTime<Utc>,
    /// Changes whenever anything shown here changes for this viewer, except
    /// view counts. Send it to `POST /sync` to learn of changes.
    pub version: String,
}

/// One activity of a page, with its item's shared columns, counts and
/// document version: what a feed's query returns.
#[derive(sqlx::FromRow)]
pub(crate) struct Row {
    pub(crate) id: Id,
    verb: Verb,
    actor_id: Id,
    actor_hidden: bool,
    pub(crate) object_id: Id,
    owner_id: Option<Id>,
    pinned: bool,
    sticky: bool,
    pub(crate) promoted: bool,
    created_at: DateTime<Utc>,
    kind: String,
    author_id: Id,
    anonymous: bool,
    audience: Audience,
    context_id: Option<Id>,
    published_at: Option<DateTime<Utc>>,
    comments_enabled: bool,
    comments: i32,
    reactions: i32,
    reposts: i32,
    views: i64,
    doc_version: i64,
}

/// The columns of [`Row`], for feeds' queries over [`FROM`].
pub(crate) const COLUMNS: &str = "a.id, a.verb, a.actor_id, a.actor_hidden, a.object_id, a.owner_id, \
     a.pinned_at IS NOT NULL AS pinned, a.sticky_at IS NOT NULL AS sticky, \
     a.promoted_at IS NOT NULL AS promoted, a.created_at, \
     c.kind, c.author_id, c.anonymous, c.audience, c.context_id, c.published_at, c.comments_enabled, \
     s.comments, s.reactions, s.reposts, s.views, COALESCE(d.version, 0) AS doc_version";

/// Activities with their item (`c`), its counts and its document version.
pub(crate) const FROM: &str = " FROM activities a JOIN content c ON c.id = a.object_id \
     JOIN content_stats s ON s.content_id = c.id LEFT JOIN content_docs d ON d.content_id = c.id";

/// Activities for `ids`, in the order given. Callers have already applied
/// visibility.
pub(crate) async fn load(state: &AppState, ctx: &ViewerCtx, ids: &[Id]) -> Result<Vec<Activity>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        Row,
        r#"SELECT a.id AS "id: Id", a.verb AS "verb: Verb", a.actor_id AS "actor_id: Id", a.actor_hidden,
                  a.object_id AS "object_id: Id", a.owner_id AS "owner_id: Id",
                  a.pinned_at IS NOT NULL AS "pinned!", a.sticky_at IS NOT NULL AS "sticky!",
                  a.promoted_at IS NOT NULL AS "promoted!", a.created_at,
                  c.kind, c.author_id AS "author_id: Id", c.anonymous, c.audience AS "audience: Audience",
                  c.context_id AS "context_id: Id", c.published_at, c.comments_enabled,
                  s.comments, s.reactions, s.reposts, s.views, COALESCE(d.version, 0) AS "doc_version!"
           FROM activities a JOIN content c ON c.id = a.object_id JOIN content_stats s ON s.content_id = c.id
           LEFT JOIN content_docs d ON d.content_id = c.id
           WHERE a.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?;
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
    render(state, ctx, rows).await
}

/// What's live about a page's items for this viewer: their reactions,
/// favorites, reposts and poll votes, and the polls' counts.
#[derive(Default)]
struct Live {
    reactions: HashMap<Id, String>,
    favorites: HashSet<Id>,
    reposted: HashSet<Id>,
    voted: HashMap<Id, Id>,
    polls: HashMap<Id, PollCounts>,
}

impl Live {
    /// One query. Signed-in viewers' parts match nothing for guests.
    async fn load(state: &AppState, ctx: &ViewerCtx, objects: &[Id]) -> Result<Self> {
        let me = ctx.acting.map(Id::get);
        let raw: Vec<i64> = objects.iter().map(|id| id.get()).collect();
        let rows = sqlx::query!(
            r#"SELECT 'r' AS "what!", r.target_id AS "id!", NULL::bigint AS "other", r.kind AS "value", NULL::bigint AS "n"
               FROM reactions r WHERE r.profile_id = $1 AND r.target_id = ANY($2)
               UNION ALL
               SELECT 'f', f.content_id, NULL, NULL, NULL
               FROM favorites f WHERE f.profile_id = $1 AND f.content_id = ANY($2)
               UNION ALL
               SELECT 's', a.object_id, NULL, NULL, NULL
               FROM activities a WHERE a.verb = 'reposted' AND a.actor_id = $1 AND a.object_id = ANY($2)
               UNION ALL
               SELECT 'v', p.content_id, v.option_id, NULL, NULL
               FROM poll_votes v JOIN polls p ON p.id = v.poll_id
               WHERE v.profile_id = $1 AND p.content_id = ANY($2)
               UNION ALL
               SELECT 'o', p.content_id, o.id, NULL, o.votes::bigint
               FROM polls p JOIN poll_options o ON o.poll_id = p.id WHERE p.content_id = ANY($2)
               UNION ALL
               SELECT 'n', p.content_id, NULL, NULL, p.voters::bigint
               FROM polls p WHERE p.content_id = ANY($2)"#,
            me,
            &raw,
        )
        .fetch_all(state.db().ro())
        .await?;
        let mut live = Self::default();
        for row in rows {
            let id = Id::from_raw(row.id);
            let count = || row.n.and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
            match row.what.as_str() {
                "r" => {
                    if let Some(kind) = row.value {
                        live.reactions.insert(id, kind);
                    }
                }
                "f" => {
                    live.favorites.insert(id);
                }
                "s" => {
                    live.reposted.insert(id);
                }
                "v" => {
                    if let Some(option) = row.other {
                        live.voted.insert(id, Id::from_raw(option));
                    }
                }
                "o" => {
                    if let Some(option) = row.other {
                        let votes = count();
                        live.polls
                            .entry(id)
                            .or_default()
                            .votes
                            .insert(Id::from_raw(option), votes);
                    }
                }
                "n" => live.polls.entry(id).or_default().voters = count(),
                _ => {}
            }
        }
        Ok(live)
    }
}

/// Activities for `rows`, in order. A page whose documents and profiles
/// are in memory costs one query, for what's live; none for a guest when
/// no item has a poll.
pub(crate) async fn render(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
) -> Result<Vec<Activity>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let profile_ids: Vec<Id> = rows
        .iter()
        .flat_map(|r| [r.actor_id, r.author_id])
        .collect();
    let object_ids: Vec<Id> = rows.iter().map(|r| r.object_id).collect();
    let wanted: Vec<docs::Wanted<'_>> = rows
        .iter()
        .map(|r| docs::Wanted {
            id: r.object_id,
            kind: &r.kind,
            version: r.doc_version,
        })
        .collect();
    let signed_in = ctx.acting.is_some();
    let live = async {
        if signed_in {
            Live::load(state, ctx, &object_ids).await
        } else {
            Ok(Live::default())
        }
    };
    let (profiles, documents, live) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &profile_ids),
        docs::resolve(state, &wanted),
        live,
    )?;
    let live = if !signed_in && documents.values().any(|d| d.poll.is_some()) {
        Live::load(state, ctx, &object_ids).await?
    } else {
        live
    };
    let moderated = state
        .ext::<una_content::Contexts>()
        .moderated(state, ctx, rows.iter().map(|r| r.context_id))
        .await?;
    let profiles: HashMap<Id, Profile> = profiles.into_iter().map(|p| (p.id, p)).collect();
    let may_vote = una_social::may_vote(state, ctx);
    let Live {
        reactions,
        favorites,
        reposted,
        voted,
        polls,
    } = live;
    let marks = ViewerMarks::from_parts(state, ctx, reactions, favorites);
    let no_counts = PollCounts::default();

    Ok(rows
        .into_iter()
        .map(|r| {
            let doc_version = r.doc_version;
            let reveal = |hidden: bool, who: Id| {
                if !hidden || ctx.owns(who) || ctx.staff {
                    profiles.get(&who).cloned()
                } else {
                    None
                }
            };
            let doc = documents.get(&r.object_id);
            // Feed posts are edited here; other kinds in their own module.
            let feed_post = r.kind == crate::KIND;
            let own = ctx.owns(r.author_id);
            let poll = doc.and_then(|d| d.poll.as_ref()).map(|def| {
                def.to_poll(
                    r.object_id,
                    r.author_id,
                    ctx,
                    may_vote,
                    polls.get(&r.object_id).unwrap_or(&no_counts),
                    voted.get(&r.object_id).copied(),
                )
            });
            (
                doc_version,
                Activity {
                    id: r.id,
                    verb: r.verb,
                    actor: reveal(r.actor_hidden, r.actor_id),
                    owner_id: r.owner_id,
                    object: Item {
                        id: r.object_id,
                        author: reveal(r.anonymous, r.author_id),
                        anonymous: r.anonymous,
                        audience: r.audience,
                        context_id: r.context_id,
                        card: doc.map(|d| d.card()).unwrap_or_default(),
                        media: doc
                            .map(|d| una_media::sign(state, d.media.iter().cloned()))
                            .unwrap_or_default(),
                        poll,
                        links: doc.map(|d| d.links.clone()).unwrap_or_default(),
                        stats: ItemStats {
                            comments: r.comments,
                            reactions: r.reactions,
                            reposts: r.reposts,
                            views: r.views,
                        },
                        published_at: r.published_at,
                        viewer: marks.viewer(
                            r.object_id,
                            r.comments_enabled,
                            feed_post && own,
                            // Group moderators delete feed posts in their group.
                            feed_post
                                && (own
                                    || ctx.staff
                                    || r.context_id.is_some_and(|c| moderated.contains(&c))),
                        ),
                        kind: r.kind,
                    },
                    pinned: r.pinned,
                    sticky: r.sticky,
                    promoted: r.promoted,
                    viewer: ctx.acting.map(|_| ActivityViewer {
                        reposted: reposted.contains(&r.object_id),
                        can_repost: matches!(r.audience, Audience::Public | Audience::Members),
                    }),
                    created_at: r.created_at,
                    version: String::new(),
                },
            )
        })
        .map(|(doc_version, mut activity)| {
            activity.version = version(&activity, doc_version);
            activity
        })
        .collect())
}

/// A digest of the activity as the viewer sees it. Media URLs are signed
/// afresh on every request, so the document's version stands for them, and
/// view counts are left out: they change too often to be worth a push.
fn version(activity: &Activity, doc_version: i64) -> String {
    let mut value = serde_json::to_value(activity).unwrap_or_default();
    if let Some(object) = value.get_mut("object").and_then(|o| o.as_object_mut()) {
        object.remove("media");
        if let Some(stats) = object.get_mut("stats").and_then(|s| s.as_object_mut()) {
            stats.remove("views");
        }
    }
    una_realtime::version_of(&serde_json::json!([doc_version, value]))
}
