//! Threaded comments on any visible content.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_acl::{Acl, RoleSet};
use una_content::{Audience, ContentState, Moderation, NewContent, ViewerCtx, push_visible};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, Job, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::CommentCreated;
use crate::{
    CommentChange, CommentRegistry, ItemViewer, SocialSettings, ViewerMarks, permissions, tags,
};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_comments, create_comment))
        .routes(routes!(list_replies))
        .routes(routes!(edit_comment, delete_comment))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Comment {
    pub id: Id,
    pub target_id: Id,
    pub parent_id: Option<Id>,
    pub depth: i16,
    /// Null for a placeholder (`deleted`).
    pub author: Option<Profile>,
    /// Empty for a placeholder (`deleted`).
    pub body: String,
    pub replies: i32,
    pub pinned: bool,
    pub created_at: DateTime<Utc>,
    pub edited_at: Option<DateTime<Utc>>,
    /// A placeholder: the comment was deleted, or its author's profile or
    /// account was with what they wrote (`delete_content`), and it was
    /// kept, with no words and no author, because replies hang under it; it
    /// goes once none is left. It is counted as the comments shown are, and
    /// can't be edited or deleted (`404`).
    /// Left out for every other comment.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// Absent for guests. `can_comment` is whether the viewer may reply.
    pub viewer: Option<ItemViewer>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    target_id: i64,
    parent_id: Option<i64>,
    depth: i16,
    author_id: i64,
    body: String,
    replies: i32,
    pinned_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
    erased: bool,
}

const SELECT: &str = "SELECT cm.id, cm.target_id, cm.parent_id, cm.depth, c.author_id, cm.body, cm.replies, \
                      cm.pinned_at, c.created_at, cm.edited_at, cm.erased_at IS NOT NULL AS erased \
                      FROM comments cm JOIN content c ON c.id = cm.id WHERE ";

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

async fn page(
    state: &AppState,
    ctx: &ViewerCtx,
    scope: Scope,
    request: &PageRequest,
) -> Result<Page<Comment>> {
    let after: Option<Cursor> = request.after()?;
    let mut query = QueryBuilder::new(SELECT);
    match scope {
        Scope::Target(target) => query
            .push("cm.target_id = ")
            .push_bind(target.get())
            .push(" AND cm.parent_id IS NULL"),
        Scope::Replies(parent) => query.push("cm.parent_id = ").push_bind(parent.get()),
    };
    query.push(" AND ");
    push_visible(&mut query, "c", ctx);
    if let Some(Cursor(last)) = after {
        query.push(" AND cm.id > ").push_bind(last.get());
    }
    query
        .push(" ORDER BY cm.id LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<Row> = query.build_query_as().fetch_all(state.db().ro()).await?;
    let comments = hydrate(state, ctx, rows).await?;
    Ok(Page::from_overfetch(
        comments,
        request.limit(),
        |c: &Comment| Cursor(c.id),
    ))
}

enum Scope {
    Target(Id),
    Replies(Id),
}

/// Comments with their authors and the viewer's state. Every row is on the
/// same item, as `page` and the single-comment endpoints load them.
async fn hydrate(state: &AppState, ctx: &ViewerCtx, rows: Vec<Row>) -> Result<Vec<Comment>> {
    let author_ids: Vec<Id> = rows.iter().map(|r| Id::from_raw(r.author_id)).collect();
    let ids: Vec<Id> = rows.iter().map(|r| Id::from_raw(r.id)).collect();
    let (authors, marks) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &author_ids),
        ViewerMarks::load(state, ctx, &ids),
    )?;
    let authors: HashMap<Id, Profile> = authors.into_iter().map(|p| (p.id, p)).collect();
    // Who may delete, and whether replies are open, depend on the item.
    let (target, open) = match rows.first().filter(|_| ctx.signed_in) {
        Some(first) => target_rules(state, Id::from_raw(first.target_id)).await?,
        None => (None, false),
    };
    let acl = state.ext::<Acl>();
    let moderator = ctx.signed_in
        && (acl.allows(
            &RoleSet::from_names(ctx.roles.iter().cloned()),
            permissions::MODERATE,
        ) || target
            .as_ref()
            .and_then(|t| t.context_id)
            .is_some_and(|c| ctx.moderates.contains(&c)));
    let editable = !acl.is_off(permissions::COMMENT)
        && acl.may_change_own(
            &RoleSet::from_names(ctx.roles.iter().cloned()),
            permissions::COMMENT,
        );
    let max_depth = i16::from(state.settings().get::<SocialSettings>().max_comment_depth);
    let stands = |author: i64| {
        let author = authors.get(&Id::from_raw(author));
        crate::kind::author_stands(&acl, ctx, author, permissions::COMMENT)
    };
    Ok(rows
        .into_iter()
        .map(|r| Comment {
            id: Id::from_raw(r.id),
            target_id: Id::from_raw(r.target_id),
            parent_id: r.parent_id.map(Id::from_raw),
            depth: r.depth,
            author: if r.erased {
                None
            } else {
                authors.get(&Id::from_raw(r.author_id)).cloned()
            },
            // None is kept; an import from UNA could have brought it again.
            body: if r.erased { String::new() } else { r.body },
            replies: r.replies,
            pinned: r.pinned_at.is_some(),
            created_at: r.created_at,
            edited_at: r.edited_at.filter(|_| !r.erased),
            deleted: r.erased,
            viewer: {
                let own = !r.erased && ctx.owns(Id::from_raw(r.author_id));
                let item_owner = target.as_ref().is_some_and(|t| ctx.owns(t.author_id));
                marks.viewer(
                    Id::from_raw(r.id),
                    open && r.depth < max_depth,
                    own && editable && stands(r.author_id),
                    !r.erased && (own || item_owner || moderator),
                )
            },
        })
        .collect())
}

/// The item, whose author and group say who else may delete, and whether
/// it takes comments now (its own switch and its module's hook, which
/// closes a locked discussion, say).
async fn target_rules(
    state: &AppState,
    target: Id,
) -> Result<(Option<una_content::ContentMeta>, bool)> {
    let mut conn = state.db().ro().acquire().await?;
    let Some(item) = una_content::load(&mut conn, target).await? else {
        return Ok((None, false));
    };
    drop(conn);
    let mut open = item.comments_enabled;
    if open && let Some(hooks) = state.ext::<CommentRegistry>().hooks(&item.kind) {
        open = hooks.check(state, target).await.is_ok();
    }
    Ok((Some(item), open))
}

/// Top-level comments on an item, oldest first.
#[utoipa::path(
    get, path = "/content/{id}/comments", tag = "social", operation_id = "listComments", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses((status = 200, body = Page<Comment>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn list_comments(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Comment>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    una_content::visible(&state, &ctx, id).await?;
    Ok(Json(page(&state, &ctx, Scope::Target(id), &request).await?))
}

/// Replies to a comment, oldest first.
#[utoipa::path(
    get, path = "/comments/{id}/replies", tag = "social", operation_id = "listReplies", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses((status = 200, body = Page<Comment>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn list_replies(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Comment>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let comment = crate::visible_item(&state, &ctx, id).await?;
    Ok(Json(
        page(&state, &ctx, Scope::Replies(comment.id), &request).await?,
    ))
}

async fn comment_target(state: &AppState, comment: Id) -> Result<Id> {
    sqlx::query_scalar!(
        r#"SELECT target_id AS "id: Id" FROM comments WHERE id = $1"#,
        comment.get()
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("comment"))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewComment {
    pub body: String,
    /// Reply to this comment instead of commenting on the item.
    pub parent_id: Option<Id>,
}

fn validate_body(body: &str) -> std::result::Result<String, Vec<FieldError>> {
    let body = body.trim();
    let mut checks = Checks::default();
    match body.chars().count() {
        0 => checks.fail("body", "empty", "Write something first."),
        1..=10_000 => {}
        _ => checks.fail("body", "too_long", "Use at most 10000 characters."),
    }
    checks.finish(body.to_owned())
}

/// A new comment that has passed its own rules, its body trimmed.
pub struct CheckedComment {
    body: String,
    parent_id: Option<Id>,
}

impl Validate for NewComment {
    type Checked = CheckedComment;

    fn validate(self) -> std::result::Result<CheckedComment, Vec<FieldError>> {
        Ok(CheckedComment {
            body: validate_body(&self.body)?,
            parent_id: self.parent_id,
        })
    }
}

/// Comments on an item, or replies to one of its comments.
#[utoipa::path(
    post, path = "/content/{id}/comments", tag = "social", operation_id = "createComment",
    params(("id" = Id, Path)), request_body = NewComment,
    responses(
        (status = 201, body = Comment),
        (status = 403, description = "`comments_closed` or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_comment(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(request): Valid<NewComment>,
) -> ApiResult<(StatusCode, Json<Comment>)> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let comment_id = create(&state, &viewer, &ctx, ip, id, request).await?;
    let row = load_row(&state, comment_id).await?;
    Ok((
        StatusCode::CREATED,
        Json(hydrate(&state, &ctx, vec![row]).await?.remove(0)),
    ))
}

/// Where a new comment goes: the item it's on, the comment it hangs under
/// and how deep, and the hooks of the item's module.
struct Placement {
    target: una_content::ContentMeta,
    parent_id: Option<Id>,
    depth: i16,
    hooks: Option<std::sync::Arc<dyn crate::CommentHooks>>,
}

/// Writes a comment on `target` as the viewer, after every check a new
/// comment needs, and answers its id.
pub(crate) async fn create(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    ip: ClientIp,
    target: Id,
    request: CheckedComment,
) -> Result<Id> {
    let author = viewer.require_profile()?;
    let placement = place(state, ctx, target, request.parent_id).await?;
    let body = request.body;
    let comment_id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    state
        .ext::<Acl>()
        .consume_in(
            &mut tx,
            viewer.account_id,
            &viewer.roles,
            permissions::COMMENT,
        )
        .await?;
    let checked = crate::Checked {
        viewer,
        text: &body,
        content_id: comment_id,
        edit: false,
        ip: ip.0,
        kind: "comment",
    };
    let moderation = crate::check_content(&mut tx, state, checked).await?;
    write(
        &mut tx, state, comment_id, author, &body, moderation, &placement,
    )
    .await?;
    tx.commit().await?;
    Ok(comment_id)
}

/// Checks that the viewer may comment on `target` (and reply to `parent`
/// on it), and finds where the comment goes.
async fn place(
    state: &AppState,
    ctx: &ViewerCtx,
    target: Id,
    parent: Option<Id>,
) -> Result<Placement> {
    // Taking part: staff reading an item through report access or an
    // elevation don't comment on it.
    let target = una_content::visible_to_take_part(state, ctx, target).await?;
    if target.kind == "comment" {
        return Err(Error::not_found("content"));
    }
    if !target.comments_enabled {
        return Err(Error::forbidden("comments_closed"));
    }
    let hooks = state.ext::<CommentRegistry>().hooks(&target.kind);
    if let Some(hooks) = &hooks {
        hooks.check(state, target.id).await?;
    }
    let Some(parent_id) = parent else {
        return Ok(Placement {
            target,
            parent_id: None,
            depth: 0,
            hooks,
        });
    };
    una_content::visible_to_take_part(state, ctx, parent_id).await?;
    let parent = sqlx::query!(
        r#"SELECT id AS "id: Id", parent_id AS "parent_id: Id", depth FROM comments WHERE id = $1 AND target_id = $2"#,
        parent_id.get(),
        target.id.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("comment"))?;
    // Too deep: attach to the same parent as the comment replied to.
    let max_depth = i16::from(state.settings().get::<SocialSettings>().max_comment_depth);
    let (parent_id, depth) = if parent.depth >= max_depth {
        (parent.parent_id.unwrap_or(parent.id), parent.depth)
    } else {
        (parent.id, parent.depth + 1)
    };
    Ok(Placement {
        target,
        parent_id: Some(parent_id),
        depth,
        hooks,
    })
}

/// The comment's rows, its counts, its tags, and what it tells others.
async fn write(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    comment_id: Id,
    author: Id,
    body: &str,
    moderation: Moderation,
    placement: &Placement,
) -> Result<()> {
    let target = &placement.target;
    let parent_id = placement.parent_id;
    if let Some(parent_id) = parent_id {
        hold_answered(&mut *tx, parent_id).await?;
    }
    una_content::insert(
        &mut *tx,
        comment_id,
        &NewContent {
            kind: "comment",
            author_id: author,
            anonymous: false,
            context_id: target.context_id,
            // Who can see a comment follows from its target.
            audience: Audience::Public,
            state: ContentState::Published,
            moderation,
            publish_at: None,
            comments_enabled: false,
        },
    )
    .await?;
    sqlx::query!(
        "INSERT INTO comments (id, target_id, parent_id, depth, body) VALUES ($1, $2, $3, $4, $5)",
        comment_id.get(),
        target.id.get(),
        parent_id.map(Id::get),
        placement.depth,
        body,
    )
    .execute(&mut *tx)
    .await?;
    if let Some(parent_id) = parent_id {
        sqlx::query!(
            "UPDATE comments SET replies = replies + 1 WHERE id = $1",
            parent_id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query!(
        "UPDATE content_stats SET comments = comments + 1 WHERE content_id = $1",
        target.id.get()
    )
    .execute(&mut *tx)
    .await?;
    tags::index_comment_text(&mut *tx, state, comment_id, author, body).await?;
    if let Some(hooks) = &placement.hooks {
        let change = CommentChange {
            comment_id,
            target_id: target.id,
            parent_id,
            author_id: author,
        };
        hooks.created(state, &mut *tx, change).await?;
    }
    // A held comment notifies nobody.
    if moderation == Moderation::Approved {
        publish(
            &mut *tx,
            state.ids(),
            &CommentCreated {
                comment_id,
                target_id: target.id,
                parent_id,
                author_id: author,
            },
        )
        .await?;
    }
    Ok(())
}

/// Holds the comment a reply answers until the reply is there, so that a
/// delete at the same moment sees the reply and keeps the comment's place.
/// `404` when the delete came first, as for a reply sent after it.
async fn hold_answered(conn: &mut sqlx::PgConnection, parent: Id) -> Result<()> {
    sqlx::query_scalar!(
        "SELECT id FROM comments WHERE id = $1 FOR NO KEY UPDATE",
        parent.get()
    )
    .fetch_optional(&mut *conn)
    .await?;
    // Read after the lock: the state as whoever held it left it.
    let there = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM content WHERE id = $1 AND state <> 'deleted') AS "there!""#,
        parent.get(),
    )
    .fetch_one(conn)
    .await?;
    if there {
        Ok(())
    } else {
        Err(Error::not_found("content"))
    }
}

async fn load_row(state: &AppState, id: Id) -> Result<Row> {
    let mut query = QueryBuilder::new(SELECT);
    query.push("cm.id = ").push_bind(id.get());
    query
        .build_query_as()
        .fetch_optional(state.db().rw())
        .await?
        .ok_or(Error::not_found("comment"))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EditComment {
    pub body: String,
}

/// The edited body, trimmed.
impl Validate for EditComment {
    type Checked = String;

    fn validate(self) -> std::result::Result<String, Vec<FieldError>> {
        validate_body(&self.body)
    }
}

/// Edits one of your own comments.
#[utoipa::path(
    patch, path = "/comments/{id}", tag = "social", operation_id = "editComment",
    params(("id" = Id, Path)), request_body = EditComment,
    responses((status = 200, body = Comment), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn edit_comment(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(body): Valid<EditComment>,
) -> ApiResult<Json<Comment>> {
    acl.check_on(permissions::COMMENT)?;
    acl.check_change_own(&viewer.roles, permissions::COMMENT)?;
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let comment = crate::visible_item(&state, &ctx, id).await?;
    if comment.kind != "comment"
        || !ctx.owns(comment.author_id)
        || load_row(&state, id).await?.erased
    {
        return Err(Error::not_found("comment").into());
    }
    crate::kind::check_standing(&state, &viewer, comment.author_id, permissions::COMMENT).await?;
    let mut tx = state.db().rw().begin().await?;
    // Its own row and then its shared one, as a delete takes them, both
    // before the words are written: that notes the item's page to be purged,
    // which a group being closed does while it holds the shared row.
    let there = sqlx::query_scalar!(
        "SELECT id FROM comments WHERE id = $1 AND erased_at IS NULL FOR NO KEY UPDATE",
        id.get()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if there.is_none() {
        // Deleted since it was read, and kept as a placeholder.
        return Err(Error::not_found("comment").into());
    }
    // Deleted since with no placeholder.
    una_content::hold(&mut tx, id).await?;
    sqlx::query!(
        "UPDATE comments SET body = $2, edited_at = now() WHERE id = $1",
        id.get(),
        body
    )
    .execute(&mut *tx)
    .await?;
    crate::check_edit(
        &mut tx,
        &state,
        crate::Checked {
            viewer: &viewer,
            text: &body,
            content_id: id,
            edit: true,
            ip: ip.0,
            kind: "comment",
        },
    )
    .await?;
    tags::index_comment_text(&mut tx, &state, id, comment.author_id, &body).await?;
    tx.commit().await?;
    let row = load_row(&state, id).await?;
    Ok(Json(hydrate(&state, &ctx, vec![row]).await?.remove(0)))
}

/// Deletes a comment: its author, the author of the item it's on, a
/// moderator of the group the item is in, or staff. One with replies stays
/// as a placeholder (`Comment.deleted`), so that they can still be read.
#[utoipa::path(
    delete, path = "/comments/{id}", tag = "social", operation_id = "deleteComment",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_comment(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let comment = crate::visible_item(&state, &ctx, id).await?;
    if comment.kind != "comment" {
        return Err(Error::not_found("comment").into());
    }
    let target_id = comment_target(&state, id).await?;
    let target = una_content::load(&mut *state.db().rw().acquire().await?, target_id)
        .await?
        .ok_or(Error::not_found("content"))?;
    if !(ctx.owns(comment.author_id)
        || ctx.owns(target.author_id)
        || acl.allows(&viewer.roles, permissions::MODERATE)
        || moderates_group(&state, &viewer, &target).await?)
    {
        return Err(Error::forbidden("permission_denied").into());
    }
    let mut tx = state.db().rw().begin().await?;
    if !mark_deleted(&mut tx, &state, id).await? {
        // Someone else's delete came first: answered as one after it is.
        return Err(Error::not_found("content").into());
    }
    // Staff deleting a comment neither theirs nor on their item is audited
    // with the delete; the item's author tidying their own thread isn't.
    if !ctx.owns(target.author_id) {
        crate::kind::audit_staff_change_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            &ctx,
            &comment,
            crate::kind::StaffChange::Delete,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whether the viewer moderates the group `item` is in, as a delete of the
/// item itself asks ([`crate::kind::require_delete`]).
async fn moderates_group(
    state: &AppState,
    viewer: &Viewer,
    item: &una_content::ContentMeta,
) -> Result<bool> {
    match item.context_id {
        Some(context) => {
            state
                .ext::<una_content::Contexts>()
                .moderates(state, viewer, context)
                .await
        }
        None => Ok(false),
    }
}

/// Whether `id` is a comment deleted or erased, kept for its replies.
pub(crate) async fn is_placeholder(conn: &mut sqlx::PgConnection, id: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM comments WHERE id = $1 AND erased_at IS NOT NULL) AS "placeholder!""#,
        id.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// Whether anything that isn't deleted answers comment `id`, but for its
/// reply `besides`.
async fn answered(conn: &mut sqlx::PgConnection, id: Id, besides: Option<Id>) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM comments r JOIN content c ON c.id = r.id
                          WHERE r.parent_id = $1 AND r.id IS DISTINCT FROM $2
                            AND c.state <> 'deleted') AS "answered!""#,
        id.get(),
        besides.map(Id::get),
    )
    .fetch_one(conn)
    .await?)
}

/// Deletes comment `id` as its author, a moderator or a resolved report
/// does. One nothing answers is marked deleted: out of the counts and its
/// item's module ([`uncount`]), and a placeholder it answered goes once
/// nothing answers that. One with replies becomes a placeholder. Answers
/// whether it did, which it doesn't when the comment is already deleted or
/// a placeholder already.
pub(crate) async fn mark_deleted(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Id,
) -> Result<bool> {
    match lock_up(&mut *conn, id).await? {
        Held::Gone | Held::Deleted(_) => Ok(false),
        Held::Answered => empty(conn, state, id).await,
        Held::Last { above, going } => {
            uncount(&mut *conn, state, id).await?;
            // Its rows stay, marked deleted, unless a placeholder above goes
            // and takes them along.
            if !above.is_empty() {
                delete_for_good(conn, state, &above, &going).await?;
            }
            Ok(true)
        }
    }
}

/// Lets one transaction at a time delete comments on each of `items` or
/// decide about one, until it ends. A delete takes a comment and then what
/// it answered, and with the last reply to a placeholder the replies to it
/// that were deleted before, wherever they are in the thread: no order of
/// their rows alone is every such change's. So this comes first of all a
/// transaction locks, and whoever waits for it holds nothing.
async fn hold_threads(conn: &mut sqlx::PgConnection, items: &[i64]) -> sqlx::Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(k)
         FROM (SELECT DISTINCT hashtextextended('social.thread:' || id, 0) AS k
               FROM unnest($1::bigint[]) AS item (id) ORDER BY k) keys",
        items,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// [`hold_threads`] for the item comment `id` is on. Answers whether the
/// comment was there.
async fn hold_thread_of(conn: &mut sqlx::PgConnection, id: Id) -> sqlx::Result<bool> {
    let item = sqlx::query_scalar!("SELECT target_id FROM comments WHERE id = $1", id.get())
        .fetch_optional(&mut *conn)
        .await?;
    let Some(item) = item else {
        return Ok(false);
    };
    hold_threads(conn, &[item]).await?;
    Ok(true)
}

/// Deletes `comments` for good, a batch of those on items that go too:
/// nothing is counted, and no module told. Newest first, so a reply goes
/// before what it answers; their shared rows follow.
pub async fn delete_comments(state: &AppState, comments: &[i64]) -> sqlx::Result<()> {
    if comments.is_empty() {
        return Ok(());
    }
    let mut tx = state.db().rw().begin().await?;
    let items = sqlx::query_scalar!(
        "SELECT DISTINCT target_id FROM comments WHERE id = ANY($1)",
        comments
    )
    .fetch_all(&mut *tx)
    .await?;
    hold_threads(&mut tx, &items).await?;
    sqlx::query!(
        "WITH held AS MATERIALIZED (
             SELECT id FROM comments WHERE id = ANY($1) ORDER BY id DESC FOR UPDATE
         )
         DELETE FROM comments WHERE id IN (SELECT id FROM held)",
        comments
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// What a comment is once [`lock_up`] holds it.
pub(crate) enum Held {
    /// It isn't there, or is a placeholder already.
    Gone,
    /// Deleted before, and nothing that isn't answers it: what goes with it,
    /// itself too.
    Deleted(Vec<i64>),
    /// Something that isn't deleted answers it, so its place stays.
    Answered,
    /// Nothing that isn't deleted answers it: it goes, and so do the
    /// placeholders above it that nothing else answers.
    Last {
        /// Those placeholders, the one it answers first.
        above: Vec<Id>,
        /// It, those and every reply under them.
        going: Vec<i64>,
    },
}

/// Locks comment `id`, which a reply being written takes too, and the
/// placeholders above it that go with it, once no other comment on its item
/// is being deleted ([`hold_threads`]): before the item's counters, as a
/// reply does, or the two would wait for each other. Then the shared rows of
/// all that goes, the replies deleted before with them, in the order of
/// their ids as every change to many takes them. A group being closed may
/// hold any of them, also one that was deleted while it waited for another.
///
/// `NO KEY`, as another comment's delete may point its item at this one (a
/// discussion's last reply), and that key's check would wait for more.
pub(crate) async fn lock_up(conn: &mut sqlx::PgConnection, id: Id) -> Result<Held> {
    if !hold_thread_of(&mut *conn, id).await? {
        return Ok(Held::Gone);
    }
    let own = match lock_one(&mut *conn, id).await? {
        Some(own) if !own.erased => own,
        _ => return Ok(Held::Gone),
    };
    // Read after the lock: a reply that took it first is seen.
    if answered(&mut *conn, id, None).await? {
        una_content::hold_all(conn, &[id.get()]).await?;
        return Ok(Held::Answered);
    }
    let mut above = Vec::new();
    // What a comment deleted before answered doesn't stay for it.
    let mut next = own.parent_id.filter(|_| !own.deleted);
    let mut below = id;
    while let Some(at) = next {
        // Nothing above a comment that stays goes.
        let goes = match lock_one(&mut *conn, at).await? {
            Some(row) if row.erased && !answered(&mut *conn, at, Some(below)).await? => row,
            _ => break,
        };
        above.push(at);
        below = at;
        next = goes.parent_id;
    }
    let tops: Vec<i64> = above.iter().chain([&id]).map(|id| id.get()).collect();
    let going = sqlx::query_scalar!(
        "WITH RECURSIVE going AS (
             SELECT id FROM unnest($1::bigint[]) AS top (id)
             UNION SELECT r.id FROM going g JOIN comments r ON r.parent_id = g.id
         )
         SELECT id FROM content WHERE id IN (SELECT id FROM going)
         ORDER BY id FOR NO KEY UPDATE",
        &tops,
    )
    .fetch_all(conn)
    .await?;
    Ok(if own.deleted {
        Held::Deleted(going)
    } else {
        Held::Last { above, going }
    })
}

/// A comment's own row, locked.
struct Locked {
    parent_id: Option<Id>,
    erased: bool,
    deleted: bool,
}

async fn lock_one(conn: &mut sqlx::PgConnection, id: Id) -> Result<Option<Locked>> {
    Ok(sqlx::query_as!(
        Locked,
        r#"SELECT cm.parent_id AS "parent_id: Id", cm.erased_at IS NOT NULL AS "erased!",
                  c.state = 'deleted' AS "deleted!"
           FROM comments cm JOIN content c ON c.id = cm.id
           WHERE cm.id = $1 FOR NO KEY UPDATE OF cm"#,
        id.get(),
    )
    .fetch_optional(conn)
    .await?)
}

/// Makes comment `id` a placeholder, as erasing its author does: no words,
/// nor whom, what and where they named, and no author shown. It stays in the
/// counts, as it is still listed; its item's module hears that it's deleted.
/// Answers whether it did, which it doesn't when the comment is already
/// deleted.
async fn empty(conn: &mut sqlx::PgConnection, state: &AppState, id: Id) -> Result<bool> {
    let Some((change, target_kind)) = lock_change(&mut *conn, id).await? else {
        return Ok(false);
    };
    // Edited here, so an import from UNA leaves it as it is.
    sqlx::query!(
        "UPDATE comments SET body = '', erased_at = now(), edited_at = now() WHERE id = $1",
        id.get()
    )
    .execute(&mut *conn)
    .await?;
    tags::index_imported_text(&mut *conn, state, id, "").await?;
    sqlx::query!("DELETE FROM content_links WHERE content_id = $1", id.get())
        .execute(&mut *conn)
        .await?;
    if let Some(hooks) = state.ext::<CommentRegistry>().hooks(&target_kind) {
        hooks.deleted(state, conn, change).await?;
    }
    Ok(true)
}

/// Comment `id` as its item's module is told of it, and the kind of that
/// item, with its shared row locked. `None` when it is deleted already.
async fn lock_change(
    conn: &mut sqlx::PgConnection,
    id: Id,
) -> Result<Option<(CommentChange, String)>> {
    // No stronger than setting its state takes: erasing marks holds the
    // item's counters when it asks for a comment's row to stay
    // (`lock_counters`), and this asks for those counters after the row.
    let row = sqlx::query!(
        r#"SELECT cm.target_id AS "target_id: Id", cm.parent_id AS "parent_id: Id",
                  c.author_id AS "author_id: Id", t.kind AS target_kind
           FROM content c JOIN comments cm ON cm.id = c.id JOIN content t ON t.id = cm.target_id
           WHERE c.id = $1 AND c.state <> 'deleted'
           FOR NO KEY UPDATE OF c"#,
        id.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|row| {
        let change = CommentChange {
            comment_id: id,
            target_id: row.target_id,
            parent_id: row.parent_id,
            author_id: row.author_id,
        };
        (change, row.target_kind)
    }))
}

/// Sets a comment's state to deleted and takes it out of its parent's and
/// its item's counts, then tells the item's module, which finds what came
/// before it. `None`, with nothing changed, when it is deleted already:
/// under its lock, so of two deletes at once only the first counts.
pub(crate) async fn uncount(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Id,
) -> Result<Option<CommentChange>> {
    let Some((change, target_kind)) = lock_change(&mut *conn, id).await? else {
        return Ok(None);
    };
    una_content::set_state(&mut *conn, id, ContentState::Deleted).await?;
    if let Some(parent) = change.parent_id {
        sqlx::query!(
            "UPDATE comments SET replies = GREATEST(replies - 1, 0) WHERE id = $1",
            parent.get()
        )
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query!(
        "UPDATE content_stats SET comments = GREATEST(comments - 1, 0) WHERE content_id = $1",
        change.target_id.get()
    )
    .execute(&mut *conn)
    .await?;
    if let Some(hooks) = state.ext::<CommentRegistry>().hooks(&target_kind) {
        hooks.deleted(state, conn, change).await?;
    }
    Ok(Some(change))
}

/// Deletes for good what [`lock_up`] found `going` with a comment that is out
/// of the counts already: the placeholders `above` it are taken out of them
/// here, each there only to hold its replies' place.
pub(crate) async fn delete_for_good(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    above: &[Id],
    going: &[i64],
) -> Result<()> {
    for id in above {
        uncount(&mut *conn, state, *id).await?;
    }
    // Every row in the order of their ids before the first goes, as the
    // erasure of someone's marks asks for them to stay. After the item's
    // counters, which that may hold as it asks.
    sqlx::query!(
        "WITH held AS MATERIALIZED (
             SELECT id FROM content WHERE id = ANY($1) ORDER BY id FOR UPDATE
         )
         DELETE FROM content WHERE id IN (SELECT id FROM held)",
        going,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Rows of `content` looked at per statement.
const SWEEP_BATCH: i64 = 1_000;

/// Deletes the shared rows that comments deleted before a trigger did it
/// left behind (`migrations/*_social_comment_rows.sql`), with what hangs on
/// them: up to the newest row there was then, oldest first, a batch at a
/// time. What a run has no time for waits for the next, and once all are
/// looked at the note of it goes and a run reads that one table.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct SweepCommentRows;

impl Job for SweepCommentRows {
    const KIND: &'static str = "social.sweep_comment_rows";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        // A batch locks the note, so two runs at once take turns, and moves
        // it on with what it deleted. A comment and its shared row are
        // written together: one without the other is one left behind. Those
        // are taken in the order of their ids, as a group being closed does.
        una_kernel::jobs::in_batches(SWEEP_BATCH as u64, crate::PRUNE_BUDGET, || async {
            let read = sqlx::query_scalar!(
                r#"WITH note AS (
                       SELECT after, until FROM comment_rows_sweep FOR UPDATE
                   ), batch AS (
                       SELECT c.id, c.kind FROM note JOIN content c ON c.id > note.after AND c.id <= note.until
                       ORDER BY c.id LIMIT $1
                   ), held AS MATERIALIZED (
                       SELECT id FROM content WHERE id IN (
                           SELECT b.id FROM batch b
                           WHERE b.kind = 'comment' AND NOT EXISTS (SELECT 1 FROM comments cm WHERE cm.id = b.id))
                       ORDER BY id FOR UPDATE
                   ), swept AS (
                       DELETE FROM content WHERE id IN (SELECT id FROM held)
                   ), moved AS (
                       UPDATE comment_rows_sweep SET after = (SELECT max(id) FROM batch)
                       WHERE EXISTS (SELECT 1 FROM batch)
                   )
                   SELECT count(*) AS "n!" FROM batch"#,
                SWEEP_BATCH,
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(read as u64)
        })
        .await?;
        sqlx::query!(
            "DELETE FROM comment_rows_sweep s
             WHERE NOT EXISTS (SELECT 1 FROM content c WHERE c.id > s.after AND c.id <= s.until)"
        )
        .execute(state.db().rw())
        .await?;
        Ok(())
    }
}
