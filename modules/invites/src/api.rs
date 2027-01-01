use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_acl::{Acl, Subject};
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, rate};
use una_mail::SendEmail;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{InvitesSettings, hash, link, new_token, permissions, usable};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_invite, my_invites))
        .routes(routes!(revoke_invite))
        .routes(routes!(check_invite))
        .routes(routes!(request_invite, list_requests))
        .routes(routes!(decide_request))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum InviteStatus {
    Pending,
    Joined,
    Expired,
    Revoked,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Invite {
    pub id: Id,
    /// Where it was emailed; `null` for a link to share, and once the account
    /// with that address, or the one that joined by it, is deleted.
    pub email: Option<String>,
    pub status: InviteStatus,
    /// Whether the link was opened.
    pub seen: bool,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedInvite {
    pub invite: Invite,
    /// The sign-up link with the invitation code. Shown only now.
    pub link: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewInvite {
    /// Email the invitation here; without one, share the link yourself.
    pub email: Option<String>,
}

/// The address as identity accepts addresses, so an invitation can only go
/// where an account could be made.
fn valid_email(email: &str) -> Result<String> {
    una_identity::validate_email(email).map_err(|e| Error::Invalid(vec![e]))
}

/// The address to email the invitation to, if any.
impl Validate for NewInvite {
    type Checked = Option<String>;

    fn validate(self) -> std::result::Result<Option<String>, Vec<FieldError>> {
        match self.email.as_deref().map(str::trim) {
            Some(e) if !e.is_empty() => una_identity::validate_email(e)
                .map(Some)
                .map_err(|e| vec![e]),
            _ => Ok(None),
        }
    }
}

fn status(
    joined: bool,
    revoked: bool,
    expires_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> InviteStatus {
    if joined {
        InviteStatus::Joined
    } else if revoked {
        InviteStatus::Revoked
    } else if expires_at <= now {
        InviteStatus::Expired
    } else {
        InviteStatus::Pending
    }
}

/// Invites someone: emails them the sign-up link, or returns it to share.
#[utoipa::path(
    post, path = "/invites", tag = "invites", operation_id = "createInvite",
    request_body = NewInvite,
    responses(
        (status = 201, body = CreatedInvite),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_invite(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Valid(email): Valid<NewInvite>,
) -> ApiResult<(StatusCode, Json<CreatedInvite>)> {
    let inviter = viewer.require_profile()?;
    if viewer.workspace_id != una_identity::HOME_WORKSPACE {
        // These are invitations to the site's own people.
        return Err(Error::forbidden("home_only").into());
    }
    acl.consume(
        state.db(),
        viewer.account_id,
        &viewer.roles,
        permissions::INVITE,
    )
    .await?;
    let settings = state.settings().get::<InvitesSettings>();
    let token = new_token()?;
    let id = state.new_id()?;
    let name = match &email {
        Some(_) => una_identity::load_profile(state.db(), viewer.workspace_id, inviter)
            .await?
            .map(|p| p.display_name)
            .unwrap_or_default(),
        None => String::new(),
    };
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        "INSERT INTO invites (id, inviter_id, email, token_hash, expires_at)
         VALUES ($1, $2, $3::text, $4, now() + make_interval(days => $5))
         RETURNING expires_at, created_at",
        id.get(),
        inviter.get(),
        email,
        hash(&token),
        i32::from(settings.invite_days),
    )
    .fetch_one(&mut *tx)
    .await?;
    let link = link(&state, &token);
    if let Some(to) = &email {
        SendEmail {
            to: to.clone(),
            locale: viewer.locale.clone(),
            template: "invites.email.invite".into(),
            args: BTreeMap::from([
                ("inviter".into(), name),
                ("link".into(), link.clone()),
                ("days".into(), settings.invite_days.to_string()),
            ]),
            ..Default::default()
        }
        .queue(&mut tx, state.ids())
        .await?;
    }
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedInvite {
            invite: Invite {
                id,
                email,
                status: InviteStatus::Pending,
                seen: false,
                expires_at: row.expires_at,
                created_at: row.created_at,
            },
            link,
        }),
    ))
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// The invitations the viewer sent, newest first. One is deleted 90 days
/// after `expires_at`, used or not.
#[utoipa::path(
    get, path = "/invites", tag = "invites", operation_id = "listMyInvites",
    params(PageRequest),
    responses((status = 200, body = Page<Invite>)),
)]
async fn my_invites(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Invite>>> {
    let me = viewer.require_profile()?;
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", email::text, joined_at IS NOT NULL AS "joined!", revoked_at IS NOT NULL AS "revoked!",
                  seen_at IS NOT NULL AS "seen!", expires_at, created_at
           FROM invites WHERE inviter_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3"#,
        me.get(),
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let now = state.clock().now();
    let invites: Vec<Invite> = rows
        .into_iter()
        .map(|r| Invite {
            id: r.id,
            email: r.email,
            status: status(r.joined, r.revoked, r.expires_at, now),
            seen: r.seen,
            expires_at: r.expires_at,
            created_at: r.created_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        invites,
        request.limit(),
        |i: &Invite| Cursor(i.id),
    )))
}

/// Revokes an unused invitation: the inviter's own, or any for staff.
#[utoipa::path(
    delete, path = "/invites/{id}", tag = "invites", operation_id = "revokeInvite",
    params(("id" = Id, Path)),
    responses((status = 204, description = "Revoked."), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn revoke_invite(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let any = acl.allows(&viewer.roles, permissions::MANAGE);
    let mut tx = state.db().rw().begin().await?;
    let revoked = sqlx::query!(
        r#"UPDATE invites i SET revoked_at = now()
           WHERE i.id = $1 AND i.joined_at IS NULL AND i.revoked_at IS NULL
             AND (i.inviter_id = $3 OR ($2 AND (i.inviter_id IS NULL OR EXISTS (
                     SELECT 1 FROM profiles p WHERE p.id = i.inviter_id AND p.workspace_id = $4))))
           RETURNING inviter_id AS "inviter_id: Id""#,
        id.get(),
        any,
        viewer.profile_id.map(Id::get),
        viewer.workspace_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("invite"))?;
    // Someone else's, or one the site sent, which is nobody's.
    if revoked.inviter_id.is_none() || revoked.inviter_id != viewer.profile_id {
        una_admin::audit_about_in(
            &mut tx,
            &state,
            (viewer.account_id, ip),
            "invites.revoke",
            &id.to_string(),
            json!({}),
            revoked
                .inviter_id
                .map_or_else(Subject::default, Subject::profile),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckInvite {
    pub code: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InviteCheck {
    pub valid: bool,
    /// The address it was sent to, to fill in the sign-up form.
    pub email: Option<String>,
    /// Whether joining needs an invitation.
    pub invite_only: bool,
}

/// Whether an invitation code can still be used, for the sign-up page.
/// Marks the invitation seen.
#[utoipa::path(
    post, path = "/invites/check", tag = "invites", operation_id = "checkInvite", security((), ("session" = []), ("bearer" = [])),
    request_body = CheckInvite,
    responses((status = 200, body = InviteCheck), (status = 429, body = Problem, content_type = "application/problem+json")),
)]
async fn check_invite(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(input): Json<CheckInvite>,
) -> ApiResult<Json<InviteCheck>> {
    rate::hit(
        state.db(),
        &format!("invites.check:{}", ip.key()),
        30,
        Duration::from_hours(1),
    )
    .await?;
    let mut conn = state.db().rw().acquire().await?;
    let found = usable(&mut conn, &input.code).await?;
    if let Some((id, _)) = &found {
        sqlx::query!(
            "UPDATE invites SET seen_at = COALESCE(seen_at, now()) WHERE id = $1",
            id.get()
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(Json(InviteCheck {
        valid: found.is_some(),
        email: found.and_then(|(_, email)| email),
        invite_only: crate::invite_only(&state),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = NewInvitationRequest)]
pub struct NewRequest {
    pub name: String,
    pub email: String,
    /// Why they'd like to join.
    #[serde(default)]
    pub note: String,
}

/// Asks for an invitation, while joining is invite-only and requests are
/// open. Answers the same whether or not the address already asked.
#[utoipa::path(
    post, path = "/invites/requests", tag = "invites", operation_id = "requestInvite", security((), ("session" = []), ("bearer" = [])),
    request_body = NewRequest,
    responses(
        (status = 202, description = "Received."),
        (status = 403, description = "`requests_closed`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn request_invite(
    State(state): State<AppState>,
    ip: ClientIp,
    Json(input): Json<NewRequest>,
) -> ApiResult<StatusCode> {
    let settings = state.settings().get::<InvitesSettings>();
    if !settings.invite_only || !settings.requests_enabled {
        return Err(Error::forbidden("requests_closed").into());
    }
    let mut errors = Vec::new();
    let name = input.name.trim().to_owned();
    if !(1..=100).contains(&name.chars().count()) {
        errors.push(una_core::FieldError::new(
            "name",
            "invalid_length",
            "Use 1 to 100 characters.",
        ));
    }
    let email = match valid_email(&input.email) {
        Ok(email) => Some(email),
        Err(Error::Invalid(mut e)) => {
            errors.append(&mut e);
            None
        }
        Err(e) => return Err(e.into()),
    };
    let note = input.note.trim().to_owned();
    if note.chars().count() > 1_000 {
        errors.push(una_core::FieldError::new(
            "note",
            "too_long",
            "Use at most 1000 characters.",
        ));
    }
    let (true, Some(email)) = (errors.is_empty(), email) else {
        return Err(Error::Invalid(errors).into());
    };
    rate::hit(
        state.db(),
        &format!("invites.request:{}", ip.key()),
        5,
        Duration::from_hours(1),
    )
    .await?;
    let mut tx = state.db().rw().begin().await?;
    let inserted = sqlx::query!(
        "INSERT INTO invite_requests (id, name, email, note) VALUES ($1, $2, $3::text, $4)
         ON CONFLICT (email) WHERE status = 'pending' DO NOTHING",
        state.new_id()?.get(),
        name,
        email,
        note,
    )
    .execute(&mut *tx)
    .await?;
    let notify = settings.requests_email.trim();
    if inserted.rows_affected() > 0 && !notify.is_empty() {
        // To the site's own address: in its default language.
        let locale = state.site_locale();
        SendEmail {
            to: notify.to_owned(),
            locale,
            template: "invites.email.request".into(),
            args: BTreeMap::from([("name".into(), name), ("email".into(), email)]),
            ..Default::default()
        }
        .queue(&mut tx, state.ids())
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "invite_request_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[schema(as = InvitationRequestStatus)]
pub enum RequestStatus {
    Pending,
    Approved,
    Rejected,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = InvitationRequest)]
pub struct InviteRequest {
    pub id: Id,
    pub name: String,
    pub email: String,
    pub note: String,
    pub status: RequestStatus,
    /// The staff member who decided it.
    pub handled_by: Option<Id>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RequestsQuery {
    /// Pending by default.
    pub status: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Who handles requests for invitations: member staff with
/// `invites.manage`, or Studio's extensions part, whose Invitations app
/// shows them. The second is a Studio permission and asks what Studio asks
/// (two-factor where the site wants it, and for a decision a recent
/// confirmation); the first asks what it always has.
const REQUEST_HANDLERS: [&str; 2] = [una_admin::permissions::EXTENSIONS, permissions::MANAGE];

/// The viewer's account, if it may handle requests for invitations
/// ([`REQUEST_HANDLERS`]); `403 permission_denied` otherwise.
pub(crate) async fn require_handler(state: &AppState, viewer: &Viewer, change: bool) -> Result<()> {
    if state
        .ext::<Acl>()
        .allows(&viewer.roles, permissions::MANAGE)
    {
        return Ok(());
    }
    let studio = una_admin::permissions::EXTENSIONS;
    if change {
        una_admin::require_admin_change(state, viewer, studio).await?;
    } else {
        una_admin::require_admin(state, viewer, studio).await?;
    }
    Ok(())
}

/// Requests for invitations, newest first. One is deleted 90 days after it
/// was decided. Staff with `invites.manage`, or Studio's extensions part.
#[utoipa::path(
    get, path = "/invites/requests", tag = "invites", operation_id = "listInviteRequests",
    extensions(("x-una-permission" = json!(REQUEST_HANDLERS))),
    params(RequestsQuery),
    responses((status = 200, body = Page<InviteRequest>), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn list_requests(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<RequestsQuery>,
) -> ApiResult<Json<Page<InviteRequest>>> {
    require_handler(&state, &viewer, false).await?;
    let status = match query.status.as_deref() {
        None | Some("pending") => RequestStatus::Pending,
        Some("approved") => RequestStatus::Approved,
        Some("rejected") => RequestStatus::Rejected,
        Some(_) => {
            return Err(Error::invalid(
                "status",
                "invalid_status",
                "Use pending, approved or rejected.",
            )
            .into());
        }
    };
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query_as!(
        InviteRequest,
        r#"SELECT id AS "id: Id", name, email::text AS "email!", note, status AS "status: RequestStatus",
                  handled_by AS "handled_by: Id", created_at
           FROM invite_requests WHERE status = $1 AND id < $2 ORDER BY id DESC LIMIT $3"#,
        status as RequestStatus,
        after.map_or(i64::MAX, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |r: &InviteRequest| Cursor(r.id),
    )))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = InvitationRequestDecision)]
pub enum Decision {
    /// Email them an invitation from the site.
    Approve,
    Reject,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = DecideInvitationRequest)]
pub struct DecideRequest {
    pub decision: Decision,
}

/// Approves a request, which emails an invitation, or rejects it. Staff
/// with `invites.manage`, or Studio's extensions part with a recent
/// confirmation. Audited.
#[utoipa::path(
    post, path = "/invites/requests/{id}", tag = "invites", operation_id = "decideInviteRequest",
    extensions(("x-una-permission" = json!(REQUEST_HANDLERS))),
    params(("id" = Id, Path)), request_body = DecideRequest,
    responses(
        (status = 200, body = InviteRequest),
        (status = 404, description = "No pending request with this id.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn decide_request(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(input): Json<DecideRequest>,
) -> ApiResult<Json<InviteRequest>> {
    require_handler(&state, &viewer, true).await?;
    let settings = state.settings().get::<InvitesSettings>();
    let mut tx = state.db().rw().begin().await?;
    let pending = sqlx::query!(
        r#"SELECT name, email::text AS "email!" FROM invite_requests WHERE id = $1 AND status = 'pending' FOR UPDATE"#,
        id.get()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("invite_request"))?;
    let (status, invite) = match input.decision {
        Decision::Reject => (RequestStatus::Rejected, None),
        Decision::Approve => {
            let token = new_token()?;
            let invite = state.new_id()?;
            sqlx::query!(
                "INSERT INTO invites (id, email, token_hash, expires_at)
                 VALUES ($1, $2::text, $3, now() + make_interval(days => $4))",
                invite.get(),
                pending.email,
                hash(&token),
                i32::from(settings.invite_days),
            )
            .execute(&mut *tx)
            .await?;
            // Someone without an account yet: the site's default language.
            let locale = state.site_locale();
            SendEmail {
                to: pending.email.clone(),
                locale,
                template: "invites.email.site_invite".into(),
                args: BTreeMap::from([
                    ("name".into(), pending.name.clone()),
                    ("link".into(), link(&state, &token)),
                    ("days".into(), settings.invite_days.to_string()),
                ]),
                ..Default::default()
            }
            .queue(&mut tx, state.ids())
            .await?;
            (RequestStatus::Approved, Some(invite))
        }
    };
    let row = sqlx::query_as!(
        InviteRequest,
        r#"UPDATE invite_requests SET status = $2, invite_id = $3, handled_by = $4, handled_at = now() WHERE id = $1
           RETURNING id AS "id: Id", name, email::text AS "email!", note, status AS "status: RequestStatus",
                     handled_by AS "handled_by: Id", created_at"#,
        id.get(),
        status as RequestStatus,
        invite.map(Id::get),
        viewer.account_id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    let action = match input.decision {
        Decision::Approve => "invites.request.approve",
        Decision::Reject => "invites.request.reject",
    };
    una_admin::audit_in(
        &mut tx,
        &state,
        viewer.account_id,
        ip,
        action,
        &id.to_string(),
        json!({ "invite": invite }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(row))
}
