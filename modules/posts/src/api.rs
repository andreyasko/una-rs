use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, is_excerpt, sanitize_within};
use una_content::{Audience, ContentState, ItemPublished, NewContent, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use una_kernel::{AppState, publish};
use una_social::categories::{self, Counted};
use una_social::kind;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{PostDeleted, PostUpdated};
use crate::view::{self, Category, Post};
use crate::{KIND, PostsSettings, SPEC, permissions};

const SUMMARY_LENGTH: usize = 280;
/// Characters of HTML, as sent and as kept.
const MAX_BODY: usize = 200_000;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_post))
        .routes(routes!(get_post, update_post, delete_post))
        .routes(routes!(revisions))
        .routes(routes!(list_categories))
        .routes(routes!(list_admin_categories, create_category))
        .routes(routes!(update_category, delete_category))
}

/// When a post becomes visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = PostStatus)]
pub enum Status {
    Draft,
    /// At `publish_at`.
    Scheduled,
    Published,
    /// Unpublished by its author; only the author and staff see it.
    Hidden,
}

impl From<Status> for ContentState {
    fn from(status: Status) -> Self {
        match status {
            Status::Draft => Self::Draft,
            Status::Scheduled => Self::Scheduled,
            Status::Published => Self::Published,
            Status::Hidden => Self::Hidden,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewPost {
    pub title: String,
    /// Plain text. Taken from the body when absent.
    pub summary: Option<String>,
    /// Rich text; sanitized to an allowlist of formatting tags.
    pub body_html: String,
    /// Absent: the author's default (`getContentDefaults`). With
    /// `context_id`, the group's visibility may narrow this to its
    /// members, and absent it is `public` there before it does.
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to.
    #[serde(default)]
    pub selected_profiles: Vec<Id>,
    /// With the audience `selected`: roles whose holders see it
    /// (`listAudienceRoles`).
    #[serde(default)]
    pub selected_roles: Vec<String>,
    /// A group to post into; the author must be allowed to post there.
    pub context_id: Option<Id>,
    pub category_id: Option<Id>,
    /// An uploaded image; attached along with `media_ids`.
    pub cover_media_id: Option<Id>,
    /// Uploads to attach, in display order.
    #[serde(default)]
    pub media_ids: Vec<Id>,
    #[serde(default)]
    pub anonymous: bool,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub comments_enabled: bool,
    #[serde(default = "published")]
    #[schema(default = "published")]
    pub status: Status,
    /// Required with `status: scheduled`.
    pub publish_at: Option<DateTime<Utc>>,
    /// A poll to put on the post.
    pub poll: Option<una_social::NewPoll>,
}

fn yes() -> bool {
    true
}

fn published() -> Status {
    Status::Published
}

pub struct Validated {
    title: String,
    summary: String,
    body: RichText,
}

/// A new post that has passed its own rules, its text sanitized.
pub struct CheckedPost {
    input: NewPost,
    text: Validated,
}

impl Validate for NewPost {
    type Checked = CheckedPost;

    fn validate(self) -> std::result::Result<CheckedPost, Vec<FieldError>> {
        let mut checks = Checks::default();
        let text = checks.take(validate_text(
            &self.title,
            self.summary.as_deref(),
            &self.body_html,
        ));
        checks.fail_if(
            self.status == Status::Hidden,
            "status",
            "invalid_status",
            "New posts can't start hidden.",
        );
        if let Some(poll) = &self.poll {
            checks.extend(una_social::poll_errors(poll, "poll"));
        }
        let text = checks.finish_taken(text)?;
        Ok(CheckedPost { input: self, text })
    }
}

fn validate_text(
    title: &str,
    summary: Option<&str>,
    body_html: &str,
) -> std::result::Result<Validated, Vec<FieldError>> {
    let mut errors = Vec::new();
    let title = title.trim().to_owned();
    if !(1..=200).contains(&title.chars().count()) {
        errors.push(FieldError::new(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    let body = sanitize_within(body_html, MAX_BODY);
    match &body {
        None => errors.push(FieldError::new(
            "body_html",
            "too_long",
            "The body is too long.",
        )),
        Some(body) if body.text.is_empty() => errors.push(FieldError::new(
            "body_html",
            "empty",
            "Write something first.",
        )),
        Some(_) => {}
    }
    let body = body.unwrap_or_default();
    let summary = match summary.map(str::trim) {
        Some(s) if s.chars().count() > 500 => {
            errors.push(FieldError::new(
                "summary",
                "too_long",
                "Use at most 500 characters.",
            ));
            String::new()
        }
        Some(s) if !s.is_empty() => s.to_owned(),
        _ => body.excerpt(SUMMARY_LENGTH),
    };
    if errors.is_empty() {
        Ok(Validated {
            title,
            summary,
            body,
        })
    } else {
        Err(errors)
    }
}

fn check_schedule(
    status: Status,
    publish_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>> {
    match (status, publish_at) {
        (Status::Scheduled, Some(at)) if at > now + Duration::seconds(30) => Ok(Some(at)),
        (Status::Scheduled, _) => Err(Error::invalid(
            "publish_at",
            "not_in_future",
            "Choose a time in the future.",
        )),
        _ => Ok(None),
    }
}

/// Refuses a category that isn't there, and keeps one that is until the
/// transaction ends: its delete waits for the post that goes into it.
async fn check_category(conn: &mut PgConnection, category: Option<Id>) -> Result<()> {
    if let Some(id) = category {
        let found = sqlx::query_scalar!(
            "SELECT id FROM post_categories WHERE id = $1 FOR KEY SHARE",
            id.get()
        )
        .fetch_optional(conn)
        .await?;
        if found.is_none() {
            return Err(Error::invalid(
                "category_id",
                "unknown_category",
                "That category doesn't exist.",
            ));
        }
    }
    Ok(())
}

pub(crate) async fn load_post(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
    with_body: bool,
) -> Result<Post> {
    let opened = kind::opened(state, ctx, &SPEC, id).await?;
    let rows = view::rows(state, &[id]).await?;
    let mut post = view::hydrate(state, ctx, rows, with_body)
        .await?
        .pop()
        .ok_or(Error::not_found("post"))?;
    if !opened.take_part {
        una_social::rows::for_reading(&mut post.actions, &[]);
    }
    Ok(post)
}

/// Writes a post. It's published at once unless it's a draft, scheduled,
/// or the site reviews new posts first.
#[utoipa::path(
    post, path = "/posts", tag = "posts", operation_id = "createPost", request_body = NewPost,
    responses(
        (status = 201, body = Post),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_post(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedPost { input, text }): Valid<NewPost>,
) -> ApiResult<(StatusCode, Json<Post>)> {
    let author = viewer.require_profile()?;
    let settings = state.settings().get::<PostsSettings>();
    let shared = kind::resolve_audience(
        &state,
        &SPEC,
        author,
        input.context_id,
        input.audience,
        kind::Requested {
            profiles: &input.selected_profiles,
            roles: &input.selected_roles,
        },
    )
    .await?;
    let publish_at = check_schedule(input.status, input.publish_at, state.clock().now())?;
    if input.anonymous && !settings.allow_anonymous {
        return Err(Error::forbidden("anonymous_disabled").into());
    }
    let media = una_media::with_cover(input.cover_media_id, &input.media_ids);
    una_media::check_count(media.len(), settings.max_attachments)?;
    let id = state.new_id()?;
    let state_now: ContentState = input.status.into();
    let mut tx = state.db().rw().begin().await?;
    check_category(&mut tx, input.category_id).await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    let moderation = kind::check_new(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        kind::NewItem {
            spec: &SPEC,
            id,
            text: &document(&text),
            review_new: settings.moderate_new_posts,
        },
    )
    .await?;
    let new = NewContent {
        kind: KIND,
        author_id: author,
        anonymous: input.anonymous,
        context_id: input.context_id,
        audience: shared.audience,
        state: state_now,
        moderation,
        publish_at,
        comments_enabled: input.comments_enabled,
    };
    una_content::insert(&mut tx, id, &new).await?;
    una_content::insert_picks(&mut tx, id, &shared.picks).await?;
    una_media::attach_with_cover(&mut tx, viewer.account_id, id, input.cover_media_id, &media)
        .await?;
    sqlx::query!(
        "INSERT INTO posts (id, title, summary, body_html, body_text, cover_media_id, category_id, reading_minutes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        id.get(),
        text.title,
        text.summary,
        text.body.html,
        text.body.text,
        input.cover_media_id.map(Id::get),
        input.category_id.map(Id::get),
        text.body.reading_minutes(),
    )
    .execute(&mut *tx)
    .await?;
    save_revision(&mut tx, id, 1, author, &text).await?;
    if let Some(poll) = &input.poll {
        una_social::create_poll(&mut tx, &state, id, poll, "poll").await?;
    }
    index(&mut tx, &state, id, author, &text).await?;
    una_content::announce(&mut tx, &state, id, &new).await?;
    tx.commit().await?;

    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let post = load_post(&state, &ctx, id, true).await?;
    Ok((StatusCode::CREATED, Json(post)))
}

async fn save_revision(
    conn: &mut PgConnection,
    id: Id,
    revision: i32,
    editor: Id,
    text: &Validated,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO post_revisions (post_id, revision, editor_id, title, summary, body_html) VALUES ($1, $2, $3, $4, $5, $6)",
        id.get(),
        revision,
        editor.get(),
        text.title,
        text.summary,
        text.body.html,
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn index(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    author: Id,
    text: &Validated,
) -> Result<()> {
    una_social::index_text(conn, state, id, author, &document(text)).await
}

/// The text a post is searched, tagged and checked by.
fn document(text: &Validated) -> String {
    format!("{}\n{}\n{}", text.title, text.summary, text.body.text)
}

/// A post the viewer may see, with its body.
#[utoipa::path(
    get, path = "/posts/{id}", tag = "posts", operation_id = "getPost", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = Post), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_post(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Post>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    Ok(Json(load_post(&state, &ctx, id, true).await?))
}

/// Fields to change; omitted ones stay. Changing the title, summary or
/// body saves a new revision.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PostChanges {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub body_html: Option<String>,
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to,
    /// in place of those picked before. Omitted: the picks stay.
    pub selected_profiles: Option<Vec<Id>>,
    /// With the audience `selected`: roles whose holders see it, in place
    /// of those picked before. Omitted: the picks stay.
    pub selected_roles: Option<Vec<String>>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<Id>)]
    pub category_id: Option<Option<Id>>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<Id>)]
    pub cover_media_id: Option<Option<Id>>,
    pub media_ids: Option<Vec<Id>>,
    pub comments_enabled: Option<bool>,
    pub status: Option<Status>,
    /// When the post is published, in the future: with the `status`
    /// `scheduled`, or alone to move a post that is scheduled already.
    /// Otherwise it changes nothing.
    pub publish_at: Option<DateTime<Utc>>,
}

/// Edits a post: its author, or staff with `posts.edit_any`.
#[utoipa::path(
    patch, path = "/posts/{id}", tag = "posts", operation_id = "updatePost",
    params(("id" = Id, Path)), request_body = PostChanges,
    responses(
        (status = 200, body = Post),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`already_published`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_post(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<PostChanges>,
) -> ApiResult<Json<Post>> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_edit(&state, &viewer, &ctx, &SPEC, &item).await?;
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("post"))?;
    let edit = PostEdit::check(&state, &item, &current, &changes).await?;
    let mut tx = state.db().rw().begin().await?;
    check_category(&mut tx, edit.moved.flatten()).await?;
    let now = una_content::hold(&mut tx, id).await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        kind::StaffChange::Edit,
    )
    .await?;
    let editing = Editing {
        read: &item,
        now: &now,
        current: &current,
        changes: &changes,
        edit: &edit,
    };
    save_edit(&mut tx, &state, &viewer, ip, editing).await?;
    tx.commit().await?;
    Ok(Json(load_post(&state, &ctx, id, true).await?))
}

/// The summary the post's author wrote. `None` for one that is only the
/// start of its text: an edit makes that anew from the text it saves.
fn own_summary(current: &view::Row) -> Option<&str> {
    let made = is_excerpt(&current.body_html, &current.summary, SUMMARY_LENGTH);
    (!made).then_some(&*current.summary)
}

/// A post's fields after an edit, checked.
struct PostEdit {
    text_changed: bool,
    text: Validated,
    shared: Option<kind::Shared>,
    /// The category it is moved to. `None` when the edit keeps the one it
    /// read: the post may have been moved since, and that stays.
    moved: Option<Option<Id>>,
    cover: Option<Id>,
    /// The state asked for, or the one the post had when the edit read it.
    state: ContentState,
    /// When it is published once it is in that state; `None` when the edit
    /// says nothing of it.
    publish_at: Option<Option<DateTime<Utc>>>,
}

impl PostEdit {
    async fn check(
        state: &AppState,
        item: &una_content::ContentMeta,
        current: &view::Row,
        changes: &PostChanges,
    ) -> una_core::Result<Self> {
        let text_changed =
            changes.title.is_some() || changes.summary.is_some() || changes.body_html.is_some();
        let text = validate_text(
            changes.title.as_deref().unwrap_or(&current.title),
            changes.summary.as_deref().or_else(|| own_summary(current)),
            changes.body_html.as_deref().unwrap_or(&current.body_html),
        )
        .map_err(Error::Invalid)?;
        let shared = kind::resolve_change(
            state,
            &SPEC,
            item,
            changes.audience,
            changes.selected_profiles.as_deref(),
            changes.selected_roles.as_deref(),
        )
        .await?;
        let moved = changes.category_id.filter(|c| *c != current.category_id);
        let new_state = changes.status.map(ContentState::from).unwrap_or(item.state);
        if item.published_at.is_some()
            && matches!(new_state, ContentState::Draft | ContentState::Scheduled)
        {
            return Err(Error::conflict("already_published"));
        }
        let now = state.clock().now();
        let publish_at = match (changes.status, changes.publish_at) {
            (Some(status), at) => Some(check_schedule(status, at.or(current.publish_at), now)?),
            // A new time alone moves a scheduled post.
            (None, Some(at)) if item.state == ContentState::Scheduled => {
                Some(check_schedule(Status::Scheduled, Some(at), now)?)
            }
            _ => None,
        };
        Ok(Self {
            text_changed,
            text,
            shared,
            moved,
            cover: changes.cover_media_id.unwrap_or(current.cover_media_id),
            state: new_state,
            publish_at,
        })
    }
}

/// An edit about to be saved: the item as the checks read it and as it is
/// held now, what was asked, and what checking made of it.
struct Editing<'a> {
    read: &'a una_content::ContentMeta,
    now: &'a una_content::ContentMeta,
    current: &'a view::Row,
    changes: &'a PostChanges,
    edit: &'a PostEdit,
}

/// Writes a checked edit: attachments, the post's and its item's rows, a
/// revision and the spam check when its text changed, and the event.
async fn save_edit(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: ClientIp,
    editing: Editing<'_>,
) -> una_core::Result<()> {
    let Editing {
        read,
        now,
        current,
        changes,
        edit,
    } = editing;
    let id = now.id;
    let editor = viewer.require_profile()?;
    let settings = state.settings().get::<PostsSettings>();
    una_media::change_attachments(
        &mut *tx,
        viewer.account_id,
        id,
        edit.cover,
        current.cover_media_id,
        changes.media_ids.as_deref(),
        settings.max_attachments,
    )
    .await?;
    let revision = current.revision + i32::from(edit.text_changed);
    let text = &edit.text;
    sqlx::query!(
        "UPDATE posts SET title = $2, summary = $3, body_html = $4, body_text = $5, cover_media_id = $6,
                          category_id = CASE WHEN $10 THEN $7 ELSE category_id END,
                          reading_minutes = $8, revision = $9
         WHERE id = $1",
        id.get(),
        text.title,
        text.summary,
        text.body.html,
        text.body.text,
        edit.cover.map(Id::get),
        edit.moved.flatten().map(Id::get),
        text.body.reading_minutes(),
        revision,
        edit.moved.is_some(),
    )
    .execute(&mut *tx)
    .await?;
    kind::save_shared(
        &mut *tx,
        state,
        id,
        edit.shared.as_ref(),
        changes.comments_enabled,
    )
    .await?;
    let asked = changes.status.map(ContentState::from);
    let saved = kind::save_state(&mut *tx, read, now, asked).await?;
    // The time belongs to the state the edit asked for.
    if let Some(publish_at) = edit.publish_at.filter(|_| saved == edit.state) {
        sqlx::query!(
            "UPDATE content SET publish_at = $2 WHERE id = $1",
            id.get(),
            publish_at,
        )
        .execute(&mut *tx)
        .await?;
    }
    let mut held = false;
    if edit.text_changed {
        held = kind::check_edit(&mut *tx, state, viewer, ip.0, &SPEC, id, &document(text)).await?;
        save_revision(&mut *tx, id, revision, editor, text).await?;
        index(&mut *tx, state, id, now.author_id, text).await?;
    }
    if now.first_published_by(saved, held) {
        publish(&mut *tx, state.ids(), &ItemPublished::of(now)).await?;
    } else {
        publish(&mut *tx, state.ids(), &PostUpdated { post_id: id }).await?;
    }
    Ok(())
}

/// Deletes a post: its author, a moderator of the group it's in, or
/// staff with `posts.delete_any`.
#[utoipa::path(delete, path = "/posts/{id}", tag = "posts", operation_id = "deletePost", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_post(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_delete(&state, &viewer, &ctx, &SPEC, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        kind::StaffChange::Delete,
    )
    .await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    publish(&mut tx, state.ids(), &PostDeleted { post_id: id }).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Revision {
    pub revision: i32,
    pub editor_id: Option<Id>,
    pub title: String,
    pub summary: String,
    pub body_html: String,
    pub created_at: DateTime<Utc>,
}

/// Every saved version of a post, newest first. Its author and staff only.
#[utoipa::path(get, path = "/posts/{id}/revisions", tag = "posts", operation_id = "listPostRevisions", params(("id" = Id, Path)), responses((status = 200, body = Vec<Revision>)))]
async fn revisions(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Vec<Revision>>> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    if !(ctx.owns(item.author_id) || kind::edits_any(&state, &viewer, &SPEC)) {
        return Err(Error::not_found("post").into());
    }
    let revisions = sqlx::query_as!(
        Revision,
        r#"SELECT revision, editor_id AS "editor_id: Id", title, summary, body_html, created_at
           FROM post_revisions WHERE post_id = $1 ORDER BY revision DESC LIMIT 200"#,
        id.get(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(revisions))
}

/// A category as the list of them gives it, with how much is in it.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ListedPostCategory)]
pub struct ListedCategory {
    #[serde(flatten)]
    category: Category,
    #[serde(flatten)]
    counted: Counted,
}

const TABLES: categories::Tables = categories::Tables {
    kind: KIND,
    categories: "post_categories",
    items: "posts",
    latest: "i.id DESC",
};

/// Post categories, in display order, with how many posts the viewer would
/// find in each.
#[utoipa::path(get, path = "/posts/categories", tag = "posts", operation_id = "listPostCategories", security((), ("session" = []), ("bearer" = [])), responses((status = 200, body = Vec<ListedCategory>)))]
async fn list_categories(
    State(state): State<AppState>,
    viewer: MaybeViewer,
) -> ApiResult<Json<Vec<ListedCategory>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let all = sqlx::query_as!(Category, r#"SELECT id AS "id: Id", slug::text AS "slug!", name FROM post_categories ORDER BY position, name"#)
        .fetch_all(state.db().ro())
        .await?;
    let counts = categories::counts(&state, &ctx, TABLES).await?;
    let listed = |category: Category| ListedCategory {
        counted: counts.get(&category.id).copied().unwrap_or_default(),
        category,
    };
    Ok(Json(all.into_iter().map(listed).collect()))
}

/// A category as whoever may change it sees it.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = AdminPostCategory)]
pub struct AdminCategory {
    pub id: Id,
    pub slug: String,
    pub name: String,
    /// Lower ones come first, those with the same one by name.
    pub position: i32,
}

/// Every category, in display order, for whoever may change them.
#[utoipa::path(get, path = "/admin/posts/categories", tag = "posts", operation_id = "listAdminPostCategories", extensions(("x-una-permission" = json!(["studio.content", "posts.manage_categories"]))), responses((status = 200, body = Vec<AdminCategory>), (status = 403, description = "`permission_denied` or `two_factor_required`.", body = Problem, content_type = "application/problem+json")))]
async fn list_admin_categories(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<AdminCategory>>> {
    una_admin::require_admin_any(&state, &viewer, &MANAGERS).await?;
    let all = sqlx::query_as!(
        AdminCategory,
        r#"SELECT id AS "id: Id", slug::text AS "slug!", name, position
           FROM post_categories ORDER BY position, name"#
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(all))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = PostCategoryInput)]
pub struct CategoryInput {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub position: i32,
}

impl Validate for CategoryInput {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            !(1..=48).contains(&self.slug.len())
                || !self
                    .slug
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "slug",
            "invalid_slug",
            "Use 1 to 48 lowercase letters, digits or dashes.",
        );
        checks.fail_if(
            !(1..=80).contains(&self.name.trim().chars().count()),
            "name",
            "invalid_length",
            "Use 1 to 80 characters.",
        );
        checks.finish(self)
    }
}

#[utoipa::path(post, path = "/admin/posts/categories", tag = "posts", operation_id = "createPostCategory", extensions(("x-una-permission" = json!(["studio.content", "posts.manage_categories"]))), request_body = CategoryInput, responses((status = 201, body = Category), (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json")))]
async fn create_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<CategoryInput>,
) -> ApiResult<(StatusCode, Json<Category>)> {
    let account = manages_categories(&state, &viewer).await?;
    let mut tx = state.db().rw().begin().await?;
    let category = sqlx::query_as!(
        Category,
        r#"INSERT INTO post_categories (id, slug, name, position) VALUES ($1, $2::text, $3, $4)
           RETURNING id AS "id: Id", slug::text AS "slug!", name"#,
        state.new_id()?.get(),
        input.slug,
        input.name.trim(),
        input.position,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?;
    audit_category(&mut tx, &state, account, ip, "created", category.id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(category)))
}

#[utoipa::path(put, path = "/admin/posts/categories/{id}", tag = "posts", operation_id = "updatePostCategory", extensions(("x-una-permission" = json!(["studio.content", "posts.manage_categories"]))), params(("id" = Id, Path)), request_body = CategoryInput, responses((status = 200, body = Category), (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json")))]
async fn update_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(input): Valid<CategoryInput>,
) -> ApiResult<Json<Category>> {
    let account = manages_categories(&state, &viewer).await?;
    let mut tx = state.db().rw().begin().await?;
    let category = sqlx::query_as!(
        Category,
        r#"UPDATE post_categories SET slug = $2::text, name = $3, position = $4 WHERE id = $1
           RETURNING id AS "id: Id", slug::text AS "slug!", name"#,
        id.get(),
        input.slug,
        input.name.trim(),
        input.position,
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?
    .ok_or(Error::not_found("category"))?;
    audit_category(&mut tx, &state, account, ip, "updated", id).await?;
    tx.commit().await?;
    Ok(Json(category))
}

/// Deletes a category; its posts become uncategorized.
#[utoipa::path(delete, path = "/admin/posts/categories/{id}", tag = "posts", operation_id = "deletePostCategory", extensions(("x-una-permission" = json!(["studio.content", "posts.manage_categories"]))), params(("id" = Id, Path)), responses((status = 204), (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json")))]
async fn delete_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let account = manages_categories(&state, &viewer).await?;
    let mut tx = state.db().rw().begin().await?;
    let deleted = sqlx::query!("DELETE FROM post_categories WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() > 0 {
        audit_category(&mut tx, &state, account, ip, "deleted", id).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Who sees the categories' order and changes them: Studio's content part, or
/// the member permission a site may give any role.
const MANAGERS: [&str; 2] = [
    una_admin::permissions::CONTENT,
    permissions::MANAGE_CATEGORIES,
];

/// The viewer's account, if it may change the categories.
async fn manages_categories(state: &AppState, viewer: &Viewer) -> una_core::Result<Id> {
    Ok(
        una_admin::require_admin_change_any(state, viewer, &MANAGERS)
            .await?
            .account,
    )
}

/// Records a change to the categories in the audit log.
async fn audit_category(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    ip: ClientIp,
    what: &str,
    id: Id,
) -> Result<()> {
    una_admin::audit_in(
        conn,
        state,
        account,
        ip,
        &format!("posts.category_{what}"),
        &id.to_string(),
        serde_json::json!({}),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let errors = validate_text("Title", None, body).err().unwrap_or_default();
        errors.into_iter().map(|e| e.code).collect()
    }

    /// The limit is the column's, so what is kept is held to it too: escapes
    /// and links' `rel` are written by the sanitizer.
    #[test]
    fn a_body_its_column_cannot_hold_is_too_long() {
        for body in [
            "a".repeat(MAX_BODY + 1),
            "&".repeat(MAX_BODY / 5 + 1),
            "<a href=/x>a</a>".repeat(MAX_BODY / 50),
            // Not read at all, so not found empty either.
            "<p></p>".repeat(MAX_BODY / 7 + 1),
        ] {
            assert_eq!(codes(&body), ["too_long"]);
        }
        assert!(codes(&"a".repeat(MAX_BODY)).is_empty());
        assert_eq!(codes("<p></p>"), ["empty"]);
    }
}
