use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::{Acl, RoleSet};
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::row_actions::{PROFILE_ROW, RowSubject, lists};
use una_identity::{
    Blocking, Connected, FieldAudience, Looker, MaybeViewer, Profile, ProfileKind, ProfileStatus,
    RowActions, Ties, Viewer,
};
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{Befriended, Blocked, Followed, FriendRequested, Unblocked, Unfollowed};
use crate::{
    CONNECT, GraphSettings, block_between, bump_pair, lock_account_blocks, lock_pair, refusal,
};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(follow, unfollow))
        .routes(routes!(befriend, unfriend))
        .routes(routes!(block, unblock))
        .routes(routes!(my_blocks))
        .routes(routes!(mute, unmute))
        .routes(routes!(my_mutes))
        .routes(routes!(connections))
        .routes(routes!(followers))
        .routes(routes!(following_list))
        .routes(routes!(friends))
        .routes(routes!(friend_requests))
}

/// The acting profile, allowed to connect, and an active person or
/// organization to connect with. A profile that blocks the acting one
/// isn't there for it (`404`).
async fn parties(state: &AppState, viewer: &Viewer, target: Id) -> Result<(Id, Profile)> {
    let actor = viewer.require_profile()?;
    state
        .ext::<Acl>()
        .consume(state.db(), viewer.account_id, &viewer.roles, CONNECT)
        .await?;
    let (target, blocking) = connectable(state, viewer, target).await?;
    if target.id == actor {
        return Err(Error::invalid("id", "self", "That's your own profile."));
    }
    if blocking.blocked_by {
        return Err(Error::not_found("profile"));
    }
    Ok((actor, target))
}

/// [`parties`], for what the target is told of: a workspace's guest isn't
/// followed or befriended by somebody they can't know of.
async fn acquainted(state: &AppState, viewer: &Viewer, target: Id) -> Result<(Id, Profile)> {
    let (actor, target) = parties(state, viewer, target).await?;
    if !una_identity::knows_of(state.db().rw(), target.id, actor).await? {
        return Err(Error::forbidden("guest_out_of_reach"));
    }
    Ok((actor, target))
}

/// An active person or organization, with how `acting` and it block each
/// other, in one query.
async fn connectable(state: &AppState, viewer: &Viewer, id: Id) -> Result<(Profile, Blocking)> {
    una_identity::load_profile_facing(state.db(), viewer.place(), id, viewer.profile_id)
        .await?
        .filter(|(p, _)| p.kind != ProfileKind::Group && p.status == ProfileStatus::Active)
        .ok_or(Error::not_found("profile"))
}

/// [`connectable`], or the viewer's own profile while it waits for
/// approval or is suspended: its owner still reads whom it is tied to.
async fn readable(state: &AppState, viewer: &MaybeViewer, id: Id) -> Result<(Profile, Blocking)> {
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id);
    una_identity::load_profile_facing(state.db(), viewer.place(), id, acting)
        .await?
        .filter(|(p, _)| {
            let own = viewer.account_id() == Some(p.account_id);
            p.kind != ProfileKind::Group
                && (p.status == ProfileStatus::Active || own && !p.status.over())
        })
        .ok_or(Error::not_found("profile"))
}

/// Whether blocks bind the viewer as to this profile: not its owner, nor
/// staff with an open elevation of `identity.profiles.view_restricted`,
/// who see past them, recorded.
fn bound(looker: &Looker, profile: &Profile) -> bool {
    looker.account != Some(profile.account_id) && !looker.staff
}

/// A profile whose connections the viewer may list: one its `visible_to`
/// reaches, or `403 profile_restricted`. The profile is read either way,
/// with the blocks between it and the acting profile; only someone signed
/// in asking about one that isn't public costs a query more, for their
/// ties to it. Across a block either way it is restricted, as `GET
/// /profiles/{id}` answers.
///
/// Answers the acting profile whose blocks filter the rows, `None` for
/// guests and for whom blocks don't bind.
async fn listable(state: &AppState, viewer: &MaybeViewer, id: Id) -> Result<Option<Id>> {
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id);
    let (profile, blocking) = readable(state, viewer, id).await?;
    let looker = Looker::of(state, viewer).await?;
    if blocking.either() && looker.account != Some(profile.account_id) {
        if !looker.staff {
            return Err(Error::forbidden("profile_restricted"));
        }
        una_identity::record_staff_read(state, viewer, profile.id, "connections").await?;
    } else if !una_identity::may_view_as(state, viewer, looker, &profile).await? {
        return Err(Error::forbidden("profile_restricted"));
    }
    Ok(acting.filter(|_| !looker.staff))
}

/// Writes a follow and counts it, and answers the event for it, which the
/// caller publishes; `None` when there was one already.
async fn add_follow(
    conn: &mut PgConnection,
    follower: Id,
    followee: Id,
) -> Result<Option<Followed>> {
    let inserted = sqlx::query!(
        "INSERT INTO follows (follower_id, followee_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        follower.get(),
        followee.get(),
    )
    .execute(&mut *conn)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(None);
    }
    bump_pair(conn, (follower, (0, 1, 0)), (followee, (1, 0, 0))).await?;
    Ok(Some(Followed {
        follower_id: follower,
        followee_id: followee,
    }))
}

/// Makes `a` and `b` friends in the caller's transaction, which has checked
/// [`block_between`]: counts the friendship, has each follow the other
/// (`a` first) and drops the requests between them. Answers the follows it
/// began, or `None`, with nothing changed, when they were friends already,
/// so a job may run it twice.
///
/// It publishes nothing. A caller whose people chose this publishes the
/// follows, and its own event; one that befriends them unasked, as an
/// invitation does, leaves them out, or both would be notified of a follow
/// neither made.
pub async fn befriend_in(conn: &mut PgConnection, a: Id, b: Id) -> Result<Option<Vec<Followed>>> {
    let formed = sqlx::query!(
        "INSERT INTO friendships (a_id, b_id) VALUES (LEAST($1::bigint, $2::bigint), GREATEST($1::bigint, $2::bigint))
         ON CONFLICT DO NOTHING",
        a.get(),
        b.get(),
    )
    .execute(&mut *conn)
    .await?;
    if formed.rows_affected() == 0 {
        return Ok(None);
    }
    bump_pair(&mut *conn, (a, (0, 0, 1)), (b, (0, 0, 1))).await?;
    let mut follows = Vec::new();
    follows.extend(add_follow(&mut *conn, a, b).await?);
    follows.extend(add_follow(&mut *conn, b, a).await?);
    delete_requests(conn, a, b).await?;
    Ok(Some(follows))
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
    delete_requests(conn, a, b).await
}

/// Drops the friend requests between two profiles, either way.
async fn delete_requests(conn: &mut PgConnection, a: Id, b: Id) -> Result<()> {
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
    responses(
        (status = 204),
        (status = 403, description = "`blocked`: the viewer blocks the profile. `guest_out_of_reach`: it is a guest of the workspace, who shares no group or conversation with the viewer.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such profile, or one that blocks the viewer.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn follow(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (actor, target) = acquainted(&state, &viewer, id).await?;
    let mut tx = state.db().rw().begin().await?;
    if let Some(refused) = refusal(block_between(&mut tx, actor, target.id).await?) {
        return Err(refused.into());
    }
    if let Some(followed) = add_follow(&mut tx, actor, target.id).await? {
        publish(&mut tx, state.ids(), &followed).await?;
    }
    tx.commit().await?;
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
    let mut tx = state.db().rw().begin().await?;
    delete_follow(&mut tx, &state, actor, id).await?;
    tx.commit().await?;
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
    responses(
        (status = 200, body = FriendResult),
        (status = 403, description = "`blocked`: the viewer blocks the profile. `guest_out_of_reach`: it is a guest of the workspace, who shares no group or conversation with the viewer.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such profile, or one that blocks the viewer.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn befriend(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<FriendResult>> {
    let (actor, target) = acquainted(&state, &viewer, id).await?;
    let mut tx = state.db().rw().begin().await?;
    if let Some(refused) = refusal(block_between(&mut tx, actor, target.id).await?) {
        return Err(refused.into());
    }
    let incoming = sqlx::query!(
        "DELETE FROM friend_requests WHERE from_id = $1 AND to_id = $2",
        target.id.get(),
        actor.get(),
    )
    .execute(&mut *tx)
    .await?;
    let status = if incoming.rows_affected() == 1 {
        if let Some(follows) = befriend_in(&mut tx, actor, target.id).await? {
            for followed in &follows {
                publish(&mut tx, state.ids(), followed).await?;
            }
            let befriended = Befriended {
                accepted_by: actor,
                requested_by: target.id,
            };
            publish(&mut tx, state.ids(), &befriended).await?;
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
        .await?;
        if already {
            FriendStatus::Friends
        } else {
            let sent = sqlx::query!(
                "INSERT INTO friend_requests (from_id, to_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                actor.get(),
                target.id.get(),
            )
            .execute(&mut *tx)
            .await?;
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
    tx.commit().await?;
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
    let mut tx = state.db().rw().begin().await?;
    delete_friendship(&mut tx, actor, id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Blocks a profile: removes every relation between the two (follows,
/// friendship, requests) and prevents new ones, and each stops seeing,
/// reaching and being told of the other (`docs/api-shared.md`, "Blocks").
/// Blocking again changes nothing.
///
/// A block is the acting profile's; the account's other profiles aren't
/// bound by it. Refused for the acting profile itself, the account's other
/// profiles (`422`), profiles of accounts whose roles hold
/// `graph.block_exempt` (`403 staff_profile`; moderators and admins by
/// default), and past `graph.max_blocks` for the whole account (`409
/// block_limit`). A profile that blocks the viewer may be blocked back.
#[utoipa::path(
    post, path = "/profiles/{id}/block", tag = "graph", operation_id = "block", params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`staff_profile`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`block_limit`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`self` or `own_profile`: a profile of the viewer's own account.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn block(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    if id == actor {
        return Err(Error::invalid("id", "self", "That's your own profile.").into());
    }
    // The target is asked about twice: with the roles its standing gives
    // it, as a request of its own would be (`profile_roles`), and with the
    // roles granted to it and to its account (and member) apart from its
    // standing.
    // A suspended standing holds no permission, so the second keeps
    // suspended staff exempt, as they were when this was a check of the
    // roles themselves.
    let target = sqlx::query!(
        r#"SELECT p.account_id AS "account_id: Id", p.kind AS "kind: ProfileKind",
                  ARRAY(SELECT r.role FROM account_roles r
                        WHERE r.account_id = p.account_id
                          AND (r.expires_at IS NULL OR r.expires_at > now())
                        UNION
                        SELECT r.role FROM profile_roles r
                        WHERE r.profile_id = p.id
                          AND (r.expires_at IS NULL OR r.expires_at > now())) AS "roles!"
           FROM profiles p WHERE p.id = $1 AND p.workspace_id = $2
             AND ($3::bigint IS NULL OR workspace_guest_sees($3, p.id))"#,
        id.get(),
        viewer.workspace_id.get(),
        viewer.place().guest.map(Id::get),
    )
    .fetch_optional(state.db().rw())
    .await?
    .filter(|p| p.kind != ProfileKind::Group)
    .ok_or(Error::not_found("profile"))?;
    if target.account_id == viewer.account_id {
        return Err(
            Error::invalid("id", "own_profile", "That's a profile of your own account.").into(),
        );
    }
    let standing = una_identity::profile_roles(&state, id).await?;
    let granted = RoleSet::from_names(
        std::iter::once(una_kernel::roles::MEMBER.to_owned())
            .chain(target.roles)
            .collect::<std::collections::BTreeSet<_>>(),
    );
    let exempt =
        acl.allows(&standing, crate::BLOCK_EXEMPT) || acl.allows(&granted, crate::BLOCK_EXEMPT);
    if exempt {
        return Err(Error::forbidden("staff_profile").into());
    }
    let max = state.settings().get::<GraphSettings>().max_blocks;
    let mut tx = state.db().rw().begin().await?;
    // The account's count first, then the pair: every block takes them in
    // this order.
    lock_account_blocks(&mut tx, viewer.account_id).await?;
    let already = block_between(&mut tx, actor, id).await?.blocks;
    if already {
        return Ok(StatusCode::NO_CONTENT);
    }
    let held = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM blocks b JOIN profiles p ON p.id = b.blocker_id
           WHERE p.account_id = $1"#,
        viewer.account_id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if held >= i64::from(max) {
        return Err(Error::conflict("block_limit").into());
    }
    let inserted = sqlx::query!(
        "INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        actor.get(),
        id.get(),
    )
    .execute(&mut *tx)
    .await?;
    delete_follow(&mut tx, &state, actor, id).await?;
    delete_follow(&mut tx, &state, id, actor).await?;
    delete_friendship(&mut tx, actor, id).await?;
    if inserted.rows_affected() == 1 {
        publish(
            &mut tx,
            state.ids(),
            &Blocked {
                blocker_id: actor,
                blocked_id: id,
            },
        )
        .await?;
        // What either one's clients hold of the other goes now.
        una_realtime::recheck(&mut tx, &[actor, id]).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lifts the acting profile's block. What it hid comes back; follows and
/// friendships it removed don't.
#[utoipa::path(delete, path = "/profiles/{id}/block", tag = "graph", operation_id = "unblock", params(("id" = Id, Path)), responses((status = 204)))]
async fn unblock(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    lock_pair(&mut tx, actor, id).await?;
    let deleted = sqlx::query!(
        "DELETE FROM blocks WHERE blocker_id = $1 AND blocked_id = $2",
        actor.get(),
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    if deleted.rows_affected() == 1 {
        publish(
            &mut tx,
            state.ids(),
            &Unblocked {
                blocker_id: actor,
                blocked_id: id,
            },
        )
        .await?;
        una_realtime::recheck(&mut tx, &[actor, id]).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Profiles the acting profile blocks, most recently blocked first, with
/// when. Profiles that aren't active since are listed too, so they can be
/// unblocked.
#[utoipa::path(get, path = "/me/blocks", tag = "graph", operation_id = "listBlocks", params(PageRequest), responses((status = 200, body = Page<Connected>)))]
async fn my_blocks(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Connected>>> {
    let actor = viewer.require_profile()?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT blocked_id AS "id: Id", created_at FROM blocks
           WHERE blocker_id = $1 AND (created_at, blocked_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
           ORDER BY created_at DESC, blocked_id DESC LIMIT $4"#,
        actor.get(),
        since,
        last,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
            None,
        )
        .await?,
    ))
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
    .await?;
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
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Profiles the acting profile mutes, most recently muted first, with
/// when. Profiles that aren't active since are listed too, so they can be
/// unmuted.
#[utoipa::path(get, path = "/me/mutes", tag = "graph", operation_id = "listMutes", params(PageRequest), responses((status = 200, body = Page<Connected>)))]
async fn my_mutes(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Connected>>> {
    let actor = viewer.require_profile()?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT muted_id AS "id: Id", created_at FROM mutes
           WHERE muter_id = $1 AND (created_at, muted_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
           ORDER BY created_at DESC, muted_id DESC LIMIT $4"#,
        actor.get(),
        since,
        last,
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
            None,
        )
        .await?,
    ))
}

/// The type of a profile's connections in the change stream.
pub(crate) const CONNECTIONS: &str = "connections";

/// Where each profile's connections are: `getConnections`, for any id (the
/// endpoint answers a profile that isn't there with `404`, its tombstone).
pub(crate) fn connection_paths<'a>(
    _state: &'a AppState,
    _profile: Id,
    ids: &'a [Id],
) -> futures::future::BoxFuture<'a, Result<std::collections::HashMap<Id, String>>> {
    Box::pin(async move {
        Ok(ids
            .iter()
            .map(|id| (*id, format!("/api/v1/profiles/{id}/connections")))
            .collect())
    })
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

/// Counts for a profile, and the viewer's relation to it. Across a block
/// either way the counts are 0, as for a profile the viewer can't see.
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
    let signed_in_as = viewer.0.as_ref().and_then(|v| v.profile_id);
    let (profile, blocking) = readable(&state, &viewer, id).await?;
    let looker = Looker::of(&state, &viewer).await?;
    let acting = signed_in_as.filter(|actor| *actor != profile.id);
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
            .await?,
        ),
    };
    // The flags above hold the ties the profile's audiences are judged by,
    // so they are read once: no query of their own here.
    let ties = relation.as_ref().map(|r| Ties {
        blocked: r.blocking || r.blocked_by,
        friends: r.friends,
        follows: r.following,
    });
    let standing = looker.relation_from(profile.account_id, ties);
    let reaches =
        |audience: FieldAudience| audience == FieldAudience::Public || standing.sees(audience);
    // Who may start a conversation is the conversations' rule
    // (`Looker::signed_in`: staff who may edit any profile), not reading's.
    let contacting = viewer.0.as_ref().map_or(standing, |v| {
        Looker::signed_in(&state, v).relation_from(profile.account_id, ties)
    });
    let can_contact = acting.is_some()
        && profile.status == ProfileStatus::Active
        && !ties.is_some_and(|t| t.blocked)
        && (profile.contactable_by == FieldAudience::Public
            || contacting.sees(profile.contactable_by));
    // Across a block the profile is private, whatever its audience.
    let closed = bound(&looker, &profile) && blocking.either();
    // Counts only staff's elevation shows them are a read past the
    // profile's audience, recorded first.
    let own = looker
        .as_themselves()
        .relation_from(profile.account_id, ties);
    let own_sight = !(looker.account != Some(profile.account_id) && blocking.either())
        && (profile.visible_to == FieldAudience::Public || own.sees(profile.visible_to));
    let stats = if !closed && reaches(profile.visible_to) {
        if !own_sight {
            una_identity::record_staff_read(&state, &viewer, profile.id, "connections").await?;
        }
        sqlx::query!(
            "SELECT followers, following, friends FROM profile_stats WHERE profile_id = $1",
            profile.id.get()
        )
        .fetch_optional(state.db().ro())
        .await?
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

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

/// A page of connected profiles; in `list` (with its viewer), each with
/// what its row offers the viewer.
async fn page(
    state: &AppState,
    rows: Vec<(Id, DateTime<Utc>)>,
    request: &PageRequest,
    list: Option<(&MaybeViewer, &str)>,
) -> Result<Page<Connected>> {
    let ids: Vec<Id> = rows.iter().map(|(id, _)| *id).collect();
    let mut profiles: std::collections::HashMap<Id, Profile> =
        una_identity::load_profiles_by_ids(state, &ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let page = Page::from_overfetch(rows, request.limit(), |(id, since)| Cursor(*since, *id));
    let mut items: Vec<Connected> = page
        .items
        .into_iter()
        .filter_map(|(id, since)| {
            profiles.remove(&id).map(|profile| Connected {
                profile,
                since,
                actions: Vec::new(),
            })
        })
        .collect();
    if let Some((viewer, list)) = list {
        let account = viewer.account_id();
        let subjects: Vec<RowSubject> = items
            .iter()
            .map(|c| RowSubject {
                id: c.profile.id,
                own: Some(c.profile.account_id) == account,
            })
            .collect();
        let actions = state
            .ext::<RowActions>()
            .resolve(state, viewer, PROFILE_ROW, list, &subjects)
            .await?;
        for (item, actions) in items.iter_mut().zip(actions) {
            item.actions = actions;
        }
    }
    Ok(Page {
        items,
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

/// Profiles following this one, newest first, but those the acting
/// profile blocks or is blocked by.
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
    let acting = listable(&state, &viewer, id).await?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT f.follower_id AS "id: Id", f.created_at FROM follows f JOIN profiles p ON p.id = f.follower_id
           WHERE f.followee_id = $1 AND p.status = 'active'
             AND ($6::bigint IS NULL OR workspace_guest_sees($6, p.id))
             AND (f.created_at, f.follower_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $5 AND b.blocked_id = f.follower_id)
                                                    OR (b.blocker_id = f.follower_id AND b.blocked_id = $5))
           ORDER BY f.created_at DESC, f.follower_id DESC LIMIT $4"#,
        id.get(),
        since,
        last,
        request.fetch_limit(),
        acting.map(Id::get),
        viewer.place().guest.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
            Some((&viewer, lists::FOLLOWERS)),
        )
        .await?,
    ))
}

/// Profiles this one follows, newest first, but those the acting profile
/// blocks or is blocked by.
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
    let acting = listable(&state, &viewer, id).await?;
    let (since, last) = bounds(&request)?;
    let rows = sqlx::query!(
        r#"SELECT f.followee_id AS "id: Id", f.created_at FROM follows f JOIN profiles p ON p.id = f.followee_id
           WHERE f.follower_id = $1 AND p.status = 'active'
             AND ($6::bigint IS NULL OR workspace_guest_sees($6, p.id))
             AND (f.created_at, f.followee_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $5 AND b.blocked_id = f.followee_id)
                                                    OR (b.blocker_id = f.followee_id AND b.blocked_id = $5))
           ORDER BY f.created_at DESC, f.followee_id DESC LIMIT $4"#,
        id.get(),
        since,
        last,
        request.fetch_limit(),
        acting.map(Id::get),
        viewer.place().guest.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
            Some((&viewer, lists::FOLLOWING)),
        )
        .await?,
    ))
}

/// This profile's friends, newest friendship first, but those the acting
/// profile blocks or is blocked by.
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
    let acting = listable(&state, &viewer, id).await?;
    let (since, last) = bounds(&request)?;
    // A pair is one row, so a profile's friends are two lists. Each is read
    // in its index's order and stops at a page: sorted together, every
    // friend would be read for each.
    let rows = sqlx::query!(
        r#"SELECT f.other AS "id!: Id", f.created_at AS "created_at!" FROM (
               (SELECT f.b_id AS other, f.created_at FROM friendships f JOIN profiles p ON p.id = f.b_id
                WHERE f.a_id = $1 AND p.status = 'active'
                  AND ($6::bigint IS NULL OR workspace_guest_sees($6, p.id))
                  AND (f.created_at, f.b_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
                  AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $5 AND b.blocked_id = f.b_id)
                                                         OR (b.blocker_id = f.b_id AND b.blocked_id = $5))
                ORDER BY f.created_at DESC, f.b_id DESC LIMIT $4)
               UNION ALL
               (SELECT f.a_id AS other, f.created_at FROM friendships f JOIN profiles p ON p.id = f.a_id
                WHERE f.b_id = $1 AND p.status = 'active'
                  AND ($6::bigint IS NULL OR workspace_guest_sees($6, p.id))
                  AND (f.created_at, f.a_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
                  AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $5 AND b.blocked_id = f.a_id)
                                                         OR (b.blocker_id = f.a_id AND b.blocked_id = $5))
                ORDER BY f.created_at DESC, f.a_id DESC LIMIT $4)
           ) f ORDER BY f.created_at DESC, f.other DESC LIMIT $4"#,
        id.get(),
        since,
        last,
        request.fetch_limit(),
        acting.map(Id::get),
        viewer.place().guest.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
            Some((&viewer, lists::FRIENDS)),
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
             AND (r.created_at, r.from_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
             AND ($5::bigint IS NULL OR workspace_guest_sees($5, r.from_id))
           ORDER BY r.created_at DESC, r.from_id DESC LIMIT $4"#,
        actor.get(),
        since,
        last,
        request.fetch_limit(),
        viewer.place().guest.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        page(
            &state,
            rows.into_iter().map(|r| (r.id, r.created_at)).collect(),
            &request,
            None,
        )
        .await?,
    ))
}
