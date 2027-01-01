//! Asking people into a workspace: by email, which only the account with
//! that address can take, or with a link whoever has it can take once.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_acl::Acl;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{NewMember, Viewer, WorkspaceRole, join_workspace};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, rate};
use una_mail::SendEmail;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::{Acting, Change, Workspace, check_room, load, lock};
use crate::{WorkspacesSettings, permissions};

/// Groups one invitation may put someone into.
const MAX_GROUPS: usize = 20;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(invite, list))
        .routes(routes!(revoke))
        .routes(routes!(check))
        .routes(routes!(accept))
}

/// An invitation's code, told from an invitation to the site by how it
/// starts.
pub struct Code(String);

impl Code {
    const PREFIX: &'static str = "ws_";

    pub(crate) fn read(given: &str) -> Option<Self> {
        let given = given.trim();
        given
            .starts_with(Self::PREFIX)
            .then(|| Self(given.to_owned()))
    }

    fn new() -> Result<Self> {
        let mut bytes = [0_u8; 24];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("system RNG failed: {e}"))?;
        Ok(Self(format!(
            "{}{}",
            Self::PREFIX,
            URL_SAFE_NO_PAD.encode(bytes)
        )))
    }

    fn hash(&self) -> Vec<u8> {
        Sha256::digest(self.0.as_bytes()).to_vec()
    }

    fn link(&self, state: &AppState) -> String {
        format!(
            "{}/register?invite={}",
            state.config().http.app_url(),
            self.0
        )
    }
}

/// An invitation that can be taken now.
pub(crate) struct Invitation {
    pub(crate) id: Id,
    pub(crate) workspace_id: Id,
    pub(crate) workspace_name: String,
    pub(crate) inviter_id: Id,
    pub(crate) inviter_name: String,
    pub(crate) email: Option<String>,
    pub(crate) role: WorkspaceRole,
    pub(crate) group_ids: Vec<i64>,
}

impl Invitation {
    /// Only the address it was sent to takes an invitation that was sent.
    pub(crate) fn check_address(&self, email: &str) -> Result<()> {
        match &self.email {
            Some(to) if !to.eq_ignore_ascii_case(email.trim()) => {
                Err(Error::forbidden("invitation_other_address"))
            }
            _ => Ok(()),
        }
    }

    /// Uses it up for `profile`, which is in the workspace already, and puts
    /// it into the invitation's groups. A guest with none of them left to see
    /// has nothing to come for.
    pub(crate) async fn accept(
        &self,
        conn: &mut PgConnection,
        state: &AppState,
        profile: Id,
    ) -> Result<()> {
        sqlx::query!(
            "UPDATE workspace_invitations SET accepted_at = now(), accepted_by = $2 WHERE id = $1",
            self.id.get(),
            profile.get(),
        )
        .execute(&mut *conn)
        .await?;
        let groups: Vec<Id> = self.group_ids.iter().copied().map(Id::from_raw).collect();
        let joined =
            una_groups::workspace::bring_in(conn, state, &groups, self.inviter_id, profile).await?;
        if joined == 0 && self.role == WorkspaceRole::Guest {
            return Err(Error::forbidden("invitation_ended"));
        }
        Change::new("join", self.workspace_id)
            .with(json!({ "invitation": self.id, "role": self.role }))
            .about(profile)
            .write(conn, state)
            .await
    }
}

/// The invitation a code names, while it can be taken: whoever sent it still
/// runs the workspace, and could still give the role.
pub(crate) async fn find(conn: &mut PgConnection, code: &Code) -> Result<Option<Invitation>> {
    let row = sqlx::query!(
        r#"SELECT i.id AS "id: Id", i.workspace_id AS "workspace_id: Id", w.name AS workspace_name,
                  p.id AS "inviter_id: Id", p.display_name AS inviter_name,
                  p.workspace_role AS "inviter_role: WorkspaceRole",
                  i.email::text, i.role AS "role: WorkspaceRole", i.group_ids
           FROM workspace_invitations i
           JOIN workspaces w ON w.id = i.workspace_id
           JOIN profiles p ON p.id = i.inviter_id AND p.status = 'active'
           WHERE i.token_hash = $1 AND i.accepted_at IS NULL AND i.revoked_at IS NULL AND i.expires_at > now()"#,
        code.hash(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row
        .filter(|r| r.inviter_role.manages(r.role))
        .map(|r| Invitation {
            id: r.id,
            workspace_id: r.workspace_id,
            workspace_name: r.workspace_name,
            inviter_id: r.inviter_id,
            inviter_name: r.inviter_name,
            email: r.email,
            role: r.role,
            group_ids: r.group_ids,
        }))
}

/// [`find`] for taking it, which one transaction at a time does: whoever
/// comes second finds it ended.
pub(crate) async fn take(conn: &mut PgConnection, code: &Code) -> Result<Invitation> {
    let ended = || Error::forbidden("invitation_ended");
    let found = find(conn, code).await?.ok_or_else(ended)?;
    lock(conn, found.workspace_id).await?;
    find(conn, code).await?.ok_or_else(ended)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceInvitationStatus {
    Pending,
    Accepted,
    Expired,
    Revoked,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceInvitation {
    pub id: Id,
    /// Where it was emailed; `null` for a link, and once the account with
    /// that address is deleted.
    pub email: Option<String>,
    pub role: WorkspaceRole,
    /// The groups whoever takes it is put into.
    pub group_ids: Vec<Id>,
    /// Who sent it; `null` once they are deleted.
    pub inviter_id: Option<Id>,
    pub status: WorkspaceInvitationStatus,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedWorkspaceInvitation {
    pub invitation: WorkspaceInvitation,
    /// The link to share, shown only now; `null` when it was emailed, since
    /// only whoever reads that mailbox may have it.
    pub link: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewWorkspaceInvitation {
    /// Emails the invitation here, and only the account with this address can
    /// take it. Without one the answer has a link, which works once.
    pub email: Option<String>,
    /// An admin may ask in members and guests, an owner anyone.
    pub role: WorkspaceRole,
    /// Groups to put them into, 20 at most, each one the viewer could invite
    /// someone into. A guest sees nothing else, so for one there is at least
    /// one.
    #[serde(default)]
    pub group_ids: Vec<Id>,
}

impl Validate for NewWorkspaceInvitation {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        self.email = self
            .email
            .filter(|e| !e.trim().is_empty())
            .and_then(|e| checks.take(una_identity::validate_email(&e).map_err(|e| vec![e])));
        self.group_ids.sort_unstable();
        self.group_ids.dedup();
        checks.fail_if(
            self.group_ids.len() > MAX_GROUPS,
            "group_ids",
            "too_many",
            "Choose 20 groups at most.",
        );
        checks.fail_if(
            self.group_ids.is_empty() && self.role == WorkspaceRole::Guest,
            "group_ids",
            "required",
            "Choose the groups the guest will see.",
        );
        checks.finish(self)
    }
}

/// Asks someone into the workspace: emails them, or answers a link to share.
/// One sent to an address before is replaced by the new one. The answer is
/// the same whoever the address belongs to, and whether or not they are in
/// the workspace already.
#[utoipa::path(
    post, path = "/workspaces/{id}/invitations", tag = "workspaces", operation_id = "inviteToWorkspace",
    extensions(("x-una-secret" = json!(true))),
    params(("id" = Id, Path)), request_body = NewWorkspaceInvitation,
    responses(
        (status = 201, body = CreatedWorkspaceInvitation),
        (status = 403, description = "`permission_denied`, also for a role or a group that isn't the viewer's to give, or `quota_used_up`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn invite(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(new): Valid<NewWorkspaceInvitation>,
) -> ApiResult<(StatusCode, Json<CreatedWorkspaceInvitation>)> {
    let mut tx = state.db().rw().begin().await?;
    let acting = Acting::hold(&mut tx, &state, &viewer, id).await?;
    acting.require_over(new.role)?;
    una_groups::workspace::may_bring(&mut tx, &state, &viewer, &new.group_ids).await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::INVITE,
    )
    .await?;
    if let Some(email) = &new.email {
        sqlx::query!(
            "UPDATE workspace_invitations SET revoked_at = now()
             WHERE workspace_id = $1 AND email = $2::text::citext AND accepted_at IS NULL AND revoked_at IS NULL",
            id.get(),
            email,
        )
        .execute(&mut *tx)
        .await?;
    }
    let days = state.settings().get::<WorkspacesSettings>().invite_days;
    let code = Code::new()?;
    let invitation = insert(&mut tx, &state, (id, acting.profile), &new, &code, days).await?;
    Change::new("invite", id)
        .with(json!({ "invitation": invitation.id, "role": new.role, "groups": new.group_ids }))
        .by(&viewer, acting.profile, ip)
        .write(&mut tx, &state)
        .await?;
    let link = code.link(&state);
    let link = match &new.email {
        Some(to) => {
            send(&mut tx, &state, (to, &viewer.locale), (&code, &link), days).await?;
            None
        }
        None => Some(link),
    };
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedWorkspaceInvitation { invitation, link }),
    ))
}

async fn insert(
    conn: &mut PgConnection,
    state: &AppState,
    (workspace, inviter): (Id, Id),
    new: &NewWorkspaceInvitation,
    code: &Code,
    days: u16,
) -> Result<WorkspaceInvitation> {
    let id = state.new_id()?;
    let groups: Vec<i64> = new.group_ids.iter().map(|id| id.get()).collect();
    let row = sqlx::query!(
        "INSERT INTO workspace_invitations (id, workspace_id, inviter_id, email, role, group_ids, token_hash, expires_at)
         VALUES ($1, $2, $3, $4::text::citext, $5, $6, $7, now() + make_interval(days => $8))
         RETURNING expires_at, created_at",
        id.get(),
        workspace.get(),
        inviter.get(),
        new.email,
        new.role as WorkspaceRole,
        &groups,
        code.hash(),
        i32::from(days),
    )
    .fetch_one(conn)
    .await?;
    Ok(WorkspaceInvitation {
        id,
        email: new.email.clone(),
        role: new.role,
        group_ids: new.group_ids.clone(),
        inviter_id: Some(inviter),
        status: WorkspaceInvitationStatus::Pending,
        expires_at: row.expires_at,
        created_at: row.created_at,
    })
}

/// Mails an invitation in the inviter's language: whose the address is isn't
/// known, and isn't looked up.
async fn send(
    conn: &mut PgConnection,
    state: &AppState,
    (to, locale): (&str, &str),
    (code, link): (&Code, &str),
    days: u16,
) -> Result<()> {
    let invitation = find(conn, code)
        .await?
        .ok_or(Error::forbidden("invitation_ended"))?;
    SendEmail {
        to: to.to_owned(),
        locale: locale.to_owned(),
        template: "workspaces.email.invitation".into(),
        args: BTreeMap::from([
            ("inviter".into(), invitation.inviter_name),
            ("workspace".into(), invitation.workspace_name),
            ("link".into(), link.to_owned()),
            ("days".into(), days.to_string()),
        ]),
        ..Default::default()
    }
    .queue(conn, state.ids())
    .await?;
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// The workspace's invitations, newest first, for who runs it. One is deleted
/// 90 days after `expires_at`, taken or not.
#[utoipa::path(
    get, path = "/workspaces/{id}/invitations", tag = "workspaces", operation_id = "listWorkspaceInvitations",
    params(("id" = Id, Path), PageRequest),
    responses(
        (status = 200, body = Page<WorkspaceInvitation>),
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
) -> ApiResult<Json<Page<WorkspaceInvitation>>> {
    crate::api::acting_in(&viewer, id)?;
    acl.check(&viewer.roles, permissions::MANAGE)?;
    if !viewer.workspace_role.runs() {
        return Err(Error::forbidden("permission_denied").into());
    }
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", email::text, role AS "role: WorkspaceRole", group_ids,
                  inviter_id AS "inviter_id: Id", accepted_at IS NOT NULL AS "accepted!",
                  revoked_at IS NOT NULL AS "revoked!", expires_at <= now() AS "expired!",
                  expires_at, created_at
           FROM workspace_invitations WHERE workspace_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3"#,
        id.get(),
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let invitations = rows
        .into_iter()
        .map(|r| WorkspaceInvitation {
            id: r.id,
            email: r.email,
            role: r.role,
            group_ids: r.group_ids.into_iter().map(Id::from_raw).collect(),
            inviter_id: r.inviter_id,
            status: match (r.accepted, r.revoked, r.expired) {
                (true, ..) => WorkspaceInvitationStatus::Accepted,
                (_, true, _) => WorkspaceInvitationStatus::Revoked,
                (_, _, true) => WorkspaceInvitationStatus::Expired,
                _ => WorkspaceInvitationStatus::Pending,
            },
            expires_at: r.expires_at,
            created_at: r.created_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        invitations,
        request.limit(),
        |i: &WorkspaceInvitation| Cursor(i.id),
    )))
}

/// Takes back an invitation nobody has taken.
#[utoipa::path(
    delete, path = "/workspaces/{id}/invitations/{invitation_id}", tag = "workspaces", operation_id = "revokeWorkspaceInvitation",
    params(("id" = Id, Path), ("invitation_id" = Id, Path)),
    responses(
        (status = 204, description = "Revoked."),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn revoke(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, invitation)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    let acting = Acting::hold(&mut tx, &state, &viewer, id).await?;
    let role = sqlx::query_scalar!(
        r#"UPDATE workspace_invitations SET revoked_at = now()
           WHERE id = $1 AND workspace_id = $2 AND accepted_at IS NULL AND revoked_at IS NULL
           RETURNING role AS "role: WorkspaceRole""#,
        invitation.get(),
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("invitation"))?;
    acting.require_over(role)?;
    Change::new("revoke", id)
        .with(json!({ "invitation": invitation }))
        .by(&viewer, acting.profile, ip)
        .write(&mut tx, &state)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckWorkspaceInvitation {
    pub code: String,
}

/// What an invitation is to, for the page its link opens. Everything but
/// `valid` is `null` or empty for one that can't be taken.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct WorkspaceInvitationCheck {
    pub valid: bool,
    pub workspace: Option<String>,
    pub inviter: Option<String>,
    pub role: Option<WorkspaceRole>,
    /// The address it was sent to, which the account that takes it has.
    pub email: Option<String>,
    /// The groups it puts whoever takes it into, 20 at most: where to go
    /// once in.
    pub groups: Vec<InvitationGroup>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvitationGroup {
    pub id: Id,
    pub name: String,
}

/// Whether an invitation can still be taken, and what it is to.
#[utoipa::path(
    post, path = "/workspaces/invitations/check", tag = "workspaces", operation_id = "checkWorkspaceInvitation",
    extensions(("x-una-secret" = json!(true))),
    security((), ("session" = []), ("bearer" = [])), request_body = CheckWorkspaceInvitation,
    responses((status = 200, body = WorkspaceInvitationCheck), (status = 429, body = Problem, content_type = "application/problem+json")),
)]
async fn check(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(input): Json<CheckWorkspaceInvitation>,
) -> ApiResult<Json<WorkspaceInvitationCheck>> {
    limit(&state, ip).await?;
    let mut conn = state.db().rw().acquire().await?;
    let found = match Code::read(&input.code) {
        Some(code) => find(&mut conn, &code).await?,
        None => None,
    };
    let Some(found) = found else {
        return Ok(Json(WorkspaceInvitationCheck::default()));
    };
    let groups: Vec<Id> = found.group_ids.iter().copied().map(Id::from_raw).collect();
    let groups = una_groups::workspace::names(&mut conn, &groups, found.inviter_id).await?;
    Ok(Json(WorkspaceInvitationCheck {
        valid: true,
        workspace: Some(found.workspace_name),
        inviter: Some(found.inviter_name),
        role: Some(found.role),
        email: found.email,
        groups: groups
            .into_iter()
            .map(|(id, name)| InvitationGroup { id, name })
            .collect(),
    }))
}

/// Codes can't be guessed; this keeps whoever tries from being a load.
async fn limit(state: &AppState, ip: ClientIp) -> Result<()> {
    rate::hit(
        state.db(),
        &format!("workspaces.invitation:{}", ip.key()),
        60,
        Duration::from_hours(1),
    )
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AcceptWorkspaceInvitation {
    pub code: String,
    /// What the viewer is called there. Someone who comes back has the
    /// profile they had, under its name.
    pub display_name: String,
}

/// The code and the name, checked.
impl Validate for AcceptWorkspaceInvitation {
    type Checked = (Code, String);

    fn validate(self) -> std::result::Result<(Code, String), Vec<FieldError>> {
        let mut checks = Checks::default();
        let name = checks
            .take(una_identity::validate_display_name(&self.display_name).map_err(|e| vec![e]));
        let code = Code::read(&self.code);
        checks.fail_if(
            code.is_none(),
            "code",
            "invalid_format",
            "This isn't an invitation to a workspace.",
        );
        match (code, name) {
            (Some(code), Some(name)) => checks.finish((code, name)),
            _ => Err(checks.into_errors()),
        }
    }
}

/// Joins a workspace with an invitation. Someone without an account gives
/// the code to `POST /auth/register` as `invite`. The session goes on acting
/// as it did: `PUT /me/active-profile` goes there.
#[utoipa::path(
    post, path = "/workspaces/invitations/accept", tag = "workspaces", operation_id = "acceptWorkspaceInvitation",
    extensions(("x-una-secret" = json!(true))),
    request_body = AcceptWorkspaceInvitation,
    responses(
        (status = 200, body = Workspace),
        (status = 403, description = "`invitation_ended`, `invitation_other_address` for one sent to another address than the account's, or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`already_member` or `workspace_limit`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn accept(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid((code, display_name)): Valid<AcceptWorkspaceInvitation>,
) -> ApiResult<Json<Workspace>> {
    viewer.roles.check_not_suspended()?;
    limit(&state, ip).await?;
    let mut tx = state.db().rw().begin().await?;
    let invitation = take(&mut tx, &code).await?;
    let email = sqlx::query_scalar!(
        r#"SELECT email::text AS "email!" FROM accounts WHERE id = $1"#,
        viewer.account_id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    invitation.check_address(&email)?;
    check_room(&mut tx, viewer.account_id).await?;
    let member = NewMember {
        account_id: viewer.account_id,
        workspace_id: invitation.workspace_id,
        role: invitation.role,
        display_name: &display_name,
    };
    let profile = join_workspace(&mut tx, &state, member).await?;
    invitation.accept(&mut tx, &state, profile).await?;
    let joined = load(&mut tx, profile).await?;
    tx.commit().await?;
    una_identity::forget_sessions(&state, viewer.account_id);
    Ok(Json(joined))
}
