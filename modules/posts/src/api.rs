use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, sanitize};
use una_content::{Audience, ContentState, Contexts, Moderation, NewContent, ViewerCtx};
use una_core::{Error, FieldError, Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{PostDeleted, PostPublished, PostUpdated};
use crate::view::{self, Category, Post};
use crate::{KIND, PostsSettings, permissions};

const SUMMARY_LENGTH: usize = 280;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_post))
        .routes(routes!(get_post, update_post, delete_post))
        .routes(routes!(moderate_post))
        .routes(routes!(revisions))
        .routes(routes!(categories))
        .routes(routes!(create_category))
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
    /// With `context_id`, the group's visibility may narrow this to its
    /// members.
    #[serde(default = "public")]
    #[schema(default = "public")]
    pub audience: Audience,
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

fn public() -> Audience {
    Audience::Public
}

fn yes() -> bool {
    true
}

fn published() -> Status {
    Status::Published
}

struct Validated {
    title: String,
    summary: String,
    body: RichText,
}

fn validate_text(title: &str, summary: Option<&str>, body_html: &str) -> Result<Validated> {
    let mut errors = Vec::new();
    let title = title.trim().to_owned();
    if !(1..=200).contains(&title.chars().count()) {
        errors.push(FieldError::new(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    if body_html.chars().count() > 200_000 {
        errors.push(FieldError::new(
            "body_html",
            "too_long",
            "The body is too long.",
        ));
    }
    let body = sanitize(body_html);
    if body.text.is_empty() {
        errors.push(FieldError::new(
            "body_html",
            "empty",
            "Write something first.",
        ));
    }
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
        Err(Error::Invalid(errors))
    }
}

/// The audience the post gets: in a group, what the group allows.
async fn resolve_audience(
    state: &AppState,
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
            "Members-only posts need a group.",
        )),
        None => Ok(requested),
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
            "invalid_schedule",
            "Choose a time in the future.",
        )),
        _ => Ok(None),
    }
}

async fn check_category(state: &AppState, category: Option<Id>) -> Result<()> {
    if let Some(id) = category {
        let exists = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM post_categories WHERE id = $1) AS "e!""#,
            id.get()
        )
        .fetch_one(state.db().ro())
        .await?;
        if !exists {
            return Err(Error::invalid(
                "category_id",
                "unknown_category",
                "That category doesn't exist.",
            ));
        }
    }
    Ok(())
}

/// Cover first, then the rest, without repeats.
fn attachments(cover: Option<Id>, media: &[Id]) -> Vec<Id> {
    let mut all: Vec<Id> = cover.into_iter().collect();
    for id in media {
        if !all.contains(id) {
            all.push(*id);
        }
    }
    all
}

pub(crate) async fn load_post(
    state: &AppState,
    ctx: &ViewerCtx,
    viewer: &MaybeViewer,
    id: Id,
    with_body: bool,
) -> Result<Post> {
    let item = una_content::visible(state.db(), ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("post"));
    }
    let edit_any = viewer
        .0
        .as_ref()
        .is_some_and(|v| state.ext::<Acl>().allows(&v.roles, permissions::EDIT_ANY));
    let rows = view::rows(state, &[id]).await?;
    view::hydrate(state, ctx, rows, with_body, edit_any)
        .await?
        .pop()
        .ok_or(Error::not_found("post"))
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
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewPost>,
) -> ApiResult<(StatusCode, Json<Post>)> {
    let author = viewer.require_profile()?;
    let settings = state.settings().get::<PostsSettings>();
    let text = validate_text(&input.title, input.summary.as_deref(), &input.body_html)?;
    let audience = resolve_audience(&state, author, input.context_id, input.audience).await?;
    let publish_at = check_schedule(input.status, input.publish_at, state.clock().now())?;
    if input.status == Status::Hidden {
        return Err(
            Error::invalid("status", "invalid_status", "New posts can't start hidden.").into(),
        );
    }
    if input.anonymous && !settings.allow_anonymous {
        return Err(Error::forbidden("anonymous_disabled").into());
    }
    let media = attachments(input.cover_media_id, &input.media_ids);
    if media.len() > settings.max_attachments as usize {
        return Err(Error::invalid(
            "media_ids",
            "too_many",
            format!("Attach at most {}.", settings.max_attachments),
        )
        .into());
    }
    check_category(&state, input.category_id).await?;
    if let Some(poll) = &input.poll {
        una_social::check_poll(poll, "poll")?;
    }
    let acl = state.ext::<Acl>();
    acl.consume(
        state.db(),
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    let id = state.new_id();
    let state_now: ContentState = input.status.into();
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let checked = una_social::Checked {
        viewer: &viewer,
        text: &document(&text),
        content_id: id,
        edit: false,
        ip: ip.0,
        kind: "blog-post",
    };
    let spam = una_social::check_content(&mut tx, &state, checked).await?;
    let moderation = if spam == Moderation::Pending
        || (settings.moderate_new_posts && !acl.allows(&viewer.roles, permissions::MODERATE))
    {
        Moderation::Pending
    } else {
        Moderation::Approved
    };
    una_content::insert(
        &mut tx,
        id,
        &NewContent {
            kind: KIND,
            author_id: author,
            anonymous: input.anonymous,
            context_id: input.context_id,
            audience,
            state: state_now,
            moderation,
            publish_at,
            comments_enabled: input.comments_enabled,
        },
    )
    .await?;
    una_media::attach(&mut tx, viewer.account_id, id, &media).await?;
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
    .await
    .map_err(Error::from)?;
    save_revision(&mut tx, id, 1, author, &text).await?;
    if let Some(poll) = &input.poll {
        una_social::create_poll(&mut tx, &state, id, poll, "poll").await?;
    }
    index(&mut tx, &state, id, author, &text).await?;
    if state_now == ContentState::Published && moderation == Moderation::Approved {
        publish(
            &mut tx,
            state.ids(),
            &PostPublished {
                post_id: id,
                author_id: author,
                anonymous: input.anonymous,
                context_id: input.context_id,
            },
        )
        .await?;
    }
    tx.commit().await.map_err(Error::from)?;

    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let post = load_post(&state, &ctx, &MaybeViewer(Some(viewer)), id, true).await?;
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
    get, path = "/posts/{id}", tag = "posts", operation_id = "getPost", params(("id" = Id, Path)),
    responses((status = 200, body = Post), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_post(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Post>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    Ok(Json(load_post(&state, &ctx, &viewer, id, true).await?))
}

/// Fields to change; omitted ones stay. Changing the title, summary or
/// body saves a new revision.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PostChanges {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub body_html: Option<String>,
    pub audience: Option<Audience>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<Id>)]
    pub category_id: Option<Option<Id>>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<Id>)]
    pub cover_media_id: Option<Option<Id>>,
    pub media_ids: Option<Vec<Id>>,
    pub comments_enabled: Option<bool>,
    pub status: Option<Status>,
    pub publish_at: Option<DateTime<Utc>>,
}

mod nullable {
    use serde::{Deserialize, Deserializer};

    pub(super) fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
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
    let editor = viewer.require_profile()?;
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    let item = una_content::visible(state.db(), &ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("post").into());
    }
    if !ctx.owns(item.author_id) {
        state
            .ext::<Acl>()
            .check(&viewer.roles, permissions::EDIT_ANY)?;
    }
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("post"))?;
    let settings = state.settings().get::<PostsSettings>();

    let text_changed =
        changes.title.is_some() || changes.summary.is_some() || changes.body_html.is_some();
    let text = validate_text(
        changes.title.as_deref().unwrap_or(&current.title),
        changes
            .summary
            .as_deref()
            .or(if changes.body_html.is_some() {
                None
            } else {
                Some(&current.summary)
            }),
        changes.body_html.as_deref().unwrap_or(&current.body_html),
    )?;
    let audience = match changes.audience {
        Some(requested) => {
            resolve_audience(&state, item.author_id, item.context_id, requested).await?
        }
        None => current.audience,
    };
    let category = changes.category_id.unwrap_or(current.category_id);
    check_category(&state, category).await?;
    let cover = changes.cover_media_id.unwrap_or(current.cover_media_id);

    let new_state = changes.status.map(ContentState::from).unwrap_or(item.state);
    let was_published = item.published_at.is_some();
    if was_published && matches!(new_state, ContentState::Draft | ContentState::Scheduled) {
        return Err(Error::conflict("already_published").into());
    }
    let publish_at = match changes.status {
        Some(status) => check_schedule(
            status,
            changes.publish_at.or(current.publish_at),
            state.clock().now(),
        )?,
        None => current.publish_at,
    };

    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    if let Some(media) = &changes.media_ids {
        let all = attachments(cover, media);
        if all.len() > settings.max_attachments as usize {
            return Err(Error::invalid(
                "media_ids",
                "too_many",
                format!("Attach at most {}.", settings.max_attachments),
            )
            .into());
        }
        una_media::replace_attachments(&mut tx, viewer.account_id, id, &all).await?;
    } else if cover != current.cover_media_id
        && let Some(cover) = cover
    {
        let mut keep: Vec<Id> = sqlx::query_scalar!(
            r#"SELECT id AS "id: Id" FROM media WHERE content_id = $1 ORDER BY position"#,
            id.get()
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(Error::from)?;
        if !keep.contains(&cover) {
            keep.insert(0, cover);
        }
        una_media::replace_attachments(&mut tx, viewer.account_id, id, &keep).await?;
    }
    let revision = if text_changed {
        current.revision + 1
    } else {
        current.revision
    };
    sqlx::query!(
        "UPDATE posts SET title = $2, summary = $3, body_html = $4, body_text = $5, cover_media_id = $6,
                          category_id = $7, reading_minutes = $8, revision = $9
         WHERE id = $1",
        id.get(),
        text.title,
        text.summary,
        text.body.html,
        text.body.text,
        cover.map(Id::get),
        category.map(Id::get),
        text.body.reading_minutes(),
        revision,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    sqlx::query!(
        "UPDATE content SET audience = $2, comments_enabled = $3, publish_at = $4, updated_at = now() WHERE id = $1",
        id.get(),
        audience as Audience,
        changes.comments_enabled.unwrap_or(current.comments_enabled),
        publish_at,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if new_state != item.state {
        una_content::set_state(&mut tx, id, new_state).await?;
    }
    let mut held = false;
    if text_changed {
        held = una_social::check_edit(
            &mut tx,
            &state,
            una_social::Checked {
                viewer: &viewer,
                text: &document(&text),
                content_id: id,
                edit: true,
                ip: ip.0,
                kind: "blog-post",
            },
        )
        .await?;
        save_revision(&mut tx, id, revision, editor, &text).await?;
        index(&mut tx, &state, id, item.author_id, &text).await?;
    }
    if !was_published
        && new_state == ContentState::Published
        && item.moderation == Moderation::Approved
        && !held
    {
        let event = PostPublished {
            post_id: id,
            author_id: item.author_id,
            anonymous: item.anonymous,
            context_id: item.context_id,
        };
        publish(&mut tx, state.ids(), &event).await?;
    } else {
        publish(&mut tx, state.ids(), &PostUpdated { post_id: id }).await?;
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(load_post(&state, &ctx, &maybe, id, true).await?))
}

/// Deletes a post: its author, a moderator of the group it's in, or
/// staff with `posts.delete_any`.
#[utoipa::path(delete, path = "/posts/{id}", tag = "posts", operation_id = "deletePost", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_post(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = una_content::visible(state.db(), &ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("post").into());
    }
    let group_moderator = match (item.context_id, viewer.profile_id) {
        (Some(context), Some(profile)) => {
            state
                .ext::<Contexts>()
                .moderates(&state, profile, context)
                .await?
        }
        _ => false,
    };
    if !ctx.owns(item.author_id) && !group_moderator {
        state
            .ext::<Acl>()
            .check(&viewer.roles, permissions::DELETE_ANY)?;
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    publish(&mut tx, state.ids(), &PostDeleted { post_id: id }).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Approve,
    Reject,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ModerationRequest {
    pub decision: Decision,
}

/// Approves or rejects a post awaiting review.
#[utoipa::path(
    post, path = "/posts/{id}/moderation", tag = "posts", operation_id = "moderatePost",
    params(("id" = Id, Path)), request_body = ModerationRequest,
    responses((status = 200, body = Post), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn moderate_post(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<ModerationRequest>,
) -> ApiResult<Json<Post>> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::MODERATE)?;
    let maybe = MaybeViewer(Some(viewer));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    let item = una_content::visible(state.db(), &ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("post").into());
    }
    let decision = match request.decision {
        Decision::Approve => Moderation::Approved,
        Decision::Reject => Moderation::Rejected,
    };
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    sqlx::query!(
        "UPDATE content SET moderation = $2, updated_at = now() WHERE id = $1",
        id.get(),
        decision as Moderation
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if decision == Moderation::Approved
        && item.moderation != Moderation::Approved
        && item.state == ContentState::Published
    {
        let event = PostPublished {
            post_id: id,
            author_id: item.author_id,
            anonymous: item.anonymous,
            context_id: item.context_id,
        };
        publish(&mut tx, state.ids(), &event).await?;
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(load_post(&state, &ctx, &maybe, id, true).await?))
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
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = una_content::visible(state.db(), &ctx, id).await?;
    if item.kind != KIND
        || !(ctx.owns(item.author_id)
            || state
                .ext::<Acl>()
                .allows(&viewer.roles, permissions::EDIT_ANY))
    {
        return Err(Error::not_found("post").into());
    }
    let revisions = sqlx::query_as!(
        Revision,
        r#"SELECT revision, editor_id AS "editor_id: Id", title, summary, body_html, created_at
           FROM post_revisions WHERE post_id = $1 ORDER BY revision DESC LIMIT 200"#,
        id.get(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(revisions))
}

/// Post categories, in display order.
#[utoipa::path(get, path = "/posts/categories", tag = "posts", operation_id = "listPostCategories", responses((status = 200, body = Vec<Category>)))]
async fn categories(State(state): State<AppState>) -> ApiResult<Json<Vec<Category>>> {
    Ok(Json(
        sqlx::query_as!(Category, r#"SELECT id AS "id: Id", slug::text AS "slug!", name FROM post_categories ORDER BY position, name"#)
            .fetch_all(state.db().ro())
            .await
            .map_err(Error::from)?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = PostCategoryInput)]
pub struct CategoryInput {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub position: i32,
}

fn validate_category(input: &CategoryInput) -> Result<()> {
    let mut errors = Vec::new();
    if !(1..=48).contains(&input.slug.len())
        || !input
            .slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        errors.push(FieldError::new(
            "slug",
            "invalid_slug",
            "Use 1 to 48 lowercase letters, digits or dashes.",
        ));
    }
    if !(1..=80).contains(&input.name.trim().chars().count()) {
        errors.push(FieldError::new(
            "name",
            "invalid_length",
            "Use 1 to 80 characters.",
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Invalid(errors))
    }
}

fn slug_conflict(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::Database(db) if db.is_unique_violation() => Error::conflict("slug_taken"),
        _ => e.into(),
    }
}

#[utoipa::path(post, path = "/admin/posts/categories", tag = "posts", operation_id = "createPostCategory", request_body = CategoryInput, responses((status = 201, body = Category), (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json")))]
async fn create_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<CategoryInput>,
) -> ApiResult<(StatusCode, Json<Category>)> {
    let account =
        una_admin::require_change(&state, &viewer, permissions::MANAGE_CATEGORIES).await?;
    validate_category(&input)?;
    let category = sqlx::query_as!(
        Category,
        r#"INSERT INTO post_categories (id, slug, name, position) VALUES ($1, $2::text, $3, $4)
           RETURNING id AS "id: Id", slug::text AS "slug!", name"#,
        state.new_id().get(),
        input.slug,
        input.name.trim(),
        input.position,
    )
    .fetch_one(state.db().rw())
    .await
    .map_err(slug_conflict)?;
    audit_category(&state, account, ip, "created", category.id).await?;
    Ok((StatusCode::CREATED, Json(category)))
}

#[utoipa::path(put, path = "/admin/posts/categories/{id}", tag = "posts", operation_id = "updatePostCategory", params(("id" = Id, Path)), request_body = CategoryInput, responses((status = 200, body = Category), (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json")))]
async fn update_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(input): Json<CategoryInput>,
) -> ApiResult<Json<Category>> {
    let account =
        una_admin::require_change(&state, &viewer, permissions::MANAGE_CATEGORIES).await?;
    validate_category(&input)?;
    let category = sqlx::query_as!(
        Category,
        r#"UPDATE post_categories SET slug = $2::text, name = $3, position = $4 WHERE id = $1
           RETURNING id AS "id: Id", slug::text AS "slug!", name"#,
        id.get(),
        input.slug,
        input.name.trim(),
        input.position,
    )
    .fetch_optional(state.db().rw())
    .await
    .map_err(slug_conflict)?
    .ok_or(Error::not_found("category"))?;
    audit_category(&state, account, ip, "updated", id).await?;
    Ok(Json(category))
}

/// Deletes a category; its posts become uncategorized.
#[utoipa::path(delete, path = "/admin/posts/categories/{id}", tag = "posts", operation_id = "deletePostCategory", params(("id" = Id, Path)), responses((status = 204), (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json")))]
async fn delete_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let account =
        una_admin::require_change(&state, &viewer, permissions::MANAGE_CATEGORIES).await?;
    let deleted = sqlx::query!("DELETE FROM post_categories WHERE id = $1", id.get())
        .execute(state.db().rw())
        .await
        .map_err(Error::from)?;
    if deleted.rows_affected() > 0 {
        audit_category(&state, account, ip, "deleted", id).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Records a change to the categories in the audit log.
async fn audit_category(
    state: &AppState,
    account: Id,
    ip: ClientIp,
    what: &str,
    id: Id,
) -> Result<()> {
    una_admin::audit(
        state,
        account,
        ip,
        &format!("posts.category_{what}"),
        &id.to_string(),
        serde_json::json!({}),
    )
    .await
}
