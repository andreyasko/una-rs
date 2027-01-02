//! What every content kind does the same way: who may post where, who may
//! see, edit and delete an item. A module describes its kind once
//! ([`KindSpec`]) and calls these instead of keeping its own copies, so a
//! rule changed here changes for posts, events, albums, files and
//! discussions alike.
//!
//! The kind's own table, its input and output types, its card and its
//! routes stay in its module.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use una_acl::{Acl, RoleSet};
use una_content::{
    Audience, ContentMeta, ContentState, Contexts, Gates, Moderation, Picks, ViewerCtx,
};
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::{MaybeViewer, Profile, ProfileStatus, Viewer};
use una_kernel::AppState;
use una_media::Media;

use crate::{ItemViewer, LinkPreview, Poll, ViewerMarks};

/// A content kind, as the shared rules need to know it.
#[derive(Debug, Clone, Copy)]
pub struct KindSpec {
    /// The `content.kind` of its items: `post`.
    pub kind: &'static str,
    /// What one is called in "not found" answers: `post`.
    pub noun: &'static str,
    /// What several are called in messages: `posts`.
    pub plural: &'static str,
    /// The permission to write one.
    pub create: &'static str,
    /// The permission to edit someone else's.
    pub edit_any: &'static str,
    /// The permission to delete someone else's.
    pub delete_any: &'static str,
    /// What the spam check calls it (Akismet's types): `blog-post`.
    pub spam_kind: &'static str,
    /// The permission whose holders publish without the site's review of
    /// new items, where a site turns that review on.
    pub review_exempt: &'static str,
    /// The item's page in the web app, `{id}` standing for its id:
    /// `/posts/{id}`. Emails link to it, after `http.app_url`. Installed
    /// with [`install_path`]. Empty for a kind that has no page, which
    /// nothing links to then.
    pub path: &'static str,
}

/// Where items have their pages in the web app, by kind, for links sent
/// outside it (emails, pushes). A profile's page is its type's
/// (`AppState::profile_types`).
#[derive(Default)]
pub struct Paths {
    items: RwLock<HashMap<String, &'static str>>,
}

impl Paths {
    pub fn install_item(&self, kind: &str, path: &'static str) {
        self.items
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(kind.to_owned(), path);
    }

    /// The page of item `id` of content kind `kind`, if the kind has one.
    pub fn item(&self, kind: &str, id: Id) -> Option<String> {
        let items = self.items.read().unwrap_or_else(|e| e.into_inner());
        items
            .get(kind)
            .map(|path| path.replace("{id}", &id.to_string()))
    }
}

/// The kinds' rules, by kind, for what shows items of many kinds (a feed's
/// row menu): who may edit and delete anyone's.
#[derive(Default)]
pub struct Specs {
    kinds: RwLock<HashMap<String, KindSpec>>,
}

impl Specs {
    pub fn install(&self, spec: &KindSpec) {
        self.kinds
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(spec.kind.to_owned(), *spec);
    }

    /// The rules of content kind `kind`, if one installed them.
    pub fn get(&self, kind: &str) -> Option<KindSpec> {
        self.kinds
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .copied()
    }
}

/// Says where the kind's items have their page ([`KindSpec::path`]) and
/// what its rules are ([`Specs`]); for `Registrar::install`.
pub fn install_path(state: &AppState, spec: &KindSpec) {
    if !spec.path.is_empty() {
        state.ext::<Paths>().install_item(spec.kind, spec.path);
    }
    state.ext::<Specs>().install(spec);
}

/// The viewer as content rules see them, for a handler that needs both.
pub async fn viewer_ctx(state: &AppState, viewer: &Viewer) -> Result<(MaybeViewer, ViewerCtx)> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(state, &maybe).await?;
    Ok((maybe, ctx))
}

/// The audience an item gets: in a group, what the group allows its author;
/// elsewhere what was asked for, which can't be the members of no group, or
/// when nothing was, the author's default ([`crate::defaults`]).
/// With `selected`, its picks too (see [`check_picks`]).
pub async fn resolve_audience(
    state: &AppState,
    spec: &KindSpec,
    author: Id,
    context: Option<Id>,
    requested: Option<Audience>,
    picks: Requested<'_>,
) -> Result<Shared> {
    if context.is_none() && is_guest(state, author).await? {
        // A guest of a workspace is there for the groups they were asked into.
        return Err(Error::forbidden("guests_post_in_groups"));
    }
    let audience = match (context, requested) {
        // In a group the group decides, from what was asked for or from
        // `public`, as before a profile had a default.
        (Some(context), requested) => {
            state
                .ext::<Contexts>()
                .posting_audience(
                    state,
                    author,
                    context,
                    requested.unwrap_or(Audience::Public),
                )
                .await?
        }
        (None, Some(Audience::Context)) => {
            return Err(Error::invalid(
                "audience",
                "context_required",
                format!("Members-only {} need a group.", spec.plural),
            ));
        }
        (None, Some(requested)) => requested,
        // The author's default (`/me/content-defaults`), which is never
        // one that needs a group or picks.
        (None, None) => crate::defaults::default_audience(state, author).await?,
    };
    let picks = check_picks(state, author, audience, picks, &Picks::default()).await?;
    Ok(Shared { audience, picks })
}

async fn is_guest(state: &AppState, profile: Id) -> Result<bool> {
    let place = una_identity::Place::of_profile(state.db().rw(), profile).await?;
    Ok(place.is_some_and(|place| place.guest.is_some()))
}

/// The audience and picks an edit of `item` gives it, with what the item has
/// for the half it doesn't ask for; `None` when it asks for neither, and
/// they stay as they are when it is written. Picks that stay
/// aren't checked again; a friend picked before who isn't one any more
/// stays picked and sees nothing until they are friends again.
pub async fn resolve_change(
    state: &AppState,
    spec: &KindSpec,
    item: &ContentMeta,
    audience: Option<Audience>,
    profiles: Option<&[Id]>,
    roles: Option<&[String]>,
) -> Result<Option<Shared>> {
    if audience.is_none() && profiles.is_none() && roles.is_none() {
        return Ok(None);
    }
    let current = if item.audience == Audience::Selected {
        una_content::picks_of(state.db(), &[item.id])
            .await?
            .remove(&item.id)
            .unwrap_or_default()
    } else {
        Picks::default()
    };
    let requested = audience.unwrap_or(item.audience);
    let keep = requested == Audience::Selected && item.audience == Audience::Selected;
    let picks = Requested {
        profiles: profiles.unwrap_or(if keep { &current.profiles } else { &[] }),
        roles: roles.unwrap_or(if keep { &current.roles } else { &[] }),
    };
    let audience = match (audience, item.context_id) {
        (Some(requested), Some(context)) => {
            state
                .ext::<Contexts>()
                .posting_audience(state, item.author_id, context, requested)
                .await?
        }
        (Some(Audience::Context), None) => {
            return Err(Error::invalid(
                "audience",
                "context_required",
                format!("Members-only {} need a group.", spec.plural),
            ));
        }
        (Some(requested), None) => requested,
        (None, _) => item.audience,
    };
    let picks = check_picks(state, item.author_id, audience, picks, &current).await?;
    Ok(Some(Shared { audience, picks }))
}

/// Saves what an edit asks for of the audience ([`resolve_change`]) and of
/// comments; what it doesn't ask for stays ([`una_content::set_shared`]).
pub async fn save_shared(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    shared: Option<&Shared>,
    comments_enabled: Option<bool>,
) -> Result<()> {
    let audience = shared.map(|shared| (shared.audience, &shared.picks));
    una_content::set_shared(conn, state, id, audience, comments_enabled).await
}

/// Writes the state an edit leaves its item in, and answers it. `read` is
/// the item as the edit's checks saw it, `now` as [`una_content::hold`]
/// answers it, and `asked` the state the edit names. Where the two differ,
/// someone changed it meanwhile, and that stands: an edit that keeps the
/// state it read, or names none, keeps the one there is, and nothing but an
/// edit that saw the item hidden shows it again. One published meanwhile
/// can't be a draft or wait for its time any more (`409 already_published`),
/// as for an edit that came later.
pub async fn save_state(
    conn: &mut PgConnection,
    read: &ContentMeta,
    now: &ContentMeta,
    asked: Option<ContentState>,
) -> Result<ContentState> {
    let Some(asked) = asked else {
        return Ok(now.state);
    };
    if now.published_at.is_some() && matches!(asked, ContentState::Draft | ContentState::Scheduled)
    {
        return Err(Error::conflict("already_published"));
    }
    let hidden = now.state == ContentState::Hidden && read.state != ContentState::Hidden;
    if asked == read.state || hidden || asked == now.state {
        return Ok(now.state);
    }
    una_content::set_state(conn, now.id, asked).await?;
    Ok(asked)
}

/// An item's audience and, with `selected`, who was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    pub audience: Audience,
    /// Empty unless the audience is `selected`.
    pub picks: Picks,
}

/// The picks a write asks for, as its body names them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Requested<'a> {
    pub profiles: &'a [Id],
    pub roles: &'a [String],
}

/// Checks picks for an item of `author` with `audience`: only `selected`
/// takes any, and it takes at least one and at most `max_selected`
/// (`social` settings). A profile newly picked (not in `current`) must be
/// the author's friend, or the write is refused with `403
/// selected_not_friend`, which says nothing of a profile the author can't
/// see; the author picking themselves is left out. A role must exist
/// (`unknown_role`) and be one a member is given rather than one of
/// [`una_content::UNPICKABLE_ROLES`] (`role_not_selectable`).
async fn check_picks(
    state: &AppState,
    author: Id,
    audience: Audience,
    requested: Requested<'_>,
    current: &Picks,
) -> Result<Picks> {
    if audience != Audience::Selected {
        if !requested.profiles.is_empty() {
            return Err(Error::invalid(
                "selected_profiles",
                "not_selected",
                "Pick people only for the audience `selected`.",
            ));
        }
        if !requested.roles.is_empty() {
            return Err(Error::invalid(
                "selected_roles",
                "not_selected",
                "Pick roles only for the audience `selected`.",
            ));
        }
        return Ok(Picks::default());
    }
    let picks = Picks::new(
        requested
            .profiles
            .iter()
            .copied()
            .filter(|p| *p != author)
            .collect(),
        requested.roles.to_vec(),
    );
    if picks.is_empty() {
        return Err(Error::invalid(
            "selected_profiles",
            "selected_empty",
            "Pick at least one friend or role.",
        ));
    }
    let max = state.settings().get::<crate::SocialSettings>().max_selected as usize;
    if picks.profiles.len() + picks.roles.len() > max {
        return Err(Error::invalid(
            "selected_profiles",
            "too_many",
            format!("Pick at most {max} friends and roles."),
        ));
    }
    if picks
        .roles
        .iter()
        .any(|r| una_content::UNPICKABLE_ROLES.contains(&r.as_str()))
    {
        return Err(Error::invalid(
            "selected_roles",
            "role_not_selectable",
            "Guests, members and restricted accounts can't be picked.",
        ));
    }
    if !picks.roles.is_empty() {
        let known = sqlx::query_scalar!("SELECT key FROM roles WHERE key = ANY($1)", &picks.roles)
            .fetch_all(state.db().ro())
            .await?;
        if known.len() != picks.roles.len() {
            return Err(Error::invalid(
                "selected_roles",
                "unknown_role",
                "Pick roles the site has.",
            ));
        }
    }
    let added: Vec<i64> = picks
        .profiles
        .iter()
        .filter(|p| !current.profiles.contains(p))
        .map(|p| p.get())
        .collect();
    if !added.is_empty() {
        let friends = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM friendships
               WHERE (a_id = $1 AND b_id = ANY($2)) OR (b_id = $1 AND a_id = ANY($2))"#,
            author.get(),
            &added,
        )
        .fetch_one(state.db().ro())
        .await?;
        if friends != added.len() as i64 {
            return Err(Error::forbidden("selected_not_friend"));
        }
    }
    Ok(picks)
}

/// The item `id` of this kind, if the viewer may see it. Another kind's
/// item is as absent as a hidden one.
pub async fn visible(
    state: &AppState,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    id: Id,
) -> Result<ContentMeta> {
    let item = una_content::visible(state, ctx, id).await?;
    if item.kind != spec.kind {
        return Err(Error::not_found(spec.noun));
    }
    Ok(item)
}

/// [`visible`], also answering whether the viewer may take part in the
/// item ([`una_content::opened`]): a single item's answer offers nothing
/// that takes part (`rows::for_reading`) when they may only read it.
pub async fn opened(
    state: &AppState,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    id: Id,
) -> Result<una_content::Opened> {
    let opened = una_content::opened(state, ctx, id).await?;
    if opened.item.kind != spec.kind {
        return Err(Error::not_found(spec.noun));
    }
    Ok(opened)
}

/// The item `id` of this kind, if the viewer may take part in it
/// ([`una_content::visible_to_take_part`]): answer, subscribe to, react
/// to. What report access or an elevation opens is read, never joined.
pub async fn visible_to_take_part(
    state: &AppState,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    id: Id,
) -> Result<ContentMeta> {
    let item = una_content::visible_to_take_part(state, ctx, id).await?;
    if item.kind != spec.kind {
        return Err(Error::not_found(spec.noun));
    }
    Ok(item)
}

/// Whether the viewer may edit any item of this kind, not only their own.
pub fn edits_any(state: &AppState, viewer: &Viewer, spec: &KindSpec) -> bool {
    state.ext::<Acl>().allows(&viewer.roles, spec.edit_any)
}

/// Lets whoever holds the kind's edit-any permission edit the item, one of
/// their own profiles' too, and its author while they may ([`check_author`]).
pub async fn require_edit(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    item: &ContentMeta,
) -> Result<()> {
    if ctx.owns(item.author_id) && !edits_any(state, viewer, spec) {
        return check_author(state, viewer, spec, item).await;
    }
    state.ext::<Acl>().check(&viewer.roles, spec.edit_any)
}

/// Whether the item's author, who is asking, may still change it: someone
/// suspended or waiting for approval may delete what they wrote and not
/// change it, unless the site lets them write ([`Acl::check_change_own`]).
/// That is asked of the profile that wrote it too, or acting as another of
/// one's profiles would get around it. Nor may someone who left the item's
/// group or was banned from it: they must still be allowed to post there, as
/// a member, and as an admin where only admins post. Of an item behind a gate
/// the gate is asked ([`Gates::check_author`]).
pub async fn check_author(
    state: &AppState,
    viewer: &Viewer,
    spec: &KindSpec,
    item: &ContentMeta,
) -> Result<()> {
    check_standing(state, viewer, item.author_id, spec.create).await?;
    if item.gate.is_some() {
        return state.ext::<Gates>().check_author(state, item).await;
    }
    if let Some(context) = item.context_id {
        state
            .ext::<Contexts>()
            .posting_audience(state, item.author_id, context, item.audience)
            .await?;
    }
    Ok(())
}

/// Whether neither the viewer nor `author`, one of their profiles, is kept
/// from changing what was written under `permission`.
pub async fn check_standing(
    state: &AppState,
    viewer: &Viewer,
    author: Id,
    permission: &str,
) -> Result<()> {
    let acl = state.ext::<Acl>();
    acl.check_change_own(&viewer.roles, permission)?;
    if viewer.profile_id == Some(author) {
        return Ok(());
    }
    let roles = una_identity::profile_roles(state, author).await?;
    acl.check_change_own(&roles, permission)
}

/// Whether the standing of `author`, one of the viewer's profiles, lets
/// them change what it wrote under `permission`, as [`check_standing`]
/// asks. The acting profile's is in the viewer's roles.
pub fn author_stands(
    acl: &Acl,
    ctx: &ViewerCtx,
    author: Option<&Profile>,
    permission: &str,
) -> bool {
    author.is_none_or(|p| match p.status {
        _ if ctx.acting == Some(p.id) => true,
        ProfileStatus::Active => true,
        // A site may let them write all the same.
        ProfileStatus::Pending => {
            let pending = RoleSet::from_names([una_kernel::roles::PENDING.to_owned()]);
            acl.may_change_own(&pending, permission)
        }
        _ => false,
    })
}

/// Lets the item's author delete it, a moderator of the group it is in,
/// and whoever holds the kind's delete-any permission.
pub async fn require_delete(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    item: &ContentMeta,
) -> Result<()> {
    if ctx.owns(item.author_id) {
        return Ok(());
    }
    if let Some(context) = state.ext::<Gates>().context_of(state, item).await?
        && state
            .ext::<Contexts>()
            .moderates(state, viewer, context)
            .await?
    {
        return Ok(());
    }
    state.ext::<Acl>().check(&viewer.roles, spec.delete_any)
}

/// What staff did to someone else's item, for [`audit_staff_change_in`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaffChange {
    Edit,
    Delete,
    /// Discussions: locked or unlocked, pinned or unpinned, marked
    /// resolved or not by a moderator.
    Lock,
    Unlock,
    Pin,
    Unpin,
    Resolve,
    Unresolve,
}

/// Audits a change to someone else's item, by a holder of the kind's
/// edit-any or delete-any permission or a moderator of its group
/// (`moderation.edit`, `moderation.delete`), in the change's transaction:
/// the change and its record commit together. An author changing their
/// own item records nothing.
pub async fn audit_staff_change_in(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: Option<IpAddr>,
    ctx: &ViewerCtx,
    item: &ContentMeta,
    change: StaffChange,
) -> Result<()> {
    if ctx.owns(item.author_id) {
        return Ok(());
    }
    let context = state.ext::<Gates>().context_in(&mut *conn, item).await?;
    let by = if context.is_some_and(|c| ctx.moderates.contains(&c)) {
        "group_moderator"
    } else {
        "permission"
    };
    una_acl::Record {
        action: match change {
            StaffChange::Edit => "moderation.edit",
            StaffChange::Delete => "moderation.delete",
            StaffChange::Lock => "moderation.lock",
            StaffChange::Unlock => "moderation.unlock",
            StaffChange::Pin => "moderation.pin",
            StaffChange::Unpin => "moderation.unpin",
            StaffChange::Resolve => "moderation.resolve",
            StaffChange::Unresolve => "moderation.unresolve",
        },
        target: item.id.to_string(),
        details: serde_json::json!({ "kind": item.kind, "by": by, "context": context }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip,
        subject: una_acl::Subject::item(item.id, Some(item.author_id)),
        elevation: None,
    }
    .write_in(conn, state.ids())
    .await?;
    Ok(())
}

/// An item about to be written, as `check_new` sees it.
pub struct NewItem<'a> {
    pub spec: &'a KindSpec,
    pub id: Id,
    /// What the spam check reads.
    pub text: &'a str,
    /// Whether the site reviews new items of the kind.
    pub review_new: bool,
}

/// The moderation a new item starts with. It waits for a moderator when
/// the spam check holds it, or when the site reviews new items of the kind
/// (`review_new`) and its author may not skip that. A refused item fails
/// with `403 spam`.
pub async fn check_new(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: Option<IpAddr>,
    item: NewItem<'_>,
) -> Result<Moderation> {
    let NewItem {
        spec,
        id,
        text,
        review_new,
    } = item;
    let checked = crate::Checked {
        viewer,
        text,
        content_id: id,
        edit: false,
        ip,
        kind: spec.spam_kind,
    };
    let spam = crate::check_content(conn, state, checked).await?;
    let reviewed = review_new && !state.ext::<Acl>().allows(&viewer.roles, spec.review_exempt);
    Ok(if spam == Moderation::Pending || reviewed {
        Moderation::Pending
    } else {
        Moderation::Approved
    })
}

/// Runs the spam check on an item's edited text. Answers whether the edit
/// left the item held for a moderator.
pub async fn check_edit(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: Option<IpAddr>,
    spec: &KindSpec,
    id: Id,
    text: &str,
) -> Result<bool> {
    let checked = crate::Checked {
        viewer,
        text,
        content_id: id,
        edit: true,
        ip,
        kind: spec.spam_kind,
    };
    crate::check_edit(conn, state, checked).await
}

/// A tile on the member dashboard counting the member's published items of
/// one kind.
pub struct AuthoredTile {
    /// The module the tile belongs to, which must be enabled for it to show.
    pub module: &'static str,
    pub kind: &'static str,
    /// The tile's key, UNA's module name where it has one: `bx_posts`.
    pub key: &'static str,
    pub title_key: &'static str,
    pub icon: &'static str,
    pub path: &'static str,
}

impl una_identity::DashboardSource for AuthoredTile {
    fn module(&self) -> &'static str {
        self.module
    }

    fn tiles<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> futures::future::BoxFuture<'a, Result<Vec<una_identity::DashboardTile>>> {
        Box::pin(async move {
            let count = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM content
                   WHERE author_id = $1 AND kind = $2 AND state = 'published'"#,
                profile.get(),
                self.kind,
            )
            .fetch_one(state.db().ro())
            .await?;
            Ok(vec![una_identity::DashboardTile {
                key: self.key.into(),
                title_key: self.title_key.into(),
                icon: self.icon.into(),
                path: self.path.into(),
                count,
            }])
        })
    }
}

/// Puts `tile` on the member dashboard. Call it where the module installs
/// its other pieces.
pub fn install_authored_tile(state: &AppState, tile: AuthoredTile) {
    state
        .ext::<una_identity::DashboardSources>()
        .install(std::sync::Arc::new(tile));
}

/// What a listing is ordered by, highest first, the id breaking ties: a
/// time column (`c.published_at`) or a count (`s.views`).
#[derive(Debug, Clone, Copy)]
pub enum SortKey {
    Time(&'static str),
    Count(&'static str),
}

impl SortKey {
    fn column(self) -> &'static str {
        match self {
            Self::Time(column) | Self::Count(column) => column,
        }
    }
}

/// Where a listing's next page starts: the sort value and the id.
#[derive(Debug, Serialize, Deserialize)]
struct ListCursor {
    t: Option<DateTime<Utc>>,
    n: Option<i64>,
    id: Id,
}

#[derive(sqlx::FromRow)]
struct ListKey {
    id: i64,
    t: Option<DateTime<Utc>>,
    n: Option<i64>,
}

/// Starts a listing's query: the id and sort value of each row of `source`,
/// which names the tables and ends where conditions go on
/// (`content c JOIN content_stats s ON s.content_id = c.id WHERE c.kind =
/// 'post' AND c.state = 'published'`). The caller pushes its conditions,
/// each starting with ` AND `, then hands the query to [`page_ids`].
pub fn select_keys(source: &str, id: &str, key: SortKey) -> QueryBuilder<Postgres> {
    let (t, n) = match key {
        SortKey::Time(column) => (column, "NULL::bigint"),
        SortKey::Count(column) => ("NULL::timestamptz", column),
    };
    QueryBuilder::new(format!(
        "SELECT {id} AS id, {t} AS t, {n} AS n FROM {source}"
    ))
}

/// Finishes a listing started with [`select_keys`]: continues after the
/// request's cursor, orders by `key` then `id`, and reads one page of ids.
/// A cursor made for another sort fails with `invalid_cursor`.
pub async fn page_ids(
    state: &AppState,
    mut sql: QueryBuilder<Postgres>,
    id: &str,
    key: SortKey,
    request: &PageRequest,
) -> Result<Page<Id>> {
    let column = key.column();
    if let Some(cursor) = request.after::<ListCursor>()? {
        sql.push(format!(" AND ({column}, {id}) < ("));
        match (key, cursor.t, cursor.n) {
            (SortKey::Time(_), Some(t), _) => sql.push_bind(t),
            (SortKey::Count(_), _, Some(n)) => sql.push_bind(n),
            _ => {
                return Err(Error::invalid(
                    "cursor",
                    "invalid_cursor",
                    "The cursor doesn't match the sort.",
                ));
            }
        };
        sql.push(", ").push_bind(cursor.id.get()).push(")");
    }
    sql.push(format!(" ORDER BY {column} DESC, {id} DESC LIMIT "))
        .push_bind(request.fetch_limit());
    let keys: Vec<ListKey> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(keys, request.limit(), |k: &ListKey| ListCursor {
        t: k.t,
        n: k.n,
        id: Id::from_raw(k.id),
    });
    Ok(Page {
        items: page.items.iter().map(|k| Id::from_raw(k.id)).collect(),
        next_cursor: page.next_cursor,
    })
}

/// How far back a list reaches, by when its items were published: a
/// list's Popular tab is its top items of the month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ListPeriod)]
pub enum Period {
    Day,
    Week,
    Month,
    Year,
}

impl Period {
    /// The condition on `c.published_at`, which the database's clock sets:
    /// static SQL, no values, to append after `WHERE`.
    pub fn condition(self) -> &'static str {
        match self {
            Self::Day => " AND c.published_at >= now() - interval '1 day'",
            Self::Week => " AND c.published_at >= now() - interval '7 days'",
            Self::Month => " AND c.published_at >= now() - interval '1 month'",
            Self::Year => " AND c.published_at >= now() - interval '1 year'",
        }
    }
}

/// Keeps a listing to the items whose text has `words`, as the search page
/// finds them (`websearch_to_tsquery`'s quotes, `or` and `-`), except that the
/// last word may be the start of one, so a list narrows as it is typed; one
/// left out (`-word`) is left out whole. The `content` row is aliased `c`; no
/// words push nothing.
pub fn push_words(sql: &mut QueryBuilder<Postgres>, words: Option<&str>) {
    let Some(words) = words else { return };
    sql.push(
        " AND EXISTS (SELECT 1 FROM content_search found WHERE found.content_id = c.id \
         AND found.document @@ ",
    );
    push_words_query(sql, words);
    sql.push(")");
}

/// Appends `words` as the `tsquery` [`push_words`] looks for.
pub fn push_words_query(sql: &mut QueryBuilder<Postgres>, words: &str) {
    // The query as text ends in its last word's closing quote, which `:*`
    // after makes a prefix (the inner replacement). A compound is itself and
    // its parts, 'wi-f' <-> 'wi' <-> 'f':*, so half typed it needs the prefix
    // too (the outer one). One expression of a bound value and immutable
    // functions, so the planner still sees how much the words match.
    sql.push("regexp_replace(regexp_replace(websearch_to_tsquery('simple', ")
        .push_bind(words.to_owned())
        .push(
            ")::text, '(^|[^!])(''[^'']+'')$', '\\1\\2:*'), \
         '(''[^'']*[-/][^'']*'')(( <-> ''[^'']+'')+:\\*)$', '\\1:*\\2')::tsquery",
        );
}

/// A page of the ids of the items of `source` the viewer may see (its
/// `content` row aliased `c`), in `key` order. `filter` pushes the listing's
/// own conditions, each starting with ` AND `.
pub async fn list_ids(
    state: &AppState,
    ctx: &ViewerCtx,
    source: &str,
    key: SortKey,
    request: &PageRequest,
    filter: impl FnOnce(&mut QueryBuilder<Postgres>),
) -> Result<Page<Id>> {
    let mut sql = select_keys(source, "c.id", key);
    sql.push(" AND ");
    una_content::push_visible(&mut sql, "c", ctx);
    filter(&mut sql);
    page_ids(state, sql, "c.id", key, request).await
}

/// Puts rows read with `= ANY(ids)` back in the order of `ids`.
pub fn in_order<R>(rows: &mut [R], ids: &[Id], id: impl Fn(&R) -> Id) {
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&id(r)).copied().unwrap_or(usize::MAX));
}

/// The start of `text`, cut at a word and marked with an ellipsis when it
/// is longer than `length` characters.
pub fn excerpt(text: &str, length: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= length {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(length).collect();
    if let Some(space) = cut.rfind(char::is_whitespace) {
        cut.truncate(space);
    }
    cut.push('…');
    cut
}

/// One item of a page, as the shared loading needs to know it.
#[derive(Debug, Clone, Copy)]
pub struct Subject {
    pub id: Id,
    pub author_id: Id,
    /// The group it is in, whose moderators may delete it. An item behind a
    /// gate has none of its own: its module gives the one the gate says.
    pub context_id: Option<Id>,
    pub audience: Audience,
}

/// Who an item with the audience `selected` is shown to, as its author
/// picked. Told to the author and staff alone: nobody else learns who
/// else was picked, and cards, which every viewer shares, never hold it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[schema(as = SelectedAudience)]
pub struct Selected {
    /// The picked profiles. One who is no longer the author's friend stays
    /// listed and sees the item again if they become friends again.
    pub profiles: Vec<Profile>,
    /// Roles whose holders see it.
    pub roles: Vec<String>,
}

/// The picks of the items among `items` (id, author, audience) that the
/// viewer may be told of: with the audience `selected`, and theirs or the
/// viewer staff. See [`selected_of`].
pub async fn selected_for(
    state: &AppState,
    ctx: &ViewerCtx,
    items: impl IntoIterator<Item = (Id, Id, Audience)>,
) -> Result<HashMap<Id, Selected>> {
    let told: Vec<(Id, Id)> = items
        .into_iter()
        .filter(|(_, author, audience)| may_see_picks(ctx, *author, *audience))
        .map(|(id, author, _)| (id, author))
        .collect();
    // Picks told to anyone but their author are read under an elevation
    // of `content.view_picks`, and audited before they are served.
    let others: Vec<(String, una_acl::Subject)> = told
        .iter()
        .filter(|(_, author)| !ctx.owns(*author))
        .map(|(id, author)| (id.to_string(), una_acl::Subject::item(*id, Some(*author))))
        .collect();
    if let (false, Some(elevation), Some(reader)) = (others.is_empty(), &ctx.picks, ctx.reader) {
        let mut conn = state.db().rw().acquire().await?;
        una_acl::elevation::record_reads(
            &mut conn,
            state.ids(),
            reader,
            elevation,
            &others,
            serde_json::json!({ "read": "picks" }),
        )
        .await?;
    }
    let ids: Vec<Id> = told.into_iter().map(|(id, _)| id).collect();
    selected_of(state, &ids).await
}

/// Whether the viewer is told whom an item of `author` with `audience` is
/// shown to: its author is, when it is `selected`, and a holder of the
/// sensitive `content.view_picks` with it open ([`ViewerCtx::picks`]).
pub fn may_see_picks(ctx: &ViewerCtx, author: Id, audience: Audience) -> bool {
    audience == Audience::Selected && (ctx.view_picks || ctx.owns(author))
}

/// [`may_see_picks`] for feeds, which are built for many viewers at once
/// and audit nothing: only the item's author is told.
pub fn may_see_own_picks(ctx: &ViewerCtx, author: Id, audience: Audience) -> bool {
    audience == Audience::Selected && ctx.owns(author)
}

/// The picks of the items among `ids` with the audience `selected`,
/// whoever asks: callers decide who is told ([`may_see_picks`]). No query
/// for no ids, else two at most for any number (the picks, then the
/// picked profiles, which come from memory when they can).
pub async fn selected_of(state: &AppState, ids: &[Id]) -> Result<HashMap<Id, Selected>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let picks = una_content::picks_of(state.db(), ids).await?;
    let mut wanted: Vec<Id> = picks.values().flat_map(|p| p.profiles.clone()).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let profiles: HashMap<Id, Profile> = if wanted.is_empty() {
        HashMap::new()
    } else {
        una_identity::load_profiles_by_ids(state, &wanted)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect()
    };
    Ok(picks
        .into_iter()
        .map(|(id, p)| {
            let selected = Selected {
                profiles: p
                    .profiles
                    .iter()
                    .filter_map(|id| profiles.get(id).cloned())
                    .collect(),
                roles: p.roles,
            };
            (id, selected)
        })
        .collect())
}

/// What a page's items show from the shared tables, besides their authors
/// and the viewer's marks. Each costs one query for the page.
#[derive(Debug, Clone, Copy, Default)]
pub struct Needs {
    pub media: bool,
    pub polls: bool,
    pub links: bool,
}

/// What a page of items shows beyond its own rows: authors, attachments,
/// polls, link previews, who `selected` items are shown to (for their
/// authors and staff), and what the viewer has done and may do. Loaded
/// once for the page by [`load`], whatever the page's length.
pub struct Loaded<'a> {
    ctx: &'a ViewerCtx,
    acl: Arc<Acl>,
    roles: RoleSet,
    profiles: HashMap<Id, Profile>,
    media: HashMap<Id, Vec<Media>>,
    polls: HashMap<Id, Poll>,
    links: HashMap<Id, Vec<LinkPreview>>,
    marks: ViewerMarks,
    selected: HashMap<Id, Selected>,
}

/// Loads what `subjects` show. `profiles` names profiles to load besides
/// the authors, such as whoever replied last.
pub async fn load<'a>(
    state: &AppState,
    ctx: &'a ViewerCtx,
    subjects: &[Subject],
    profiles: &[Id],
    needs: Needs,
) -> Result<Loaded<'a>> {
    let ids: Vec<Id> = subjects.iter().map(|s| s.id).collect();
    let mut profile_ids: Vec<Id> = subjects.iter().map(|s| s.author_id).collect();
    profile_ids.extend_from_slice(profiles);
    // Polls and links read nothing for no items.
    let none: &[Id] = &[];
    let media = async {
        if needs.media {
            una_media::for_content(state, &ids).await
        } else {
            Ok(HashMap::new())
        }
    };
    let (profiles, media, polls, links, marks, selected) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &profile_ids),
        media,
        crate::polls_for(state, ctx, if needs.polls { &ids } else { none }),
        crate::links_for(state, if needs.links { &ids } else { none }),
        ViewerMarks::load(state, ctx, &ids),
        selected_for(
            state,
            ctx,
            subjects.iter().map(|s| (s.id, s.author_id, s.audience))
        ),
    )?;
    Ok(Loaded {
        ctx,
        acl: state.ext::<Acl>(),
        roles: RoleSet::from_names(ctx.roles.iter().cloned()),
        profiles: profiles.into_iter().map(|p| (p.id, p)).collect(),
        media,
        polls,
        links,
        marks,
        selected,
    })
}

/// [`load`] for many viewers of a few items, each with the ones it is shown
/// of `subjects`: what is each viewer's own is read in one query for all of
/// them, and the rest once. For what the change stream sends to everyone who
/// has an item open. Of items without polls and shown by no `selected`
/// audience, which are read per viewer.
pub async fn load_many<'a>(
    state: &AppState,
    viewers: &[&'a ViewerCtx],
    subjects: &[Subject],
) -> Result<Vec<Loaded<'a>>> {
    let ids: Vec<Id> = subjects.iter().map(|s| s.id).collect();
    let authors: Vec<Id> = subjects.iter().map(|s| s.author_id).collect();
    let (profiles, media, links, marks) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &authors),
        una_media::for_content(state, &ids),
        crate::links_for(state, &ids),
        ViewerMarks::load_many(state, viewers, &ids),
    )?;
    let profiles: HashMap<Id, Profile> = profiles.into_iter().map(|p| (p.id, p)).collect();
    Ok(viewers
        .iter()
        .zip(marks)
        .map(|(ctx, marks)| Loaded {
            ctx,
            acl: state.ext::<Acl>(),
            roles: RoleSet::from_names(ctx.roles.iter().cloned()),
            profiles: profiles.clone(),
            media: media.clone(),
            polls: HashMap::new(),
            links: links.clone(),
            marks,
            selected: HashMap::new(),
        })
        .collect())
}

impl Loaded<'_> {
    pub fn profile(&self, id: Id) -> Option<Profile> {
        self.profiles.get(&id).cloned()
    }

    /// The item's attachments, in order. They can be taken once.
    pub fn media(&mut self, id: Id) -> Vec<Media> {
        self.media.remove(&id).unwrap_or_default()
    }

    pub fn poll(&mut self, id: Id) -> Option<Poll> {
        self.polls.remove(&id)
    }

    pub fn links(&mut self, id: Id) -> Vec<LinkPreview> {
        self.links.remove(&id).unwrap_or_default()
    }

    /// Who the item is shown to, for its author and staff, when its
    /// audience is `selected`. It can be taken once.
    pub fn selected(&mut self, id: Id) -> Option<Selected> {
        self.selected.remove(&id)
    }

    /// Whether the viewer wrote the item.
    pub fn owns(&self, subject: &Subject) -> bool {
        self.ctx.owns(subject.author_id)
    }

    /// Whether the viewer, who wrote the item, may still change it by their
    /// standing, as [`check_author`] asks.
    pub fn may_change(&self, spec: &KindSpec, subject: &Subject) -> bool {
        self.acl.may_change_own(&self.roles, spec.create)
            && author_stands(
                &self.acl,
                self.ctx,
                self.profiles.get(&subject.author_id),
                spec.create,
            )
    }

    /// Whether the viewer holds `permission`.
    pub fn allows(&self, permission: &str) -> bool {
        self.acl.allows(&self.roles, permission)
    }

    /// Whether the viewer moderates items like this one: they hold the
    /// kind's delete-any permission or moderate the group it is in.
    pub fn moderates(&self, spec: &KindSpec, subject: &Subject) -> bool {
        self.allows(spec.delete_any)
            || subject
                .context_id
                .is_some_and(|c| self.ctx.moderates.contains(&c))
    }

    /// What the viewer has done with the item and may do with it, as
    /// [`require_edit`] and [`require_delete`] would decide; `None` for a
    /// guest. `comments_open` is whether the item takes comments now.
    pub fn viewer(
        &self,
        spec: &KindSpec,
        subject: &Subject,
        comments_open: bool,
    ) -> Option<ItemViewer> {
        let owner = self.owns(subject);
        self.marks.viewer(
            subject.id,
            comments_open,
            owner && self.may_change(spec, subject) || self.allows(spec.edit_any),
            owner || self.moderates(spec, subject),
        )
    }
}
