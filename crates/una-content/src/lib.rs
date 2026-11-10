//! Shared content rows and the one visibility policy every module uses.
//!
//! [`can_view`] states the policy for a single item. [`push_visible`] writes
//! the same rule as a SQL predicate, so feeds and lists filter in the
//! database and pages are never short. A randomized test checks that the
//! two agree.
//!
//! UNA packed privacy, a membership level or a negative context id into one
//! `allow_view_to` string and checked most lists in PHP after the query.
//! Here those are separate typed columns, and list queries never re-check
//! visibility in application code.

pub mod html;

mod events;

pub use events::ItemPublished;

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use una_core::{Error, Id, Result};
use una_db::Db;
use una_identity::MaybeViewer;
use una_kernel::{AppState, Manifest, Module, Registrar};
use utoipa::ToSchema;

pub struct ContentModule;

impl Module for ContentModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "content",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity", "graph"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|_state: AppState| async { Ok(Contexts::default()) });
        r.extension(|state: AppState| async move { Ok(Cards::new(state.config().cache.items())) });
        r.extension(|state: AppState| async move {
            Ok(ViewerContexts(una_kernel::IdCache::new(
                state.config().cache.sessions(),
            )))
        });
        r.on_change_detail(
            VIEWERS_CHANGED,
            |state: AppState, id: Option<String>| async move {
                if let Some(viewers) = state.try_ext::<ViewerContexts>() {
                    viewers.0.changed(id.as_deref());
                }
                Ok(())
            },
        );
        r.on_change_detail(
            CARDS_CHANGED,
            |state: AppState, id: Option<String>| async move {
                if let Some(cards) = state.try_ext::<Cards>() {
                    cards.cache.changed(id.as_deref());
                }
                Ok(())
            },
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "audience", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Public,
    /// Anyone signed in.
    Members,
    /// The author's followers and friends.
    Followers,
    Friends,
    /// Members of the context it was posted into.
    Context,
    /// Only the author.
    Private,
}

impl Audience {
    pub const ALL: [Self; 6] = [
        Self::Public,
        Self::Members,
        Self::Followers,
        Self::Friends,
        Self::Context,
        Self::Private,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "content_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ContentState {
    Draft,
    /// Waiting for `publish_at`.
    Scheduled,
    /// Waiting for media processing.
    Processing,
    Published,
    /// Hidden by its author.
    Hidden,
    Deleted,
}

impl ContentState {
    pub const ALL: [Self; 6] = [
        Self::Draft,
        Self::Scheduled,
        Self::Processing,
        Self::Published,
        Self::Hidden,
        Self::Deleted,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "moderation_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Moderation {
    Approved,
    Pending,
    Rejected,
}

impl Moderation {
    pub const ALL: [Self; 3] = [Self::Approved, Self::Pending, Self::Rejected];
}

/// The columns visibility and shared features need.
#[derive(Debug, Clone)]
pub struct ContentMeta {
    pub id: Id,
    pub kind: String,
    pub author_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
    pub audience: Audience,
    pub state: ContentState,
    pub moderation: Moderation,
    pub comments_enabled: bool,
    /// Roles that may see it, on top of its audience; `None` for anyone.
    pub allowed_roles: Option<Vec<String>>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// What a visibility decision needs to know about the requester.
#[derive(Debug, Clone, Default)]
pub struct ViewerCtx {
    pub signed_in: bool,
    /// The profile the request acts as; graph relations are its relations.
    pub acting: Option<Id>,
    /// Every profile of the requester's account: they see their own content
    /// whichever profile they act as.
    pub owned: Vec<Id>,
    /// Moderators and admins see everything that isn't deleted.
    pub staff: bool,
    /// Contexts the acting profile is an active member of.
    pub contexts: Vec<Id>,
    /// Those of `contexts` whose content it moderates.
    pub moderates: Vec<Id>,
    /// The requester's roles, for content limited to some roles.
    pub roles: Vec<String>,
}

impl ViewerCtx {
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
            return Ok(Self::guest());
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
        Ok(Self {
            signed_in: true,
            acting: viewer.profile_id,
            owned: standing.owned,
            staff: viewer.roles.is_staff(),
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
struct Standing {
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
struct ViewerContexts(una_kernel::IdCache<Standing>);

/// How the acting profile relates to an item's author.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ties {
    pub follows_author: bool,
    pub friends_with_author: bool,
    /// Either blocks the other.
    pub blocked: bool,
}

/// The visibility policy for one item.
pub fn can_view(viewer: &ViewerCtx, item: &ContentMeta, ties: &Ties) -> bool {
    if item.state == ContentState::Deleted {
        return false;
    }
    if viewer.staff || viewer.owns(item.author_id) {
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
pub const VIEWER_COLUMNS: &str = "staff boolean, signed_in boolean, acting bigint, owned bigint[], contexts bigint[], roles text[]";

/// One viewer as a row for [`VIEWER_COLUMNS`]; add your own keys to it.
pub fn viewer_row(viewer: &ViewerCtx) -> serde_json::Map<String, serde_json::Value> {
    let ids = |ids: &[Id]| ids.iter().map(|id| id.get()).collect::<Vec<_>>();
    let mut row = serde_json::Map::new();
    row.insert("staff".into(), viewer.staff.into());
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

    fn push_staff(self, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Bound(v) => {
                query.push(if v.staff { "TRUE" } else { "FALSE" });
            }
            Self::Columns(v) => {
                query.push(format!("{}.staff", safe_alias(v)));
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
    viewer.push_staff(query);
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

const META_COLUMNS: &str = "c.id, c.kind, c.author_id, c.anonymous, c.context_id, c.audience, c.state, \
                            c.moderation, c.comments_enabled, c.allowed_roles, c.published_at, c.created_at";

#[derive(sqlx::FromRow)]
struct MetaRow {
    id: i64,
    kind: String,
    author_id: i64,
    anonymous: bool,
    context_id: Option<i64>,
    audience: Audience,
    state: ContentState,
    moderation: Moderation,
    comments_enabled: bool,
    allowed_roles: Option<Vec<String>>,
    published_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl From<MetaRow> for ContentMeta {
    fn from(r: MetaRow) -> Self {
        Self {
            id: Id::from_raw(r.id),
            kind: r.kind,
            author_id: Id::from_raw(r.author_id),
            anonymous: r.anonymous,
            context_id: r.context_id.map(Id::from_raw),
            audience: r.audience,
            state: r.state,
            moderation: r.moderation,
            comments_enabled: r.comments_enabled,
            allowed_roles: r.allowed_roles,
            published_at: r.published_at,
            created_at: r.created_at,
        }
    }
}

/// An item `viewer` may see, or `NotFound` (never `Forbidden`, which would
/// confirm that something hidden exists).
pub async fn visible(db: &Db, viewer: &ViewerCtx, id: Id) -> Result<ContentMeta> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {META_COLUMNS} FROM content c WHERE c.id = "
    ));
    query.push_bind(id.get()).push(" AND ");
    push_visible(&mut query, "c", viewer);
    let row: Option<MetaRow> = query.build_query_as().fetch_optional(db.ro()).await?;
    row.map(ContentMeta::from)
        .ok_or(Error::not_found("content"))
}

/// Ids among `ids` that `viewer` may see.
pub async fn visible_ids(db: &Db, viewer: &ViewerCtx, ids: &[Id]) -> Result<Vec<Id>> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut query = QueryBuilder::new("SELECT c.id FROM content c WHERE c.id = ANY(");
    query.push_bind(ids).push(") AND ");
    push_visible(&mut query, "c", viewer);
    let rows: Vec<i64> = query.build_query_scalar().fetch_all(db.ro()).await?;
    Ok(rows.into_iter().map(Id::from_raw).collect())
}

/// A row of `content` without visibility checks, for owners and jobs.
pub async fn load(conn: &mut PgConnection, id: Id) -> Result<Option<ContentMeta>> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {META_COLUMNS} FROM content c WHERE c.id = "
    ));
    query.push_bind(id.get());
    let row: Option<MetaRow> = query.build_query_as().fetch_optional(conn).await?;
    Ok(row.map(ContentMeta::from))
}

#[derive(Debug, Clone)]
pub struct NewContent {
    pub kind: &'static str,
    pub author_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
    pub audience: Audience,
    pub state: ContentState,
    pub moderation: Moderation,
    pub publish_at: Option<DateTime<Utc>>,
    pub comments_enabled: bool,
}

/// Inserts the shared row and its counters; the module inserts its own row
/// with the same id in the same transaction.
pub async fn insert(conn: &mut PgConnection, id: Id, new: &NewContent) -> Result<()> {
    sqlx::query!(
        "INSERT INTO content (id, kind, author_id, anonymous, context_id, audience, state, moderation,
                              publish_at, published_at, comments_enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, CASE WHEN $7 = 'published'::content_state THEN now() END, $10)",
        id.get(),
        new.kind,
        new.author_id.get(),
        new.anonymous,
        new.context_id.map(Id::get),
        new.audience as Audience,
        new.state as ContentState,
        new.moderation as Moderation,
        new.publish_at,
        new.comments_enabled,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO content_stats (content_id) VALUES ($1)",
        id.get()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Limits who may see items to `roles` (on top of their audience), or
/// lifts the limit with `None`. Staff and authors always see their items.
pub async fn set_allowed_roles(
    conn: &mut PgConnection,
    ids: &[Id],
    roles: Option<&[String]>,
) -> Result<()> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    sqlx::query!(
        "UPDATE content SET allowed_roles = $2 WHERE id = ANY($1) AND allowed_roles IS DISTINCT FROM $2",
        &ids,
        roles as Option<&[String]>,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Moves an item to `state`, stamping `published_at` the first time it's published.
pub async fn set_state(conn: &mut PgConnection, id: Id, state: ContentState) -> Result<()> {
    sqlx::query!(
        "UPDATE content SET state = $2, updated_at = now(),
             published_at = CASE WHEN $2 = 'published'::content_state THEN COALESCE(published_at, now())
                                 ELSE published_at END
         WHERE id = $1",
        id.get(),
        state as ContentState,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Saves an edit to what every kind lets its author change: the audience
/// and whether the item takes comments.
pub async fn set_shared(
    conn: &mut PgConnection,
    id: Id,
    audience: Audience,
    comments_enabled: bool,
) -> Result<()> {
    sqlx::query!(
        "UPDATE content SET audience = $2, comments_enabled = $3, updated_at = now() WHERE id = $1",
        id.get(),
        audience as Audience,
        comments_enabled,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Announces a new item ([`ItemPublished`]) if it starts out published and
/// approved. A draft, a scheduled or a held item is announced when it gets
/// there.
pub async fn announce(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    new: &NewContent,
) -> Result<()> {
    if new.state == ContentState::Published && new.moderation == Moderation::Approved {
        let event = ItemPublished::new(new.kind, id, new.author_id, new.anonymous, new.context_id);
        una_kernel::publish(conn, state.ids(), &event).await?;
    }
    Ok(())
}

impl ContentMeta {
    /// Whether an edit that leaves the item in `state` publishes it for the
    /// first time, so it is announced rather than reported as changed.
    /// `held` is whether the edit left it waiting for a moderator.
    pub fn first_published_by(&self, state: ContentState, held: bool) -> bool {
        self.published_at.is_none()
            && state == ContentState::Published
            && self.moderation == Moderation::Approved
            && !held
    }
}

/// An active membership of a context.
#[derive(Debug, Clone, Copy)]
pub struct Membership {
    pub context: Id,
    /// The member moderates the context's content.
    pub moderates: bool,
}

/// Context memberships, provided by the module that owns contexts (groups).
pub trait ContextProvider: Send + Sync + 'static {
    /// Contexts `profile` is an active member of. Read from the primary:
    /// the result is kept in memory.
    fn memberships<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> BoxFuture<'a, Result<Vec<Membership>>>;

    /// The audience content posted by `profile` into `context` gets, given
    /// the one requested, or `Forbidden` when `profile` may not post there.
    fn posting_audience<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
        requested: Audience,
    ) -> BoxFuture<'a, Result<Audience>>;

    /// Whether `profile` moderates content in `context`.
    fn moderates<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
    ) -> BoxFuture<'a, Result<bool>>;

    /// Active members of `context` with ids above `after`, in id order.
    fn members<'a>(
        &'a self,
        state: &'a AppState,
        context: Id,
        after: Id,
        limit: i64,
    ) -> BoxFuture<'a, Result<Vec<Id>>>;

    fn member_count<'a>(&'a self, state: &'a AppState, context: Id) -> BoxFuture<'a, Result<i64>>;
}

/// Where content modules ask about contexts (groups). Until a module
/// installs a provider there are no memberships and nothing can be posted
/// into a context.
#[derive(Default)]
pub struct Contexts(RwLock<Option<Arc<dyn ContextProvider>>>);

impl Contexts {
    pub fn install(&self, provider: Arc<dyn ContextProvider>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(provider);
    }

    fn provider(&self) -> Option<Arc<dyn ContextProvider>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub async fn memberships(&self, state: &AppState, profile: Id) -> Result<Vec<Membership>> {
        match self.provider() {
            Some(provider) => provider.memberships(state, profile).await,
            None => Ok(Vec::new()),
        }
    }

    pub async fn posting_audience(
        &self,
        state: &AppState,
        profile: Id,
        context: Id,
        requested: Audience,
    ) -> Result<Audience> {
        match self.provider() {
            Some(provider) => {
                provider
                    .posting_audience(state, profile, context, requested)
                    .await
            }
            None => Err(Error::not_found("context")),
        }
    }

    pub async fn moderates(&self, state: &AppState, profile: Id, context: Id) -> Result<bool> {
        match self.provider() {
            Some(provider) => provider.moderates(state, profile, context).await,
            None => Ok(false),
        }
    }

    /// The contexts of a page of items whose content the viewer moderates,
    /// for the delete actions items show (the server checks each delete).
    /// Answered from the viewer's context, without a query.
    pub async fn moderated(
        &self,
        _state: &AppState,
        ctx: &ViewerCtx,
        contexts: impl IntoIterator<Item = Option<Id>>,
    ) -> Result<HashSet<Id>> {
        Ok(contexts
            .into_iter()
            .flatten()
            .filter(|c| ctx.moderates.contains(c))
            .collect())
    }

    pub async fn members(
        &self,
        state: &AppState,
        context: Id,
        after: Id,
        limit: i64,
    ) -> Result<Vec<Id>> {
        match self.provider() {
            Some(provider) => provider.members(state, context, after, limit).await,
            None => Ok(Vec::new()),
        }
    }

    pub async fn member_count(&self, state: &AppState, context: Id) -> Result<i64> {
        match self.provider() {
            Some(provider) => provider.member_count(state, context).await,
            None => Ok(0),
        }
    }
}

/// What a feed shows of an item, beyond the shared columns.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct Card {
    pub title: Option<String>,
    /// Plain text: a summary, an excerpt or the whole short text.
    pub text: String,
    /// Sanitized HTML, for kinds whose whole body belongs in a feed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_html: Option<String>,
    /// Other items whose media a feed shows with this one, such as an
    /// album's first photos. The source returns only items exactly as
    /// visible as this one.
    #[serde(skip)]
    pub media_of: Vec<Id>,
}

/// Loads cards for one content kind. Implemented by the module that owns
/// the kind, so feeds show its items without depending on it.
pub trait CardSource: Send + Sync + 'static {
    /// Cards for `ids`, all of this kind; missing ids are skipped. Cards of
    /// cacheable sources are kept in memory, so read them from the primary.
    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<std::collections::HashMap<Id, Card>>>;

    /// The table holding the kind's own rows, keyed by content id (`id`),
    /// that its cards are read from. A cacheable source's table must have
    /// the triggers that keep copies current: `una_rows_changed('content.cards', 'id')`
    /// and `content_docs_rows_changed('id')`, after UPDATE and after DELETE.
    /// A guardrail test checks every installed source.
    fn table(&self) -> &'static str;

    /// Whether a card depends only on its item's own row in [`table`],
    /// which then tells servers when it changes. Cards of such sources are
    /// kept in memory and in prebuilt documents. An album's card shows
    /// other items, so it isn't.
    ///
    /// [`table`]: CardSource::table
    fn cacheable(&self) -> bool {
        true
    }
}

/// An installed card source, for guardrail tests.
#[derive(Debug, Clone)]
pub struct CardSourceInfo {
    pub kind: String,
    pub table: &'static str,
    pub cacheable: bool,
}

/// The change topic whose detail is an item whose card changed.
pub const CARDS_CHANGED: &str = "content.cards";

/// Card sources by content kind, and the cards of cacheable kinds.
pub struct Cards {
    sources: RwLock<std::collections::HashMap<String, Arc<dyn CardSource>>>,
    cache: una_kernel::IdCache<Card>,
}

impl Cards {
    pub fn new(ttl: std::time::Duration) -> Self {
        Self {
            sources: RwLock::default(),
            cache: una_kernel::IdCache::new(ttl),
        }
    }

    pub fn install(&self, kind: &str, source: Arc<dyn CardSource>) {
        self.sources
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(kind.to_owned(), source);
    }

    fn source(&self, kind: &str) -> Option<Arc<dyn CardSource>> {
        self.sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .cloned()
    }

    /// Every installed source, by kind.
    pub fn installed(&self) -> Vec<CardSourceInfo> {
        let sources = self.sources.read().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<CardSourceInfo> = sources
            .iter()
            .map(|(kind, source)| CardSourceInfo {
                kind: kind.clone(),
                table: source.table(),
                cacheable: source.cacheable(),
            })
            .collect();
        all.sort_by(|a, b| a.kind.cmp(&b.kind));
        all
    }

    /// Whether items of `kind` have cards that depend only on their own
    /// rows, so what's built from them can be kept until those rows change.
    pub fn keepable(&self, kind: &str) -> bool {
        self.source(kind).is_some_and(|s| s.cacheable())
    }

    /// Cards for items of mixed kinds, read from the primary without the
    /// in-memory copies, for building what's kept elsewhere.
    pub async fn load_fresh(
        &self,
        state: &AppState,
        items: &[(Id, String)],
    ) -> Result<std::collections::HashMap<Id, Card>> {
        let mut by_kind: std::collections::BTreeMap<&str, Vec<Id>> = Default::default();
        for (id, kind) in items {
            by_kind.entry(kind.as_str()).or_default().push(*id);
        }
        let mut all = std::collections::HashMap::new();
        for (kind, ids) in by_kind {
            if let Some(source) = self.source(kind) {
                all.extend(source.cards(state, &ids).await?);
            }
        }
        Ok(all)
    }

    /// Cards for items of mixed kinds, one query per kind. Kinds without a
    /// source get no card.
    pub async fn load(
        &self,
        state: &AppState,
        items: &[(Id, String)],
    ) -> Result<std::collections::HashMap<Id, Card>> {
        let mut by_kind: std::collections::BTreeMap<&str, Vec<Id>> = Default::default();
        for (id, kind) in items {
            by_kind.entry(kind.as_str()).or_default().push(*id);
        }
        let mut all = std::collections::HashMap::new();
        for (kind, ids) in by_kind {
            let Some(source) = self.source(kind) else {
                continue;
            };
            if source.cacheable() {
                let cards = self
                    .cache
                    .get_or_load(&ids, None, |missing| async move {
                        source.cards(state, &missing).await
                    })
                    .await?;
                all.extend(cards);
            } else {
                all.extend(source.cards(state, &ids).await?);
            }
        }
        Ok(all)
    }
}
