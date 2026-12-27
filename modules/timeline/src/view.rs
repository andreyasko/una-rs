//! Activities as clients see them, rendered from a page's rows, its items'
//! prebuilt documents and one query for what's live, whatever kinds of
//! content the page mixes.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, Card, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_identity::row_actions::{FEED_ROW, RowAction, lists};
use una_kernel::AppState;
use una_media::Media;
use una_social::kind::author_stands;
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
    pub score: i32,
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
    /// With the audience `selected`, who it is shown to: for its author
    /// and staff alone, `null` for everyone else.
    pub selected: Option<una_social::kind::Selected>,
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
    /// What the item's menu (`feed_row`, which Studio edits) offers the
    /// viewer, in its order, editing and deleting as the item's own module
    /// decides them: none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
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
#[derive(Clone, sqlx::FromRow)]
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
    featured: bool,
    comments: i32,
    reactions: i32,
    reposts: i32,
    views: i64,
    vote_score: i32,
    doc_version: i64,
}

/// The columns of [`Row`], for feeds' queries over [`FROM`].
pub(crate) const COLUMNS: &str = "a.id, a.verb, a.actor_id, a.actor_hidden, a.object_id, a.owner_id, \
     a.pinned_at IS NOT NULL AS pinned, a.sticky_at IS NOT NULL AS sticky, \
     a.promoted_at IS NOT NULL AS promoted, a.created_at, \
     c.kind, c.author_id, c.anonymous, c.audience, c.context_id, c.published_at, c.comments_enabled, \
     c.featured_at IS NOT NULL AS featured, s.comments, s.reactions, s.reposts, s.views, (s.score_up - s.score_down) AS vote_score, COALESCE(d.version, 0) AS doc_version";

/// Activities with their item (`c`), its counts and its document version.
pub(crate) const FROM: &str = " FROM activities a JOIN content c ON c.id = a.object_id \
     JOIN content_stats s ON s.content_id = c.id LEFT JOIN content_docs d ON d.content_id = c.id";

/// Activities for `ids`, in the order given. Callers have already applied
/// visibility.
pub(crate) async fn load(state: &AppState, ctx: &ViewerCtx, ids: &[Id]) -> Result<Vec<Activity>> {
    let mut rows = rows(state, ids).await?;
    una_social::kind::in_order(&mut rows, ids, |r| r.id);
    render(state, ctx, rows).await
}

/// The rows of activities `ids`, in no particular order. One query.
pub(crate) async fn rows(state: &AppState, ids: &[Id]) -> Result<Vec<Row>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    Ok(sqlx::query_as!(
        Row,
        r#"SELECT a.id AS "id: Id", a.verb AS "verb: Verb", a.actor_id AS "actor_id: Id", a.actor_hidden,
                  a.object_id AS "object_id: Id", a.owner_id AS "owner_id: Id",
                  a.pinned_at IS NOT NULL AS "pinned!", a.sticky_at IS NOT NULL AS "sticky!",
                  a.promoted_at IS NOT NULL AS "promoted!", a.created_at,
                  c.kind, c.author_id AS "author_id: Id", c.anonymous, c.audience AS "audience: Audience",
                  c.context_id AS "context_id: Id", c.published_at, c.comments_enabled,
                  c.featured_at IS NOT NULL AS "featured!", s.comments, s.reactions, s.reposts, s.views, (s.score_up - s.score_down) AS "vote_score!", COALESCE(d.version, 0) AS "doc_version!"
           FROM activities a JOIN content c ON c.id = a.object_id JOIN content_stats s ON s.content_id = c.id
           LEFT JOIN content_docs d ON d.content_id = c.id
           WHERE a.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?)
}

/// What's live about a page's items for one viewer: their reactions,
/// favorites, reposts and poll votes.
#[derive(Clone, Default)]
struct Live {
    reactions: HashMap<Id, String>,
    favorites: HashSet<Id>,
    reposted: HashSet<Id>,
    voted: HashMap<Id, Id>,
    votes: HashMap<Id, i16>,
}

impl Live {
    /// What's live for each of `profiles` about `objects`, in one query;
    /// the polls' counts are everyone's. No profiles: the counts alone.
    async fn load(
        state: &AppState,
        profiles: &[Id],
        objects: &[Id],
    ) -> Result<(HashMap<Id, Self>, HashMap<Id, PollCounts>)> {
        let viewers: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
        let raw: Vec<i64> = objects.iter().map(|id| id.get()).collect();
        let rows = sqlx::query!(
            r#"SELECT 'r' AS "what!", r.profile_id AS "who", r.target_id AS "id!", NULL::bigint AS "other", r.kind AS "value", NULL::bigint AS "n"
               FROM reactions r WHERE r.profile_id = ANY($1) AND r.target_id = ANY($2)
               UNION ALL
               SELECT 'f', f.profile_id, f.content_id, NULL, NULL, NULL
               FROM favorites f WHERE f.profile_id = ANY($1) AND f.content_id = ANY($2)
               UNION ALL
               SELECT 'k', k.profile_id, k.target_id, NULL, NULL, k.value::bigint
               FROM votes k WHERE k.profile_id = ANY($1) AND k.target_id = ANY($2)
               UNION ALL
               SELECT 's', a.actor_id, a.object_id, NULL, NULL, NULL
               FROM activities a WHERE a.verb = 'reposted' AND a.actor_id = ANY($1) AND a.object_id = ANY($2)
               UNION ALL
               SELECT 'v', v.profile_id, p.content_id, v.option_id, NULL, NULL
               FROM poll_votes v JOIN polls p ON p.id = v.poll_id
               WHERE v.profile_id = ANY($1) AND p.content_id = ANY($2)
               UNION ALL
               SELECT 'o', NULL, p.content_id, o.id, NULL, o.votes::bigint
               FROM polls p JOIN poll_options o ON o.poll_id = p.id WHERE p.content_id = ANY($2)
               UNION ALL
               SELECT 'n', NULL, p.content_id, NULL, NULL, p.voters::bigint
               FROM polls p WHERE p.content_id = ANY($2)"#,
            &viewers,
            &raw,
        )
        .fetch_all(state.db().ro())
        .await?;
        let mut live: HashMap<Id, Self> = HashMap::new();
        let mut polls: HashMap<Id, PollCounts> = HashMap::new();
        for row in rows {
            let id = Id::from_raw(row.id);
            let count = || row.n.and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
            let who = Id::from_raw(row.who.unwrap_or_default());
            match row.what.as_str() {
                "r" => {
                    if let Some(kind) = row.value {
                        live.entry(who).or_default().reactions.insert(id, kind);
                    }
                }
                "f" => {
                    live.entry(who).or_default().favorites.insert(id);
                }
                "s" => {
                    live.entry(who).or_default().reposted.insert(id);
                }
                "k" => {
                    if let Some(v) = row.n.and_then(|n| i16::try_from(n).ok()) {
                        live.entry(who).or_default().votes.insert(id, v);
                    }
                }
                "v" => {
                    if let Some(option) = row.other {
                        live.entry(who)
                            .or_default()
                            .voted
                            .insert(id, Id::from_raw(option));
                    }
                }
                "o" => {
                    if let Some(option) = row.other {
                        let votes = count();
                        polls
                            .entry(id)
                            .or_default()
                            .votes
                            .insert(Id::from_raw(option), votes);
                    }
                }
                "n" => polls.entry(id).or_default().voters = count(),
                _ => {}
            }
        }
        Ok((live, polls))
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
    Ok(render_many(state, vec![(ctx, rows)])
        .await?
        .pop()
        .unwrap_or_default())
}

/// [`render`] for many viewers at once, each with their rows: what every
/// viewer sees the same way (profiles, documents, polls' counts) is loaded
/// once, and what's each viewer's own (reactions, saves, reposts, votes)
/// in one query for all of them. Answers in the order of `batch`.
pub(crate) async fn render_many(
    state: &AppState,
    batch: Vec<(&ViewerCtx, Vec<Row>)>,
) -> Result<Vec<Vec<Activity>>> {
    Ok(render_with(state, batch, None).await?.0)
}

/// [`render`] for the timeline of `subject`, with that profile as anyone
/// may be shown it: read with the page's authors, of whom it usually is
/// one, so knowing whose timeline it is costs no query of its own.
pub(crate) async fn render_about(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    subject: Id,
) -> Result<(Vec<Activity>, Option<Profile>)> {
    let (mut pages, subject) = render_with(state, vec![(ctx, rows)], Some(subject)).await?;
    Ok((pages.pop().unwrap_or_default(), subject))
}

/// [`render_many`], also answering the profile `also` when one is asked for.
async fn render_with(
    state: &AppState,
    batch: Vec<(&ViewerCtx, Vec<Row>)>,
    also: Option<Id>,
) -> Result<(Vec<Vec<Activity>>, Option<Profile>)> {
    let all = || batch.iter().flat_map(|(_, rows)| rows.iter());
    if all().next().is_none() {
        let subject = match also {
            Some(id) => una_identity::load_profiles_by_ids(state, &[id])
                .await?
                .into_iter()
                .next(),
            None => None,
        };
        return Ok((batch.iter().map(|_| Vec::new()).collect(), subject));
    }
    let mut profile_ids: Vec<Id> = all()
        .flat_map(|r| [r.actor_id, r.author_id])
        .chain(also)
        .collect();
    profile_ids.sort_unstable();
    profile_ids.dedup();
    let mut seen = HashSet::new();
    let object_ids: Vec<Id> = all()
        .map(|r| r.object_id)
        .filter(|id| seen.insert(*id))
        .collect();
    let mut seen = HashSet::new();
    let wanted: Vec<docs::Wanted<'_>> = all()
        .filter(|r| seen.insert((r.object_id, r.doc_version)))
        .map(|r| docs::Wanted {
            id: r.object_id,
            kind: &r.kind,
            version: r.doc_version,
        })
        .collect();
    let mut acting: Vec<Id> = batch.iter().filter_map(|(ctx, _)| ctx.acting).collect();
    acting.sort_unstable();
    acting.dedup();
    let live = async {
        if acting.is_empty() {
            Ok((HashMap::new(), HashMap::new()))
        } else {
            Live::load(state, &acting, &object_ids).await
        }
    };
    // Who `selected` items are shown to, for the viewers told of it.
    let mut picked: Vec<Id> = batch
        .iter()
        .flat_map(|(ctx, rows)| {
            rows.iter()
                .filter(|r| una_social::kind::may_see_own_picks(ctx, r.author_id, r.audience))
                .map(|r| r.object_id)
        })
        .collect();
    picked.sort_unstable();
    picked.dedup();
    let (profiles, documents, (live, polls), selected) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &profile_ids),
        docs::resolve(state, &wanted),
        live,
        una_social::kind::selected_of(state, &picked),
    )?;
    // Guests need polls' counts too, when an item has a poll.
    let polls = if acting.is_empty() && documents.values().any(|d| d.poll.is_some()) {
        Live::load(state, &[], &object_ids).await?.1
    } else {
        polls
    };
    let profiles: HashMap<Id, Profile> = profiles.into_iter().map(|p| (p.id, p)).collect();
    let subject = also.and_then(|id| profiles.get(&id).cloned());
    let page = Shared {
        state,
        profiles: &profiles,
        documents: &documents,
        polls: &polls,
        selected: &selected,
        no_counts: PollCounts::default(),
    };
    let mut out = Vec::with_capacity(batch.len());
    for (ctx, rows) in batch {
        let seen = seen_by(state, ctx, &rows, &live).await?;
        let activities = rows
            .into_iter()
            .map(|r| render_row(&page, &seen, r))
            .collect();
        out.push(activities);
    }
    Ok((out, subject))
}

/// What a page's rows are rendered with, the same for every viewer.
struct Shared<'a> {
    state: &'a AppState,
    profiles: &'a HashMap<Id, Profile>,
    documents: &'a HashMap<Id, std::sync::Arc<docs::ItemDoc>>,
    polls: &'a HashMap<Id, PollCounts>,
    selected: &'a HashMap<Id, una_social::kind::Selected>,
    no_counts: PollCounts,
}

/// What one viewer's rows are rendered with.
struct Seen<'a> {
    ctx: &'a ViewerCtx,
    acl: std::sync::Arc<una_acl::Acl>,
    reposted: HashSet<Id>,
    voted: HashMap<Id, Id>,
    moderated: HashSet<Id>,
    poll_rights: una_social::PollRights,
    moderates_all: bool,
    changes_own: bool,
    marks: ViewerMarks,
    menu: una_social::rows::Menu,
    /// For each kind on the page whose rules are known: whether the viewer
    /// may edit anyone's, and delete anyone's.
    rights: HashMap<String, Rights>,
}

/// What the viewer may do with items of one kind.
#[derive(Clone, Copy, Default)]
struct Rights {
    /// The permission that makes one, which changing one's own asks for.
    create: &'static str,
    change_own: bool,
    edit_any: bool,
    delete_any: bool,
}

/// What the viewer may do with items of each kind in `rows`, by the kinds'
/// rules ([`una_social::kind::Specs`]). Reads nothing.
fn kind_rights(state: &AppState, ctx: &ViewerCtx, rows: &[Row]) -> HashMap<String, Rights> {
    let (specs, acl) = (
        state.ext::<una_social::kind::Specs>(),
        state.ext::<una_acl::Acl>(),
    );
    let roles = una_acl::RoleSet::from_names(ctx.roles.iter().cloned());
    let mut rights = HashMap::new();
    for r in rows {
        if rights.contains_key(&r.kind) {
            continue;
        }
        if let Some(spec) = specs.get(&r.kind) {
            let may = Rights {
                create: spec.create,
                change_own: acl.may_change_own(&roles, spec.create),
                edit_any: acl.allows(&roles, spec.edit_any),
                delete_any: acl.allows(&roles, spec.delete_any),
            };
            rights.insert(r.kind.clone(), may);
        }
    }
    rights
}

async fn seen_by<'a>(
    state: &AppState,
    ctx: &'a ViewerCtx,
    rows: &[Row],
    live: &HashMap<Id, Live>,
) -> Result<Seen<'a>> {
    let Live {
        reactions,
        favorites,
        reposted,
        voted,
        votes,
    } = ctx
        .acting
        .and_then(|me| live.get(&me))
        .cloned()
        .unwrap_or_default();
    let moderated = state
        .ext::<una_content::Contexts>()
        .moderated(state, ctx, rows.iter().map(|r| r.context_id))
        .await?;
    let poll_rights = una_social::poll_rights(state, ctx);
    let acl = state.ext::<una_acl::Acl>();
    let roles = una_acl::RoleSet::from_names(ctx.roles.iter().cloned());
    // The delete answer follows the write's check (`moderates`), and the
    // edit's its own (`check_author`).
    let moderates_all = acl.allows(&roles, crate::permissions::MODERATE);
    let changes_own = acl.may_change_own(&roles, crate::permissions::POST);
    let marks = ViewerMarks::from_parts(state, ctx, reactions, favorites, votes);
    let menu = una_social::rows::Menu::new(state, ctx, FEED_ROW, lists::FEED);
    let rights = if menu.offered.is_empty() {
        HashMap::new()
    } else {
        kind_rights(state, ctx, rows)
    };
    Ok(Seen {
        ctx,
        acl,
        reposted,
        voted,
        moderated,
        poll_rights,
        moderates_all,
        changes_own,
        marks,
        menu,
        rights,
    })
}

/// What the item of `r` offers the viewer in its menu. A feed post is
/// managed here, as `viewer` says; another kind's edit and delete are
/// decided as its own module decides them (`require_edit`,
/// `require_delete`), and a kind whose rules aren't known offers neither.
fn row_actions(
    seen: &Seen<'_>,
    r: &Row,
    viewer: Option<&ItemViewer>,
    own: bool,
    author: Option<&Profile>,
) -> Vec<RowAction> {
    let Some(viewer) = viewer else {
        return Vec::new();
    };
    if seen.menu.offered.is_empty() {
        return Vec::new();
    }
    let managed = if r.kind == crate::KIND {
        viewer.clone()
    } else {
        let moderates = r.context_id.is_some_and(|c| seen.moderated.contains(&c));
        managed(
            viewer,
            &r.kind,
            own,
            seen.rights.get(&r.kind).map(|may| Rights {
                change_own: may.change_own
                    && author_stands(&seen.acl, seen.ctx, author, may.create),
                ..*may
            }),
            moderates,
        )
    };
    let facts = seen.menu.facts(&managed, own, r.featured);
    seen.menu.decide(&facts, r.object_id, own)
}

/// `viewer` with editing and deleting an item of another kind than a feed
/// post decided by that kind's rules: `rights` says what the viewer may do
/// with its items (`None` for a kind whose rules aren't known, which offers
/// neither), and `moderates` that they moderate the group it is in.
fn managed(
    viewer: &ItemViewer,
    kind: &str,
    own: bool,
    rights: Option<Rights>,
    moderates: bool,
) -> ItemViewer {
    let Some(rights) = rights else {
        return ItemViewer {
            can_edit: false,
            can_delete: false,
            ..viewer.clone()
        };
    };
    // A discussion's author edits it only while it's unlocked, which the
    // feed doesn't read: staff alone are offered it here.
    let author_edits = own && rights.change_own && kind != "discussion";
    ItemViewer {
        can_edit: rights.edit_any || author_edits,
        can_delete: own || rights.delete_any || moderates,
        ..viewer.clone()
    }
}

fn render_row(page: &Shared<'_>, seen: &Seen<'_>, r: Row) -> Activity {
    let doc_version = r.doc_version;
    let reveal = |hidden: bool, who: Id| {
        if !hidden || seen.ctx.owns(who) || seen.ctx.reveal_anonymous {
            page.profiles.get(&who).cloned()
        } else {
            None
        }
    };
    let doc = page.documents.get(&r.object_id);
    // Feed posts are edited here; other kinds in their own module.
    let feed_post = r.kind == crate::KIND;
    let own = seen.ctx.owns(r.author_id);
    let author = page.profiles.get(&r.author_id);
    let post = crate::permissions::POST;
    let poll = doc.and_then(|d| d.poll.as_ref()).map(|def| {
        def.to_poll(
            r.object_id,
            r.author_id,
            seen.ctx,
            seen.poll_rights,
            page.polls.get(&r.object_id).unwrap_or(&page.no_counts),
            seen.voted.get(&r.object_id).copied(),
        )
    });
    let viewer = seen.marks.viewer(
        r.object_id,
        r.comments_enabled,
        feed_post && own && seen.changes_own && author_stands(&seen.acl, seen.ctx, author, post),
        // Group moderators delete feed posts in their group.
        feed_post
            && (own
                || seen.moderates_all
                || r.context_id.is_some_and(|c| seen.moderated.contains(&c))),
    );
    let actions = row_actions(seen, &r, viewer.as_ref(), own, author);
    let mut activity = Activity {
        id: r.id,
        verb: r.verb,
        actor: reveal(r.actor_hidden, r.actor_id),
        owner_id: r.owner_id,
        object: Item {
            id: r.object_id,
            author: reveal(r.anonymous, r.author_id),
            anonymous: r.anonymous,
            audience: r.audience,
            selected: una_social::kind::may_see_own_picks(seen.ctx, r.author_id, r.audience)
                .then(|| page.selected.get(&r.object_id).cloned())
                .flatten(),
            context_id: r.context_id,
            card: doc.map(|d| d.card()).unwrap_or_default(),
            media: doc
                .map(|d| una_media::sign(page.state, d.media.iter().cloned()))
                .unwrap_or_default(),
            poll,
            links: doc.map(|d| d.links.clone()).unwrap_or_default(),
            stats: ItemStats {
                comments: r.comments,
                reactions: r.reactions,
                reposts: r.reposts,
                views: r.views,
                score: r.vote_score,
            },
            published_at: r.published_at,
            viewer,
            actions,
            kind: r.kind,
        },
        pinned: r.pinned,
        sticky: r.sticky,
        promoted: r.promoted,
        viewer: seen.ctx.acting.map(|_| ActivityViewer {
            reposted: seen.reposted.contains(&r.object_id),
            can_repost: matches!(r.audience, Audience::Public | Audience::Members),
        }),
        created_at: r.created_at,
        version: String::new(),
    };
    activity.version = version(&activity, doc_version);
    activity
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_kind_is_managed_by_its_rules() {
        let viewer = ItemViewer {
            can_react: true,
            can_edit: true,
            can_delete: true,
            ..ItemViewer::default()
        };
        let may = |kind, own, rights: Option<(bool, bool)>, moderates| {
            let rights = rights.map(|(edit_any, delete_any)| Rights {
                create: "posts.create",
                change_own: true,
                edit_any,
                delete_any,
            });
            let m = managed(&viewer, kind, own, rights, moderates);
            (m.can_edit, m.can_delete)
        };
        // Suspended: they may still delete their own.
        let own = managed(&viewer, "post", true, Some(Rights::default()), false);
        assert_eq!((own.can_edit, own.can_delete), (false, true));
        // Rules unknown: neither, even their own.
        assert_eq!(may("poll", true, None, true), (false, false));
        // A member: their own post; nobody else's, in a group they don't moderate.
        assert_eq!(may("post", true, Some((false, false)), false), (true, true));
        assert_eq!(
            may("post", false, Some((false, false)), false),
            (false, false)
        );
        // The group's moderator deletes it, and doesn't edit it.
        assert_eq!(
            may("post", false, Some((false, false)), true),
            (false, true)
        );
        // Staff edit and delete anyone's.
        assert_eq!(may("event", false, Some((true, true)), false), (true, true));
        // A discussion's author deletes it here but edits it on its page.
        assert_eq!(
            may("discussion", true, Some((false, false)), false),
            (false, true)
        );
        assert!(managed(&viewer, "post", false, None, false).can_react);
    }
}
