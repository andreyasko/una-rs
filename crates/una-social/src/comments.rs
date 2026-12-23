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
use una_kernel::{AppState, publish};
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
    /// A placeholder: its author deleted their profile or account with
    /// what they wrote (`delete_content`), and it was kept, with no words
    /// and no author, because replies hang under it; it goes once none is
    /// left. It can't be edited.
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
    let (target_author, open) = match rows.first().filter(|_| ctx.signed_in) {
        Some(first) => target_rules(state, Id::from_raw(first.target_id)).await?,
        None => (None, false),
    };
    let moderator = ctx.signed_in
        && state.ext::<Acl>().allows(
            &RoleSet::from_names(ctx.roles.iter().cloned()),
            permissions::MODERATE,
        );
    let max_depth = i16::from(state.settings().get::<SocialSettings>().max_comment_depth);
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
            body: r.body,
            replies: r.replies,
            pinned: r.pinned_at.is_some(),
            created_at: r.created_at,
            edited_at: r.edited_at,
            deleted: r.erased,
            viewer: {
                let own = !r.erased && ctx.owns(Id::from_raw(r.author_id));
                let item_owner = target_author.is_some_and(|a| ctx.owns(a));
                marks.viewer(
                    Id::from_raw(r.id),
                    open && r.depth < max_depth,
                    own,
                    own || item_owner || moderator,
                )
            },
        })
        .collect())
}

/// The item's author and whether it takes comments now (its own switch
/// and its module's hook, which closes a locked discussion, say).
async fn target_rules(state: &AppState, target: Id) -> Result<(Option<Id>, bool)> {
    let mut conn = state.db().ro().acquire().await?;
    let Some(item) = una_content::load(&mut conn, target).await? else {
        return Ok((None, false));
    };
    drop(conn);
    let mut open = item.comments_enabled;
    if open && let Some(hooks) = state.ext::<CommentRegistry>().hooks(&item.kind) {
        open = hooks.check(state, target).await.is_ok();
    }
    Ok((Some(item.author_id), open))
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
    state
        .ext::<Acl>()
        .consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::COMMENT,
        )
        .await?;
    let comment_id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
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
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(body): Valid<EditComment>,
) -> ApiResult<Json<Comment>> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let comment = crate::visible_item(&state, &ctx, id).await?;
    if comment.kind != "comment"
        || !ctx.owns(comment.author_id)
        || load_row(&state, id).await?.erased
    {
        return Err(Error::not_found("comment").into());
    }
    let mut tx = state.db().rw().begin().await?;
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

/// Deletes a comment: its author, the author of the item it's on, or a moderator.
#[utoipa::path(
    delete, path = "/comments/{id}", tag = "social", operation_id = "deleteComment",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_comment(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(comment_registry): Ext<CommentRegistry>,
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
    let mut tx = state.db().rw().begin().await?;
    let target = una_content::load(&mut tx, target_id)
        .await?
        .ok_or(Error::not_found("content"))?;
    let moderator = acl.allows(&viewer.roles, permissions::MODERATE);
    if !(ctx.owns(comment.author_id) || ctx.owns(target.author_id) || moderator) {
        return Err(Error::forbidden("permission_denied").into());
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
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    let parent = sqlx::query_scalar!(
        r#"SELECT parent_id AS "id: Id" FROM comments WHERE id = $1"#,
        id.get()
    )
    .fetch_one(&mut *tx)
    .await?;
    if let Some(parent) = parent {
        sqlx::query!(
            "UPDATE comments SET replies = GREATEST(replies - 1, 0) WHERE id = $1",
            parent.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query!(
        "UPDATE content_stats SET comments = GREATEST(comments - 1, 0) WHERE content_id = $1",
        target_id.get()
    )
    .execute(&mut *tx)
    .await?;
    if let Some(hooks) = comment_registry.hooks(&target.kind) {
        let change = CommentChange {
            comment_id: id,
            target_id,
            parent_id: parent,
            author_id: comment.author_id,
        };
        hooks.deleted(&state, &mut tx, change).await?;
    }
    // A placeholder it answered goes once nothing answers it.
    prune_placeholders(&mut tx, &state, parent).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whether anything that isn't deleted answers comment `id`.
pub(crate) async fn answered(conn: &mut sqlx::PgConnection, id: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM comments r JOIN content c ON c.id = r.id
                          WHERE r.parent_id = $1 AND c.state <> 'deleted') AS "answered!""#,
        id.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// A comment being deleted for good, as [`delete_for_good`] needs it.
pub(crate) struct Gone {
    pub(crate) change: CommentChange,
    pub(crate) target_kind: String,
    /// It still counts in its item's and its parent's counts (it wasn't
    /// deleted before).
    pub(crate) counted: bool,
}

/// Deletes a comment's row for good, its replies that are deleted with it,
/// after taking it out of the counts and its item's module as a delete
/// does when it still counts: first marked deleted, so the module finds
/// what came before it.
pub(crate) async fn delete_for_good(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    gone: &Gone,
) -> Result<()> {
    let change = gone.change;
    if gone.counted {
        una_content::set_state(&mut *conn, change.comment_id, ContentState::Deleted).await?;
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
        if let Some(hooks) = state.ext::<CommentRegistry>().hooks(&gone.target_kind) {
            hooks.deleted(state, &mut *conn, change).await?;
        }
    }
    sqlx::query!("DELETE FROM content WHERE id = $1", change.comment_id.get())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Removes the placeholder `parent` (a comment whose author's words were
/// erased) once nothing answers it any more, and so on up the thread: a
/// placeholder is there only to hold its replies' place. Under each one's
/// lock, which a reply being written takes too.
pub(crate) async fn prune_placeholders(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    mut parent: Option<Id>,
) -> Result<()> {
    while let Some(id) = parent {
        let row = sqlx::query!(
            r#"SELECT cm.target_id AS "target_id: Id", cm.parent_id AS "parent_id: Id",
                      c.author_id AS "author_id: Id", c.state::text <> 'deleted' AS "counted!",
                      t.kind AS target_kind
               FROM comments cm JOIN content c ON c.id = cm.id JOIN content t ON t.id = cm.target_id
               WHERE cm.id = $1 AND cm.erased_at IS NOT NULL
               FOR UPDATE OF cm"#,
            id.get(),
        )
        .fetch_optional(&mut *conn)
        .await?;
        let Some(row) = row else {
            return Ok(());
        };
        if answered(&mut *conn, id).await? {
            return Ok(());
        }
        let gone = Gone {
            change: CommentChange {
                comment_id: id,
                target_id: row.target_id,
                parent_id: row.parent_id,
                author_id: row.author_id,
            },
            target_kind: row.target_kind,
            counted: row.counted,
        };
        delete_for_good(&mut *conn, state, &gone).await?;
        parent = row.parent_id;
    }
    Ok(())
}
