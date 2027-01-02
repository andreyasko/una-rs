//! Who is asking, and the one rule for what they may see: [`can_view`] for
//! a single item and [`push_visible`] for the same rule as SQL.

use sqlx::{Postgres, QueryBuilder};
use una_acl::Acl;
use una_core::{Error, Id, Result};
use una_identity::MaybeViewer;
use una_kernel::AppState;

use crate::{Audience, ContentMeta, ContentState, Contexts, Gates, Moderation, permissions};

/// What a visibility decision needs to know about the requester.
#[derive(Debug, Clone, Default)]
pub struct ViewerCtx {
    /// The workspace whose items they see; with none, no item.
    pub workspace: Option<Id>,
    pub signed_in: bool,
    /// The profile the request acts as; graph relations are its relations.
    pub acting: Option<Id>,
    /// Every profile of the requester's account in the workspace: they see
    /// their own content whichever of them they act as.
    pub owned: Vec<Id>,
    /// Holds `content.view_unpublished`: opened by id, an item waiting for
    /// review, rejected, scheduled or processing is seen as its audience
    /// would see it published (moderators and admins by default). Lists
    /// never show them.
    pub view_unpublished: bool,
    /// Holds `content.reveal_anonymous`: told who wrote anonymous items.
    pub reveal_anonymous: bool,
    /// Told whom `selected` items are shown to: holds the sensitive
    /// `content.view_picks` and has it open ([`ViewerCtx::picks`]).
    pub view_picks: bool,
    /// Holds `social.moderate`: opened by id, an item with an open report
    /// (or one a reported comment is on) is seen whatever its audience,
    /// each read audited (`report.read`).
    pub reports: bool,
    /// Who is asking, to audit what they read past their own audience.
    pub reader: Option<una_acl::Reader>,
    /// The open elevation of the sensitive `content.view_private`: opened
    /// by id, an item its audience leaves the viewer out of is seen, each
    /// read audited (`elevation.read`). Never in lists.
    pub private: Option<una_acl::Elevation>,
    /// The open elevation of `content.view_picks`, whose reads are audited.
    pub picks: Option<una_acl::Elevation>,
    /// The acting profile is a guest of its workspace: nothing outside
    /// `contexts` is there for it but its own.
    pub guest: bool,
    /// Contexts the acting profile is an active member of.
    pub contexts: Vec<Id>,
    /// Those of `contexts` whose content it moderates: none while its
    /// standing limits it, as [`Contexts::moderates`] says.
    pub moderates: Vec<Id>,
    /// The requester's roles, for content limited to some roles.
    pub roles: Vec<String>,
}

impl ViewerCtx {
    /// A guest holding none of the view permissions, as a guest does by
    /// default; [`ViewerCtx::load`] asks the Acl, so that a site may grant
    /// them to guests too. A guest sees the site's own workspace.
    pub fn guest() -> Self {
        Self {
            workspace: Some(una_identity::HOME_WORKSPACE),
            roles: vec![una_kernel::roles::GUEST.to_owned()],
            ..Self::default()
        }
    }

    /// The requester's context. For a profile it comes from memory when
    /// it can: triggers tell servers when a profile's memberships or its
    /// account's profiles change.
    pub async fn load(state: &AppState, viewer: &MaybeViewer) -> Result<Self> {
        let Some(viewer) = &viewer.0 else {
            // A guest has no session to open an elevation on.
            let (acl, roles) = (state.ext::<Acl>(), una_acl::RoleSet::guest());
            return Ok(Self {
                view_unpublished: acl.allows(&roles, permissions::VIEW_UNPUBLISHED),
                reveal_anonymous: acl.allows(&roles, permissions::REVEAL_ANONYMOUS),
                ..Self::guest()
            });
        };
        let standing = match viewer.profile_id {
            Some(profile) => state
                .ext::<ViewerContexts>()
                .0
                .get_or_load(&[profile], None, |_| async move {
                    let standing = Standing::load(state, viewer, Some(profile)).await?;
                    Ok::<_, Error>(std::collections::HashMap::from([(profile, standing)]))
                })
                .await?
                .remove(&profile)
                .unwrap_or_default(),
            None => Standing::load(state, viewer, None).await?,
        };
        let acl = state.ext::<Acl>();
        // Holding a sensitive permission isn't using it: only an elevation
        // open on this session counts, read for those who hold one (one
        // query, from the primary), so nobody else pays for it.
        let holds = |p: &str| acl.allows(&viewer.roles, p);
        let (private, picks) = if holds(permissions::VIEW_PRIVATE) || holds(permissions::VIEW_PICKS)
        {
            let open = una_acl::elevation::open_on(state.db(), viewer.session_id).await?;
            let find = |p: &str| open.iter().find(|e| e.permission == p && holds(p)).cloned();
            (
                find(permissions::VIEW_PRIVATE),
                find(permissions::VIEW_PICKS),
            )
        } else {
            (None, None)
        };
        Ok(Self {
            workspace: Some(viewer.workspace_id),
            guest: viewer.place().guest.is_some(),
            signed_in: true,
            acting: viewer.profile_id,
            owned: standing.owned,
            view_unpublished: holds(permissions::VIEW_UNPUBLISHED),
            reveal_anonymous: holds(permissions::REVEAL_ANONYMOUS),
            view_picks: picks.is_some(),
            reports: holds(permissions::MODERATE_REPORTS),
            reader: Some(una_acl::Reader {
                account: viewer.account_id,
                profile: viewer.profile_id,
                session: viewer.session_id,
            }),
            private,
            picks,
            contexts: standing.contexts,
            moderates: if viewer.roles.limited().is_none() {
                standing.moderates
            } else {
                Vec::new()
            },
            roles: viewer.roles.iter().map(str::to_owned).collect(),
        })
    }

    pub fn owns(&self, author: Id) -> bool {
        self.owned.contains(&author)
    }

    /// Whether an item is where the viewer is let in, whatever its audience:
    /// everything in their workspace, or for a guest of it what is in their
    /// contexts. A gate answers for what is behind it.
    fn reaches(&self, item: &ContentMeta) -> bool {
        !self.guest
            || item.gate.is_some()
            || item.context_id.is_some_and(|c| self.contexts.contains(&c))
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
    async fn load(
        state: &AppState,
        viewer: &una_identity::Viewer,
        profile: Option<Id>,
    ) -> Result<Self> {
        let memberships = async {
            match profile {
                Some(profile) => state.ext::<Contexts>().memberships(state, profile).await,
                None => Ok(Vec::new()),
            }
        };
        let (owned, memberships) = futures::try_join!(
            una_identity::owned_profile_ids(
                state.db().rw(),
                viewer.account_id,
                viewer.workspace_id
            ),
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
    /// The item's gate opens to the viewer ([`Gates::opens`]); asked only of
    /// items behind one.
    pub gate: bool,
}

/// The visibility policy for one item, as lists apply it: one of the
/// viewer's workspace, and there its author's,
/// or published, approved and shown to the viewer by its audience, or by
/// its gate for one behind a gate, which only its module lists
/// ([`push_visible`]). Nobody sees past it in a list; opened by id,
/// [`crate::visible`] also lets holders of `content.view_unpublished`,
/// report moderators and open elevations through.
pub fn can_view(viewer: &ViewerCtx, item: &ContentMeta, ties: &Ties) -> bool {
    if viewer.workspace != Some(item.workspace_id) || item.state == ContentState::Deleted {
        return false;
    }
    if viewer.owns(item.author_id) {
        return true;
    }
    if !viewer.reaches(item) {
        return false;
    }
    if item.state != ContentState::Published || item.moderation != Moderation::Approved {
        return false;
    }
    audience_lets(viewer, item, ties)
}

/// Whether the item's audience, roles and blocks let the viewer see it,
/// whatever its state.
fn audience_lets(viewer: &ViewerCtx, item: &ContentMeta, ties: &Ties) -> bool {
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
    if item.gate.is_some() {
        return ties.gate;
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
/// aliased `alias`, for a list. Every value is bound, never interpolated.
/// An item behind a gate is left out, its author's own too: the module that
/// keeps it lists it ([`crate::Gate`]). For ids already known, ask
/// [`push_visible_by_id`].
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
pub const VIEWER_COLUMNS: &str = "workspace bigint, guest boolean, signed_in boolean, acting bigint, owned bigint[], contexts bigint[], roles text[]";

/// One viewer as a row for [`VIEWER_COLUMNS`]; add your own keys to it.
pub fn viewer_row(viewer: &ViewerCtx) -> serde_json::Map<String, serde_json::Value> {
    let ids = |ids: &[Id]| ids.iter().map(|id| id.get()).collect::<Vec<_>>();
    let mut row = serde_json::Map::new();
    row.insert("workspace".into(), viewer.workspace.map(Id::get).into());
    row.insert("guest".into(), viewer.guest.into());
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
    /// The workspace whose items the viewer sees, as a `bigint`.
    pub fn push_workspace(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push_bind(v.workspace.map(Id::get)).push("::bigint");
            }
            Self::Columns(v) => {
                query.push(format!("{}.workspace", safe_alias(v)));
            }
        }
    }

    /// Whether the viewer is a guest of the workspace, who reaches nothing
    /// outside their contexts, as a `boolean`. A gate asks it where it lets
    /// in more than members.
    pub fn push_guest(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push(if v.guest { "TRUE" } else { "FALSE" });
            }
            Self::Columns(v) => {
                query.push(format!("{}.guest", safe_alias(v)));
            }
        }
    }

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

    /// Whether the viewer is signed in, as a `boolean`.
    pub fn push_signed_in(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push_bind(v.signed_in);
            }
            Self::Columns(v) => {
                query.push(format!("{}.signed_in", safe_alias(v)));
            }
        }
    }

    /// The contexts the acting profile is an active member of, as a
    /// `bigint[]`.
    pub fn push_contexts(self, query: &mut QueryBuilder<Postgres>) {
        self.push_ids(query, "contexts", |v| &v.contexts);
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

    /// The viewer's roles, as a `text[]`.
    pub fn push_roles(self, query: &mut QueryBuilder<Postgres>) {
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
    push_rule(query, alias, viewer, Shown::Published, None);
}

/// [`push_visible_as`] for items asked for by id, whichever kind they are:
/// one behind a gate is seen when its gate opens. Not for a list, which
/// would show a module's items where the module doesn't.
///
/// # Panics
/// If an alias isn't a plain lowercase identifier.
pub fn push_visible_by_id(
    query: &mut QueryBuilder<Postgres>,
    alias: &str,
    viewer: ViewerValues<'_>,
    gates: &Gates,
) {
    push_rule(query, alias, viewer, Shown::Published, Some(gates));
}

/// Which items [`push_rule`] lets an audience see.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shown {
    /// Published and approved, as every list shows them.
    Published,
    /// Also waiting for review, rejected, scheduled or processing: what
    /// `content.view_unpublished` opens by id.
    Unpublished,
}

/// The visibility rule as SQL. Nothing of another workspace passes, a gate's
/// items and the viewer's own there included. The predicate has no clause for staff:
/// staff see what they see because they hold a permission, by id
/// ([`crate::visible`]), never by an `OR TRUE` here. Without `gates` items
/// behind one are left out; with them, a gate answers in the audience's place.
pub(crate) fn push_rule(
    query: &mut QueryBuilder<Postgres>,
    alias: &str,
    viewer: ViewerValues<'_>,
    shown: Shown,
    gates: Option<&Gates>,
) {
    let c = safe_alias(alias);

    query.push(format!("({c}.workspace_id = "));
    viewer.push_workspace(query);
    query.push(format!(" AND {c}.state <> 'deleted' AND "));
    if gates.is_none() {
        query.push(format!("{c}.gate IS NULL AND "));
    }
    query.push("(");
    query.push(format!("{c}.author_id = ANY("));
    viewer.push_ids(query, "owned", |v| &v.owned);
    query.push(")");
    query.push(match shown {
        Shown::Published => format!(" OR ({c}.state = 'published' AND {c}.moderation = 'approved'"),
        Shown::Unpublished => {
            format!(" OR ({c}.state IN ('published', 'scheduled', 'processing')")
        }
    });
    if !matches!(viewer, ViewerValues::Bound(v) if !v.guest) {
        query.push(" AND (NOT ");
        viewer.push_guest(query);
        // No context is a no, and not null, which would be no answer.
        query.push(format!(
            " OR {c}.gate IS NOT NULL OR ({c}.context_id IS NOT NULL AND {c}.context_id = ANY("
        ));
        viewer.push_ids(query, "contexts", |v| &v.contexts);
        query.push(")))");
    }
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
    if let Some(gates) = gates {
        gates.push_opens(query, c, viewer);
    }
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
