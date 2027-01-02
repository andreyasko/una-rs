use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::html::{RichText, is_excerpt, sanitize_within};
use una_content::{Audience, ContentState, ItemPublished, NewContent, ViewerCtx};
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use una_kernel::{AppState, publish};
use una_social::kind;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{EventDeleted, EventUpdated};
use crate::view::{self, Event};
use crate::{EventsSettings, KIND, SPEC, permissions};

const SUMMARY_LENGTH: usize = 280;
/// Characters of HTML, as sent and as kept.
const MAX_BODY: usize = 200_000;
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
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<DateTime<Utc>>)]
    pub ends_at: Option<Option<DateTime<Utc>>>,
    pub all_day: Option<bool>,
    pub timezone: Option<String>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub location: Option<Option<String>>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub online_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<i32>)]
    pub capacity: Option<Option<i32>>,
    pub audience: Option<Audience>,
    /// With the audience `selected`: friends of the author to show it to,
    /// in place of those picked before. Omitted: the picks stay.
    pub selected_profiles: Option<Vec<Id>>,
    /// With the audience `selected`: roles whose holders see it, in place
    /// of those picked before. Omitted: the picks stay.
    pub selected_roles: Option<Vec<String>>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<Id>)]
    pub cover_media_id: Option<Option<Id>>,
    pub media_ids: Option<Vec<Id>>,
    pub comments_enabled: Option<bool>,
    pub status: Option<EventStatus>,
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
pub struct Validated {
    title: String,
    summary: String,
    body: RichText,
    timezone: String,
    location: Option<String>,
    online_url: Option<String>,
}

/// Whether `zone` could be a time zone's name. That it is one is asked for
/// a zone someone gives ([`known_timezone`]).
fn valid_timezone(zone: &str) -> bool {
    (1..=64).contains(&zone.len())
        && zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'/'))
}

/// The time zone of that name, as the tz database spells it, older names
/// included (browsers still report `Asia/Calcutta`). The database is the
/// binary's own: the one Postgres uses may leave the older names out, by
/// how its host packages them.
fn known_timezone(zone: &str) -> Result<String> {
    // Names the database holds that aren't places' zones: no browser takes them.
    const NOT_ZONES: [&str; 4] = ["Factory", "Etc/Unknown", "localtime", "posixrules"];
    jiff::tz::TimeZoneDatabase::bundled()
        .get(zone)
        .ok()
        .and_then(|found| found.iana_name().map(str::to_owned))
        .filter(|name| !NOT_ZONES.contains(&name.as_str()))
        .ok_or_else(|| {
            Error::invalid(
                "timezone",
                "invalid_timezone",
                "Use a time zone name such as Europe/Berlin.",
            )
        })
}

fn valid_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Trimmed, and `None` when blank.
fn present(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn validate(fields: &Fields<'_>) -> std::result::Result<Validated, Vec<FieldError>> {
    let mut errors = Vec::new();
    let title = fields.title.trim().to_owned();
    if !(1..=200).contains(&title.chars().count()) {
        errors.push(FieldError::new(
            "title",
            "invalid_length",
            "Use 1 to 200 characters.",
        ));
    }
    let body = sanitize_within(fields.body_html, MAX_BODY);
    if body.is_none() {
        errors.push(FieldError::new(
            "body_html",
            "too_long",
            "The description is too long.",
        ));
    }
    let body = body.unwrap_or_default();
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
            "https_required",
            "Use a whole https:// link.",
        ));
    } else if online_url.as_ref().is_some_and(|u| u.len() > 500) {
        errors.push(FieldError::new(
            "online_url",
            "too_long",
            "Use at most 500 characters.",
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
        Err(errors)
    }
}

/// A new event that has passed its own rules, its text normalized.
pub struct CheckedEvent {
    input: NewEvent,
    text: Validated,
}

impl Validate for NewEvent {
    type Checked = CheckedEvent;

    fn validate(self) -> std::result::Result<CheckedEvent, Vec<FieldError>> {
        let text = validate(&Fields {
            title: &self.title,
            summary: self.summary.as_deref(),
            body_html: &self.body_html,
            starts_at: self.starts_at,
            ends_at: self.ends_at,
            timezone: &self.timezone,
            location: self.location.as_deref(),
            online_url: self.online_url.as_deref(),
            capacity: self.capacity,
        })?;
        Ok(CheckedEvent { input: self, text })
    }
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
    id: Id,
    with_body: bool,
) -> Result<Event> {
    let opened = kind::opened(state, ctx, &SPEC, id).await?;
    let rows = view::rows(state, &[id]).await?;
    let mut event = view::hydrate(state, ctx, rows, with_body)
        .await?
        .pop()
        .ok_or(Error::not_found("event"))?;
    if !opened.take_part {
        una_social::rows::for_reading(&mut event.actions, crate::rows::TAKING_PART);
    }
    Ok(event)
}

/// The event, if the viewer may see it and it's an event.
pub(crate) async fn visible_event(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    kind::visible(state, ctx, &SPEC, id).await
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
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(CheckedEvent { input, mut text }): Valid<NewEvent>,
) -> ApiResult<(StatusCode, Json<Event>)> {
    let author = viewer.require_profile()?;
    text.timezone = known_timezone(&text.timezone)?;
    let settings = state.settings().get::<EventsSettings>();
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
    let media = una_media::with_cover(input.cover_media_id, &input.media_ids);
    una_media::check_count(media.len(), settings.max_attachments)?;
    let id = state.new_id()?;
    let state_now: ContentState = input.status.into();
    let mut tx = state.db().rw().begin().await?;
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
            review_new: settings.moderate_new_events,
        },
    )
    .await?;
    let new = NewContent {
        kind: KIND,
        author_id: author,
        anonymous: false,
        context_id: input.context_id,
        audience: shared.audience,
        state: state_now,
        moderation,
        publish_at: None,
        comments_enabled: input.comments_enabled,
    };
    una_content::insert(&mut tx, id, &new).await?;
    una_content::insert_picks(&mut tx, id, &shared.picks).await?;
    una_media::attach_with_cover(&mut tx, viewer.account_id, id, input.cover_media_id, &media)
        .await?;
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
    .await?;
    index(&mut tx, &state, id, author, &text).await?;
    una_content::announce(&mut tx, &state, id, &new).await?;
    tx.commit().await?;

    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let event = load_event(&state, &ctx, id, true).await?;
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
    get, path = "/events/{id}", tag = "events", operation_id = "getEvent", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = Event), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_event(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Event>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    Ok(Json(load_event(&state, &ctx, id, true).await?))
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
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = visible_event(&state, &ctx, id).await?;
    kind::require_edit(&state, &viewer, &ctx, &SPEC, &item).await?;
    let current = view::rows(&state, &[id])
        .await?
        .pop()
        .ok_or(Error::not_found("event"))?;
    let edit = EventEdit::check(&state, &item, &current, &changes).await?;
    let mut tx = state.db().rw().begin().await?;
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
    Ok(Json(load_event(&state, &ctx, id, true).await?))
}

/// The summary the event's author wrote. `None` for one that is only the
/// start of its description: an edit makes that anew from the description it saves.
fn own_summary(current: &view::Row) -> Option<&str> {
    let made = is_excerpt(&current.body_html, &current.summary, SUMMARY_LENGTH);
    (!made).then_some(&*current.summary)
}

/// An event's fields after an edit, checked.
struct EventEdit {
    text_changed: bool,
    text: Validated,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    capacity: Option<i32>,
    shared: Option<kind::Shared>,
    cover: Option<Id>,
}

impl EventEdit {
    async fn check(
        state: &AppState,
        item: &una_content::ContentMeta,
        current: &view::Row,
        changes: &EventChanges,
    ) -> Result<Self> {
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
        let mut text = validate(&Fields {
            title: changes.title.as_deref().unwrap_or(&current.title),
            summary: changes.summary.as_deref().or_else(|| own_summary(current)),
            body_html: changes.body_html.as_deref().unwrap_or(&current.body_html),
            starts_at,
            ends_at,
            timezone: changes.timezone.as_deref().unwrap_or(&current.timezone),
            location: location.as_deref(),
            online_url: online_url.as_deref(),
            capacity,
        })
        .map_err(Error::Invalid)?;
        // One it has from before stays, so that the event can be edited.
        if text.timezone != current.timezone {
            text.timezone = known_timezone(&text.timezone)?;
        }
        let shared = kind::resolve_change(
            state,
            &SPEC,
            item,
            changes.audience,
            changes.selected_profiles.as_deref(),
            changes.selected_roles.as_deref(),
        )
        .await?;
        let asked = changes.status.map(ContentState::from);
        if item.published_at.is_some() && asked == Some(ContentState::Draft) {
            return Err(Error::conflict("already_published"));
        }
        Ok(Self {
            text_changed,
            text,
            starts_at,
            ends_at,
            capacity,
            shared,
            cover: changes.cover_media_id.unwrap_or(current.cover_media_id),
        })
    }
}

/// An edit about to be saved: the item as the checks read it and as it is
/// held now, what was asked, and what checking made of it.
struct Editing<'a> {
    read: &'a una_content::ContentMeta,
    now: &'a una_content::ContentMeta,
    current: &'a view::Row,
    changes: &'a EventChanges,
    edit: &'a EventEdit,
}

/// Writes a checked edit: attachments, the event's and its item's rows,
/// the spam check and search text when its text changed, and the event.
async fn save_edit(
    tx: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: ClientIp,
    editing: Editing<'_>,
) -> Result<()> {
    let Editing {
        read,
        now,
        current,
        changes,
        edit,
    } = editing;
    let id = now.id;
    let settings = state.settings().get::<EventsSettings>();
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
    let text = &edit.text;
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
        edit.cover.map(Id::get),
        edit.starts_at,
        edit.ends_at,
        changes.all_day.unwrap_or(current.all_day),
        text.timezone,
        text.location,
        text.online_url,
        edit.capacity,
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
    let mut held = false;
    if edit.text_changed {
        held = kind::check_edit(&mut *tx, state, viewer, ip.0, &SPEC, id, &document(text)).await?;
        index(&mut *tx, state, id, now.author_id, text).await?;
    }
    if now.first_published_by(saved, held) {
        publish(&mut *tx, state.ids(), &ItemPublished::of(now)).await?;
    } else {
        publish(&mut *tx, state.ids(), &EventUpdated { event_id: id }).await?;
    }
    Ok(())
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
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (_, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let item = visible_event(&state, &ctx, id).await?;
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
    publish(&mut tx, state.ids(), &EventDeleted { event_id: id }).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(body: &str) -> Vec<String> {
        let now = Utc::now();
        let fields = Fields {
            title: "Title",
            summary: None,
            body_html: body,
            starts_at: now,
            ends_at: None,
            timezone: "Europe/Berlin",
            location: None,
            online_url: None,
            capacity: None,
        };
        let errors = validate(&fields).err().unwrap_or_default();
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
    }
}
