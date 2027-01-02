//! Workspaces themselves: making one, the viewer's own, and the one they act
//! in. A request reaches no other: one of somebody else's answers as what
//! doesn't exist.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::{Acl, Record, Subject};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{HOME_WORKSPACE, NewMember, Viewer, WorkspaceRole, join_workspace};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{name, permissions};

/// Workspaces one account may be in, left ones with them: what
/// `GET /workspaces` answers whole.
pub(crate) const MAX_WORKSPACES: i64 = 100;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create, mine))
        .routes(routes!(get, update))
}

/// A workspace, and what the viewer is in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Workspace {
    pub id: Id,
    pub name: String,
    /// The name its address is made of.
    pub slug: String,
    /// The viewer's profile there: `PUT /me/active-profile` with it goes to
    /// the workspace.
    pub profile_id: Id,
    pub role: WorkspaceRole,
    /// The viewer is out of it: it can't be gone to, and the profile can
    /// still be deleted (`DELETE /profiles/{id}`).
    pub left: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewWorkspace {
    /// 1 to 100 characters.
    pub name: String,
    /// The name its address is made of: 2 to 40 lowercase Latin letters,
    /// digits and hyphens. Without one it is made from the name.
    pub slug: Option<String>,
    /// What the viewer is called there. Nothing of their other profiles is
    /// shown in it.
    pub display_name: String,
}

pub struct CheckedWorkspace {
    name: String,
    slug: Option<String>,
    display_name: String,
}

impl Validate for NewWorkspace {
    type Checked = CheckedWorkspace;

    fn validate(self) -> std::result::Result<CheckedWorkspace, Vec<FieldError>> {
        let mut checks = Checks::default();
        let one = |r: std::result::Result<String, FieldError>| r.map_err(|e| vec![e]);
        let name = checks.take(one(name::check_name(&self.name)));
        let slug = self
            .slug
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| checks.take(one(name::check_slug(&s))));
        let display_name =
            checks.take(one(una_identity::validate_display_name(&self.display_name)));
        let (Some(name), Some(display_name)) = (name, display_name) else {
            return Err(checks.into_errors());
        };
        checks.finish(CheckedWorkspace {
            name,
            slug,
            display_name,
        })
    }
}

/// Makes a workspace with the viewer as its owner, under a new profile. The
/// session goes on acting as it did: `PUT /me/active-profile` goes there.
#[utoipa::path(
    post, path = "/workspaces", tag = "workspaces", operation_id = "createWorkspace",
    request_body = NewWorkspace,
    responses(
        (status = 201, body = Workspace),
        (status = 403, description = "`workspaces_off` on a site that doesn't let people make them, `permission_denied` or `quota_used_up`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`slug_taken` or `workspace_limit`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(new): Valid<NewWorkspace>,
) -> ApiResult<(StatusCode, Json<Workspace>)> {
    if !crate::enabled(&state) {
        return Err(Error::forbidden("workspaces_off").into());
    }
    let mut tx = state.db().rw().begin().await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    check_room(&mut tx, viewer.account_id).await?;
    let (id, _) = name::make(&mut tx, &state, &new.name, new.slug.as_deref()).await?;
    let member = NewMember {
        account_id: viewer.account_id,
        workspace_id: id,
        role: WorkspaceRole::Owner,
        display_name: &new.display_name,
    };
    let profile = join_workspace(&mut tx, &state, member).await?;
    Change::new("create", id)
        .by(&viewer, profile, ip)
        .write(&mut tx, &state)
        .await?;
    let made = load(&mut tx, profile).await?;
    tx.commit().await?;
    una_identity::forget_sessions(&state, viewer.account_id);
    Ok((StatusCode::CREATED, Json(made)))
}

/// Refuses one workspace more than an account may be in. Locks the account
/// until the transaction ends, so two at once count each other.
pub(crate) async fn check_room(conn: &mut PgConnection, account: Id) -> Result<()> {
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
        account.get()
    )
    .fetch_one(&mut *conn)
    .await?;
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM profiles
           WHERE account_id = $1 AND workspace_id <> 1 AND kind <> 'group' AND status <> 'deleted'"#,
        account.get(),
    )
    .fetch_one(conn)
    .await?;
    if n >= MAX_WORKSPACES {
        return Err(Error::conflict("workspace_limit"));
    }
    Ok(())
}

/// The workspaces the viewer's account is in, and those it left, by name. The
/// site's own isn't one of them.
#[utoipa::path(
    get, path = "/workspaces", tag = "workspaces", operation_id = "listMyWorkspaces",
    responses((status = 200, body = Vec<Workspace>)),
)]
async fn mine(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<Workspace>>> {
    let rows = sqlx::query_as!(
        Workspace,
        r#"SELECT w.id AS "id: Id", w.name, w.slug AS "slug!", p.id AS "profile_id: Id",
                  p.workspace_role AS "role: WorkspaceRole", p.status = 'left' AS "left!", w.created_at
           FROM profiles p JOIN workspaces w ON w.id = p.workspace_id
           WHERE p.account_id = $1 AND p.workspace_id <> 1 AND p.kind <> 'group' AND p.status <> 'deleted'
           ORDER BY lower(w.name), w.id LIMIT $2"#,
        viewer.account_id.get(),
        MAX_WORKSPACES,
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(rows))
}

/// The workspace of a profile in it, as its person is answered it.
pub(crate) async fn load(conn: &mut PgConnection, profile: Id) -> Result<Workspace> {
    sqlx::query_as!(
        Workspace,
        r#"SELECT w.id AS "id: Id", w.name, w.slug AS "slug!", p.id AS "profile_id: Id",
                  p.workspace_role AS "role: WorkspaceRole", p.status = 'left' AS "left!", w.created_at
           FROM profiles p JOIN workspaces w ON w.id = p.workspace_id
           WHERE p.id = $1 AND p.workspace_id <> 1"#,
        profile.get(),
    )
    .fetch_optional(conn)
    .await?
    .ok_or(Error::not_found("workspace"))
}

/// The viewer's profile in the workspace `id`, which is the one they act in:
/// `404` for any other, theirs or not.
pub(crate) fn acting_in(viewer: &Viewer, id: Id) -> Result<Id> {
    if id != viewer.workspace_id || id == HOME_WORKSPACE {
        return Err(Error::not_found("workspace"));
    }
    viewer.require_profile()
}

/// The workspace the viewer acts in.
#[utoipa::path(
    get, path = "/workspaces/{id}", tag = "workspaces", operation_id = "getWorkspace",
    params(("id" = Id, Path)),
    responses((status = 200, body = Workspace), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Workspace>> {
    let me = acting_in(&viewer, id)?;
    let mut conn = state.db().ro().acquire().await?;
    Ok(Json(load(&mut conn, me).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WorkspaceUpdate {
    pub name: Option<String>,
    /// Its address changes with it, and the old one is free for others.
    pub slug: Option<String>,
}

impl Validate for WorkspaceUpdate {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        let one = |r: std::result::Result<String, FieldError>| r.map_err(|e| vec![e]);
        let name = self
            .name
            .and_then(|n| checks.take(one(name::check_name(&n))));
        let slug = self
            .slug
            .and_then(|s| checks.take(one(name::check_slug(&s))));
        checks.finish(Self { name, slug })
    }
}

/// Renames the workspace. Its owners and admins may.
#[utoipa::path(
    patch, path = "/workspaces/{id}", tag = "workspaces", operation_id = "updateWorkspace",
    params(("id" = Id, Path)), request_body = WorkspaceUpdate,
    responses(
        (status = 200, body = Workspace),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`slug_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(change): Valid<WorkspaceUpdate>,
) -> ApiResult<Json<Workspace>> {
    let mut tx = state.db().rw().begin().await?;
    let acting = Acting::hold(&mut tx, &state, &viewer, id).await?;
    sqlx::query!(
        "UPDATE workspaces SET name = COALESCE($2, name), slug = COALESCE($3, slug) WHERE id = $1",
        id.get(),
        change.name,
        change.slug,
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?;
    Change::new("update", id)
        .with(json!({ "name": change.name, "slug": change.slug }))
        .by(&viewer, acting.profile, ip)
        .write(&mut tx, &state)
        .await?;
    let now = load(&mut tx, acting.profile).await?;
    tx.commit().await?;
    Ok(Json(now))
}

/// Who runs the workspace they act in, for a change to it or its people.
pub(crate) struct Acting {
    pub(crate) profile: Id,
    pub(crate) role: WorkspaceRole,
}

impl Acting {
    /// Refuses unless the viewer runs the workspace. It stays locked until
    /// the transaction ends, as every change to its people and invitations
    /// locks it first: the role read here is still theirs when the change
    /// commits, and the last owner can't be lost to two changes at once.
    pub(crate) async fn hold(
        conn: &mut PgConnection,
        state: &AppState,
        viewer: &Viewer,
        id: Id,
    ) -> Result<Self> {
        let profile = acting_in(viewer, id)?;
        state
            .ext::<Acl>()
            .check(&viewer.roles, permissions::MANAGE)?;
        lock(conn, id).await?;
        let role = role_of(conn, id, profile)
            .await?
            .filter(|role| role.runs())
            .ok_or(Error::forbidden("permission_denied"))?;
        Ok(Self { profile, role })
    }

    /// Refuses to give `role`, or to act on someone who has it, above what
    /// the viewer's own may.
    pub(crate) fn require_over(&self, role: WorkspaceRole) -> Result<()> {
        if self.role.manages(role) {
            Ok(())
        } else {
            Err(Error::forbidden("permission_denied"))
        }
    }
}

/// Lets one transaction at a time change who is in a workspace.
pub(crate) async fn lock(conn: &mut PgConnection, id: Id) -> Result<()> {
    sqlx::query!(
        "SELECT id FROM workspaces WHERE id = $1 FOR UPDATE",
        id.get()
    )
    .fetch_optional(conn)
    .await?
    .ok_or(Error::not_found("workspace"))?;
    Ok(())
}

/// What `profile` is in the workspace, while it is in it.
pub(crate) async fn role_of(
    conn: &mut PgConnection,
    workspace: Id,
    profile: Id,
) -> Result<Option<WorkspaceRole>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT workspace_role AS "role: WorkspaceRole" FROM profiles
           WHERE id = $1 AND workspace_id = $2 AND kind <> 'group' AND status NOT IN ('deleted', 'left')"#,
        profile.get(),
        workspace.get(),
    )
    .fetch_optional(conn)
    .await?)
}

/// One change to a workspace, for the audit log (`workspace.<action>`). An
/// address isn't part of it.
pub(crate) struct Change<'a> {
    action: &'a str,
    workspace: Id,
    details: serde_json::Value,
    about: Option<Id>,
    account: Option<Id>,
    profile: Option<Id>,
    ip: Option<std::net::IpAddr>,
}

impl<'a> Change<'a> {
    pub(crate) fn new(action: &'a str, workspace: Id) -> Self {
        Self {
            action,
            workspace,
            details: json!({}),
            about: None,
            account: None,
            profile: None,
            ip: None,
        }
    }

    pub(crate) fn with(self, details: serde_json::Value) -> Self {
        Self { details, ..self }
    }

    /// Whom it is about.
    pub(crate) fn about(self, profile: Id) -> Self {
        Self {
            about: Some(profile),
            ..self
        }
    }

    pub(crate) fn by(self, viewer: &Viewer, profile: Id, ip: ClientIp) -> Self {
        Self {
            account: Some(viewer.account_id),
            profile: Some(profile),
            ip: ip.0,
            ..self
        }
    }

    pub(crate) async fn write(self, conn: &mut PgConnection, state: &AppState) -> Result<()> {
        Record {
            action: &format!("workspace.{}", self.action),
            target: self.workspace.to_string(),
            details: self.details,
            account: self.account,
            profile: self.profile,
            ip: self.ip,
            subject: self.about.map_or_else(Subject::default, Subject::profile),
            elevation: None,
        }
        .write_in(conn, state.ids())
        .await?;
        Ok(())
    }
}
