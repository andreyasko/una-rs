use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, sanitize};
use una_content::{
    Audience, ContentState, Contexts, ItemPublished, Moderation, NewContent, ViewerCtx,
};
use una_core::{Error, FieldError, Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{EventDeleted, EventUpdated};
use crate::view::{self, Event};
use crate::{EventsSettings, KIND, permissions};

const SUMMARY_LENGTH: usize = 280;
const MAX_CAPACITY: i32 = 1_000_000;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_event))
        .routes(routes!(get_event, update_event, delete_event))
}

/// Whether an event is visible beyond its author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EventStatus {
    Draft,
    Published,
}

impl From<EventStatus> for ContentState {
    fn from(status: EventStatus) -> Self {
        match status {
            EventStatus::Draft => Self::Draft,
            EventStatus::Published => Self::Published,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewEvent {
    pub title: String,
    /// Plain text. Taken from the description when absent.
    pub summary: Option<String>,
    /// Rich text; sanitized to an allowlist of formatting tags. May be empty.
    #[serde(default)]
    pub body_html: String,
    pub starts_at: DateTime<Utc>,
    /// At or after `starts_at`.
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub all_day: bool,
    /// An IANA zone name, such as `Europe/Berlin`.
    pub timezone: String,
    /// Where it happens, as free text.
    pub location: Option<String>,
    /// An `https://` link for joining online.
    pub online_url: Option<String>,
    /// How many may say they're going, 1 to 1000000; absent for no limit.
    pub capacity: Option<i32>,
    /// With `context_id`, the group's visibility may narrow this to its
    /// members.
    #[serde(default = "public")]
    #[schema(default = "public")]
    pub audience: Audience,
    /// A group to post into; the author must be allowed to post there.
    pub context_id: Option<Id>,
    /// An uploaded image; attached along with `media_ids`.
    pub cover_media_id: Option<Id>,
    /// Uploads to attach, in display order.
    #[serde(default)]
    pub media_ids: Vec<Id>,
    #[serde(default = "yes")]
    #[schema(default = true)]
    pub comments_enabled: bool,
    #[serde(default = "published")]
    #[schema(default = "published")]
    pub status: EventStatus,
}

fn public() -> Audience {
    Audience::Public
}

fn yes() -> bool {
    true
}

fn published() -> EventStatus {
    EventStatus::Published
}

/// Fields to change; omitted ones stay, and `null` clears the optional ones.
#[derive(Debug, Deserialize, ToSchema)]
pub struct EventChanges {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub body_html: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<DateTime<Utc>>)]
    pub ends_at: Option<Option<DateTime<Utc>>>,
    pub all_day: Option<bool>,
    pub timezone: Option<String>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub location: Option<Option<String>>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<String>)]
    pub online_url: Option<Option<String>>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<i32>)]
    pub capacity: Option<Option<i32>>,
    pub audience: Option<Audience>,
    #[serde(default, with = "nullable")]
    #[schema(value_type = Option<Id>)]
    pub cover_media_id: Option<Option<Id>>,
    pub media_ids: Option<Vec<Id>>,
    pub comments_enabled: Option<bool>,
    pub status: Option<EventStatus>,
}

mod nullable {
    use serde::{Deserialize, Deserializer};

    pub(super) fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

/// An event's own fields, before they're checked.
struct Fields<'a> {
    title: &'a str,
    summary: Option<&'a str>,
    body_html: &'a str,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    timezone: &'a str,
    location: Option<&'a str>,
    online_url: Option<&'a str>,
    capacity: Option<i32>,
}

/// The fields, checked and normalized.
struct Validated {
    title: String,
    summary: String,
    body: RichText,
    timezone: String,
    location: Option<String>,
    online_url: Option<String>,
}

fn valid_timezone(zone: &str) -> bool {
    (1..=64).contains(&zone.len())
        && zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'/'))
}

fn valid_url(url: &str) -> bool {
    url.len() <= 500
        && url
            .strip_prefix("https://")
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Trimmed, and `None` when blank.
fn present(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn validate(fields: &Fields<'_>) -> Result<Validated> {
    let mut errors = Vec::new();
    let title = fields.title.trim().to_owned();
    if !(1..=200).contains(&title.chars().count()) {
        errors.push(FieldError::new(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    if fields.body_html.chars().count() > 200_000 {
        errors.push(FieldError::new(
            "body_html",
            "too_long",
            "The description is too long.",
        ));
    }
    let body = sanitize(fields.body_html);
    let summary = match fields.summary.map(str::trim) {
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
    if fields.ends_at.is_some_and(|end| end < fields.starts_at) {
        errors.push(FieldError::new(
            "ends_at",
            "ends_before_start",
            "End at or after the start.",
        ));
    }
    let timezone = fields.timezone.trim().to_owned();
    if !valid_timezone(&timezone) {
        errors.push(FieldError::new(
            "timezone",
            "invalid_timezone",
            "Use a time zone name such as Europe/Berlin.",
        ));
    }
    let location = present(fields.location);
    if location.as_ref().is_some_and(|l| l.chars().count() > 300) {
        errors.push(FieldError::new(
            "location",
            "too_long",
            "Use at most 300 characters.",
        ));
    }
    let online_url = present(fields.online_url);
    if online_url.as_deref().is_some_and(|u| !valid_url(u)) {
        errors.push(FieldError::new(
            "online_url",
            "invalid_url",
            "Use an https:// link of at most 500 characters.",
        ));
    }
    if fields
        .capacity
        .is_some_and(|c| !(1..=MAX_CAPACITY).contains(&c))
    {
        errors.push(FieldError::new(
            "capacity",
            "out_of_range",
            "Use 1 to 1000000.",
        ));
    }
    if errors.is_empty() {
        Ok(Validated {
            title,
            summary,
            body,
            timezone,
            location,
            online_url,
        })
    } else {
        Err(Error::Invalid(errors))
    }
}

/// The audience the event gets: in a group, what the group allows.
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
            "Members-only events need a group.",
        )),
        None => Ok(requested),
    }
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

fn too_many(settings: &EventsSettings) -> Error {
    Error::invalid(
        "media_ids",
        "too_many",
        format!("Attach at most {}.", settings.max_attachments),
    )
}

/// The text an event is searched, tagged and checked by.
fn document(text: &Validated) -> String {
    let mut doc = format!("{}\n{}", text.title, text.summary);
    if let Some(location) = &text.location {
        doc.push('\n');
        doc.push_str(location);
    }
    doc.push('\n');
    doc.push_str(&text.body.text);
    doc
}

pub(crate) async fn load_event(
    state: &AppState,
    ctx: &ViewerCtx,
    viewer: &MaybeViewer,
    id: Id,
    with_body: bool,
) -> Result<Event> {
    let item = una_content::visible(state.db(), ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("event"));
    }
    let edit_any = viewer
        .0
        .as_ref()
        .is_some_and(|v| state.ext::<Acl>().allows(&v.roles, permissions::EDIT_ANY));
    let rows = view::rows(state, &[id]).await?;
    view::hydrate(state, ctx, rows, with_body, edit_any)
        .await?
        .pop()
        .ok_or(Error::not_found("event"))
}

/// The event, if the viewer may see it and it's an event.
pub(crate) async fn visible_event(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    let item = una_content::visible(state.db(), ctx, id).await?;
    if item.kind != KIND {
        return Err(Error::not_found("event"));
    }
    Ok(item)
}

/// Creates an event. It's published at once unless it's a draft or the
/// site reviews new events first.
#[utoipa::path(
    post, path = "/events", tag = "events", operation_id = "createEvent", request_body = NewEvent,
    responses(
        (status = 201, body = Event),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_event(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<NewEvent>,
) -> ApiResult<(StatusCode, Json<Event>)> {
    let author = viewer.require_profile()?;
    let settings = state.settings().get::<EventsSettings>();
    let text = validate(&Fields {
        title: &input.title,
        summary: input.summary.as_deref(),
        body_html: &input.body_html,
        starts_at: input.starts_at,
        ends_at: input.ends_at,
        timezone: &input.timezone,
        location: input.location.as_deref(),
        online_url: input.online_url.as_deref(),
        capacity: input.capacity,
    })?;
    let audience = resolve_audience(&state, author, input.context_id, input.audience).await?;
    let media = attachments(input.cover_media_id, &input.media_ids);
    if media.len() > settings.max_attachments as usize {
        return Err(too_many(&settings).into());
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
        || (settings.moderate_new_events && !una_social::may_moderate(&state, &viewer.roles))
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
            anonymous: false,
            context_id: input.context_id,
            audience,
            state: state_now,
            moderation,
            publish_at: None,
            comments_enabled: input.comments_enabled,
        },
    )
    .await?;
    una_media::attach(&mut tx, viewer.account_id, id, &media).await?;
    sqlx::query!(
        "INSERT INTO events (id, title, summary, body_html, body_text, cover_media_id, starts_at, ends_at,
                             all_day, timezone, location, online_url, capacity)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        id.get(),
        text.title,
        text.summary,
        text.body.html,
        text.body.text,
        input.cover_media_id.map(Id::get),
        input.starts_at,
        input.ends_at,
        input.all_day,
        text.timezone,
        text.location,
        text.online_url,
        input.capacity,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    index(&mut tx, &state, id, author, &text).await?;
    if state_now == ContentState::Published && moderation == Moderation::Approved {
        let event = ItemPublished {
            item_id: id,
            author_id: author,
            anonymous: false,
            context_id: input.context_id,
        };
        publish(&mut tx, state.ids(), &event).await?;
    }
    tx.commit().await.map_err(Error::from)?;

    let maybe = MaybeViewer(Some(viewer));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    let event = load_event(&state, &ctx, &maybe, id, true).await?;
    Ok((StatusCode::CREATED, Json(event)))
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

/// An event the viewer may see, with its description.
#[utoipa::path(
    get, path = "/events/{id}", tag = "events", operation_id = "getEvent", params(("id" = Id, Path)),
    responses((status = 200, body = Event), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_event(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Event>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    Ok(Json(load_event(&state, &ctx, &viewer, id, true).await?))
}

/// Edits an event: its author, or staff with `events.edit_any`.
#[utoipa::path(
    patch, path = "/events/{id}", tag = "events", operation_id = "updateEvent",
    params(("id" = Id, Path)), request_body = EventChanges,
    responses(
        (status = 200, body = Event),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`already_published`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_event(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(changes): Json<EventChanges>,
) -> ApiResult<Json<Event>> {
    viewer.require_profile()?;
    let maybe = MaybeViewer(Some(viewer.clone()));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    let item = visible_event(&state, &ctx, id).await?;
    if !ctx.owns(item.author_id) {
        state
            .ext::<Acl>()
            .check(&viewer.roles, permissions::EDIT_ANY)?;
    }
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("event"))?;
    let settings = state.settings().get::<EventsSettings>();

    let text_changed = changes.title.is_some()
        || changes.summary.is_some()
        || changes.body_html.is_some()
        || changes.location.is_some();
    let starts_at = changes.starts_at.unwrap_or(current.starts_at);
    let ends_at = changes.ends_at.unwrap_or(current.ends_at);
    let capacity = changes.capacity.unwrap_or(current.capacity);
    let location = changes.location.clone().unwrap_or(current.location.clone());
    let online_url = changes
        .online_url
        .clone()
        .unwrap_or(current.online_url.clone());
    let text = validate(&Fields {
        title: changes.title.as_deref().unwrap_or(&current.title),
        // A new description gives a new summary unless one comes with it.
        summary: changes
            .summary
            .as_deref()
            .or(if changes.body_html.is_some() {
                None
            } else {
                Some(&current.summary)
            }),
        body_html: changes.body_html.as_deref().unwrap_or(&current.body_html),
        starts_at,
        ends_at,
        timezone: changes.timezone.as_deref().unwrap_or(&current.timezone),
        location: location.as_deref(),
        online_url: online_url.as_deref(),
        capacity,
    })?;
    let audience = match changes.audience {
        Some(requested) => {
            resolve_audience(&state, item.author_id, item.context_id, requested).await?
        }
        None => current.audience,
    };
    let cover = changes.cover_media_id.unwrap_or(current.cover_media_id);
    let new_state = changes.status.map(ContentState::from).unwrap_or(item.state);
    let was_published = item.published_at.is_some();
    if was_published && new_state == ContentState::Draft {
        return Err(Error::conflict("already_published").into());
    }

    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    if let Some(media) = &changes.media_ids {
        let all = attachments(cover, media);
        if all.len() > settings.max_attachments as usize {
            return Err(too_many(&settings).into());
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
        if keep.len() > settings.max_attachments as usize {
            return Err(too_many(&settings).into());
        }
        una_media::replace_attachments(&mut tx, viewer.account_id, id, &keep).await?;
    }
    sqlx::query!(
        "UPDATE events SET title = $2, summary = $3, body_html = $4, body_text = $5, cover_media_id = $6,
                           starts_at = $7, ends_at = $8, all_day = $9, timezone = $10, location = $11,
                           online_url = $12, capacity = $13
         WHERE id = $1",
        id.get(),
        text.title,
        text.summary,
        text.body.html,
        text.body.text,
        cover.map(Id::get),
        starts_at,
        ends_at,
        changes.all_day.unwrap_or(current.all_day),
        text.timezone,
        text.location,
        text.online_url,
        capacity,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    sqlx::query!(
        "UPDATE content SET audience = $2, comments_enabled = $3, updated_at = now() WHERE id = $1",
        id.get(),
        audience as Audience,
        changes.comments_enabled.unwrap_or(current.comments_enabled),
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
        index(&mut tx, &state, id, item.author_id, &text).await?;
    }
    if !was_published
        && new_state == ContentState::Published
        && item.moderation == Moderation::Approved
        && !held
    {
        let event = ItemPublished {
            item_id: id,
            author_id: item.author_id,
            anonymous: false,
            context_id: item.context_id,
        };
        publish(&mut tx, state.ids(), &event).await?;
    } else {
        publish(&mut tx, state.ids(), &EventUpdated { event_id: id }).await?;
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(load_event(&state, &ctx, &maybe, id, true).await?))
}

/// Deletes an event: its author, a moderator of the group it's in, or
/// staff with `events.delete_any`.
#[utoipa::path(
    delete, path = "/events/{id}", tag = "events", operation_id = "deleteEvent", params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_event(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = visible_event(&state, &ctx, id).await?;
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
    publish(&mut tx, state.ids(), &EventDeleted { event_id: id }).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}
