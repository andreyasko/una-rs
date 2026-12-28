//! The event as clients see it, loaded for many events in a fixed number
//! of queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_identity::row_actions::{EVENT_ROW, RowAction, lists};
use una_kernel::AppState;
use una_media::Media;
use una_social::kind::{self, Needs, Subject};
use utoipa::ToSchema;

use crate::SPEC;

use crate::attendance::RsvpStatus;
use crate::rows::Facts;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct EventStats {
    pub comments: i32,
    pub reactions: i32,
    pub views: i64,
}

/// What the viewer did with an event and may do.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct EventViewer {
    /// Their answer, if they gave one.
    pub rsvp: Option<RsvpStatus>,
    /// Their reaction, if any.
    pub reaction: Option<String>,
    pub favorited: bool,
    pub can_react: bool,
    /// The event takes comments and the viewer may comment.
    pub can_comment: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Event {
    pub id: Id,
    pub title: String,
    pub summary: String,
    /// Sanitized HTML, possibly empty. Only on single-event responses.
    pub body_html: Option<String>,
    pub author: Option<Profile>,
    /// The group it was posted in.
    pub context_id: Option<Id>,
    pub audience: Audience,
    /// With the audience `selected`, who it is shown to: for its author
    /// and staff alone, `null` for everyone else.
    pub selected: Option<una_social::kind::Selected>,
    pub state: ContentState,
    pub moderation: Moderation,
    pub cover: Option<Media>,
    pub media: Vec<Media>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    /// The times' dates matter, not their hours.
    pub all_day: bool,
    /// The IANA zone to show the times in, such as `Europe/Berlin`.
    pub timezone: String,
    pub location: Option<String>,
    pub online_url: Option<String>,
    /// How many may be going; absent for no limit.
    pub capacity: Option<i32>,
    pub going_count: i32,
    pub comments_enabled: bool,
    pub featured: bool,
    pub stats: EventStats,
    /// Absent for guests.
    pub viewer: Option<EventViewer>,
    /// What the row's menu (`event_row`, which Studio edits) offers the
    /// viewer, in its order: none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) struct Row {
    pub(crate) id: Id,
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) body_html: String,
    pub(crate) cover_media_id: Option<Id>,
    pub(crate) starts_at: DateTime<Utc>,
    pub(crate) ends_at: Option<DateTime<Utc>>,
    pub(crate) all_day: bool,
    pub(crate) timezone: String,
    pub(crate) location: Option<String>,
    pub(crate) online_url: Option<String>,
    pub(crate) capacity: Option<i32>,
    pub(crate) going_count: i32,
    pub(crate) author_id: Id,
    pub(crate) context_id: Option<Id>,
    pub(crate) audience: Audience,
    pub(crate) state: ContentState,
    pub(crate) moderation: Moderation,
    pub(crate) comments_enabled: bool,
    pub(crate) featured: bool,
    pub(crate) published_at: Option<DateTime<Utc>>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
    pub(crate) comments: i32,
    pub(crate) reactions: i32,
    pub(crate) views: i64,
}

impl Row {
    fn subject(&self) -> Subject {
        Subject {
            id: self.id,
            author_id: self.author_id,
            context_id: self.context_id,
            audience: self.audience,
        }
    }
}

/// Rows for `ids`, in the order given; ids that don't exist are skipped.
/// Callers have already checked visibility.
pub(crate) async fn rows(state: &AppState, ids: &[Id]) -> Result<Vec<Row>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        Row,
        r#"SELECT e.id AS "id: Id", e.title, e.summary, e.body_html, e.cover_media_id AS "cover_media_id: Id",
                  e.starts_at, e.ends_at, e.all_day, e.timezone, e.location, e.online_url, e.capacity, e.going_count,
                  c.author_id AS "author_id: Id", c.context_id AS "context_id: Id", c.audience AS "audience: Audience",
                  c.state AS "state: ContentState", c.moderation AS "moderation: Moderation", c.comments_enabled,
                  c.featured_at IS NOT NULL AS "featured!", c.published_at, c.created_at, c.updated_at,
                  s.comments, s.reactions, s.views
           FROM events e JOIN content c ON c.id = e.id JOIN content_stats s ON s.content_id = e.id
           WHERE e.id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?;
    kind::in_order(&mut rows, ids, |r| r.id);
    Ok(rows)
}

/// The acting profile's answers to `ids`.
async fn answers(state: &AppState, ctx: &ViewerCtx, ids: &[Id]) -> Result<HashMap<Id, RsvpStatus>> {
    let Some(me) = ctx.acting else {
        return Ok(HashMap::new());
    };
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT event_id AS "event_id: Id", status AS "status: RsvpStatus"
           FROM event_attendees WHERE profile_id = $1 AND event_id = ANY($2)"#,
        me.get(),
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(rows.into_iter().map(|r| (r.event_id, r.status)).collect())
}

/// Turns rows into events with authors, media and the viewer's answers, in
/// a fixed number of queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_body: bool,
) -> Result<Vec<Event>> {
    let subjects: Vec<Subject> = rows.iter().map(Row::subject).collect();
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let needs = Needs {
        media: true,
        ..Needs::default()
    };
    let (mut loaded, answers) = futures::try_join!(
        kind::load(state, ctx, &subjects, &[], needs),
        answers(state, ctx, &ids),
    )?;
    let menu = una_social::rows::Menu::new(state, ctx, EVENT_ROW, lists::EVENTS);
    let now = state.clock().now();
    let suspended = una_acl::RoleSet::from_names(ctx.roles.iter().cloned()).suspended();

    Ok(rows
        .into_iter()
        .map(|r| {
            let subject = r.subject();
            let (cover, media) = una_media::split_cover(loaded.media(r.id), r.cover_media_id);
            let item = loaded.viewer(&SPEC, &subject, r.comments_enabled);
            let rsvp = answers.get(&r.id).copied();
            let actions = match &item {
                Some(v) if !menu.offered.is_empty() => {
                    let own = loaded.owns(&subject);
                    let facts = Facts {
                        item: menu.facts(v, own, r.featured),
                        rsvp,
                        suspended,
                        state: r.state,
                        ends: r.ends_at.unwrap_or(r.starts_at),
                        now,
                        capacity: r.capacity,
                        going_count: r.going_count,
                    };
                    menu.decide(&facts, r.id, own)
                }
                _ => Vec::new(),
            };
            let viewer = item.map(|v| EventViewer {
                rsvp,
                reaction: v.reaction,
                favorited: v.favorited,
                can_react: v.can_react,
                can_comment: v.can_comment,
                can_edit: v.can_edit,
                can_delete: v.can_delete,
            });
            Event {
                id: r.id,
                title: r.title,
                summary: r.summary,
                body_html: with_body.then_some(r.body_html),
                author: loaded.profile(r.author_id),
                context_id: r.context_id,
                audience: r.audience,
                selected: loaded.selected(r.id),
                state: r.state,
                moderation: r.moderation,
                cover,
                media,
                starts_at: r.starts_at,
                ends_at: r.ends_at,
                all_day: r.all_day,
                timezone: r.timezone,
                location: r.location,
                online_url: r.online_url,
                capacity: r.capacity,
                going_count: r.going_count,
                comments_enabled: r.comments_enabled,
                featured: r.featured,
                stats: EventStats {
                    comments: r.comments,
                    reactions: r.reactions,
                    views: r.views,
                },
                viewer,
                actions,
                published_at: r.published_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
