//! Who is in a workspace, as what, and how they leave it.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::Acl;
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::deletion::{Holding, ProfileDeletionCheck};
use una_identity::{HOME_WORKSPACE, ImagePath, Viewer, WorkspaceRole, leave_workspace};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::{Acting, Change, acting_in, lock, role_of};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(remove))
        .routes(routes!(set_role))
}

/// Someone in a workspace: what every profile shows of itself there,
/// whatever it keeps to fewer.
#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceMember {
    pub profile_id: Id,
    pub display_name: String,
    pub handle: Option<String>,
    pub avatar: Option<ImagePath>,
    pub role: WorkspaceRole,
    /// An agent rather than a person. Agents are added and removed where they
    /// are made.
    pub agent: bool,
    pub joined_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Who is in the workspace, newest first. Not for its guests, who see the
/// people of their groups.
#[utoipa::path(
    get, path = "/workspaces/{id}/members", tag = "workspaces", operation_id = "listWorkspaceMembers",
    params(("id" = Id, Path), PageRequest),
    responses(
        (status = 200, body = Page<WorkspaceMember>),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<WorkspaceMember>>> {
    acting_in(&viewer, id)?;
    acl.check(&viewer.roles, una_identity::permissions::PROFILES_VIEW)?;
    if viewer.workspace_role == WorkspaceRole::Guest {
        return Err(Error::forbidden("permission_denied").into());
    }
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query_as!(
        WorkspaceMember,
        r#"SELECT p.id AS "profile_id: Id", p.display_name, p.handle::text AS handle,
                  p.avatar_media_id AS "avatar: ImagePath", p.workspace_role AS "role: WorkspaceRole",
                  a.email::text LIKE '%@una.invalid' AS "agent!", p.created_at AS joined_at
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.workspace_id = $1 AND p.kind = 'person' AND p.status = 'active' AND p.id < $2
           ORDER BY p.id DESC LIMIT $3"#,
        id.get(),
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |m: &WorkspaceMember| Cursor(m.profile_id),
    )))
}

/// How many others own the workspace, and how many other people are in it,
/// both of those who can act now.
struct Others {
    owners: i64,
    people: i64,
}

async fn others(conn: &mut PgConnection, workspace: Id, than: Id) -> Result<Others> {
    Ok(sqlx::query_as!(
        Others,
        r#"SELECT count(*) FILTER (WHERE p.workspace_role = 'owner') AS "owners!", count(*) AS "people!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.workspace_id = $1 AND p.id <> $2 AND p.kind = 'person' AND p.status = 'active'
             AND a.status = 'active' AND a.email::text NOT LIKE '%@una.invalid'"#,
        workspace.get(),
        than.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// Refuses to lose a workspace's last owner while others are in it: one of
/// them has to be made an owner first.
async fn keep_an_owner(conn: &mut PgConnection, workspace: Id, without: Id) -> Result<()> {
    let others = others(conn, workspace, without).await?;
    if others.owners == 0 && others.people > 0 {
        return Err(Error::conflict("last_owner"));
    }
    Ok(())
}

/// Whether `profile` is a person, and not a service such as an agent.
async fn is_person(conn: &mut PgConnection, profile: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT a.email::text NOT LIKE '%@una.invalid' AS "person!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1"#,
        profile.get(),
    )
    .fetch_optional(conn)
    .await?
    .unwrap_or_default())
}

/// What `profile` is in the workspace, for a change to it by who runs it.
async fn theirs(conn: &mut PgConnection, workspace: Id, profile: Id) -> Result<WorkspaceRole> {
    match role_of(conn, workspace, profile).await? {
        Some(role) if is_person(conn, profile).await? => Ok(role),
        _ => Err(Error::not_found("member")),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WorkspaceRoleChange {
    pub role: WorkspaceRole,
}

/// Gives someone another role: an owner to anyone, themselves included, an
/// admin to members and guests, as either of these.
#[utoipa::path(
    put, path = "/workspaces/{id}/members/{profile_id}/role", tag = "workspaces", operation_id = "setWorkspaceRole",
    params(("id" = Id, Path), ("profile_id" = Id, Path)), request_body = WorkspaceRoleChange,
    responses(
        (status = 204),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_owner`: make someone else an owner first.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_role(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
    Json(change): Json<WorkspaceRoleChange>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    let acting = Acting::hold(&mut tx, &state, &viewer, id).await?;
    let had = theirs(&mut tx, id, profile).await?;
    acting.require_over(had)?;
    acting.require_over(change.role)?;
    if had == change.role {
        return Ok(StatusCode::NO_CONTENT);
    }
    if had == WorkspaceRole::Owner {
        // Also with nobody else in it: a workspace keeps an owner.
        if others(&mut tx, id, profile).await?.owners == 0 {
            return Err(Error::conflict("last_owner").into());
        }
    }
    sqlx::query!(
        "UPDATE profiles SET workspace_role = $2, updated_at = now() WHERE id = $1",
        profile.get(),
        change.role as WorkspaceRole,
    )
    .execute(&mut *tx)
    .await?;
    Change::new("role", id)
        .with(json!({ "from": had, "to": change.role }))
        .about(profile)
        .by(&viewer, acting.profile, ip)
        .write(&mut tx, &state)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes someone out of the workspace, or leaves it: one's own profile.
///
/// Nobody acts as the profile from then on, and its memberships in groups
/// end; what it wrote stays, under its name. Groups it owned pass to the
/// next in each, while someone who leaves hands them on first. Asked back,
/// the same person has the same profile.
#[utoipa::path(
    delete, path = "/workspaces/{id}/members/{profile_id}", tag = "workspaces", operation_id = "removeWorkspaceMember",
    params(("id" = Id, Path), ("profile_id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_owner`: make someone else an owner first; or `owns_groups` for someone leaving: hand them on first.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn remove(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, profile)): Path<(Id, Id)>,
) -> ApiResult<Response> {
    let me = acting_in(&viewer, id)?;
    let leaving = profile == me;
    let mut tx = state.db().rw().begin().await?;
    if leaving {
        lock(&mut tx, id).await?;
        theirs(&mut tx, id, me).await?;
        if una_groups::workspace::owned_by(&mut tx, me).await? > 0 {
            return Err(Error::conflict("owns_groups").into());
        }
    } else {
        let acting = Acting::hold(&mut tx, &state, &viewer, id).await?;
        let had = theirs(&mut tx, id, profile).await?;
        acting.require_over(had)?;
    }
    keep_an_owner(&mut tx, id, profile).await?;
    una_groups::workspace::leave_all(&mut tx, &state, profile).await?;
    sqlx::query!(
        "UPDATE workspace_invitations SET revoked_at = now()
         WHERE inviter_id = $1 AND accepted_at IS NULL AND revoked_at IS NULL",
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    let acts_now = leave_workspace(&mut tx, &state, profile, viewer.session_id).await?;
    Change::new(if leaving { "leave" } else { "remove" }, id)
        .about(profile)
        .by(&viewer, me, ip)
        .write(&mut tx, &state)
        .await?;
    tx.commit().await?;
    if leaving {
        una_identity::forget_sessions(&state, viewer.account_id);
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Some(now) = acts_now {
        response.extensions_mut().insert(now);
    }
    Ok(response)
}

/// A workspace's last owner isn't deleted alone while others are in it
/// (`409 last_owner`).
pub(crate) struct LastOwner;

impl ProfileDeletionCheck for LastOwner {
    fn holds<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        profile: Id,
    ) -> BoxFuture<'a, Result<Option<Holding>>> {
        Box::pin(async move {
            let Some(workspace) = una_identity::workspace_of(&mut *conn, profile)
                .await?
                .filter(|id| *id != HOME_WORKSPACE)
            else {
                return Ok(None);
            };
            if role_of(conn, workspace, profile).await? != Some(WorkspaceRole::Owner) {
                return Ok(None);
            }
            let others = others(conn, workspace, profile).await?;
            Ok(
                (others.owners == 0 && others.people > 0).then_some(Holding {
                    code: "last_owner",
                    count: 1,
                }),
            )
        })
    }
}

/// What a deleted profile leaves in its workspace: no invitation anyone could
/// still take, no address it wrote to, and an owner. An account may be
/// deleted whatever it owns, so its workspace passes to who has run it
/// longest, or has been in it longest.
pub(crate) async fn forget(state: &AppState, profile: Id) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let Some(workspace) = una_identity::workspace_of(&mut *tx, profile)
        .await?
        .filter(|id| *id != HOME_WORKSPACE)
    else {
        return Ok(());
    };
    lock(&mut tx, workspace).await?;
    sqlx::query!(
        "DELETE FROM workspace_invitations WHERE inviter_id = $1 AND accepted_at IS NULL",
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE workspace_invitations SET email = NULL
         WHERE (inviter_id = $1 OR accepted_by = $1) AND email IS NOT NULL",
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    let heir = sqlx::query_scalar!(
        r#"UPDATE profiles SET workspace_role = 'owner', updated_at = now()
           WHERE id = (
               SELECT p.id FROM profiles p JOIN accounts a ON a.id = p.account_id
               WHERE p.workspace_id = $1 AND p.kind = 'person' AND p.status = 'active'
                 AND a.status = 'active' AND a.email::text NOT LIKE '%@una.invalid'
                 AND p.workspace_role IN ('admin', 'member')
               ORDER BY p.workspace_role, p.id LIMIT 1)
             AND NOT EXISTS (
               SELECT 1 FROM profiles o JOIN accounts a ON a.id = o.account_id
               WHERE o.workspace_id = $1 AND o.workspace_role = 'owner'
                 AND o.status NOT IN ('deleted', 'left') AND a.status <> 'deleted')
           RETURNING id AS "id: Id""#,
        workspace.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(heir) = heir {
        Change::new("role", workspace)
            .with(json!({ "to": WorkspaceRole::Owner, "by": "last_owner_deleted" }))
            .about(heir)
            .write(&mut tx, state)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
