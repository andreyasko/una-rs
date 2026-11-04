//! Activities as clients see them, loaded for a page in a fixed number of
//! queries whatever kinds of content it mixes.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, Card, Cards, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_kernel::AppState;
use una_media::Media;
use una_social::{ItemViewer, ViewerMarks};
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
}

struct Row {
    id: Id,
    verb: Verb,
    actor_id: Id,
    actor_hidden: bool,
    object_id: Id,
    owner_id: Option<Id>,
    pinned: bool,
    sticky: bool,
    promoted: bool,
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
}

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
                  s.comments, s.reactions, s.reposts, s.views
           FROM activities a JOIN content c ON c.id = a.object_id JOIN content_stats s ON s.content_id = c.id
           WHERE a.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?;
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));

    let profile_ids: Vec<Id> = rows
        .iter()
        .flat_map(|r| [r.actor_id, r.author_id])
        .collect();
    let objects: Vec<(Id, String)> = rows.iter().map(|r| (r.object_id, r.kind.clone())).collect();
    let object_ids: Vec<Id> = objects.iter().map(|(id, _)| *id).collect();
    // Independent lookups run at once: a page costs one round trip of
    // latency for them, not five.
    let card_sources = state.ext::<Cards>();
    let contexts = state.ext::<una_content::Contexts>();
    let (profiles, cards, media, marks, reposted, polls, links, moderated) = futures::try_join!(
        una_identity::load_profiles_by_ids(state.db(), &profile_ids),
        card_sources.load(state, &objects),
        una_media::for_content(state, &object_ids),
        ViewerMarks::load(state, ctx, &object_ids),
        reposts_of(state, ctx, &object_ids),
        una_social::polls_for(state, ctx, &object_ids),
        una_social::links_for(state, &object_ids),
        contexts.moderated(state, ctx, rows.iter().map(|r| r.context_id)),
    )?;
    let profiles: HashMap<Id, Profile> = profiles.into_iter().map(|p| (p.id, p)).collect();
    // Cards can borrow other items' media (an album shows its first photos).
    let borrowed: Vec<Id> = cards
        .values()
        .flat_map(|c| c.media_of.iter().copied())
        .collect();
    let mut media = media;
    if !borrowed.is_empty() {
        let lent = una_media::for_content(state, &borrowed).await?;
        for (id, card) in &cards {
            if media.get(id).is_some_and(|m| !m.is_empty()) {
                continue;
            }
            let shown: Vec<Media> = card
                .media_of
                .iter()
                .filter_map(|other| lent.get(other))
                .flatten()
                .cloned()
                .collect();
            if !shown.is_empty() {
                media.insert(*id, shown);
            }
        }
    }

    Ok(rows
        .into_iter()
        .map(|r| {
            let reveal = |hidden: bool, who: Id| {
                if !hidden || ctx.owns(who) || ctx.staff {
                    profiles.get(&who).cloned()
                } else {
                    None
                }
            };
            // Feed posts are edited here; other kinds in their own module.
            let feed_post = r.kind == crate::KIND;
            let own = ctx.owns(r.author_id);
            Activity {
                id: r.id,
                verb: r.verb,
                actor: reveal(r.actor_hidden, r.actor_id),
                owner_id: r.owner_id,
                object: Item {
                    id: r.object_id,
                    kind: r.kind,
                    author: reveal(r.anonymous, r.author_id),
                    anonymous: r.anonymous,
                    audience: r.audience,
                    context_id: r.context_id,
                    // Several activities in a page can share an object.
                    card: cards.get(&r.object_id).cloned().unwrap_or_default(),
                    media: media.get(&r.object_id).cloned().unwrap_or_default(),
                    poll: polls.get(&r.object_id).cloned(),
                    links: links.get(&r.object_id).cloned().unwrap_or_default(),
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
                },
                pinned: r.pinned,
                sticky: r.sticky,
                promoted: r.promoted,
                viewer: ctx.acting.map(|_| ActivityViewer {
                    reposted: reposted.contains(&r.object_id),
                    can_repost: matches!(r.audience, Audience::Public | Audience::Members),
                }),
                created_at: r.created_at,
            }
        })
        .collect())
}

/// Which of `objects` the viewer reposted.
async fn reposts_of(state: &AppState, ctx: &ViewerCtx, objects: &[Id]) -> Result<HashSet<Id>> {
    let Some(me) = ctx.acting else {
        return Ok(HashSet::new());
    };
    let raw: Vec<i64> = objects.iter().map(|id| id.get()).collect();
    Ok(sqlx::query_scalar!(
        r#"SELECT object_id AS "id: Id" FROM activities
           WHERE verb = 'reposted' AND actor_id = $1 AND object_id = ANY($2)"#,
        me.get(),
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?
    .into_iter()
    .collect())
}
