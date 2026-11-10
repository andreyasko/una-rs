//! What every content kind does the same way: who may post where, who may
//! see, edit and delete an item. A module describes its kind once
//! ([`KindSpec`]) and calls these instead of keeping its own copies, so a
//! rule changed here changes for posts, events, albums, files and
//! discussions alike.
//!
//! The kind's own table, its input and output types, its card and its
//! routes stay in its module.

use std::net::IpAddr;

use sqlx::PgConnection;
use una_acl::Acl;
use una_content::{Audience, ContentMeta, Contexts, Moderation, ViewerCtx};
use una_core::{Error, Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;

/// A content kind, as the shared rules need to know it.
#[derive(Debug, Clone, Copy)]
pub struct KindSpec {
    /// The `content.kind` of its items: `post`.
    pub kind: &'static str,
    /// What one is called in "not found" answers: `post`.
    pub noun: &'static str,
    /// What several are called in messages: `posts`.
    pub plural: &'static str,
    /// The permission to edit someone else's.
    pub edit_any: &'static str,
    /// The permission to delete someone else's.
    pub delete_any: &'static str,
    /// What the spam check calls it (Akismet's types): `blog-post`.
    pub spam_kind: &'static str,
    /// The permission whose holders publish without the site's review of
    /// new items, where a site turns that review on.
    pub review_exempt: &'static str,
}

/// The viewer as content rules see them, for a handler that needs both.
pub async fn viewer_ctx(state: &AppState, viewer: &Viewer) -> Result<(MaybeViewer, ViewerCtx)> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(state, &maybe).await?;
    Ok((maybe, ctx))
}

/// The audience an item gets: in a group, what the group allows its author;
/// elsewhere what was asked for, which can't be the members of no group.
pub async fn resolve_audience(
    state: &AppState,
    spec: &KindSpec,
    author: Id,
    context: Option<Id>,
    requested: Audience,
) -> Result<Audience> {
    match context {
        Some(context) => {
            state
                .ext::<Contexts>()
                .posting_audience(state, author, context, requested)
                .await
        }
        None if requested == Audience::Context => Err(Error::invalid(
            "audience",
            "context_required",
            format!("Members-only {} need a group.", spec.plural),
        )),
        None => Ok(requested),
    }
}

/// The item `id` of this kind, if the viewer may see it. Another kind's
/// item is as absent as a hidden one.
pub async fn visible(
    state: &AppState,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    id: Id,
) -> Result<ContentMeta> {
    let item = una_content::visible(state.db(), ctx, id).await?;
    if item.kind != spec.kind {
        return Err(Error::not_found(spec.noun));
    }
    Ok(item)
}

/// Whether the viewer may edit any item of this kind, not only their own.
pub fn edits_any(state: &AppState, viewer: &Viewer, spec: &KindSpec) -> bool {
    state.ext::<Acl>().allows(&viewer.roles, spec.edit_any)
}

/// Lets the item's author edit it, and whoever holds the kind's
/// edit-any permission.
pub fn require_edit(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    spec: &KindSpec,
    item: &ContentMeta,
) -> Result<()> {
    if ctx.owns(item.author_id) {
        return Ok(());
    }
    state.ext::<Acl>().check(&viewer.roles, spec.edit_any)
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
    if let (Some(context), Some(profile)) = (item.context_id, viewer.profile_id)
        && state
            .ext::<Contexts>()
            .moderates(state, profile, context)
            .await?
    {
        return Ok(());
    }
    state.ext::<Acl>().check(&viewer.roles, spec.delete_any)
}

/// The moderation a new item starts with. It waits for a moderator when
/// the spam check holds it, or when the site reviews new items of the kind
/// (`review_new`) and its author may not skip that. A refused item fails
/// with `403 spam`.
#[allow(clippy::too_many_arguments)]
pub async fn check_new(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: Option<IpAddr>,
    spec: &KindSpec,
    id: Id,
    text: &str,
    review_new: bool,
) -> Result<Moderation> {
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
