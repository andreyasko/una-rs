//! The event as clients see it, loaded for many events in a fixed number
//! of queries.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use una_content::{Audience, ContentState, Moderation, ViewerCtx};
use una_core::{Id, Result};
use una_identity::Profile;
use una_kernel::AppState;
use una_media::Media;
use una_social::ViewerMarks;
use utoipa::ToSchema;

use crate::attendance::RsvpStatus;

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_html: Option<String>,
    pub author: Option<Profile>,
    /// The group it was posted in.
    pub context_id: Option<Id>,
    pub audience: Audience,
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
    let order: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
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
/// four queries.
pub(crate) async fn hydrate(
    state: &AppState,
    ctx: &ViewerCtx,
    rows: Vec<Row>,
    with_body: bool,
    can_edit_any: bool,
) -> Result<Vec<Event>> {
    let author_ids: Vec<Id> = rows.iter().map(|r| r.author_id).collect();
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let contexts = state.ext::<una_content::Contexts>();
    let (authors, mut media, marks, answers, moderated) = futures::try_join!(
        una_identity::load_profiles_by_ids(state, &author_ids),
        una_media::for_content(state, &ids),
        ViewerMarks::load(state, ctx, &ids),
        answers(state, ctx, &ids),
        contexts.moderated(state, ctx, rows.iter().map(|r| r.context_id)),
    )?;
    let authors: HashMap<Id, Profile> = authors.into_iter().map(|p| (p.id, p)).collect();
    let delete_any = state.ext::<una_acl::Acl>().allows(
        &una_acl::RoleSet::from_names(ctx.roles.iter().cloned()),
        crate::permissions::DELETE_ANY,
    );

    Ok(rows
        .into_iter()
        .map(|r| {
            let owner = ctx.owns(r.author_id);
            let attached = media.remove(&r.id).unwrap_or_default();
            let cover = r
                .cover_media_id
                .and_then(|cover| attached.iter().find(|m| m.id == cover).cloned());
            let viewer = marks
                .viewer(
                    r.id,
                    r.comments_enabled,
                    owner || can_edit_any,
                    owner || delete_any || r.context_id.is_some_and(|c| moderated.contains(&c)),
                )
                .map(|v| EventViewer {
                    rsvp: answers.get(&r.id).copied(),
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
                author: authors.get(&r.author_id).cloned(),
                context_id: r.context_id,
                audience: r.audience,
                state: r.state,
                moderation: r.moderation,
                cover,
                media: attached
                    .into_iter()
                    .filter(|m| Some(m.id) != r.cover_media_id)
                    .collect(),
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
                published_at: r.published_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }
        })
        .collect())
}
