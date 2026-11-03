//! Joining, leaving, approving, roles, bans, ownership and invitations.
//!
//! Nobody can act on a member whose role is equal to or above their own,
//! and there is always exactly one owner.

use axum::extract::State;
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::{MaybeViewer, Profile, ProfileKind, ProfileStatus, Viewer};
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::GroupsSettings;
use crate::api::{Group, looker, to_group};
use crate::events::{Invited, JoinApproved, JoinRequested, MemberJoined, MemberLeft};
use crate::model::{
    GroupRow, JoinPolicy, Looker, Membership, Role, Status, Visibility, load_group, membership,
    visible_group,
};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(join, leave))
        .routes(routes!(list_members))
        .routes(routes!(approve))
        .routes(routes!(remove_member))
        .routes(routes!(set_role))
        .routes(routes!(ban, unban))
        .routes(routes!(transfer))
        .routes(routes!(invite))
        .routes(routes!(create_invite_link))
        .routes(routes!(revoke_invite_link))
}

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

async fn adjust_count(conn: &mut PgConnection, group: Id, delta: i32) -> Result<()> {
    sqlx::query!(
        "UPDATE groups SET member_count = GREATEST(member_count + $2, 0) WHERE id = $1",
        group.get(),
        delta
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn activate(
    conn: &mut PgConnection,
    state: &AppState,
    group: Id,
    profile: Id,
    invited_by: Option<Id>,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO group_members (group_id, profile_id, role, status, invited_by, joined_at)
         VALUES ($1, $2, 'member', 'active', $3, now())
         ON CONFLICT (group_id, profile_id) DO UPDATE SET status = 'active', joined_at = now(), updated_at = now()",
        group.get(),
        profile.get(),
        invited_by.map(Id::get),
    )
    .execute(&mut *conn)
    .await?;
    adjust_count(conn, group, 1).await?;
    publish(
        conn,
        state.ids(),
        &MemberJoined {
            group_id: group,
            profile_id: profile,
        },
    )
    .await?;
    Ok(())
}

/// The acting profile and its active role, which must be at least `needed`.
async fn acting_role(
    state: &AppState,
    viewer: &Viewer,
    group: Id,
    needed: Role,
) -> Result<(Id, Role, GroupRow, Looker)> {
    let actor = viewer.require_profile()?;
    let looker = looker(state, &MaybeViewer(Some(viewer.clone())));
    let (row, membership) = visible_group(state, looker, group).await?;
    let role = match membership.and_then(Membership::active_role) {
        Some(role) if role.at_least(needed) => role,
        // Staff act as owners.
        _ if looker.staff => Role::Owner,
        _ => return Err(Error::forbidden("permission_denied")),
    };
    Ok((actor, role, row, looker))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct JoinRequest {
    /// From an invite link.
    pub token: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JoinResult {
    pub status: Status,
}

/// Joins a group: at once if it's open, with an invitation or invite link;
/// as a request awaiting approval otherwise.
#[utoipa::path(
    post, path = "/groups/{id}/membership", tag = "groups", operation_id = "joinGroup",
    params(("id" = Id, Path)), request_body = JoinRequest,
    responses(
        (status = 200, body = JoinResult),
        (status = 403, description = "`banned` or `invitation_required`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn join(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<JoinRequest>,
) -> ApiResult<Json<JoinResult>> {
    let profile = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let group = load_group(&mut tx, id)
        .await?
        .ok_or(Error::not_found("group"))?;
    let current = membership(&mut tx, id, profile).await?;

    // Some(creator) when the token is valid.
    let link: Option<Option<Id>> = match &request.token {
        Some(token) => sqlx::query_scalar!(
            r#"UPDATE group_invite_links SET uses = uses + 1
               WHERE token_hash = $1 AND group_id = $2 AND expires_at > now() AND (max_uses IS NULL OR uses < max_uses)
               RETURNING created_by AS "created_by: Id""#,
            hash(token),
            id.get(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(Error::from)?,
        None => None,
    };
    if request.token.is_some() && link.is_none() {
        return Err(Error::unauthenticated_because("invalid_token").into());
    }
    // Without a link, a secret group can't be joined or even confirmed to exist.
    let insider = current.is_some_and(|m| m.status == Status::Invited);
    if group.visibility == Visibility::Secret && link.is_none() && !insider {
        return Err(Error::not_found("group").into());
    }

    let status = match current.map(|m| m.status) {
        Some(Status::Banned) => return Err(Error::forbidden("banned").into()),
        Some(Status::Active) => Status::Active,
        Some(Status::Invited) => {
            activate(&mut tx, &state, id, profile, None).await?;
            Status::Active
        }
        _ if link.is_some() => {
            activate(&mut tx, &state, id, profile, link.flatten()).await?;
            Status::Active
        }
        Some(Status::Pending) => Status::Pending,
        None => match group.join_policy {
            JoinPolicy::Open => {
                activate(&mut tx, &state, id, profile, None).await?;
                Status::Active
            }
            JoinPolicy::Approval => {
                sqlx::query!(
                    "INSERT INTO group_members (group_id, profile_id, role, status) VALUES ($1, $2, 'member', 'pending')",
                    id.get(),
                    profile.get(),
                )
                .execute(&mut *tx)
                .await
                .map_err(Error::from)?;
                publish(
                    &mut tx,
                    state.ids(),
                    &JoinRequested {
                        group_id: id,
                        profile_id: profile,
                    },
                )
                .await?;
                Status::Pending
            }
            JoinPolicy::Invite => return Err(Error::forbidden("invitation_required").into()),
        },
    };
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(JoinResult { status }))
}

/// Leaves a group, or withdraws a request or invitation. The owner must
/// give ownership to someone else first.
#[utoipa::path(
    delete, path = "/groups/{id}/membership", tag = "groups", operation_id = "leaveGroup", params(("id" = Id, Path)),
    responses((status = 204), (status = 409, description = "`owner_must_transfer`.", body = Problem, content_type = "application/problem+json")),
)]
async fn leave(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    match membership(&mut tx, id, profile).await? {
        Some(m) if m.role == Role::Owner => {
            return Err(Error::conflict("owner_must_transfer").into());
        }
        // Leaving doesn't lift a ban.
        Some(m) if m.status == Status::Banned => {}
        Some(m) => {
            sqlx::query!(
                "DELETE FROM group_members WHERE group_id = $1 AND profile_id = $2",
                id.get(),
                profile.get()
            )
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;
            if m.status == Status::Active {
                adjust_count(&mut tx, id, -1).await?;
                left(&state, &mut tx, id, profile).await?;
            }
        }
        None => {}
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MembersQuery {
    /// Defaults to active members. Other statuses need a moderator.
    pub status: Option<Status>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Member {
    pub profile: Profile,
    pub role: Role,
    pub status: Status,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

/// A group's members, newest first.
#[utoipa::path(get, path = "/groups/{id}/members", tag = "groups", operation_id = "listGroupMembers", params(("id" = Id, Path), MembersQuery), responses((status = 200, body = Page<Member>)))]
async fn list_members(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<MembersQuery>,
) -> ApiResult<Json<Page<Member>>> {
    let looker = looker(&state, &viewer);
    let (_, membership) = visible_group(&state, looker, id).await?;
    let status = query.status.unwrap_or(Status::Active);
    let moderator = looker.staff
        || membership
            .and_then(Membership::active_role)
            .is_some_and(|r| r.at_least(Role::Moderator));
    if status != Status::Active && !moderator {
        return Err(Error::forbidden("permission_denied").into());
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT profile_id AS "profile_id: Id", role AS "role: Role", status AS "status: Status", updated_at
           FROM group_members
           WHERE group_id = $1 AND status = $2 AND ($3::timestamptz IS NULL OR (updated_at, profile_id) < ($3, $4))
           ORDER BY updated_at DESC, profile_id DESC LIMIT $5"#,
        id.get(),
        status as Status,
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    let ids: Vec<Id> = rows.iter().map(|r| r.profile_id).collect();
    let profiles: std::collections::HashMap<Id, Profile> =
        una_identity::load_profiles_by_ids(state.db(), &ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let page = Page::from_overfetch(rows, request.limit(), |r| {
        Cursor(r.updated_at, r.profile_id)
    });
    Ok(Json(Page {
        items: page
            .items
            .into_iter()
            .filter_map(|r| {
                profiles.get(&r.profile_id).cloned().map(|profile| Member {
                    profile,
                    role: r.role,
                    status: r.status,
                    since: r.updated_at,
                })
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}

/// Accepts a request to join. Moderators and above.
#[utoipa::path(post, path = "/groups/{id}/members/{profile}/approve", tag = "groups", operation_id = "approveMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn approve(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let (actor, _, _, _) = acting_role(&state, &viewer, id, Role::Moderator).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    match membership(&mut tx, id, profile).await? {
        Some(m) if m.status == Status::Pending => {
            activate(&mut tx, &state, id, profile, Some(actor)).await?;
            publish(
                &mut tx,
                state.ids(),
                &JoinApproved {
                    group_id: id,
                    profile_id: profile,
                    by_id: actor,
                },
            )
            .await?;
        }
        _ => return Err(Error::not_found("request").into()),
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The target's membership, which `role` must outrank.
async fn outranked(
    conn: &mut PgConnection,
    group: Id,
    profile: Id,
    role: Role,
) -> Result<Membership> {
    let target = membership(conn, group, profile)
        .await?
        .ok_or(Error::not_found("member"))?;
    if !role.outranks(target.role) {
        return Err(Error::forbidden("role_too_high"));
    }
    Ok(target)
}

/// Removes a member, request or invitation. Moderators and above, for
/// members below their own role.
#[utoipa::path(delete, path = "/groups/{id}/members/{profile}", tag = "groups", operation_id = "removeMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn remove_member(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let (_, role, _, _) = acting_role(&state, &viewer, id, Role::Moderator).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let target = outranked(&mut tx, id, profile, role).await?;
    sqlx::query!(
        "DELETE FROM group_members WHERE group_id = $1 AND profile_id = $2",
        id.get(),
        profile.get()
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if target.status == Status::Active {
        adjust_count(&mut tx, id, -1).await?;
        left(&state, &mut tx, id, profile).await?;
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RoleRequest {
    /// `admin`, `moderator` or `member`. Ownership moves with `/transfer`.
    pub role: Role,
}

/// Changes an active member's role. Admins set moderators and members;
/// only the owner names admins.
#[utoipa::path(put, path = "/groups/{id}/members/{profile}/role", tag = "groups", operation_id = "setMemberRole", params(("id" = Id, Path), ("profile" = Id, Path)), request_body = RoleRequest, responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn set_role(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, profile)): Path<(Id, Id)>,
    Json(request): Json<RoleRequest>,
) -> ApiResult<StatusCode> {
    let (_, role, _, _) = acting_role(&state, &viewer, id, Role::Admin).await?;
    if request.role == Role::Owner || !role.outranks(request.role) {
        return Err(Error::forbidden("role_too_high").into());
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let target = outranked(&mut tx, id, profile, role).await?;
    if target.status != Status::Active {
        return Err(Error::not_found("member").into());
    }
    sqlx::query!(
        "UPDATE group_members SET role = $3, updated_at = now() WHERE group_id = $1 AND profile_id = $2",
        id.get(),
        profile.get(),
        request.role as Role,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Bans a profile from the group; it can't rejoin or be invited until unbanned.
#[utoipa::path(post, path = "/groups/{id}/members/{profile}/ban", tag = "groups", operation_id = "banMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn ban(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let (actor, role, _, _) = acting_role(&state, &viewer, id, Role::Moderator).await?;
    if actor == profile {
        return Err(Error::invalid("profile", "self", "You can't ban yourself.").into());
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let current = membership(&mut tx, id, profile).await?;
    if let Some(target) = current
        && !role.outranks(target.role)
    {
        return Err(Error::forbidden("role_too_high").into());
    }
    sqlx::query!(
        "INSERT INTO group_members (group_id, profile_id, role, status) VALUES ($1, $2, 'member', 'banned')
         ON CONFLICT (group_id, profile_id) DO UPDATE SET role = 'member', status = 'banned', updated_at = now()",
        id.get(),
        profile.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if current.is_some_and(|m| m.status == Status::Active) {
        adjust_count(&mut tx, id, -1).await?;
        left(&state, &mut tx, id, profile).await?;
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/groups/{id}/members/{profile}/ban", tag = "groups", operation_id = "unbanMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204)))]
async fn unban(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    acting_role(&state, &viewer, id, Role::Moderator).await?;
    sqlx::query!(
        "DELETE FROM group_members WHERE group_id = $1 AND profile_id = $2 AND status = 'banned'",
        id.get(),
        profile.get()
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TransferRequest {
    pub profile_id: Id,
}

/// Makes an active member the owner; the current owner becomes an admin.
#[utoipa::path(post, path = "/groups/{id}/transfer", tag = "groups", operation_id = "transferGroup", params(("id" = Id, Path)), request_body = TransferRequest, responses((status = 200, body = Group)))]
async fn transfer(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<TransferRequest>,
) -> ApiResult<Json<Group>> {
    let (actor, role, _, _) = acting_role(&state, &viewer, id, Role::Owner).await?;
    if role != Role::Owner {
        return Err(Error::forbidden("permission_denied").into());
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    membership(&mut tx, id, request.profile_id)
        .await?
        .filter(|m| m.status == Status::Active)
        .ok_or(Error::not_found("member"))?;
    sqlx::query!("UPDATE group_members SET role = 'admin', updated_at = now() WHERE group_id = $1 AND role = 'owner'", id.get())
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
    sqlx::query!(
        "UPDATE group_members SET role = 'owner', updated_at = now() WHERE group_id = $1 AND profile_id = $2",
        id.get(),
        request.profile_id.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    let row = load_group(&mut tx, id)
        .await?
        .ok_or(Error::not_found("group"))?;
    let mine = membership(&mut tx, id, actor).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(to_group(row, mine)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InviteRequest {
    pub profile_id: Id,
}

/// Invites a person or organization. Any member may invite, except in
/// invite-only groups, where moderators and above do. Inviting someone who
/// asked to join, as a moderator, lets them in.
#[utoipa::path(post, path = "/groups/{id}/invitations", tag = "groups", operation_id = "inviteToGroup", params(("id" = Id, Path)), request_body = InviteRequest, responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn invite(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<InviteRequest>,
) -> ApiResult<StatusCode> {
    let (actor, role, group, _) = acting_role(&state, &viewer, id, Role::Member).await?;
    if group.join_policy == JoinPolicy::Invite && !role.at_least(Role::Moderator) {
        return Err(Error::forbidden("permission_denied").into());
    }
    let invitee = una_identity::load_profile(state.db(), request.profile_id)
        .await?
        .filter(|p| p.kind != ProfileKind::Group && p.status == ProfileStatus::Active)
        .ok_or(Error::not_found("profile"))?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    match membership(&mut tx, id, invitee.id).await? {
        Some(m) if m.status == Status::Banned => return Err(Error::forbidden("banned").into()),
        Some(m) if m.status == Status::Pending && role.at_least(Role::Moderator) => {
            activate(&mut tx, &state, id, invitee.id, Some(actor)).await?;
        }
        Some(_) => {}
        None => {
            sqlx::query!(
                "INSERT INTO group_members (group_id, profile_id, role, status, invited_by) VALUES ($1, $2, 'member', 'invited', $3)",
                id.get(),
                invitee.id.get(),
                actor.get(),
            )
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;
            publish(
                &mut tx,
                state.ids(),
                &Invited {
                    group_id: id,
                    profile_id: invitee.id,
                    by_id: actor,
                },
            )
            .await?;
        }
    }
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct InviteLinkRequest {
    pub max_uses: Option<i32>,
    /// Defaults to the site's setting.
    pub days: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InviteLink {
    pub id: Id,
    /// Shown once. Send it as `token` to join.
    pub token: String,
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

/// Creates a shareable invite link. Moderators and above.
#[utoipa::path(post, path = "/groups/{id}/invite-links", tag = "groups", operation_id = "createInviteLink", params(("id" = Id, Path)), request_body = InviteLinkRequest, responses((status = 201, body = InviteLink)))]
async fn create_invite_link(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<InviteLinkRequest>,
) -> ApiResult<(StatusCode, Json<InviteLink>)> {
    let (actor, _, _, _) = acting_role(&state, &viewer, id, Role::Moderator).await?;
    let default_days = state.settings().get::<GroupsSettings>().invite_link_days;
    let days = request.days.unwrap_or(default_days).clamp(1, 365);
    if request.max_uses.is_some_and(|n| !(1..=10_000).contains(&n)) {
        return Err(Error::invalid("max_uses", "out_of_range", "Must be 1 to 10000.").into());
    }
    let mut bytes = [0_u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("system RNG failed: {e}"))?;
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let link_id = state.new_id();
    let expires_at = sqlx::query_scalar!(
        "INSERT INTO group_invite_links (id, group_id, token_hash, created_by, max_uses, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6)) RETURNING expires_at",
        link_id.get(),
        id.get(),
        hash(&token),
        actor.get(),
        request.max_uses,
        days as i32,
    )
    .fetch_one(state.db().rw())
    .await
    .map_err(Error::from)?;
    let url = format!(
        "{}/groups/{id}/join?token={token}",
        state.config().http.app_url()
    );
    Ok((
        StatusCode::CREATED,
        Json(InviteLink {
            id: link_id,
            token,
            url,
            expires_at,
        }),
    ))
}

#[utoipa::path(delete, path = "/groups/{id}/invite-links/{link}", tag = "groups", operation_id = "revokeInviteLink", params(("id" = Id, Path), ("link" = Id, Path)), responses((status = 204)))]
async fn revoke_invite_link(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, link)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    acting_role(&state, &viewer, id, Role::Moderator).await?;
    sqlx::query!(
        "DELETE FROM group_invite_links WHERE id = $1 AND group_id = $2",
        link.get(),
        id.get()
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn left(state: &AppState, conn: &mut PgConnection, group: Id, profile: Id) -> Result<()> {
    let event = MemberLeft {
        group_id: group,
        profile_id: profile,
    };
    publish(conn, state.ids(), &event).await?;
    Ok(())
}
