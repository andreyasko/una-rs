//! Who is in a conversation, a page at a time, and the direct conversation
//! with someone, found without making it.

use std::collections::HashMap;

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{Profile, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::conversations::membership;
use crate::view::{self, Conversation, ConversationRole};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(find_direct))
        .routes(routes!(list_members))
}

/// The direct conversation the viewer has with a profile, hidden or not,
/// as `getConversation` answers it; `404` when they have none. Nothing is
/// made: `startConversation` makes it with its first message. Sending into
/// one the viewer hid shows it again.
#[utoipa::path(
    get, path = "/conversations/direct/{profile_id}", tag = "messages", operation_id = "findDirectConversation",
    params(("profile_id" = Id, Path, description = "The other member.")),
    responses(
        (status = 200, body = Conversation),
        (status = 404, description = "The two have no direct conversation.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn find_direct(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(profile): Path<Id>,
) -> ApiResult<Json<Conversation>> {
    let me = viewer.require_profile()?;
    if profile == me {
        return Err(Error::not_found("conversation").into());
    }
    let id = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM conversations
           WHERE kind = 'direct' AND direct_low = $1 AND direct_high = $2"#,
        me.min(profile).get(),
        me.max(profile).get(),
    )
    .fetch_optional(state.db().ro())
    .await
    .map_err(Error::from)?
    .ok_or(Error::not_found("conversation"))?;
    Ok(Json(view::one(&state, me, id).await?))
}

/// A current member of a conversation.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationMember {
    pub profile: Profile,
    /// A group conversation's owner; everyone else, and everyone in a talk,
    /// is a member.
    pub role: ConversationRole,
    /// Deletes others' messages: a group conversation's owner, or a
    /// moderator of a talk's group or event.
    pub moderator: bool,
    pub joined_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

/// A conversation's current members, the first to join first, for its
/// members (`Conversation.members` shows ten). `404` for anyone else.
#[utoipa::path(
    get, path = "/conversations/{id}/members", tag = "messages", operation_id = "listConversationMembers",
    params(("id" = Id, Path), PageRequest),
    responses(
        (status = 200, body = Page<ConversationMember>),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_members(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<ConversationMember>>> {
    let me = viewer.require_profile()?;
    let after: Option<Cursor> = request.after()?;
    let mut conn = state.db().ro().acquire().await.map_err(Error::from)?;
    membership(&mut conn, id, me, false).await?;
    let rows = sqlx::query!(
        r#"SELECT profile_id AS "profile_id!: Id", role AS "role!: ConversationRole",
                  joined_at AS "joined_at!",
                  coalesce(messages_moderator(conversation_id, profile_id), false) AS "moderator!"
           FROM conversation_members
           WHERE conversation_id = $1 AND left_at IS NULL
             AND (joined_at, profile_id) > (COALESCE($2::timestamptz, '-infinity'), $3)
           ORDER BY joined_at, profile_id LIMIT $4"#,
        id.get(),
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MIN, |c| c.1.get()),
        request.fetch_limit(),
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(Error::from)?;
    drop(conn);
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor(r.joined_at, r.profile_id));
    let ids: Vec<Id> = page.items.iter().map(|r| r.profile_id).collect();
    let profiles: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(&state, &ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let items = page
        .items
        .into_iter()
        .filter_map(|r| {
            Some(ConversationMember {
                profile: profiles.get(&r.profile_id)?.clone(),
                role: r.role,
                moderator: r.moderator,
                joined_at: r.joined_at,
            })
        })
        .collect();
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}
