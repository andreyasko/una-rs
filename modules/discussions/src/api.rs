use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, sanitize};
use una_content::{Audience, ContentMeta, ContentState, Contexts, NewContent, ViewerCtx};
use una_core::{Error, FieldError, Id, Result};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{DiscussionDeleted, DiscussionStarted, DiscussionUpdated};
use crate::view::{self, Discussion, ViewerState};
use crate::{DiscussionsSettings, KIND, categories, mark_read, permissions, subscribe};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_discussion))
        .routes(routes!(
            get_discussion,
            update_discussion,
            delete_discussion
        ))
        .routes(routes!(lock, unlock))
        .routes(routes!(pin, unpin))
        .routes(routes!(resolve, unresolve))
        .routes(routes!(subscribe_to, unsubscribe))
        .routes(routes!(read))
        .routes(routes!(participants))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewDiscussion {
    pub title: String,
    /// Rich text; sanitized to an allowlist of formatting tags.
    pub body_html: String,
    pub category_id: Option<Id>,
    /// A group to start it in; the author must be allowed to post there.
    pub context_id: Option<Id>,
    /// With `context_id`, the group's visibility may narrow this to its
    /// members.
    #[serde(default = "public")]
    #[schema(default = "public")]
    pub audience: Audience,
    /// A question that can be marked resolved.
    #[serde(default)]
    pub resolvable: bool,
    /// A poll to put on the discussion.
    pub poll: Option<una_social::NewPoll>,
}

fn public() -> Audience {
    Audience::Public
}

struct Text {
    title: String,
    body: RichText,
}

fn validate_text(title: &str, body_html: &str) -> Result<Text> {
    let mut errors = Vec::new();
    let title = title.trim().to_owned();
    if !(1..=200).contains(&title.chars().count()) {
        errors.push(FieldError::new(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    if body_html.chars().count() > 100_000 {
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
    if errors.is_empty() {
        Ok(Text { title, body })
    } else {
        Err(Error::Invalid(errors))
    }
}

/// The audience the discussion gets: in a group, what the group allows.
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
            "Members-only discussions need a group.",
        )),
        None => Ok(requested),
    }
}

async fn index(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    author: Id,
    text: &Text,
) -> Result<()> {
    una_social::index_text(conn, state, id, author, &document(text)).await
}

/// The text a discussion is searched, tagged and checked by.
fn document(text: &Text) -> String {
    format!("{}\n{}", text.title, text.body.text)
}

async fn ctx_of(state: &AppState, viewer: &Viewer) -> Result<(MaybeViewer, ViewerCtx)> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(state, &maybe).await?;
    Ok((maybe, ctx))
}

/// A discussion the viewer may see.
async fn visible(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<ContentMeta> {
    let item = una_content::visible(state.db(), ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("discussion"));
    }
    Ok(item)
}

/// Staff with `discussions.moderate`, or a moderator of the group it's in.
pub(crate) async fn moderates(
    state: &AppState,
    viewer: &Viewer,
    item: &ContentMeta,
) -> Result<bool> {
    if state
        .ext::<Acl>()
        .allows(&viewer.roles, permissions::MODERATE)
    {
        return Ok(true);
    }
    match (item.context_id, viewer.profile_id) {
        (Some(context), Some(profile)) => {
            state
                .ext::<Contexts>()
                .moderates(state, profile, context)
                .await
        }
        _ => Ok(false),
    }
}

async fn require_moderator(state: &AppState, viewer: &Viewer, item: &ContentMeta) -> Result<()> {
    if moderates(state, viewer, item).await? {
        Ok(())
    } else {
        Err(Error::forbidden("permission_denied"))
    }
}

pub(crate) async fn load(
    state: &AppState,
    ctx: &ViewerCtx,
    viewer: &MaybeViewer,
    id: Id,
    with_body: bool,
) -> Result<Discussion> {
    let rows = view::rows(state, &[id]).await?;
    view::hydrate(state, ctx, viewer, rows, with_body)
        .await?
        .pop()
        .ok_or(Error::not_found("discussion"))
}

/// Starts a discussion. The author is subscribed to it unless the site
/// turned that off.
#[utoipa::path(
    post, path = "/discussions", tag = "discussions", operation_id = "createDiscussion",
    request_body = NewDiscussion,
    responses(
        (status = 201, body = Discussion),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_discussion(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewDiscussion>,
) -> ApiResult<(StatusCode, Json<Discussion>)> {
    let author = viewer.require_profile()?;
    let text = validate_text(&input.title, &input.body_html)?;
    let audience = resolve_audience(&state, author, input.context_id, input.audience).await?;
    let (maybe, ctx) = ctx_of(&state, &viewer).await?;
    if let Some(poll) = &input.poll {
        una_social::check_poll(poll, "poll")?;
    }
    state
        .ext::<Acl>()
        .consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::CREATE,
        )
        .await?;

    let id = state.new_id();
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let limit = categories::check_target(&mut tx, &ctx, input.category_id).await?;
    let checked = una_social::Checked {
        viewer: &viewer,
        text: &document(&text),
        content_id: id,
        edit: false,
        ip: ip.0,
        kind: "forum-post",
    };
    let moderation = una_social::check_content(&mut tx, &state, checked).await?;
    una_content::insert(
        &mut tx,
        id,
        &NewContent {
            kind: KIND,
            author_id: author,
            anonymous: false,
            context_id: input.context_id,
            audience,
            state: ContentState::Published,
            moderation,
            publish_at: None,
            comments_enabled: true,
        },
    )
    .await?;
    if limit.is_some() {
        una_content::set_allowed_roles(&mut tx, &[id], limit.as_deref()).await?;
    }
    sqlx::query!(
        "INSERT INTO discussions (id, title, body_html, body_text, category_id, resolvable)
         VALUES ($1, $2, $3, $4, $5, $6)",
        id.get(),
        text.title,
        text.body.html,
        text.body.text,
        input.category_id.map(Id::get),
        input.resolvable,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if let Some(poll) = &input.poll {
        una_social::create_poll(&mut tx, &state, id, poll, "poll").await?;
    }
    index(&mut tx, &state, id, author, &text).await?;
    mark_read(&mut tx, id, author, 0).await?;
    if state
        .settings()
        .get::<DiscussionsSettings>()
        .subscribe_authors
    {
        subscribe(&mut tx, id, author).await?;
    }
    let event = DiscussionStarted {
        discussion_id: id,
        author_id: author,
        context_id: input.context_id,
    };
    publish(&mut tx, state.ids(), &event).await?;
    tx.commit().await.map_err(Error::from)?;
    let discussion = load(&state, &ctx, &maybe, id, true).await?;
    Ok((StatusCode::CREATED, Json(discussion)))
}

/// A discussion the viewer may see, with its body. Reading it doesn't
/// mark it read: clients call `PUT /discussions/{id}/read` once the
/// replies have been shown.
#[utoipa::path(
    get, path = "/discussions/{id}", tag = "discussions", operation_id = "getDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_discussion(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    visible(&state, &ctx, id).await?;
    Ok(Json(load(&state, &ctx, &viewer, id, true).await?))
}

/// Fields to change; omitted ones stay.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DiscussionChanges {
    pub title: Option<String>,
    pub body_html: Option<String>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<Id>)]
    pub category_id: Option<Option<Id>>,
    pub audience: Option<Audience>,
    /// Turning this off also clears a resolution.
    pub resolvable: Option<bool>,
}

mod nullable {
    use serde::{Deserialize, Deserializer};

    pub(super) fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

/// Edits a discussion: its author while it's unlocked, or a moderator.
#[utoipa::path(
    patch, path = "/discussions/{id}", tag = "discussions", operation_id = "updateDiscussion",
    params(("id" = Id, Path)), request_body = DiscussionChanges,
    responses(
        (status = 200, body = Discussion),
        (status = 403, description = "`discussion_locked` or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_discussion(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<DiscussionChanges>,
) -> ApiResult<Json<Discussion>> {
    let (maybe, ctx) = ctx_of(&state, &viewer).await?;
    let item = visible(&state, &ctx, id).await?;
    let staff = state
        .ext::<Acl>()
        .allows(&viewer.roles, permissions::MODERATE);
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("discussion"))?;
    if !staff {
        if !ctx.owns(item.author_id) {
            return Err(Error::forbidden("permission_denied").into());
        }
        if current.locked {
            return Err(Error::forbidden("discussion_locked").into());
        }
    }
    let text_changed = changes.title.is_some() || changes.body_html.is_some();
    let text = validate_text(
        changes.title.as_deref().unwrap_or(&current.title),
        changes.body_html.as_deref().unwrap_or(&current.body_html),
    )?;
    let audience = match changes.audience {
        Some(requested) => {
            resolve_audience(&state, item.author_id, item.context_id, requested).await?
        }
        None => item.audience,
    };
    let resolvable = changes.resolvable.unwrap_or(current.resolvable);

    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let category = changes.category_id.unwrap_or(current.category_id);
    if category != current.category_id {
        let limit = categories::check_target(&mut tx, &ctx, category).await?;
        una_content::set_allowed_roles(&mut tx, &[id], limit.as_deref()).await?;
    }
    sqlx::query!(
        "UPDATE discussions SET title = $2, body_html = $3, body_text = $4, category_id = $5, resolvable = $6,
                                resolved_at = CASE WHEN $6 THEN resolved_at END,
                                resolved_by = CASE WHEN $6 THEN resolved_by END,
                                answer_id = CASE WHEN $6 THEN answer_id END
         WHERE id = $1",
        id.get(),
        text.title,
        text.body.html,
        text.body.text,
        category.map(Id::get),
        resolvable,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    sqlx::query!(
        "UPDATE content SET audience = $2, updated_at = now() WHERE id = $1",
        id.get(),
        audience as Audience,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if text_changed {
        una_social::check_edit(
            &mut tx,
            &state,
            una_social::Checked {
                viewer: &viewer,
                text: &document(&text),
                content_id: id,
                edit: true,
                ip: ip.0,
                kind: "forum-post",
            },
        )
        .await?;
        index(&mut tx, &state, id, item.author_id, &text).await?;
    }
    publish(
        &mut tx,
        state.ids(),
        &DiscussionUpdated { discussion_id: id },
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(load(&state, &ctx, &maybe, id, true).await?))
}

/// Deletes a discussion: its author, a moderator of its group, or staff.
#[utoipa::path(
    delete, path = "/discussions/{id}", tag = "discussions", operation_id = "deleteDiscussion",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_discussion(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = ctx_of(&state, &viewer).await?;
    let item = visible(&state, &ctx, id).await?;
    if !ctx.owns(item.author_id) {
        require_moderator(&state, &viewer, &item).await?;
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    publish(
        &mut tx,
        state.ids(),
        &DiscussionDeleted { discussion_id: id },
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets or clears a moderator flag; repeating a request changes nothing.
async fn set_flag(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
    flag: Flag,
    on: bool,
) -> Result<Discussion> {
    let (maybe, ctx) = ctx_of(state, viewer).await?;
    let item = visible(state, &ctx, id).await?;
    require_moderator(state, viewer, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    match flag {
        Flag::Locked => sqlx::query!(
            "UPDATE discussions SET locked_at = CASE WHEN $2 THEN COALESCE(locked_at, now()) END WHERE id = $1",
            id.get(),
            on
        ),
        Flag::Pinned => sqlx::query!(
            "UPDATE discussions SET pinned_at = CASE WHEN $2 THEN COALESCE(pinned_at, now()) END WHERE id = $1",
            id.get(),
            on
        ),
    }
    .execute(&mut *tx)
    .await?;
    publish(
        &mut tx,
        state.ids(),
        &DiscussionUpdated { discussion_id: id },
    )
    .await?;
    tx.commit().await?;
    load(state, &ctx, &maybe, id, true).await
}

#[derive(Clone, Copy)]
enum Flag {
    Locked,
    Pinned,
}

/// Locks a discussion: nobody can reply, and its author can't edit it.
/// Staff, or a moderator of its group.
#[utoipa::path(
    post, path = "/discussions/{id}/lock", tag = "discussions", operation_id = "lockDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn lock(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, id, Flag::Locked, true).await?,
    ))
}

#[utoipa::path(
    delete, path = "/discussions/{id}/lock", tag = "discussions", operation_id = "unlockDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn unlock(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, id, Flag::Locked, false).await?,
    ))
}

/// Pins a discussion above the others in lists. Staff, or a moderator of
/// its group.
#[utoipa::path(
    post, path = "/discussions/{id}/pin", tag = "discussions", operation_id = "pinDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn pin(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, id, Flag::Pinned, true).await?,
    ))
}

#[utoipa::path(
    delete, path = "/discussions/{id}/pin", tag = "discussions", operation_id = "unpinDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn unpin(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, id, Flag::Pinned, false).await?,
    ))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct Resolution {
    /// The reply that answered it.
    pub answer_id: Option<Id>,
}

async fn may_resolve(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    item: &ContentMeta,
) -> Result<()> {
    if ctx.owns(item.author_id) {
        Ok(())
    } else {
        require_moderator(state, viewer, item).await
    }
}

/// Marks a question resolved, optionally by one of its replies. Its author
/// or a moderator.
#[utoipa::path(
    post, path = "/discussions/{id}/resolution", tag = "discussions", operation_id = "resolveDiscussion",
    params(("id" = Id, Path)), request_body = Resolution,
    responses(
        (status = 200, body = Discussion),
        (status = 409, description = "`not_resolvable`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`unknown_answer`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn resolve(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<Resolution>,
) -> ApiResult<Json<Discussion>> {
    let resolver = viewer.require_profile()?;
    let (maybe, ctx) = ctx_of(&state, &viewer).await?;
    let item = visible(&state, &ctx, id).await?;
    may_resolve(&state, &viewer, &ctx, &item).await?;
    if let Some(answer) = request.answer_id {
        let ok = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM comments cm JOIN content c ON c.id = cm.id
                   WHERE cm.id = $1 AND cm.target_id = $2 AND c.state = 'published'
               ) AS "e!""#,
            answer.get(),
            id.get(),
        )
        .fetch_one(state.db().rw())
        .await
        .map_err(Error::from)?;
        if !ok {
            return Err(Error::invalid(
                "answer_id",
                "unknown_answer",
                "Choose a reply to this discussion.",
            )
            .into());
        }
    }
    let updated = sqlx::query!(
        "UPDATE discussions SET resolved_at = COALESCE(resolved_at, now()), resolved_by = $2, answer_id = $3
         WHERE id = $1 AND resolvable",
        id.get(),
        resolver.get(),
        request.answer_id.map(Id::get),
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    if updated.rows_affected() == 0 {
        return Err(Error::conflict("not_resolvable").into());
    }
    Ok(Json(load(&state, &ctx, &maybe, id, true).await?))
}

#[utoipa::path(
    delete, path = "/discussions/{id}/resolution", tag = "discussions", operation_id = "unresolveDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn unresolve(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    let (maybe, ctx) = ctx_of(&state, &viewer).await?;
    let item = visible(&state, &ctx, id).await?;
    may_resolve(&state, &viewer, &ctx, &item).await?;
    sqlx::query!(
        "UPDATE discussions SET resolved_at = NULL, resolved_by = NULL, answer_id = NULL WHERE id = $1",
        id.get()
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(Json(load(&state, &ctx, &maybe, id, true).await?))
}

/// Subscribes the acting profile to new replies.
#[utoipa::path(
    put, path = "/discussions/{id}/subscription", tag = "discussions", operation_id = "subscribeToDiscussion",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn subscribe_to(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let (_, ctx) = ctx_of(&state, &viewer).await?;
    visible(&state, &ctx, id).await?;
    let mut conn = state.db().rw().acquire().await.map_err(Error::from)?;
    subscribe(&mut conn, id, profile).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/discussions/{id}/subscription", tag = "discussions", operation_id = "unsubscribeFromDiscussion",
    params(("id" = Id, Path)),
    responses((status = 204)),
)]
async fn unsubscribe(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    sqlx::query!(
        "DELETE FROM discussion_subscriptions WHERE discussion_id = $1 AND profile_id = $2",
        id.get(),
        profile.get()
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct ReadPosition {
    /// The last reply shown. Omit to mark every reply read.
    pub reply_id: Option<Id>,
}

/// Moves the acting profile's read position forward. It never moves back,
/// so a client showing an older page can't undo a newer read.
#[utoipa::path(
    put, path = "/discussions/{id}/read", tag = "discussions", operation_id = "markDiscussionRead",
    params(("id" = Id, Path)), request_body = ReadPosition,
    responses((status = 200, body = ViewerState), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn read(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(position): Json<ReadPosition>,
) -> ApiResult<Json<ViewerState>> {
    let profile = viewer.require_profile()?;
    let (maybe, ctx) = ctx_of(&state, &viewer).await?;
    visible(&state, &ctx, id).await?;
    let latest = sqlx::query_scalar!(
        "SELECT COALESCE(last_reply_id, 0) AS \"latest!\" FROM discussions WHERE id = $1",
        id.get()
    )
    .fetch_one(state.db().rw())
    .await
    .map_err(Error::from)?;
    let upto = position.reply_id.map_or(latest, |r| r.get().min(latest));
    let mut conn = state.db().rw().acquire().await.map_err(Error::from)?;
    mark_read(&mut conn, id, profile, upto).await?;
    drop(conn);
    let discussion = load(&state, &ctx, &maybe, id, false).await?;
    discussion
        .viewer
        .map(Json)
        .ok_or(Error::not_found("discussion").into())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Participant {
    pub profile: Profile,
    pub replies: i64,
}

/// The people replying most, up to 20.
#[utoipa::path(
    get, path = "/discussions/{id}/participants", tag = "discussions", operation_id = "listDiscussionParticipants",
    params(("id" = Id, Path)),
    responses((status = 200, body = Vec<Participant>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn participants(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Vec<Participant>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    visible(&state, &ctx, id).await?;
    let counts = sqlx::query!(
        r#"SELECT c.author_id AS "author_id: Id", count(*) AS "replies!"
           FROM comments cm JOIN content c ON c.id = cm.id
           WHERE cm.target_id = $1 AND c.state = 'published'
           GROUP BY c.author_id ORDER BY count(*) DESC, c.author_id LIMIT 20"#,
        id.get()
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    let ids: Vec<Id> = counts.iter().map(|c| c.author_id).collect();
    let mut profiles = una_identity::load_profiles_by_ids(state.db(), &ids).await?;
    Ok(Json(
        counts
            .into_iter()
            .filter_map(|c| {
                let at = profiles.iter().position(|p| p.id == c.author_id)?;
                Some(Participant {
                    profile: profiles.swap_remove(at),
                    replies: c.replies,
                })
            })
            .collect(),
    ))
}
