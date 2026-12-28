//! Who's going: UNA's "join", as answers that need no approval. A
//! `capacity` caps who's going; `going_count` on the event follows the
//! rows through a trigger, in the same transaction.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_content::{ContentState, ViewerCtx};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use una_kernel::{AppState, Enqueue, Job, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::{load_event, visible_event};
use crate::events::AttendanceChanged;
use crate::view::Event;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(answer, withdraw))
        .routes(routes!(list_attendees))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "event_rsvp", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[schema(as = EventRsvpStatus)]
pub enum RsvpStatus {
    Going,
    Maybe,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EventRsvp {
    pub status: RsvpStatus,
}

/// Someone who answered an event.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct EventAttendee {
    pub profile: Profile,
    pub status: RsvpStatus,
    /// When they first answered.
    pub created_at: DateTime<Utc>,
}

pub type Attendee = EventAttendee;

/// The event the viewer may answer: one they may see, that's published and
/// not over yet.
async fn answerable(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
) -> una_core::Result<una_content::ContentMeta> {
    // Answering is taking part: an event staff read through report access
    // or an elevation isn't one they answer.
    let item = una_social::kind::visible_to_take_part(state, ctx, &crate::SPEC, id).await?;
    if item.state != ContentState::Published {
        return Err(Error::conflict("event_not_published"));
    }
    Ok(item)
}

/// Says the acting profile is going to an event, or may go. Answering
/// again changes the answer.
#[utoipa::path(
    put, path = "/events/{id}/rsvp", tag = "events", operation_id = "rsvpEvent",
    params(("id" = Id, Path)), request_body = EventRsvp,
    responses(
        (status = 200, body = Event),
        (status = 403, description = "`profile_required` or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`event_full`, `event_ended` or `event_not_published`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn answer(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(input): Json<EventRsvp>,
) -> ApiResult<Json<Event>> {
    viewer.roles.check_not_suspended()?;
    let me = viewer.require_profile()?;
    let maybe = MaybeViewer(Some(viewer));
    let ctx = ViewerCtx::load(&state, &maybe).await?;
    answerable(&state, &ctx, id).await?;

    let mut tx = state.db().rw().begin().await?;
    // Answers to one event wait for each other, so two can't both take
    // the last place.
    let event = sqlx::query!(
        r#"SELECT e.capacity, e.going_count, coalesce(e.ends_at, e.starts_at) AS "ends!",
                  a.status AS "current?: RsvpStatus"
           FROM events e LEFT JOIN event_attendees a ON a.event_id = e.id AND a.profile_id = $2
           WHERE e.id = $1
           FOR UPDATE OF e"#,
        id.get(),
        me.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("event"))?;
    if event.ends < state.clock().now() {
        return Err(Error::conflict("event_ended").into());
    }
    if event.current == Some(input.status) {
        drop(tx);
        return Ok(Json(load_event(&state, &ctx, id, true).await?));
    }
    if input.status == RsvpStatus::Going
        && let Some(capacity) = event.capacity
    {
        let others = event.going_count - i32::from(event.current == Some(RsvpStatus::Going));
        if others >= capacity {
            return Err(Error::conflict("event_full").into());
        }
    }
    sqlx::query!(
        "INSERT INTO event_attendees (event_id, profile_id, status) VALUES ($1, $2, $3)
         ON CONFLICT (event_id, profile_id) DO UPDATE SET status = EXCLUDED.status",
        id.get(),
        me.get(),
        input.status as RsvpStatus,
    )
    .execute(&mut *tx)
    .await?;
    let changed = AttendanceChanged {
        event_id: id,
        profile_id: me,
        status: Some(input.status),
    };
    publish(&mut tx, state.ids(), &changed).await?;
    tx.commit().await?;
    Ok(Json(load_event(&state, &ctx, id, true).await?))
}

/// Withdraws the acting profile's answer, if it gave one: `204` either way,
/// also for an event it can't see or that isn't there.
#[utoipa::path(
    delete, path = "/events/{id}/rsvp", tag = "events", operation_id = "withdrawEventRsvp",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`profile_required`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn withdraw(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let me = viewer.require_profile()?;
    // Whoever left the group or lost the audience still gives up their
    // place, so nothing asks whether they see the event; the answer is the
    // same whether or not there is one.
    let mut tx = state.db().rw().begin().await?;
    take_back(&mut tx, &state, id, me).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes back `profile`'s answer to `event`, if it gave one: the event's
/// count and its talk follow.
async fn take_back(
    conn: &mut PgConnection,
    state: &AppState,
    event: Id,
    profile: Id,
) -> una_core::Result<()> {
    let removed = sqlx::query!(
        "DELETE FROM event_attendees WHERE event_id = $1 AND profile_id = $2",
        event.get(),
        profile.get(),
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if removed > 0 {
        let changed = AttendanceChanged {
            event_id: event,
            profile_id: profile,
            status: None,
        };
        publish(conn, state.ids(), &changed).await?;
    }
    Ok(())
}

/// Answers handled per run of [`ForgetAttendee`] before it queues the rest.
const FORGET_BATCH: i64 = 200;

/// A deleted profile's answers, gone once it is (alone or with its
/// account), as its memberships of groups are: each the way taking it back
/// goes, so its place is free. Run again, there is nothing left.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct ForgetAttendee {
    pub profile_id: Id,
}

impl Job for ForgetAttendee {
    const KIND: &'static str = "events.forget_attendee";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let profile = self.profile_id;
        let events = sqlx::query_scalar!(
            r#"SELECT event_id AS "event_id: Id" FROM event_attendees
               WHERE profile_id = $1 ORDER BY event_id LIMIT $2"#,
            profile.get(),
            FORGET_BATCH,
        )
        .fetch_all(state.db().rw())
        .await?;
        for event in &events {
            let mut tx = state.db().rw().begin().await?;
            take_back(&mut tx, &state, *event, profile).await?;
            tx.commit().await?;
        }
        if events.len() as i64 == FORGET_BATCH {
            let mut tx = state.db().rw().begin().await?;
            Enqueue::new(&self)?.send(&mut tx, state.ids()).await?;
            tx.commit().await?;
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AttendeesQuery {
    /// Only those with this answer.
    pub status: Option<RsvpStatus>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Keyset position: when they answered, and who.
#[derive(Debug, Serialize, Deserialize)]
struct Cursor {
    t: DateTime<Utc>,
    id: Id,
}

/// Who answered an event, in the order they answered. Those the acting
/// profile blocks or is blocked by are left out, but for staff.
#[utoipa::path(
    get, path = "/events/{id}/attendees", tag = "events", operation_id = "listEventAttendees", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), AttendeesQuery),
    responses(
        (status = 200, body = Page<EventAttendee>),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_attendees(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<AttendeesQuery>,
) -> ApiResult<Json<Page<EventAttendee>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    visible_event(&state, &ctx, id).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT profile_id AS "profile_id: Id", status AS "status: RsvpStatus", created_at
           FROM event_attendees a
           WHERE event_id = $1 AND ($2::event_rsvp IS NULL OR status = $2)
             AND (created_at, profile_id) > (COALESCE($3::timestamptz, '-infinity'), $4)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $6 AND b.blocked_id = a.profile_id)
                                                    OR (b.blocker_id = a.profile_id AND b.blocked_id = $6))
           ORDER BY created_at, profile_id
           LIMIT $5"#,
        id.get(),
        query.status as Option<RsvpStatus>,
        after.as_ref().map(|c| c.t),
        after.as_ref().map_or(0, |c| c.id.get()),
        request.fetch_limit(),
        ctx.acting.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor {
        t: r.created_at,
        id: r.profile_id,
    });
    let ids: Vec<Id> = page.items.iter().map(|r| r.profile_id).collect();
    let mut profiles: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(&state, &ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let items = page
        .items
        .into_iter()
        .filter_map(|r| {
            profiles.remove(&r.profile_id).map(|profile| EventAttendee {
                profile,
                status: r.status,
                created_at: r.created_at,
            })
        })
        .collect();
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}
