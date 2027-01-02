use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_content::html::{RichText, sanitize_within};
use una_content::{Audience, ContentMeta, ContentState, Contexts, NewContent, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{ActivityCreated, Reposted};
use crate::view::{self, Activity};
use crate::{KIND, Posted, TimelineSettings, permissions, record_posted};

/// The most uploads a feed post holds.
pub const MAX_MEDIA: usize = 10;
/// Characters of HTML, as sent and as kept.
const MAX_BODY: usize = 40_000;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_feed_post))
        .routes(routes!(composer))
        .routes(routes!(get_feed_post, update_feed_post, delete_feed_post))
        .routes(routes!(get_activity, delete_activity))
        .routes(routes!(repost))
        .routes(routes!(pin, unpin))
        .routes(routes!(stick, unstick))
        .routes(routes!(promote, unpromote))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFeedPost {
    /// Rich text; sanitized to an allowlist of formatting tags.
    #[serde(default)]
    pub body_html: String,
    /// Uploads to attach, in display order. A post needs text or media.
    #[serde(default)]
    pub media_ids: Vec<Id>,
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
    /// A poll; a post with one needs no text.
    pub poll: Option<una_social::NewPoll>,
}

/// A new feed post that has passed its own rules, its body sanitized.
pub struct CheckedFeedPost {
    input: NewFeedPost,
    body: RichText,
}

impl Validate for NewFeedPost {
    type Checked = CheckedFeedPost;

    fn validate(self) -> std::result::Result<CheckedFeedPost, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.media_ids.len() > MAX_MEDIA,
            "media_ids",
            "too_many",
            format!("Attach at most {MAX_MEDIA}."),
        );
        let body = checks.take(validate_body(
            &self.body_html,
            !self.media_ids.is_empty() || self.poll.is_some(),
        ));
        if let Some(poll) = &self.poll {
            checks.extend(una_social::poll_errors(poll, "poll"));
        }
        let body = checks.finish_taken(body)?;
        Ok(CheckedFeedPost { input: self, body })
    }
}

fn validate_body(
    body_html: &str,
    has_media: bool,
) -> std::result::Result<RichText, Vec<FieldError>> {
    let mut checks = Checks::default();
    let Some(body) = sanitize_within(body_html, MAX_BODY) else {
        checks.fail("body_html", "too_long", "The post is too long.");
        return Err(checks.into_errors());
    };
    checks.fail_if(
        body.text.chars().count() > 10_000,
        "body_html",
        "too_long",
        "Use at most 10000 characters.",
    );
    checks.fail_if(
        body.text.is_empty() && !has_media,
        "body_html",
        "empty",
        "Write something or attach a file.",
    );
    checks.finish(body)
}

async fn ctx_of(state: &AppState, viewer: &Viewer) -> Result<(MaybeViewer, ViewerCtx)> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(state, &maybe).await?;
    Ok((maybe, ctx))
}

/// The `posted` activity of a feed post the viewer may see.
async fn posted_activity(state: &AppState, ctx: &ViewerCtx, post: Id) -> Result<(ContentMeta, Id)> {
    let (opened, activity) = opened_post(state, ctx, post).await?;
    Ok((opened.item, activity))
}

/// [`posted_activity`], also answering whether the viewer may take part in
/// the post ([`una_content::opened`]).
async fn opened_post(
    state: &AppState,
    ctx: &ViewerCtx,
    post: Id,
) -> Result<(una_content::Opened, Id)> {
    let opened = una_content::opened(state, ctx, post).await?;
    if opened.item.kind != KIND {
        return Err(Error::not_found("feed_post"));
    }
    let activity = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM activities WHERE object_id = $1 AND verb = 'posted'"#,
        post.get()
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("feed_post"))?;
    Ok((opened, activity))
}

/// [`one`], offering nothing that takes part in an object the viewer may
/// only read (`una_social::rows::for_reading`).
async fn opened_one(
    state: &AppState,
    ctx: &ViewerCtx,
    activity: Id,
    take_part: bool,
) -> Result<Activity> {
    let mut activity = one(state, ctx, activity).await?;
    if !take_part {
        una_social::rows::for_reading(&mut activity.object.actions, &[]);
    }
    Ok(activity)
}

async fn one(state: &AppState, ctx: &ViewerCtx, activity: Id) -> Result<Activity> {
    view::load(state, ctx, &[activity])
        .await?
        .pop()
        .ok_or(Error::not_found("activity"))
}

/// The page a composer is on (the `timeline.post` block's parameters).
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct ComposerQuery {
    /// The profile whose page it is, from the page's `{id}`: the acting
    /// profile's own, or a group. Absent on a page about no one (the home):
    /// the viewer's own timeline.
    pub id: Option<Id>,
}

/// Where a post written in the composer goes.
#[derive(Debug, Serialize, ToSchema)]
pub struct Composer {
    /// The group the post goes into; null for the acting profile's own
    /// timeline.
    pub context_id: Option<Id>,
}

/// Where a post written on a page goes, for the composer block
/// (`timeline.post`), as UNA's "post to timeline" block: on the home page
/// and the acting profile's own page, its own timeline; on a group's page,
/// the group, when the viewer may post there. Anywhere else, and for a
/// viewer who may not post, a refusal, so the block isn't shown: `404` for
/// another profile or a group the viewer can't see, `403`
/// (`not_a_member`, `admins_only`, `permission_denied`) for the rest. A
/// viewer whose standing limits them (`Me.standing`: an unconfirmed email,
/// a profile waiting, a suspension) is answered as if they may post, so
/// the block stays and says why it is off; their post is refused with the
/// standing's code.
#[utoipa::path(
    get, path = "/feeds/composer", tag = "timeline", operation_id = "getComposer", params(ComposerQuery),
    responses(
        (status = 200, body = Composer),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn composer(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(contexts): Ext<Contexts>,
    viewer: Viewer,
    Query(query): Query<ComposerQuery>,
) -> ApiResult<Json<Composer>> {
    let author = viewer.require_profile()?;
    if viewer.roles.limited().is_none() {
        acl.check(&viewer.roles, permissions::POST)?;
    }
    let context_id = match query.id {
        None => None,
        Some(id) if id == author => None,
        // The check a post into the group makes (`createFeedPost`).
        Some(id) => {
            contexts
                .posting_audience(&state, author, id, Audience::Public)
                .await?;
            Some(id)
        }
    };
    Ok(Json(Composer { context_id }))
}

/// Writes a short post on the author's timeline, or into a group.
#[utoipa::path(
    post, path = "/feed-posts", tag = "timeline", operation_id = "createFeedPost", request_body = NewFeedPost,
    responses(
        (status = 201, body = Activity),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_feed_post(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedFeedPost { input, body }): Valid<NewFeedPost>,
) -> ApiResult<(StatusCode, Json<Activity>)> {
    let author = viewer.require_profile()?;
    let shared = una_social::kind::resolve_audience(
        &state,
        &crate::SPEC,
        author,
        input.context_id,
        input.audience,
        una_social::kind::Requested {
            profiles: &input.selected_profiles,
            roles: &input.selected_roles,
        },
    )
    .await?;
    let (_, ctx) = ctx_of(&state, &viewer).await?;

    let id = state.new_id()?;
    let activity = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    acl.consume_in(&mut tx, viewer.account_id, &viewer.roles, permissions::POST)
        .await?;
    let checked = una_social::Checked {
        viewer: &viewer,
        text: &body.text,
        content_id: id,
        edit: false,
        ip: ip.0,
        kind: "comment",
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
            audience: shared.audience,
            state: ContentState::Published,
            moderation,
            publish_at: None,
            comments_enabled: true,
        },
    )
    .await?;
    una_content::insert_picks(&mut tx, id, &shared.picks).await?;
    sqlx::query!(
        "INSERT INTO feed_posts (id, body_html, body_text) VALUES ($1, $2, $3)",
        id.get(),
        body.html,
        body.text,
    )
    .execute(&mut *tx)
    .await?;
    una_media::attach(&mut tx, viewer.account_id, id, &input.media_ids).await?;
    if let Some(poll) = &input.poll {
        una_social::create_poll(&mut tx, &state, id, poll, "poll").await?;
    }
    una_social::index_text(&mut tx, &state, id, author, &body.text).await?;
    let posted = Posted {
        object_id: id,
        actor_id: author,
        anonymous: false,
        context_id: input.context_id,
    };
    record_posted(&mut tx, state.ids(), activity, &posted).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(one(&state, &ctx, activity).await?),
    ))
}

/// A feed post, as its `posted` activity.
#[utoipa::path(
    get, path = "/feed-posts/{id}", tag = "timeline", operation_id = "getFeedPost", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = Activity), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_feed_post(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Activity>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let (opened, activity) = opened_post(&state, &ctx, id).await?;
    Ok(Json(
        opened_one(&state, &ctx, activity, opened.take_part).await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FeedPostChanges {
    pub body_html: String,
}

/// Edits one of your own feed posts.
#[utoipa::path(
    patch, path = "/feed-posts/{id}", tag = "timeline", operation_id = "updateFeedPost",
    params(("id" = Id, Path)), request_body = FeedPostChanges,
    responses((status = 200, body = Activity), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_feed_post(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<FeedPostChanges>,
) -> ApiResult<Json<Activity>> {
    let (_, ctx) = ctx_of(&state, &viewer).await?;
    let (item, activity) = posted_activity(&state, &ctx, id).await?;
    if !ctx.owns(item.author_id) {
        return Err(Error::not_found("feed_post").into());
    }
    una_social::kind::check_author(&state, &viewer, &crate::SPEC, &item).await?;
    let has_media = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM media WHERE content_id = $1)
                  OR EXISTS (SELECT 1 FROM polls WHERE content_id = $1) AS "e!""#,
        id.get()
    )
    .fetch_one(state.db().rw())
    .await?;
    let body = validate_body(&changes.body_html, has_media).map_err(Error::Invalid)?;
    let mut tx = state.db().rw().begin().await?;
    una_content::hold(&mut tx, id).await?;
    sqlx::query!(
        "UPDATE feed_posts SET body_html = $2, body_text = $3, edited_at = now() WHERE id = $1",
        id.get(),
        body.html,
        body.text,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE content SET updated_at = now() WHERE id = $1",
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    una_social::check_edit(
        &mut tx,
        &state,
        una_social::Checked {
            viewer: &viewer,
            text: &body.text,
            content_id: id,
            edit: true,
            ip: ip.0,
            kind: "comment",
        },
    )
    .await?;
    una_social::index_text(&mut tx, &state, id, item.author_id, &body.text).await?;
    tx.commit().await?;
    Ok(Json(one(&state, &ctx, activity).await?))
}

/// Staff with `timeline.moderate`, or a moderator of the group it's in.
async fn moderates(state: &AppState, viewer: &Viewer, context: Option<Id>) -> Result<bool> {
    if state
        .ext::<Acl>()
        .allows(&viewer.roles, permissions::MODERATE)
    {
        return Ok(true);
    }
    match context {
        Some(context) => {
            state
                .ext::<Contexts>()
                .moderates(state, viewer, context)
                .await
        }
        None => Ok(false),
    }
}

/// Deletes a feed post: its author, a moderator of its group, or staff.
#[utoipa::path(
    delete, path = "/feed-posts/{id}", tag = "timeline", operation_id = "deleteFeedPost", params(("id" = Id, Path)),
    responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json"), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_feed_post(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = ctx_of(&state, &viewer).await?;
    let (item, _) = posted_activity(&state, &ctx, id).await?;
    if !ctx.owns(item.author_id) && !moderates(&state, &viewer, item.context_id).await? {
        return Err(Error::forbidden("permission_denied").into());
    }
    let mut tx = state.db().rw().begin().await?;
    una_social::kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &item,
        una_social::kind::StaffChange::Delete,
    )
    .await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// An activity and its object, if the viewer may see the object and the
/// actor isn't blocked.
struct Seen {
    id: Id,
    actor_id: Id,
    owner_id: Option<Id>,
    reposted: bool,
    object: ContentMeta,
    /// The viewer may take part in the object, not only read it.
    take_part: bool,
}

async fn seen(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<Seen> {
    let row = sqlx::query!(
        r#"SELECT actor_id AS "actor_id: Id", owner_id AS "owner_id: Id", object_id AS "object_id: Id",
                  verb = 'reposted' AS "reposted!", actor_hidden
           FROM activities WHERE id = $1"#,
        id.get()
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("activity"))?;
    let opened = una_content::opened(state, ctx, row.object_id)
        .await
        .map_err(|_| Error::not_found("activity"))?;
    if let Some(me) = ctx.acting
        && !row.actor_hidden
    {
        let mut conn = state.db().ro().acquire().await?;
        if una_graph::blocked_either(&mut conn, me, row.actor_id).await? {
            return Err(Error::not_found("activity"));
        }
    }
    Ok(Seen {
        id,
        actor_id: row.actor_id,
        owner_id: row.owner_id,
        reposted: row.reposted,
        object: opened.item,
        take_part: opened.take_part,
    })
}

#[utoipa::path(
    get, path = "/activities/{id}", tag = "timeline", operation_id = "getActivity", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = Activity), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_activity(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Activity>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let seen = seen(&state, &ctx, id).await?;
    Ok(Json(opened_one(&state, &ctx, id, seen.take_part).await?))
}

/// Undoes one of your own reposts. A post is deleted through its own
/// endpoint, which takes its activity with it.
#[utoipa::path(
    delete, path = "/activities/{id}", tag = "timeline", operation_id = "deleteActivity", params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`not_a_repost`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_activity(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = ctx_of(&state, &viewer).await?;
    let activity = seen(&state, &ctx, id).await?;
    if !activity.reposted {
        return Err(Error::conflict("not_a_repost").into());
    }
    if !ctx.owns(activity.actor_id) {
        return Err(Error::forbidden("permission_denied").into());
    }
    let mut tx = state.db().rw().begin().await?;
    let deleted = sqlx::query!("DELETE FROM activities WHERE id = $1", id.get())
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 1 {
        sqlx::query!(
            "UPDATE content_stats SET reposts = GREATEST(reposts - 1, 0) WHERE content_id = $1",
            activity.object.id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Reposts an activity's item to the acting profile's timeline and
/// followers. Only public and members-only items can be reposted; doing it
/// again returns the existing repost.
#[utoipa::path(
    post, path = "/activities/{id}/repost", tag = "timeline", operation_id = "repost", params(("id" = Id, Path)),
    responses(
        (status = 201, body = Activity),
        (status = 200, description = "Already reposted.", body = Activity),
        (status = 403, description = "`not_repostable` or `permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn repost(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<(StatusCode, Json<Activity>)> {
    let me = viewer.require_profile()?;
    let (_, ctx) = ctx_of(&state, &viewer).await?;
    let source = seen(&state, &ctx, id).await?;
    let object = source.object;
    // Reposting is taking part: not what report access or an elevation
    // opens for reading.
    una_content::visible_to_take_part(&state, &ctx, object.id)
        .await
        .map_err(|_| Error::not_found("activity"))?;
    if !matches!(object.audience, Audience::Public | Audience::Members)
        || object.state != ContentState::Published
    {
        return Err(Error::forbidden("not_repostable").into());
    }
    let existing = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM activities WHERE verb = 'reposted' AND actor_id = $1 AND object_id = $2"#,
        me.get(),
        object.id.get()
    )
    .fetch_optional(state.db().rw())
    .await?;
    if let Some(existing) = existing {
        return Ok((StatusCode::OK, Json(one(&state, &ctx, existing).await?)));
    }
    acl.consume(
        state.db(),
        viewer.account_id,
        &viewer.roles,
        permissions::REPOST,
    )
    .await?;
    let activity = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    let inserted = sqlx::query!(
        "INSERT INTO activities (id, verb, actor_id, object_id, owner_id) VALUES ($1, 'reposted', $2, $3, $2)
         ON CONFLICT (actor_id, object_id) WHERE verb = 'reposted' DO NOTHING",
        activity.get(),
        me.get(),
        object.id.get(),
    )
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        // A concurrent request won.
        tx.rollback().await?;
        return Err(Error::conflict("already_reposted").into());
    }
    sqlx::query!(
        "UPDATE content_stats SET reposts = reposts + 1 WHERE content_id = $1",
        object.id.get()
    )
    .execute(&mut *tx)
    .await?;
    publish(
        &mut tx,
        state.ids(),
        &ActivityCreated {
            activity_id: activity,
        },
    )
    .await?;
    let event = Reposted {
        activity_id: activity,
        object_id: object.id,
        actor_id: me,
    };
    publish(&mut tx, state.ids(), &event).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(one(&state, &ctx, activity).await?),
    ))
}

#[derive(Clone, Copy)]
enum Mark {
    Pinned,
    Sticky,
    Promoted,
}

/// Sets or clears a mark; repeating a request changes nothing.
async fn set_mark(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
    mark: Mark,
    on: bool,
) -> Result<Activity> {
    let (_, ctx) = ctx_of(state, viewer).await?;
    let activity = seen(state, &ctx, id).await?;
    let staff = state
        .ext::<Acl>()
        .allows(&viewer.roles, permissions::MODERATE);
    match mark {
        // The timeline's owner pins: its profile, or a moderator of its group.
        Mark::Pinned => {
            let Some(owner) = activity.owner_id else {
                return Err(Error::forbidden("permission_denied"));
            };
            if !ctx.owns(owner) && !moderates(state, viewer, Some(owner)).await? {
                return Err(Error::forbidden("permission_denied"));
            }
            if on {
                let max = state.settings().get::<TimelineSettings>().max_pinned;
                let pinned = sqlx::query_scalar!(
                    r#"SELECT count(*) AS "n!" FROM activities WHERE owner_id = $1 AND pinned_at IS NOT NULL AND id <> $2"#,
                    owner.get(),
                    id.get()
                )
                .fetch_one(state.db().rw())
                .await?;
                if pinned >= i64::from(max) {
                    return Err(Error::conflict("pin_limit"));
                }
            }
        }
        Mark::Sticky | Mark::Promoted => {
            if !staff {
                return Err(Error::forbidden("permission_denied"));
            }
        }
    }
    let query = match mark {
        Mark::Pinned => sqlx::query!(
            "UPDATE activities SET pinned_at = CASE WHEN $2 THEN COALESCE(pinned_at, now()) END WHERE id = $1",
            activity.id.get(),
            on
        ),
        Mark::Sticky => sqlx::query!(
            "UPDATE activities SET sticky_at = CASE WHEN $2 THEN COALESCE(sticky_at, now()) END WHERE id = $1",
            activity.id.get(),
            on
        ),
        Mark::Promoted => sqlx::query!(
            "UPDATE activities SET promoted_at = CASE WHEN $2 THEN COALESCE(promoted_at, now()) END WHERE id = $1",
            activity.id.get(),
            on
        ),
    };
    query.execute(state.db().rw()).await?;
    one(state, &ctx, id).await
}

macro_rules! mark_routes {
    ($on:ident, $off:ident, $path:literal, $mark:expr, $on_id:literal, $off_id:literal, $doc:literal) => {
        #[doc = $doc]
        #[utoipa::path(
            post, path = $path, tag = "timeline", operation_id = $on_id, params(("id" = Id, Path)),
            responses(
                (status = 200, body = Activity),
                (status = 403, body = Problem, content_type = "application/problem+json"),
                (status = 404, body = Problem, content_type = "application/problem+json"),
            ),
        )]
        async fn $on(
            State(state): State<AppState>,
            viewer: Viewer,
            Path(id): Path<Id>,
        ) -> ApiResult<Json<Activity>> {
            Ok(Json(set_mark(&state, &viewer, id, $mark, true).await?))
        }

        #[utoipa::path(
            delete, path = $path, tag = "timeline", operation_id = $off_id, params(("id" = Id, Path)),
            responses(
                (status = 200, body = Activity),
                (status = 403, body = Problem, content_type = "application/problem+json"),
            ),
        )]
        async fn $off(
            State(state): State<AppState>,
            viewer: Viewer,
            Path(id): Path<Id>,
        ) -> ApiResult<Json<Activity>> {
            Ok(Json(set_mark(&state, &viewer, id, $mark, false).await?))
        }
    };
}

mark_routes!(
    pin,
    unpin,
    "/activities/{id}/pin",
    Mark::Pinned,
    "pinActivity",
    "unpinActivity",
    "Pins an activity to the top of its timeline: the timeline's profile, a moderator of its group, or staff. `409 pin_limit` past the site's limit."
);
mark_routes!(
    stick,
    unstick,
    "/activities/{id}/stick",
    Mark::Sticky,
    "stickActivity",
    "unstickActivity",
    "Keeps an activity at the top of the public feed. Staff only."
);
mark_routes!(
    promote,
    unpromote,
    "/activities/{id}/promote",
    Mark::Promoted,
    "promoteActivity",
    "unpromoteActivity",
    "Shows an activity at the top of everyone's home and For You feeds. Staff only."
);

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let errors = validate_body(body, false).err().unwrap_or_default();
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
        assert!(codes(&"a".repeat(10_000)).is_empty());
        assert_eq!(codes("<p></p>"), ["empty"]);
    }
}
