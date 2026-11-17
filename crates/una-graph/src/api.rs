use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::{
    FieldAudience, Looker, MaybeViewer, Profile, ProfileKind, ProfileStatus, Ties, Viewer,
};
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{Befriended, Blocked, Followed, FriendRequested, Unfollowed};
use crate::{CONNECT, blocked_either, bump_pair};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(follow, unfollow))
        .routes(routes!(befriend, unfriend))
        .routes(routes!(block, unblock))
        .routes(routes!(mute, unmute))
        .routes(routes!(connections))
        .routes(routes!(followers))
        .routes(routes!(following_list))
        .routes(routes!(friends))
        .routes(routes!(friend_requests))
}

/// The acting profile, allowed to connect, and an active person or
/// organization to connect with.
async fn parties(state: &AppState, viewer: &Viewer, target: Id) -> Result<(Id, Profile)> {
    let actor = viewer.require_profile()?;
    state
        .ext::<Acl>()
        .consume(state.db(), viewer.account_id, &viewer.roles, CONNECT)
        .await?;
    let target = connectable(state, target).await?;
    if target.id == actor {
        return Err(Error::invalid("id", "self", "That's your own profile."));
    }
    Ok((actor, target))
}

async fn connectable(state: &AppState, id: Id) -> Result<Profile> {
    una_identity::load_profile(state.db(), id)
        .await?
        .filter(|p| p.kind != ProfileKind::Group && p.status == ProfileStatus::Active)
        .ok_or(Error::not_found("profile"))
}

/// A profile whose connections the viewer may list: one its `visible_to`
/// reaches, or `403 profile_restricted`. The profile is read either way;
/// only someone signed in asking about one that isn't public costs a
/// query more, for their ties to it.
async fn listable(state: &AppState, viewer: &MaybeViewer, id: Id) -> Result<()> {
    let profile = connectable(state, id).await?;
    una_identity::require_view(state, viewer, &profile).await
}

async fn insert_follow(
    conn: &mut PgConnection,
    state: &AppState,
    follower: Id,
    followee: Id,
) -> Result<()> {
    let inserted = sqlx::query!(
        "INSERT INTO follows (follower_id, followee_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        follower.get(),
        followee.get(),
    )
    .execute(&mut *conn)
    .await?;
    if inserted.rows_affected() == 1 {
        bump_pair(conn, (follower, (0, 1, 0)), (followee, (1, 0, 0))).await?;
        publish(
            conn,
            state.ids(),
            &Followed {
                follower_id: follower,
                followee_id: followee,
            },
        )
        .await?;
    }
    Ok(())
}

async fn delete_follow(
    conn: &mut PgConnection,
    state: &AppState,
    follower: Id,
    followee: Id,
) -> Result<()> {
    let deleted = sqlx::query!(
        "DELETE FROM follows WHERE follower_id = $1 AND followee_id = $2",
        follower.get(),
        followee.get(),
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        bump_pair(conn, (follower, (0, -1, 0)), (followee, (-1, 0, 0))).await?;
        publish(
            conn,
            state.ids(),
            &Unfollowed {
                follower_id: follower,
                followee_id: followee,
            },
        )
        .await?;
    }
    Ok(())
}

async fn delete_friendship(conn: &mut PgConnection, a: Id, b: Id) -> Result<()> {
    let deleted = sqlx::query!(
        "DELETE FROM friendships WHERE a_id = LEAST($1::bigint, $2::bigint) AND b_id = GREATEST($1::bigint, $2::bigint)",
        a.get(),
        b.get(),
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        bump_pair(conn, (a, (0, 0, -1)), (b, (0, 0, -1))).await?;
    }
    sqlx::query!(
        "DELETE FROM friend_requests WHERE (from_id = $1 AND to_id = $2) OR (from_id = $2 AND to_id = $1)",
        a.get(),
        b.get(),
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Follows a profile.
#[utoipa::path(
    post, path = "/profiles/{id}/follow", tag = "graph", operation_id = "follow",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 403, description = "`blocked`.", body = Problem, content_type = "application/problem+json")),
)]
async fn follow(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (actor, target) = parties(&state, &viewer, id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    if blocked_either(&mut tx, actor, target.id).await? {
        return Err(Error::forbidden("blocked").into());
    }
    insert_follow(&mut tx, &state, actor, target.id).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Stops following a profile.
#[utoipa::path(delete, path = "/profiles/{id}/follow", tag = "graph", operation_id = "unfollow", params(("id" = Id, Path)), responses((status = 204)))]
async fn unfollow(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    delete_follow(&mut tx, &state, actor, id).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FriendStatus {
    /// A request is waiting for the other profile.
    Requested,
    Friends,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FriendResult {
    pub status: FriendStatus,
}

/// Sends a friend request, or accepts one the other profile sent. Friends
/// follow each other.
#[utoipa::path(
    post, path = "/profiles/{id}/friend", tag = "graph", operation_id = "befriend",
    params(("id" = Id, Path)),
    responses((status = 200, body = FriendResult), (status = 403, description = "`blocked`.", body = Problem, content_type = "application/problem+json")),
)]
async fn befriend(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<FriendResult>> {
    let (actor, target) = parties(&state, &viewer, id).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    if blocked_either(&mut tx, actor, target.id).await? {
        return Err(Error::forbidden("blocked").into());
    }
    let incoming = sqlx::query!(
        "DELETE FROM friend_requests WHERE from_id = $1 AND to_id = $2",
        target.id.get(),
        actor.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    let status = if incoming.rows_affected() == 1 {
        let formed = sqlx::query!(
            "INSERT INTO friendships (a_id, b_id) VALUES (LEAST($1::bigint, $2::bigint), GREATEST($1::bigint, $2::bigint))
             ON CONFLICT DO NOTHING",
            actor.get(),
            target.id.get(),
        )
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
        if formed.rows_affected() == 1 {
            bump_pair(&mut tx, (actor, (0, 0, 1)), (target.id, (0, 0, 1))).await?;
            insert_follow(&mut tx, &state, actor, target.id).await?;
            insert_follow(&mut tx, &state, target.id, actor).await?;
            publish(
                &mut tx,
                state.ids(),
                &Befriended {
                    accepted_by: actor,
                    requested_by: target.id,
                },
            )
            .await?;
        }
        FriendStatus::Friends
    } else {
        let already = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM friendships
                              WHERE a_id = LEAST($1::bigint, $2::bigint) AND b_id = GREATEST($1::bigint, $2::bigint)) AS "f!""#,
            actor.get(),
            target.id.get(),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(Error::from)?;
        if already {
            FriendStatus::Friends
        } else {
            let sent = sqlx::query!(
                "INSERT INTO friend_requests (from_id, to_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                actor.get(),
                target.id.get(),
            )
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;
            if sent.rows_affected() == 1 {
                publish(
                    &mut tx,
                    state.ids(),
                    &FriendRequested {
                        from_id: actor,
                        to_id: target.id,
                    },
                )
                .await?;
            }
            FriendStatus::Requested
        }
    };
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(FriendResult { status }))
}

/// Cancels a request, declines one, or ends a friendship. Follows stay.
#[utoipa::path(delete, path = "/profiles/{id}/friend", tag = "graph", operation_id = "unfriend", params(("id" = Id, Path)), responses((status = 204)))]
async fn unfriend(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    delete_friendship(&mut tx, actor, id).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Blocks a profile: removes every relation between the two and prevents new ones.
#[utoipa::path(post, path = "/profiles/{id}/block", tag = "graph", operation_id = "block", params(("id" = Id, Path)), responses((status = 204)))]
async fn block(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    if id == actor {
        return Err(Error::invalid("id", "self", "That's your own profile.").into());
    }
    let target = una_identity::load_profile(state.db(), id)
        .await?
        .ok_or(Error::not_found("profile"))?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let inserted = sqlx::query!(
        "INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        actor.get(),
        target.id.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    delete_follow(&mut tx, &state, actor, target.id).await?;
    delete_follow(&mut tx, &state, target.id, actor).await?;
    delete_friendship(&mut tx, actor, target.id).await?;
    if inserted.rows_affected() == 1 {
        publish(
            &mut tx,
            state.ids(),
            &Blocked {
                blocker_id: actor,
                blocked_id: target.id,
            },
        )
        .await?;
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/profiles/{id}/block", tag = "graph", operation_id = "unblock", params(("id" = Id, Path)), responses((status = 204)))]
async fn unblock(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    sqlx::query!(
        "DELETE FROM blocks WHERE blocker_id = $1 AND blocked_id = $2",
        actor.get(),
        id.get()
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Mutes a profile: it stays connected but leaves your feeds.
#[utoipa::path(post, path = "/profiles/{id}/mute", tag = "graph", operation_id = "mute", params(("id" = Id, Path)), responses((status = 204)))]
async fn mute(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (actor, target) = parties(&state, &viewer, id).await?;
    sqlx::query!(
        "INSERT INTO mutes (muter_id, muted_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        actor.get(),
        target.id.get(),
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/profiles/{id}/mute", tag = "graph", operation_id = "unmute", params(("id" = Id, Path)), responses((status = 204)))]
async fn unmute(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    sqlx::query!(
        "DELETE FROM mutes WHERE muter_id = $1 AND muted_id = $2",
        actor.get(),
        id.get()
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A profile's counts and the viewer's ties to it. The three counts are 0
/// for a viewer the profile's `visible_to` doesn't reach, who may not list
/// them either.
#[derive(Debug, Serialize, ToSchema)]
pub struct Connections {
    pub followers: i32,
    pub following: i32,
    pub friends: i32,
    /// How the acting profile relates to this one; absent for guests.
    pub viewer: Option<Relation>,
    /// Whether this profile's setting (`contactable_by`) and blocks let
    /// the acting profile start a new conversation with it: false for
    /// guests, for the profile itself and across a block. It is that and
    /// no more: a conversation the two already have stays usable where
    /// this is false, and where it is true `POST /conversations` may still
    /// refuse for what isn't asked here (the viewer's permission to start
    /// conversations and its quota, an account that is suspended).
    pub can_contact: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Relation {
    pub following: bool,
    pub followed_by: bool,
    pub friends: bool,
    pub request_sent: bool,
    pub request_received: bool,
    pub blocking: bool,
    pub muting: bool,
    /// The other side of `blocking`, which the viewer isn't told.
    #[serde(skip)]
    blocked_by: bool,
}

/// Counts for a profile, and the viewer's relation to it.
///
/// Following and asking to be a friend stay open whatever the profile's
/// `visible_to` is: that is how a viewer comes to be in its audience.
#[utoipa::path(
    get, path = "/profiles/{id}/connections", tag = "graph", operation_id = "getConnections", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Connections), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn connections(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Connections>> {
    let profile = connectable(&state, id).await?;
    let acting = viewer
        .0
        .as_ref()
        .and_then(|v| v.profile_id)
        .filter(|actor| *actor != profile.id);
    let relation = match acting {
        None => None,
        Some(actor) => Some(
            sqlx::query_as!(
                Relation,
                r#"SELECT
                     EXISTS (SELECT 1 FROM follows WHERE follower_id = $1 AND followee_id = $2) AS "following!",
                     EXISTS (SELECT 1 FROM follows WHERE follower_id = $2 AND followee_id = $1) AS "followed_by!",
                     EXISTS (SELECT 1 FROM friendships WHERE a_id = LEAST($1::bigint, $2::bigint)
                                                         AND b_id = GREATEST($1::bigint, $2::bigint)) AS "friends!",
                     EXISTS (SELECT 1 FROM friend_requests WHERE from_id = $1 AND to_id = $2) AS "request_sent!",
                     EXISTS (SELECT 1 FROM friend_requests WHERE from_id = $2 AND to_id = $1) AS "request_received!",
                     EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $1 AND blocked_id = $2) AS "blocking!",
                     EXISTS (SELECT 1 FROM mutes WHERE muter_id = $1 AND muted_id = $2) AS "muting!",
                     EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $2 AND blocked_id = $1) AS "blocked_by!""#,
                actor.get(),
                profile.id.get(),
            )
            .fetch_one(state.db().ro())
            .await
            .map_err(Error::from)?,
        ),
    };
    // The flags above hold the ties the profile's audiences are judged by,
    // so they are read once: no query of their own here.
    let ties = relation.as_ref().map(|r| Ties {
        blocked: r.blocking || r.blocked_by,
        friends: r.friends,
        follows: r.following,
    });
    let standing = Looker::of(&state, &viewer).relation_from(profile.account_id, ties);
    let reaches =
        |audience: FieldAudience| audience == FieldAudience::Public || standing.sees(audience);
    let can_contact =
        acting.is_some() && !ties.is_some_and(|t| t.blocked) && reaches(profile.contactable_by);
    let stats = if reaches(profile.visible_to) {
        sqlx::query!(
            "SELECT followers, following, friends FROM profile_stats WHERE profile_id = $1",
            profile.id.get()
        )
        .fetch_optional(state.db().ro())
        .await
        .map_err(Error::from)?
    } else {
        None
    };
    Ok(Json(Connections {
        followers: stats.as_ref().map_or(0, |s| s.followers),
        following: stats.as_ref().map_or(0, |s| s.following),
        friends: stats.as_ref().map_or(0, |s| s.friends),
        viewer: relation,
        can_contact,
    }))
}

/// A connected profile and when the connection was made.
#[derive(Debug, Serialize, ToSchema)]
pub struct Connected {
    pub profile: Profile,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

async fn page(
    state: &AppState,
    rows: Vec<(Id, DateTime<Utc>)>,
    request: &PageRequest,
) -> Result<Page<Connected>> {
    let ids: Vec<Id> = rows.iter().map(|(id, _)| *id).collect();
    let mut profiles: std::collections::HashMap<Id, Profile> =
        una_identity::load_profiles_by_ids(state, &ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let page = Page::from_overfetch(rows, request.limit(), |(id, since)| Cursor(*since, *id));
    Ok(Page {
        items: page
            .items
            .into_iter()
            .filter_map(|(id, since)| {
                profiles
                    .remove(&id)
                    .map(|profile| Connected { profile, since })
            })
            .collect(),
        next_cursor: page.next_cursor,
    })
}

fn bounds(request: &PageRequest) -> Result<(Option<DateTime<Utc>>, i64)> {
    let after: Option<Cursor> = request.after()?;
    Ok((
        after.as_ref().map(|c| c.0),
        after.map_or(i64::MAX, |c| c.1.get()),
    ))
}

/// Profiles following this one, newest first.
///
/// Only for viewers the profile's `visible_to` reaches.
#[utoipa::path(
    get, path = "/profiles/{id}/followers", tag = "graph", operation_id = "listFollowers", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses(
        (status = 200, body = Page<Connected>),
        (status = 403, description = "`profile_restricted`: the profile isn't visible to the viewer.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn followers(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Connected>>> {
    listable(&state, &viewer, id).await?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT f.follower_id AS "id: Id", f.created_at FROM follows f JOIN profiles p ON p.id = f.follower_id
           WHERE f.followee_id = $1 AND p.status = 'active'
             AND ($2::timestamptz IS NULL OR (f.created_at, f.follower_id) < ($2, $3))
           ORDER BY f.created_at DESC, f.follower_id DESC LIMIT $4"#,
        id.get(),
        since,
        last,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
        )
        .await?,
    ))
}

/// Profiles this one follows, newest first.
///
/// Only for viewers the profile's `visible_to` reaches.
#[utoipa::path(
    get, path = "/profiles/{id}/following", tag = "graph", operation_id = "listFollowing", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses(
        (status = 200, body = Page<Connected>),
        (status = 403, description = "`profile_restricted`: the profile isn't visible to the viewer.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn following_list(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Connected>>> {
    listable(&state, &viewer, id).await?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT f.followee_id AS "id: Id", f.created_at FROM follows f JOIN profiles p ON p.id = f.followee_id
           WHERE f.follower_id = $1 AND p.status = 'active'
             AND ($2::timestamptz IS NULL OR (f.created_at, f.followee_id) < ($2, $3))
           ORDER BY f.created_at DESC, f.followee_id DESC LIMIT $4"#,
        id.get(),
        since,
        last,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
        )
        .await?,
    ))
}

/// This profile's friends, newest friendship first.
///
/// Only for viewers the profile's `visible_to` reaches.
#[utoipa::path(
    get, path = "/profiles/{id}/friends", tag = "graph", operation_id = "listFriends", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PageRequest),
    responses(
        (status = 200, body = Page<Connected>),
        (status = 403, description = "`profile_restricted`: the profile isn't visible to the viewer.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn friends(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Connected>>> {
    listable(&state, &viewer, id).await?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT f.other AS "id!: Id", f.created_at AS "created_at!" FROM (
               SELECT b_id AS other, created_at FROM friendships WHERE a_id = $1
               UNION ALL
               SELECT a_id AS other, created_at FROM friendships WHERE b_id = $1
           ) f JOIN profiles p ON p.id = f.other
           WHERE p.status = 'active' AND ($2::timestamptz IS NULL OR (f.created_at, f.other) < ($2, $3))
           ORDER BY f.created_at DESC, f.other DESC LIMIT $4"#,
        id.get(),
        since,
        last,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
        )
        .await?,
    ))
}

/// Friend requests waiting for the acting profile, newest first.
#[utoipa::path(get, path = "/me/friend-requests", tag = "graph", operation_id = "listFriendRequests", params(PageRequest), responses((status = 200, body = Page<Connected>)))]
async fn friend_requests(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Connected>>> {
    let actor = viewer.require_profile()?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT r.from_id AS "id: Id", r.created_at FROM friend_requests r JOIN profiles p ON p.id = r.from_id
           WHERE r.to_id = $1 AND p.status = 'active'
             AND ($2::timestamptz IS NULL OR (r.created_at, r.from_id) < ($2, $3))
           ORDER BY r.created_at DESC, r.from_id DESC LIMIT $4"#,
        actor.get(),
        since,
        last,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
        )
        .await?,
    ))
}
