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
use una_acl::Acl;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::row_actions::{PROFILE_ROW, RowSubject, lists};
use una_identity::{MaybeViewer, Place, Profile, ProfileKind, ProfileStatus, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::{Group, check_runs, looker, rights, to_group};
use crate::events::{Invited, JoinApproved, JoinRequested, MemberJoined, MemberLeft};
use crate::model::{
    GroupRow, JoinPolicy, Lock, Membership, Role, Status, Visibility, hold_members, load_group,
    locked_membership, membership, visible_group,
};
use crate::{GroupsSettings, permissions};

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

pub(crate) async fn adjust_count(conn: &mut PgConnection, group: Id, delta: i32) -> Result<()> {
    sqlx::query!(
        "UPDATE groups SET member_count = GREATEST(member_count + $2, 0) WHERE id = $1",
        group.get(),
        delta
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Makes `profile` an active member. A ban placed meanwhile stands
/// (`403 banned`), and someone already active is left as they are.
pub(crate) async fn activate(
    conn: &mut PgConnection,
    state: &AppState,
    group: Id,
    profile: Id,
    invited_by: Option<Id>,
) -> Result<()> {
    let changed = sqlx::query!(
        "INSERT INTO group_members (group_id, profile_id, role, status, invited_by, joined_at)
         VALUES ($1, $2, 'member', 'active', $3, now())
         ON CONFLICT (group_id, profile_id) DO UPDATE SET status = 'active', joined_at = now(), updated_at = now()
         WHERE group_members.status NOT IN ('banned', 'active')",
        group.get(),
        profile.get(),
        invited_by.map(Id::get),
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 0 {
        return match membership(conn, group, profile).await? {
            Some(m) if m.status == Status::Banned => Err(Error::forbidden("banned")),
            _ => Ok(()),
        };
    }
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

/// Who acts on a group's members ([`acting_role`]).
pub(crate) struct Acting {
    actor: Id,
    pub(crate) role: Role,
    pub(crate) group: GroupRow,
    /// Staff (`groups.manage_any`) acting as owner, not by a role of
    /// their own in the group: what they do is audited, and they can't
    /// let themselves in.
    as_staff: bool,
}

impl Acting {
    /// Audits what staff did in a group they don't run, in the change's
    /// transaction (`group.<action>`), about `profile` when the change is
    /// about a member. A role of their own in the group records nothing.
    async fn audit_in(
        &self,
        conn: &mut PgConnection,
        state: &AppState,
        viewer: &Viewer,
        ip: Option<std::net::IpAddr>,
        done: StaffAction<'_>,
    ) -> Result<()> {
        if !self.as_staff {
            return Ok(());
        }
        audit_staff_in(conn, state, viewer, ip, self.group.id, done).await
    }

    /// Staff acting as owner don't make themselves (or another profile of
    /// their account) a member: invited, approved or let in, they would
    /// read the group's members-only content with no record and no
    /// reason. A member of their own standing may.
    async fn refuse_self(
        &self,
        conn: &mut PgConnection,
        viewer: &Viewer,
        profile: Id,
    ) -> Result<()> {
        if self.as_staff
            && una_identity::owned_profile_ids(conn, viewer.account_id, viewer.workspace_id)
                .await?
                .contains(&profile)
        {
            return Err(Error::forbidden("staff_self_membership"));
        }
        Ok(())
    }
}

/// What staff did in a group, for its audit record (`group.<action>`).
pub(crate) struct StaffAction<'a> {
    action: &'a str,
    /// The member it is about, if any.
    profile: Option<Id>,
    details: serde_json::Value,
}

impl<'a> StaffAction<'a> {
    /// Something done to the group itself.
    pub(crate) fn on_group(action: &'a str) -> Self {
        Self {
            action,
            profile: None,
            details: serde_json::json!({}),
        }
    }

    /// Something done to one of its members.
    pub(crate) fn about(action: &'a str, profile: Id) -> Self {
        Self {
            profile: Some(profile),
            ..Self::on_group(action)
        }
    }

    /// Staff joining (`group.join`), `via` how: once in, they read its
    /// members-only content as any member does, and the record says they
    /// hold the right to manage every group.
    fn joined(profile: Id, via: &'a str) -> Self {
        Self::about("join", profile).with(serde_json::json!({ "via": via }))
    }

    pub(crate) fn with(self, details: serde_json::Value) -> Self {
        Self { details, ..self }
    }
}

/// Audits a staff action on a group in the change's transaction: the
/// group is the subject item, and the member it is about, if any, the
/// subject profile.
pub(crate) async fn audit_staff_in(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    ip: Option<std::net::IpAddr>,
    group: Id,
    done: StaffAction<'_>,
) -> Result<()> {
    let StaffAction {
        action,
        profile,
        details,
    } = done;
    let mut all = serde_json::json!({ "group": group, "profile": profile, "by": "staff" });
    if let (serde_json::Value::Object(all), serde_json::Value::Object(more)) = (&mut all, details) {
        all.extend(more);
    }
    una_acl::Record {
        action: &format!("group.{action}"),
        target: group.to_string(),
        details: all,
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip,
        subject: una_acl::Subject {
            account: None,
            profile: Some(profile.unwrap_or(group)),
            item: Some(group),
        },
        elevation: None,
    }
    .write_in(conn, state.ids())
    .await?;
    Ok(())
}

/// The acting profile and its active role, which must be at least `needed`.
/// While the account's standing limits it, an admin or a moderator can't use
/// theirs ([`check_runs`]) and counts as a member, and the owner may still
/// give the group away, as they must to leave it or to delete their profile.
/// The actor's membership stays locked until `conn`'s transaction ends, so
/// a role taken away meanwhile can't still be used.
pub(crate) async fn acting_role(
    state: &AppState,
    conn: &mut PgConnection,
    viewer: &Viewer,
    group: Id,
    needed: Role,
) -> Result<Acting> {
    let actor = viewer.require_profile()?;
    let staff = looker(state, &MaybeViewer(Some(viewer.clone()))).staff;
    let row = load_group(conn, viewer.place(), group)
        .await?
        .ok_or(Error::not_found("group"))?;
    let membership = locked_membership(conn, group, actor, Lock::Share).await?;
    let insider = membership.is_some_and(|m| matches!(m.status, Status::Active | Status::Invited));
    if row.visibility == Visibility::Secret && !insider && !staff {
        return Err(Error::not_found("group"));
    }
    let runs = check_runs(state, viewer);
    let theirs = membership
        .and_then(Membership::active_role)
        .filter(|role| role.at_least(needed));
    let (role, as_staff) = match (theirs, runs) {
        (Some(role), Ok(())) => (role, false),
        (Some(_), Err(_)) if needed == Role::Member => (Role::Member, false),
        (Some(Role::Owner), Err(_)) if needed == Role::Owner => (Role::Owner, false),
        // Staff act as owners, audited.
        _ if staff => (Role::Owner, true),
        (Some(_), Err(refused)) => return Err(refused),
        (None, _) => return Err(Error::forbidden("permission_denied")),
    };
    Ok(Acting {
        actor,
        role,
        group: row,
        as_staff,
    })
}

/// In what standing the viewer changes how the group looks to everyone: an
/// admin of it or above, else staff.
pub(crate) async fn administers(
    state: &AppState,
    conn: &mut PgConnection,
    viewer: &Viewer,
    group: Id,
) -> Result<una_content::Administers> {
    let acting = acting_role(state, conn, viewer, group, Role::Admin).await?;
    Ok(if acting.as_staff {
        una_content::Administers::Staff
    } else {
        una_content::Administers::Member
    })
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
        (status = 403, description = "`account_suspended`, `banned`, `invitation_required`, or `staff_self_membership` for staff joining by what they did as staff.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn join(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<JoinRequest>,
) -> ApiResult<Json<JoinResult>> {
    // Before the group is read: the answer doesn't say whether it's there.
    viewer.roles.check_not_suspended()?;
    let profile = viewer.require_profile()?;
    // Staff (`groups.manage_any`) join as everyone does, recorded, and
    // never by what they did as staff: a link made by any profile of
    // their account, or a group they opened themselves.
    let staff = looker(&state, &MaybeViewer(Some(viewer.clone()))).staff;
    let own = if staff {
        una_identity::owned_profile_ids(state.db().rw(), viewer.account_id, viewer.workspace_id)
            .await?
    } else {
        Vec::new()
    };
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[profile]).await?;
    // A link says of the group that it is there, to a workspace's guest too.
    let place = Place {
        guest: viewer.place().guest.filter(|_| request.token.is_none()),
        ..viewer.place()
    };
    let group = load_group(&mut tx, place, id)
        .await?
        .ok_or(Error::not_found("group"))?;
    let current = locked_membership(&mut tx, id, profile, Lock::Update).await?;
    let insider = current.is_some_and(|m| m.status == Status::Invited);
    let hidden = group.visibility == Visibility::Secret
        || viewer.place().guest.is_some() && current.is_none();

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
        .await?,
        None => None,
    };
    // Without a link, a secret group can't be joined or even confirmed to
    // exist, not even by a token that doesn't work; nor any, by a guest.
    if hidden && link.is_none() && !insider {
        return Err(Error::not_found("group").into());
    }
    if request.token.is_some() && link.is_none() {
        return Err(Error::unauthenticated_because("invalid_token").into());
    }

    let j = Joining {
        state: &state,
        viewer: &viewer,
        ip: ip.0,
        group: id,
        profile,
        staff,
    };
    let status = decide(
        &mut tx,
        &j,
        current.map(|m| m.status),
        link,
        &own,
        group.join_policy,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(JoinResult { status }))
}

/// Who joins which group, and whether as staff.
struct Joining<'a> {
    state: &'a AppState,
    viewer: &'a Viewer,
    ip: Option<std::net::IpAddr>,
    group: Id,
    profile: Id,
    staff: bool,
}

/// What joining makes of the joiner's membership, by what they hold: an
/// invitation, a link, or the group's join policy.
async fn decide(
    tx: &mut PgConnection,
    j: &Joining<'_>,
    current: Option<Status>,
    link: Option<Option<Id>>,
    own: &[Id],
    policy: JoinPolicy,
) -> Result<Status> {
    let (staff, id, profile) = (j.staff, j.group, j.profile);
    Ok(match current {
        Some(Status::Banned) => return Err(Error::forbidden("banned")),
        Some(Status::Active) => Status::Active,
        Some(Status::Invited) => {
            if staff {
                audit_staff_in(
                    tx,
                    j.state,
                    j.viewer,
                    j.ip,
                    id,
                    StaffAction::joined(profile, "invitation"),
                )
                .await?;
            }
            activate(tx, j.state, id, profile, None).await?;
            Status::Active
        }
        // A link made by a profile of the joiner's own account, who isn't
        // a member: staff acting as owner made it, and they don't let
        // themselves in by it, as whichever profile.
        _ if staff && link.is_some_and(|by| by.is_some_and(|by| own.contains(&by))) => {
            return Err(Error::forbidden("staff_self_membership"));
        }
        _ if link.is_some() => {
            if staff {
                audit_staff_in(
                    tx,
                    j.state,
                    j.viewer,
                    j.ip,
                    id,
                    StaffAction::joined(profile, "link"),
                )
                .await?;
            }
            activate(tx, j.state, id, profile, link.flatten()).await?;
            Status::Active
        }
        Some(Status::Pending) => Status::Pending,
        None => join_by_policy(tx, j, policy).await?,
    })
}

async fn join_by_policy(
    tx: &mut PgConnection,
    j: &Joining<'_>,
    policy: JoinPolicy,
) -> Result<Status> {
    let (staff, id, profile) = (j.staff, j.group, j.profile);
    Ok(match policy {
        JoinPolicy::Open => {
            if staff && opened_as_staff(tx, id, j.viewer.account_id).await? {
                return Err(Error::forbidden("staff_self_membership"));
            }
            if staff {
                audit_staff_in(
                    tx,
                    j.state,
                    j.viewer,
                    j.ip,
                    id,
                    StaffAction::joined(profile, "open"),
                )
                .await?;
            }
            activate(tx, j.state, id, profile, None).await?;
            Status::Active
        }
        JoinPolicy::Approval => {
            sqlx::query!(
                "INSERT INTO group_members (group_id, profile_id, role, status) VALUES ($1, $2, 'member', 'pending')",
                id.get(),
                profile.get(),
            )
            .execute(&mut *tx)
            .await?;
            publish(
                tx,
                j.state.ids(),
                &JoinRequested {
                    group_id: id,
                    profile_id: profile,
                },
            )
            .await?;
            Status::Pending
        }
        JoinPolicy::Invite => return Err(Error::forbidden("invitation_required")),
    })
}

/// Whether the account, as staff, changed the group's visibility or join
/// policy (a `group.edit` of theirs that names either): staff who opened a
/// group don't then join it through the door they opened.
async fn opened_as_staff(conn: &mut PgConnection, group: Id, account: Id) -> Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM admin_audit
               WHERE subject_item_id = $1 AND account_id = $2 AND action = 'group.edit'
                 AND (jsonb_typeof(details->'visibility') = 'string'
                      OR jsonb_typeof(details->'join_policy') = 'string')
           ) AS "opened!""#,
        group.get(),
        account.get(),
    )
    .fetch_one(conn)
    .await
    .map_err(Error::from)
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
    let mut tx = state.db().rw().begin().await?;
    match locked_membership(&mut tx, id, profile, Lock::Update).await? {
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
            .await?;
            if m.status == Status::Active {
                adjust_count(&mut tx, id, -1).await?;
                left(&state, &mut tx, id, profile).await?;
            }
        }
        None => {}
    }
    tx.commit().await?;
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
    /// What the row offers the viewer (the `profile_row` menu), in its
    /// order: active members only; none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<una_identity::RowAction>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

/// A group's members, newest first. Those the acting profile blocks or is
/// blocked by are left out, but for the group's moderators and staff.
#[utoipa::path(get, path = "/groups/{id}/members", tag = "groups", operation_id = "listGroupMembers", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path), MembersQuery), responses((status = 200, body = Page<Member>)))]
async fn list_members(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<MembersQuery>,
) -> ApiResult<Json<Page<Member>>> {
    let looker = looker(&state, &viewer);
    let (group, membership) = visible_group(&state, looker, id).await?;
    let status = query.status.unwrap_or(Status::Active);
    let insider = membership.and_then(Membership::active_role);
    let runs = rights(&state, viewer.0.as_ref()).runs;
    let moderates = runs && insider.is_some_and(|r| r.at_least(Role::Moderator));
    let moderator = looker.staff || moderates;
    if status != Status::Active && !moderator {
        return Err(Error::forbidden("permission_denied").into());
    }
    // Staff reading who is in a secret group they aren't in, or who asked
    // to join, was invited or banned where they don't moderate: the
    // permission is the reason, and the read is recorded first.
    if looker.staff
        && !moderates
        && (status != Status::Active
            || (group.visibility == Visibility::Secret && insider.is_none()))
        && let Some(staff) = &viewer.0
    {
        let mut conn = state.db().rw().acquire().await?;
        audit_staff_in(
            &mut conn,
            &state,
            staff,
            None,
            id,
            StaffAction::on_group("members_read").with(serde_json::json!({ "status": status })),
        )
        .await?;
    }
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    // Moderators list everyone, as they must to moderate; anyone else
    // doesn't see those the acting profile blocks or is blocked by.
    let unseen = looker.profile.filter(|_| !moderator);
    let rows = sqlx::query!(
        r#"SELECT profile_id AS "profile_id: Id", role AS "role: Role", status AS "status: Status", updated_at
           FROM group_members m
           WHERE group_id = $1 AND status = $2 AND (updated_at, profile_id) < (COALESCE($3::timestamptz, 'infinity'), $4)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = $6 AND b.blocked_id = m.profile_id)
                                                    OR (b.blocker_id = m.profile_id AND b.blocked_id = $6))
           ORDER BY updated_at DESC, profile_id DESC LIMIT $5"#,
        id.get(),
        status as Status,
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        request.fetch_limit(),
        unseen.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?;
    let ids: Vec<Id> = rows.iter().map(|r| r.profile_id).collect();
    let profiles: std::collections::HashMap<Id, Profile> =
        una_identity::load_profiles_by_ids(&state, &ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let page = Page::from_overfetch(rows, request.limit(), |r| {
        Cursor(r.updated_at, r.profile_id)
    });
    let mut items: Vec<Member> = page
        .items
        .into_iter()
        .filter_map(|r| {
            profiles.get(&r.profile_id).cloned().map(|profile| Member {
                profile,
                role: r.role,
                status: r.status,
                since: r.updated_at,
                actions: Vec::new(),
            })
        })
        .collect();
    // Requests, invitations and bans have the moderators' own tools.
    if status == Status::Active {
        add_row_actions(&state, &viewer, &mut items).await?;
    }
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

/// Each member's row actions, as the viewer may take them.
async fn add_row_actions(
    state: &AppState,
    viewer: &MaybeViewer,
    items: &mut [Member],
) -> Result<()> {
    let account = viewer.account_id();
    let rows: Vec<RowSubject> = items
        .iter()
        .map(|m| RowSubject {
            id: m.profile.id,
            own: Some(m.profile.account_id) == account,
        })
        .collect();
    let actions = state
        .ext::<una_identity::RowActions>()
        .resolve(state, viewer, PROFILE_ROW, lists::MEMBERS, &rows)
        .await?;
    for (item, actions) in items.iter_mut().zip(actions) {
        item.actions = actions;
    }
    Ok(())
}

/// Accepts a request to join. Moderators and above.
#[utoipa::path(post, path = "/groups/{id}/members/{profile}/approve", tag = "groups", operation_id = "approveMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn approve(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[viewer.require_profile()?, profile]).await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Moderator).await?;
    let actor = acting.actor;
    acting.refuse_self(&mut tx, &viewer, profile).await?;
    match locked_membership(&mut tx, id, profile, Lock::Update).await? {
        Some(m) if m.status == Status::Pending => {
            acting
                .audit_in(
                    &mut tx,
                    &state,
                    &viewer,
                    ip.0,
                    StaffAction::about("approve", profile),
                )
                .await?;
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
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The target's membership, which `role` must outrank.
async fn outranked(
    conn: &mut PgConnection,
    group: Id,
    profile: Id,
    role: Role,
) -> Result<Membership> {
    let target = locked_membership(conn, group, profile, Lock::Update)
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
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[viewer.require_profile()?, profile]).await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Moderator).await?;
    let target = outranked(&mut tx, id, profile, acting.role).await?;
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::about("remove", profile)
                .with(serde_json::json!({ "status": target.status })),
        )
        .await?;
    sqlx::query!(
        "DELETE FROM group_members WHERE group_id = $1 AND profile_id = $2",
        id.get(),
        profile.get()
    )
    .execute(&mut *tx)
    .await?;
    if target.status == Status::Active {
        adjust_count(&mut tx, id, -1).await?;
        left(&state, &mut tx, id, profile).await?;
    }
    tx.commit().await?;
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
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
    Json(request): Json<RoleRequest>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[viewer.require_profile()?, profile]).await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Admin).await?;
    let role = acting.role;
    if request.role == Role::Owner || !role.outranks(request.role) {
        return Err(Error::forbidden("role_too_high").into());
    }
    let target = outranked(&mut tx, id, profile, role).await?;
    if target.status != Status::Active {
        return Err(Error::not_found("member").into());
    }
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::about("set_role", profile)
                .with(serde_json::json!({ "from": target.role, "to": request.role })),
        )
        .await?;
    sqlx::query!(
        "UPDATE group_members SET role = $3, updated_at = now() WHERE group_id = $1 AND profile_id = $2",
        id.get(),
        profile.get(),
        request.role as Role,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Bans a profile from the group; it can't rejoin or be invited until unbanned.
#[utoipa::path(post, path = "/groups/{id}/members/{profile}/ban", tag = "groups", operation_id = "banMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn ban(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[viewer.require_profile()?, profile]).await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Moderator).await?;
    let (actor, role) = (acting.actor, acting.role);
    if actor == profile {
        return Err(Error::invalid("profile", "self", "You can't ban yourself.").into());
    }
    let current = locked_membership(&mut tx, id, profile, Lock::Update).await?;
    if let Some(target) = current
        && !role.outranks(target.role)
    {
        return Err(Error::forbidden("role_too_high").into());
    }
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::about("ban", profile),
        )
        .await?;
    sqlx::query!(
        "INSERT INTO group_members (group_id, profile_id, role, status, banned_by_role) VALUES ($1, $2, 'member', 'banned', $3)
         ON CONFLICT (group_id, profile_id) DO UPDATE
         SET role = 'member', status = 'banned', banned_by_role = $3, updated_at = now()",
        id.get(),
        profile.get(),
        role as Role,
    )
    .execute(&mut *tx)
    .await?;
    if current.is_some_and(|m| m.status == Status::Active) {
        adjust_count(&mut tx, id, -1).await?;
        left(&state, &mut tx, id, profile).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lifts a ban. It takes at least the role of whoever placed it.
#[utoipa::path(delete, path = "/groups/{id}/members/{profile}/ban", tag = "groups", operation_id = "unbanMember", params(("id" = Id, Path), ("profile" = Id, Path)), responses((status = 204), (status = 403, description = "`role_too_high`.", body = Problem, content_type = "application/problem+json")))]
async fn unban(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[viewer.require_profile()?, profile]).await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Moderator).await?;
    let role = acting.role;
    let banned_by = sqlx::query_scalar!(
        r#"SELECT banned_by_role AS "role: Role" FROM group_members
           WHERE group_id = $1 AND profile_id = $2 AND status = 'banned' FOR UPDATE"#,
        id.get(),
        profile.get()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(banned_by) = banned_by else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if banned_by.is_some_and(|by| !role.at_least(by)) {
        return Err(Error::forbidden("role_too_high").into());
    }
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::about("unban", profile),
        )
        .await?;
    sqlx::query!(
        "DELETE FROM group_members WHERE group_id = $1 AND profile_id = $2 AND status = 'banned'",
        id.get(),
        profile.get()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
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
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<TransferRequest>,
) -> ApiResult<Json<Group>> {
    let mut tx = state.db().rw().begin().await?;
    hold_members(
        &mut tx,
        id,
        &[viewer.require_profile()?, request.profile_id],
    )
    .await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Owner).await?;
    let (actor, role) = (acting.actor, acting.role);
    if role != Role::Owner {
        return Err(Error::forbidden("permission_denied").into());
    }
    locked_membership(&mut tx, id, request.profile_id, Lock::Update)
        .await?
        .filter(|m| m.status == Status::Active)
        .ok_or(Error::not_found("member"))?;
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::about("transfer", request.profile_id),
        )
        .await?;
    sqlx::query!("UPDATE group_members SET role = 'admin', updated_at = now() WHERE group_id = $1 AND role = 'owner'", id.get())
        .execute(&mut *tx)
        .await?;
    sqlx::query!(
        "UPDATE group_members SET role = 'owner', updated_at = now() WHERE group_id = $1 AND profile_id = $2",
        id.get(),
        request.profile_id.get(),
    )
    .execute(&mut *tx)
    .await?;
    let row = load_group(&mut tx, viewer.place(), id)
        .await?
        .ok_or(Error::not_found("group"))?;
    let mine = membership(&mut tx, id, actor).await?;
    tx.commit().await?;
    let rights = rights(&state, Some(&viewer));
    Ok(Json(to_group(row, mine, rights)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InviteRequest {
    pub profile_id: Id,
}

/// Invites a person or organization. Any member may invite into an open
/// group; where joining needs approval or an invitation, moderators and
/// above do. Inviting someone who asked to join, as a moderator, lets them in.
/// Only an invitation that wasn't there counts against the hourly limit.
///
/// Not across a block: `403 blocked` when the viewer blocks the profile,
/// `404` when it blocks the viewer, as for a profile that isn't there.
#[utoipa::path(post, path = "/groups/{id}/invitations", tag = "groups", operation_id = "inviteToGroup", params(("id" = Id, Path)), request_body = InviteRequest, responses((status = 204), (status = 403, description = "`blocked`, `banned`, `permission_denied` or `quota_used_up`.", body = Problem, content_type = "application/problem+json"), (status = 404, body = Problem, content_type = "application/problem+json"), (status = 409, description = "`already_member`.", body = Problem, content_type = "application/problem+json")))]
async fn invite(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<InviteRequest>,
) -> ApiResult<StatusCode> {
    acl.check(&viewer.roles, permissions::INVITE)?;
    let invitee = una_identity::load_profile(state.db(), viewer.place(), request.profile_id)
        .await?
        .filter(|p| p.kind != ProfileKind::Group && p.status == ProfileStatus::Active)
        .ok_or(Error::not_found("profile"))?;
    let mut tx = state.db().rw().begin().await?;
    hold_members(&mut tx, id, &[viewer.require_profile()?, invitee.id]).await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Member).await?;
    let (actor, role) = (acting.actor, acting.role);
    let group = &acting.group;
    acting.refuse_self(&mut tx, &viewer, invitee.id).await?;
    // A member's invitation would let someone past the approval.
    if group.join_policy != JoinPolicy::Open && !role.at_least(Role::Moderator) {
        return Err(Error::forbidden("permission_denied").into());
    }
    if let Some(refused) =
        una_graph::refusal(una_graph::block_between(&mut tx, actor, invitee.id).await?)
    {
        return Err(refused.into());
    }
    let current = locked_membership(&mut tx, id, invitee.id, Lock::Update).await?;
    match current.map(|m| m.status) {
        Some(Status::Banned) => return Err(Error::forbidden("banned").into()),
        Some(Status::Active) => return Err(Error::conflict("already_member").into()),
        _ => {}
    }
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::about("invite", invitee.id),
        )
        .await?;
    match current {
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
            .await?;
            acl.consume_in(
                &mut tx,
                viewer.account_id,
                &viewer.roles,
                permissions::INVITE,
            )
            .await?;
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
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct InviteLinkRequest {
    pub max_uses: Option<i32>,
    /// Defaults to the site's setting.
    pub days: Option<u32>,
}

impl Validate for InviteLinkRequest {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            self.max_uses.is_some_and(|n| !(1..=10_000).contains(&n)),
            "max_uses",
            "out_of_range",
            "Must be 1 to 10000.",
        );
        checks.finish(self)
    }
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
#[utoipa::path(post, path = "/groups/{id}/invite-links", tag = "groups", operation_id = "createInviteLink", extensions(("x-una-secret" = json!(true))), params(("id" = Id, Path)), request_body = InviteLinkRequest, responses((status = 201, body = InviteLink)))]
async fn create_invite_link(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(request): Valid<InviteLinkRequest>,
) -> ApiResult<(StatusCode, Json<InviteLink>)> {
    acl.check(&viewer.roles, permissions::INVITE)?;
    let mut tx = state.db().rw().begin().await?;
    let acting = acting_role(&state, &mut tx, &viewer, id, Role::Moderator).await?;
    let actor = acting.actor;
    acting
        .audit_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            StaffAction::on_group("invite_link"),
        )
        .await?;
    let default_days = state.settings().get::<GroupsSettings>().invite_link_days;
    let days = request.days.unwrap_or(default_days).clamp(1, 365);
    let mut bytes = [0_u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("system RNG failed: {e}"))?;
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let link_id = state.new_id()?;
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
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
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
    let mut tx = state.db().rw().begin().await?;
    acting_role(&state, &mut tx, &viewer, id, Role::Moderator).await?;
    sqlx::query!(
        "DELETE FROM group_invite_links WHERE id = $1 AND group_id = $2",
        link.get(),
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn left(
    state: &AppState,
    conn: &mut PgConnection,
    group: Id,
    profile: Id,
) -> Result<()> {
    let event = MemberLeft {
        group_id: group,
        profile_id: profile,
    };
    publish(conn, state.ids(), &event).await?;
    Ok(())
}
