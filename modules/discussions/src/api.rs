use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, sanitize_within};
use una_content::{Audience, ContentMeta, ContentState, Contexts, NewContent, Opened, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use una_kernel::{AppState, publish};
use una_social::kind::{self, StaffChange};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{DiscussionDeleted, DiscussionUpdated};
use crate::view::{self, Discussion, ViewerState};
use crate::{DiscussionsSettings, KIND, SPEC, categories, mark_read, permissions, subscribe};

/// Characters of HTML, as sent and as kept.
const MAX_BODY: usize = 100_000;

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
    /// A question that can be marked resolved.
    #[serde(default)]
    pub resolvable: bool,
    /// A poll to put on the discussion.
    pub poll: Option<una_social::NewPoll>,
}

pub struct Text {
    title: String,
    body: RichText,
}

/// A new discussion that has passed its own rules, its text sanitized.
pub struct CheckedDiscussion {
    input: NewDiscussion,
    text: Text,
}

impl Validate for NewDiscussion {
    type Checked = CheckedDiscussion;

    fn validate(self) -> std::result::Result<CheckedDiscussion, Vec<FieldError>> {
        let mut checks = Checks::default();
        let text = checks.take(validate_text(&self.title, &self.body_html));
        if let Some(poll) = &self.poll {
            checks.extend(una_social::poll_errors(poll, "poll"));
        }
        let text = checks.finish_taken(text)?;
        Ok(CheckedDiscussion { input: self, text })
    }
}

fn validate_text(title: &str, body_html: &str) -> std::result::Result<Text, Vec<FieldError>> {
    let mut checks = Checks::default();
    let title = title.trim().to_owned();
    checks.fail_if(
        !(1..=200).contains(&title.chars().count()),
        "title",
        "invalid_length",
        "Use 1 to 200 characters.",
    );
    let body = sanitize_within(body_html, MAX_BODY);
    match &body {
        None => checks.fail("body_html", "too_long", "The body is too long."),
        Some(body) => checks.fail_if(
            body.text.is_empty(),
            "body_html",
            "empty",
            "Write something first.",
        ),
    }
    let body = body.unwrap_or_default();
    checks.finish(Text { title, body })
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
    match item.context_id {
        Some(context) => {
            state
                .ext::<Contexts>()
                .moderates(state, viewer, context)
                .await
        }
        None => Ok(false),
    }
}

async fn require_moderator(state: &AppState, viewer: &Viewer, item: &ContentMeta) -> Result<()> {
    if moderates(state, viewer, item).await? {
        Ok(())
    } else {
        Err(Error::forbidden("permission_denied"))
    }
}

/// The discussion as the viewer is answered it, after a change too: one they
/// may only read (`Opened::take_part`) offers nothing that takes part.
pub(crate) async fn load(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
    take_part: bool,
) -> Result<Discussion> {
    let rows = view::rows(state, &[id]).await?;
    let mut discussion = view::hydrate(state, ctx, rows, true)
        .await?
        .pop()
        .ok_or(Error::not_found("discussion"))?;
    if !take_part {
        una_social::rows::for_reading(&mut discussion.actions, crate::rows::TAKING_PART);
    }
    Ok(discussion)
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
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedDiscussion { input, text }): Valid<NewDiscussion>,
) -> ApiResult<(StatusCode, Json<Discussion>)> {
    let author = viewer.require_profile()?;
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
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    acl.check(&viewer.roles, permissions::CREATE)?;

    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    let limit = categories::check_target(&mut tx, &ctx, input.category_id).await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    // Sites don't review new discussions; only the spam check can hold one.
    let moderation = kind::check_new(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        kind::NewItem {
            spec: &SPEC,
            id,
            text: &document(&text),
            review_new: false,
        },
    )
    .await?;
    let new = NewContent {
        kind: KIND,
        author_id: author,
        anonymous: false,
        context_id: input.context_id,
        audience: shared.audience,
        state: ContentState::Published,
        moderation,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut tx, id, &new).await?;
    una_content::insert_picks(&mut tx, id, &shared.picks).await?;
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
    .await?;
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
    // A held discussion is announced when a moderator approves it.
    una_content::announce(&mut tx, &state, id, &new).await?;
    tx.commit().await?;
    let discussion = load(&state, &ctx, id, true).await?;
    Ok((StatusCode::CREATED, Json(discussion)))
}

/// A discussion the viewer may see, with its body. Reading it doesn't
/// mark it read: clients call `PUT /discussions/{id}/read` once the
/// replies have been shown.
#[utoipa::path(
    get, path = "/discussions/{id}", tag = "discussions", operation_id = "getDiscussion", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_discussion(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let opened = kind::opened(&state, &ctx, &SPEC, id).await?;
    Ok(Json(load(&state, &ctx, id, opened.take_part).await?))
}

/// Fields to change; omitted ones stay.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DiscussionChanges {
    pub title: Option<String>,
    pub body_html: Option<String>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<Id>)]
    pub category_id: Option<Option<Id>>,
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to,
    /// in place of those picked before. Omitted: the picks stay.
    pub selected_profiles: Option<Vec<Id>>,
    /// With the audience `selected`: roles whose holders see it, in place
    /// of those picked before. Omitted: the picks stay.
    pub selected_roles: Option<Vec<String>>,
    /// Turning this off also clears a resolution.
    pub resolvable: Option<bool>,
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
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<DiscussionChanges>,
) -> ApiResult<Json<Discussion>> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let Opened { item, take_part } = kind::opened(&state, &ctx, &SPEC, id).await?;
    let staff = acl.allows(&viewer.roles, permissions::MODERATE);
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("discussion"))?;
    if !staff {
        if !ctx.owns(item.author_id) {
            return Err(Error::forbidden("permission_denied").into());
        }
        kind::check_author(&state, &viewer, &SPEC, &item).await?;
        if current.locked {
            return Err(Error::forbidden("discussion_locked").into());
        }
    }
    let text_changed = changes.title.is_some() || changes.body_html.is_some();
    let text = validate_text(
        changes.title.as_deref().unwrap_or(&current.title),
        changes.body_html.as_deref().unwrap_or(&current.body_html),
    )
    .map_err(Error::Invalid)?;
    let shared = kind::resolve_change(
        &state,
        &SPEC,
        &item,
        changes.audience,
        changes.selected_profiles.as_deref(),
        changes.selected_roles.as_deref(),
    )
    .await?;
    let resolvable = changes.resolvable.unwrap_or(current.resolvable);

    let mut tx = state.db().rw().begin().await?;
    // One the edit read and keeps stays as it is by now: it may have been
    // moved since.
    let moved = changes.category_id.filter(|c| *c != current.category_id);
    // The categories before the discussion, as a change to a category does.
    let limit = match moved {
        Some(category) => categories::check_target(&mut tx, &ctx, category).await?,
        None => None,
    };
    una_content::hold(&mut tx, id).await?;
    if moved.is_some() {
        una_content::set_allowed_roles(&mut tx, &[id], limit.as_deref()).await?;
    }
    sqlx::query!(
        "UPDATE discussions SET title = $2, body_html = $3, body_text = $4, resolvable = $6,
                                category_id = CASE WHEN $7 THEN $5 ELSE category_id END,
                                resolved_at = CASE WHEN $6 THEN resolved_at END,
                                resolved_by = CASE WHEN $6 THEN resolved_by END,
                                answer_id = CASE WHEN $6 THEN answer_id END
         WHERE id = $1",
        id.get(),
        text.title,
        text.body.html,
        text.body.text,
        moved.flatten().map(Id::get),
        resolvable,
        moved.is_some(),
    )
    .execute(&mut *tx)
    .await?;
    kind::save_shared(&mut tx, &state, id, shared.as_ref(), None).await?;
    if text_changed {
        kind::check_edit(&mut tx, &state, &viewer, ip.0, &SPEC, id, &document(&text)).await?;
        index(&mut tx, &state, id, item.author_id, &text).await?;
    }
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        StaffChange::Edit,
    )
    .await?;
    publish(
        &mut tx,
        state.ids(),
        &DiscussionUpdated { discussion_id: id },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(load(&state, &ctx, id, take_part).await?))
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
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = kind::visible(&state, &ctx, &SPEC, id).await?;
    if !ctx.owns(item.author_id) {
        require_moderator(&state, &viewer, &item).await?;
    }
    let mut tx = state.db().rw().begin().await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        StaffChange::Delete,
    )
    .await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    publish(
        &mut tx,
        state.ids(),
        &DiscussionDeleted { discussion_id: id },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets or clears a moderator flag; repeating a request changes nothing.
async fn set_flag(
    state: &AppState,
    viewer: &Viewer,
    ip: Option<std::net::IpAddr>,
    id: Id,
    flag: Flag,
    on: bool,
) -> Result<Discussion> {
    let (_, ctx) = kind::viewer_ctx(state, viewer).await?;
    let Opened { item, take_part } = kind::opened(state, &ctx, &SPEC, id).await?;
    require_moderator(state, viewer, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    let change = match (flag, on) {
        (Flag::Locked, true) => StaffChange::Lock,
        (Flag::Locked, false) => StaffChange::Unlock,
        (Flag::Pinned, true) => StaffChange::Pin,
        (Flag::Pinned, false) => StaffChange::Unpin,
    };
    kind::audit_staff_change_in(&mut tx, state, viewer, ip, &ctx, &item, change).await?;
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
    load(state, &ctx, id, take_part).await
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
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, ip.0, id, Flag::Locked, true).await?,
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
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, ip.0, id, Flag::Locked, false).await?,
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
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, ip.0, id, Flag::Pinned, true).await?,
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
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    Ok(Json(
        set_flag(&state, &viewer, ip.0, id, Flag::Pinned, false).await?,
    ))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct Resolution {
    /// The reply that answered it.
    pub answer_id: Option<Id>,
}

/// Lets a moderator through, one of their own profiles' discussion too, and
/// its author while their standing allows it.
async fn may_resolve(
    state: &AppState,
    viewer: &Viewer,
    ctx: &ViewerCtx,
    item: &ContentMeta,
) -> Result<()> {
    if !ctx.owns(item.author_id) {
        return require_moderator(state, viewer, item).await;
    }
    let standing = kind::check_standing(state, viewer, item.author_id, permissions::CREATE).await;
    if standing.is_err() && moderates(state, viewer, item).await? {
        return Ok(());
    }
    standing
}

fn unknown_answer() -> Error {
    Error::invalid(
        "answer_id",
        "unknown_answer",
        "Choose a reply to this discussion.",
    )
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
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<Resolution>,
) -> ApiResult<Json<Discussion>> {
    let resolver = viewer.require_profile()?;
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let Opened { item, take_part } = kind::opened(&state, &ctx, &SPEC, id).await?;
    may_resolve(&state, &viewer, &ctx, &item).await?;
    if let Some(answer) = request.answer_id {
        let ok = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM comments cm JOIN content c ON c.id = cm.id
                   WHERE cm.id = $1 AND cm.target_id = $2 AND c.state = 'published' AND cm.erased_at IS NULL
               ) AS "e!""#,
            answer.get(),
            id.get(),
        )
        .fetch_one(state.db().rw())
        .await?;
        if !ok {
            return Err(unknown_answer().into());
        }
    }
    let mut tx = state.db().rw().begin().await?;
    let updated = sqlx::query!(
        "UPDATE discussions SET resolved_at = COALESCE(resolved_at, now()), resolved_by = $2, answer_id = $3
         WHERE id = $1 AND resolvable",
        id.get(),
        resolver.get(),
        request.answer_id.map(Id::get),
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| match e.as_database_error() {
        // The reply went for good since it was read.
        Some(db) if db.constraint() == Some("discussions_answer_id_fkey") => unknown_answer(),
        _ => e.into(),
    })?;
    if updated.rows_affected() == 0 {
        return Err(Error::conflict("not_resolvable").into());
    }
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        StaffChange::Resolve,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(load(&state, &ctx, id, take_part).await?))
}

#[utoipa::path(
    delete, path = "/discussions/{id}/resolution", tag = "discussions", operation_id = "unresolveDiscussion",
    params(("id" = Id, Path)),
    responses((status = 200, body = Discussion), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn unresolve(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Discussion>> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let Opened { item, take_part } = kind::opened(&state, &ctx, &SPEC, id).await?;
    may_resolve(&state, &viewer, &ctx, &item).await?;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE discussions SET resolved_at = NULL, resolved_by = NULL, answer_id = NULL WHERE id = $1",
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        StaffChange::Unresolve,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(load(&state, &ctx, id, take_part).await?))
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
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    // Following a discussion's replies is taking part in it.
    kind::visible_to_take_part(&state, &ctx, &SPEC, id).await?;
    let mut conn = state.db().rw().acquire().await?;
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
    .await?;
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
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    kind::visible(&state, &ctx, &SPEC, id).await?;
    let latest = sqlx::query_scalar!(
        "SELECT COALESCE(last_reply_id, 0) AS \"latest!\" FROM discussions WHERE id = $1",
        id.get()
    )
    .fetch_one(state.db().rw())
    .await?;
    let upto = position.reply_id.map_or(latest, |r| r.get().min(latest));
    let mut conn = state.db().rw().acquire().await?;
    mark_read(&mut conn, id, profile, upto).await?;
    drop(conn);
    let discussion = load(&state, &ctx, id, false).await?;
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
    get, path = "/discussions/{id}/participants", tag = "discussions", operation_id = "listDiscussionParticipants", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Vec<Participant>), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn participants(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Vec<Participant>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    kind::visible(&state, &ctx, &SPEC, id).await?;
    let counts = sqlx::query!(
        r#"SELECT c.author_id AS "author_id: Id", count(*) AS "replies!"
           FROM comments cm JOIN content c ON c.id = cm.id
           WHERE cm.target_id = $1 AND c.state = 'published' AND cm.erased_at IS NULL
           GROUP BY c.author_id ORDER BY count(*) DESC, c.author_id LIMIT 20"#,
        id.get()
    )
    .fetch_all(state.db().ro())
    .await?;
    let ids: Vec<Id> = counts.iter().map(|c| c.author_id).collect();
    let mut profiles = una_identity::load_profiles_by_ids(&state, &ids).await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let errors = validate_text("Title", body).err().unwrap_or_default();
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
