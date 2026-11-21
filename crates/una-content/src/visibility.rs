//! Who is asking, and the one rule for what they may see: [`can_view`] for
//! a single item and [`push_visible`] for the same rule as SQL.

use sqlx::{Postgres, QueryBuilder};
use una_acl::Acl;
use una_core::{Error, Id, Result};
use una_identity::MaybeViewer;
use una_kernel::AppState;

use crate::{Audience, ContentMeta, ContentState, Contexts, Moderation, permissions};

/// What a visibility decision needs to know about the requester.
#[derive(Debug, Clone, Default)]
pub struct ViewerCtx {
    pub signed_in: bool,
    /// The profile the request acts as; graph relations are its relations.
    pub acting: Option<Id>,
    /// Every profile of the requester's account: they see their own content
    /// whichever profile they act as.
    pub owned: Vec<Id>,
    /// Holds `content.view_any`: sees every item that isn't deleted, past
    /// its audience, state, moderation and blocks (moderators and admins
    /// by default).
    pub view_any: bool,
    /// Holds `content.reveal_anonymous`: told who wrote anonymous items.
    pub reveal_anonymous: bool,
    /// Holds `content.view_picks`: told whom `selected` items are shown to.
    pub view_picks: bool,
    /// Contexts the acting profile is an active member of.
    pub contexts: Vec<Id>,
    /// Those of `contexts` whose content it moderates.
    pub moderates: Vec<Id>,
    /// The requester's roles, for content limited to some roles.
    pub roles: Vec<String>,
}

impl ViewerCtx {
    /// A guest holding none of the view permissions, as a guest does by
    /// default; [`ViewerCtx::load`] asks the Acl, so that a site may grant
    /// them to guests too.
    pub fn guest() -> Self {
        Self {
            roles: vec![una_kernel::roles::GUEST.to_owned()],
            ..Self::default()
        }
    }

    /// The requester's context. For a profile it comes from memory when
    /// it can: triggers tell servers when a profile's memberships or its
    /// account's profiles change.
    pub async fn load(state: &AppState, viewer: &MaybeViewer) -> Result<Self> {
        let Some(viewer) = &viewer.0 else {
            let (acl, roles) = (state.ext::<Acl>(), una_acl::RoleSet::guest());
            return Ok(Self {
                view_any: acl.allows(&roles, permissions::VIEW_ANY),
                reveal_anonymous: acl.allows(&roles, permissions::REVEAL_ANONYMOUS),
                view_picks: acl.allows(&roles, permissions::VIEW_PICKS),
                ..Self::guest()
            });
        };
        let standing = match viewer.profile_id {
            Some(profile) => state
                .ext::<ViewerContexts>()
                .0
                .get_or_load(&[profile], None, |_| async move {
                    let standing = Standing::load(state, viewer.account_id, Some(profile)).await?;
                    Ok::<_, Error>(std::collections::HashMap::from([(profile, standing)]))
                })
                .await?
                .remove(&profile)
                .unwrap_or_default(),
            None => Standing::load(state, viewer.account_id, None).await?,
        };
        let acl = state.ext::<Acl>();
        Ok(Self {
            signed_in: true,
            acting: viewer.profile_id,
            owned: standing.owned,
            view_any: acl.allows(&viewer.roles, permissions::VIEW_ANY),
            reveal_anonymous: acl.allows(&viewer.roles, permissions::REVEAL_ANONYMOUS),
            view_picks: acl.allows(&viewer.roles, permissions::VIEW_PICKS),
            contexts: standing.contexts,
            moderates: standing.moderates,
            roles: viewer.roles.iter().map(str::to_owned).collect(),
        })
    }

    pub fn owns(&self, author: Id) -> bool {
        self.owned.contains(&author)
    }
}

/// The change topic whose detail is a profile whose memberships, or whose
/// account's profiles, changed.
pub const VIEWERS_CHANGED: &str = "content.viewers";

/// What [`ViewerCtx`] needs from the database about a profile.
#[derive(Debug, Clone, Default)]
pub(crate) struct Standing {
    owned: Vec<Id>,
    contexts: Vec<Id>,
    moderates: Vec<Id>,
}

impl Standing {
    /// Two queries at once, from the primary: the result is kept.
    async fn load(state: &AppState, account: Id, profile: Option<Id>) -> Result<Self> {
        let memberships = async {
            match profile {
                Some(profile) => state.ext::<Contexts>().memberships(state, profile).await,
                None => Ok(Vec::new()),
            }
        };
        let (owned, memberships) = futures::try_join!(
            una_identity::owned_profile_ids(state.db(), account),
            memberships,
        )?;
        Ok(Self {
            owned,
            moderates: memberships
                .iter()
                .filter(|m| m.moderates)
                .map(|m| m.context)
                .collect(),
            contexts: memberships.into_iter().map(|m| m.context).collect(),
        })
    }
}

/// Signed-in requesters' standing by acting profile, kept for
/// `[cache] sessions_seconds`.
pub(crate) struct ViewerContexts(pub(crate) una_kernel::IdCache<Standing>);

/// How the acting profile relates to an item's author.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ties {
    pub follows_author: bool,
    pub friends_with_author: bool,
    /// Either blocks the other.
    pub blocked: bool,
    /// The item's author picked the acting profile (`content_picks`);
    /// asked only of items with audience `selected`.
    pub picked: bool,
}

/// The visibility policy for one item.
pub fn can_view(viewer: &ViewerCtx, item: &ContentMeta, ties: &Ties) -> bool {
    if item.state == ContentState::Deleted {
        return false;
    }
    if viewer.view_any || viewer.owns(item.author_id) {
        return true;
    }
    if item.state != ContentState::Published || item.moderation != Moderation::Approved {
        return false;
    }
    let acting = viewer.acting.is_some();
    // An anonymous item stays visible across a block: hiding it would name its author.
    if acting && ties.blocked && !item.anonymous {
        return false;
    }
    if let Some(allowed) = &item.allowed_roles
        && !allowed.iter().any(|r| viewer.roles.contains(r))
    {
        return false;
    }
    match item.audience {
        Audience::Public => true,
        Audience::Members => viewer.signed_in,
        Audience::Followers => acting && (ties.follows_author || ties.friends_with_author),
        Audience::Friends => acting && ties.friends_with_author,
        Audience::Context => item
            .context_id
            .is_some_and(|c| viewer.contexts.contains(&c)),
        Audience::Private => false,
        // A picked profile still has to be the author's friend, as UNA
        // checks for its "Specific friends"; a picked role is enough by
        // itself. In a group, only its members.
        Audience::Selected => {
            item.context_id.is_none_or(|c| viewer.contexts.contains(&c))
                && ((acting && ties.picked && ties.friends_with_author)
                    || item.selected_roles.iter().any(|r| viewer.roles.contains(r)))
        }
    }
}

/// Appends [`can_view`] as a SQL boolean expression over the `content` row
/// aliased `alias`. Every value is bound, never interpolated.
///
/// # Panics
/// If `alias` isn't a plain lowercase identifier.
pub fn push_visible(query: &mut QueryBuilder<Postgres>, alias: &str, viewer: &ViewerCtx) {
    push_visible_as(query, alias, ViewerValues::Bound(viewer));
}

/// Where the viewer's values in [`push_visible_as`] come from.
#[derive(Clone, Copy)]
pub enum ViewerValues<'a> {
    /// Bound from one viewer, as [`push_visible`] does.
    Bound(&'a ViewerCtx),
    /// Columns of a row aliased so, with one viewer a row: the columns of
    /// [`VIEWER_COLUMNS`], filled by [`viewer_row`]. One query then answers
    /// for many viewers (`jsonb_to_recordset`).
    Columns(&'a str),
}

/// The record columns [`ViewerValues::Columns`] reads, for
/// `jsonb_to_recordset(...) AS v(<these>, ...)`.
pub const VIEWER_COLUMNS: &str = "view_any boolean, signed_in boolean, acting bigint, owned bigint[], contexts bigint[], roles text[]";

/// One viewer as a row for [`VIEWER_COLUMNS`]; add your own keys to it.
pub fn viewer_row(viewer: &ViewerCtx) -> serde_json::Map<String, serde_json::Value> {
    let ids = |ids: &[Id]| ids.iter().map(|id| id.get()).collect::<Vec<_>>();
    let mut row = serde_json::Map::new();
    row.insert("view_any".into(), viewer.view_any.into());
    row.insert("signed_in".into(), viewer.signed_in.into());
    row.insert("acting".into(), viewer.acting.map(Id::get).into());
    row.insert("owned".into(), ids(&viewer.owned).into());
    row.insert("contexts".into(), ids(&viewer.contexts).into());
    row.insert("roles".into(), viewer.roles.clone().into());
    row
}

fn safe_alias(alias: &str) -> &str {
    assert!(
        !alias.is_empty() && alias.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
        "unsafe SQL alias `{alias}`"
    );
    alias
}

impl ViewerValues<'_> {
    /// The acting profile, as a `bigint` (null for guests).
    pub fn push_acting(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push_bind(v.acting.map(Id::get)).push("::bigint");
            }
            Self::Columns(v) => {
                query.push(format!("{}.acting", safe_alias(v)));
            }
        }
    }

    fn push_view_any(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push(if v.view_any { "TRUE" } else { "FALSE" });
            }
            Self::Columns(v) => {
                query.push(format!("{}.view_any", safe_alias(v)));
            }
        }
    }

    fn push_signed_in(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push_bind(v.signed_in);
            }
            Self::Columns(v) => {
                query.push(format!("{}.signed_in", safe_alias(v)));
            }
        }
    }

    fn push_ids(
        self,
        query: &mut QueryBuilder<Postgres>,
        column: &str,
        ids: impl Fn(&ViewerCtx) -> &[Id],
    ) {
        match self {
            Self::Bound(v) => {
                query
                    .push_bind(ids(v).iter().map(|id| id.get()).collect::<Vec<i64>>())
                    .push("::bigint[]");
            }
            Self::Columns(v) => {
                query.push(format!("{}.{column}", safe_alias(v)));
            }
        }
    }

    fn push_roles(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push_bind(v.roles.clone()).push("::text[]");
            }
            Self::Columns(v) => {
                query.push(format!("{}.roles", safe_alias(v)));
            }
        }
    }
}

/// [`push_visible`] with the viewer's values from `viewer`: bound, or the
/// columns of a viewers row, so one statement checks many viewers.
///
/// # Panics
/// If an alias isn't a plain lowercase identifier.
pub fn push_visible_as(query: &mut QueryBuilder<Postgres>, alias: &str, viewer: ViewerValues<'_>) {
    let c = safe_alias(alias);

    query.push(format!("({c}.state <> 'deleted' AND ("));
    viewer.push_view_any(query);
    query.push(format!(" OR {c}.author_id = ANY("));
    viewer.push_ids(query, "owned", |v| &v.owned);
    query.push(")");
    query.push(format!(
        " OR ({c}.state = 'published' AND {c}.moderation = 'approved'"
    ));
    query.push(format!(
        " AND ({c}.anonymous OR NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = "
    ));
    query.push(format!("{c}.author_id AND b.blocked_id = "));
    viewer.push_acting(query);
    query.push(") OR (b.blocker_id = ");
    viewer.push_acting(query);
    query.push(format!(" AND b.blocked_id = {c}.author_id)))"));
    query.push(format!(
        " AND ({c}.allowed_roles IS NULL OR {c}.allowed_roles && "
    ));
    viewer.push_roles(query);
    query.push(")");
    query.push(format!(" AND ({c}.audience = 'public'"));
    query.push(format!(" OR ({c}.audience = 'members' AND "));
    viewer.push_signed_in(query);
    query.push(")");
    query.push(format!(" OR ({c}.audience = 'followers' AND ("));
    query.push("EXISTS (SELECT 1 FROM follows f WHERE f.follower_id = ");
    viewer.push_acting(query);
    query.push(format!(" AND f.followee_id = {c}.author_id) OR "));
    push_friendship(query, c, viewer);
    query.push("))");
    query.push(format!(" OR ({c}.audience = 'friends' AND "));
    push_friendship(query, c, viewer);
    query.push(")");
    query.push(format!(
        " OR ({c}.audience = 'context' AND {c}.context_id = ANY("
    ));
    viewer.push_ids(query, "contexts", |v| &v.contexts);
    query.push("))");
    // Picked and still a friend, or holding a picked role; in a group,
    // a member. The pick is found by `content_picks`' primary key.
    query.push(format!(
        " OR ({c}.audience = 'selected' AND ({c}.context_id IS NULL OR {c}.context_id = ANY("
    ));
    viewer.push_ids(query, "contexts", |v| &v.contexts);
    query.push(format!(")) AND ({c}.selected_roles && "));
    viewer.push_roles(query);
    query.push(format!(
        " OR (EXISTS (SELECT 1 FROM content_picks p WHERE p.content_id = {c}.id AND p.profile_id = "
    ));
    viewer.push_acting(query);
    query.push(") AND ");
    push_friendship(query, c, viewer);
    query.push(")))");
    query.push("))))");
}

fn push_friendship(query: &mut QueryBuilder<Postgres>, c: &str, viewer: ViewerValues<'_>) {
    query.push("EXISTS (SELECT 1 FROM friendships fr WHERE ");
    viewer.push_acting(query);
    query.push(" IS NOT NULL AND fr.a_id = LEAST(");
    viewer.push_acting(query);
    query.push(format!(", {c}.author_id) AND fr.b_id = GREATEST("));
    viewer.push_acting(query);
    query.push(format!(", {c}.author_id))"));
}
