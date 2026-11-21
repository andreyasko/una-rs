//! Elevations of the viewer's session: opening a sensitive permission for
//! a while with a stated reason (docs/access-model.md, "Sensitive
//! permissions and audited access"). The logic is `una_acl::elevation`.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use una_acl::{Acl, Elevation, ElevationSettings, Reader};
use una_core::{Error, Id};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use utoipa::ToSchema;

use crate::viewer::Viewer;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ElevationRequest {
    /// A sensitive permission the viewer holds (`listPermissions` marks
    /// them `sensitive`).
    pub permission: String,
    /// Why, in the viewer's own words: 10 to 500 characters. It is kept
    /// with every read made under the elevation.
    pub reason: String,
    /// One of the site's reasons (`elevation.reasons`), when the site lists
    /// any; refused when it lists none.
    pub reason_choice: Option<String>,
}

/// The sensitive permissions the viewer may open, and the site's reasons.
#[derive(Debug, Serialize, ToSchema)]
pub struct Elevations {
    /// Open on this session now, oldest first.
    pub open: Vec<Elevation>,
    /// The sensitive permissions the viewer holds, sorted: what may be
    /// opened.
    pub available: Vec<&'static str>,
    /// The site's reasons to choose from; empty when a written reason is
    /// all that is asked.
    pub reasons: Vec<String>,
    /// How long an elevation lasts.
    pub minutes: u32,
}

fn reader(viewer: &Viewer) -> Reader {
    Reader {
        account: viewer.account_id,
        profile: viewer.profile_id,
        session: viewer.session_id,
    }
}

/// The elevations open on the viewer's session, what it may open and the
/// site's reasons. A list as short as the sensitive permissions declared.
#[utoipa::path(
    get, path = "/me/elevations", tag = "account", operation_id = "listElevations",
    responses((status = 200, body = Elevations)),
)]
pub(crate) async fn list_elevations(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Elevations>> {
    let settings = state.settings().get::<ElevationSettings>();
    let open = una_acl::elevation::open_on(state.db(), viewer.session_id).await?;
    Ok(Json(Elevations {
        open,
        available: state.ext::<Acl>().sensitive_held(&viewer.roles),
        reasons: settings
            .reasons
            .iter()
            .map(|r| r.trim().to_owned())
            .collect(),
        minutes: settings.minutes,
    }))
}

/// Opens a sensitive permission the viewer holds on this session for
/// `elevation.minutes` (15 by default), with a reason. Holding a sensitive
/// permission opens nothing by itself: what it reaches (another member's
/// conversations, hidden profile fields, items whose audience leaves the
/// viewer out) is served only under an open elevation, by id, never in
/// lists, and each read is audited with the reason (`elevation.read`). The
/// opening is audited too (`elevation.open`); opening the same permission
/// again replaces the open one. Needs a recent `POST /me/confirm`.
#[utoipa::path(
    post, path = "/me/elevations", tag = "account", operation_id = "openElevation",
    request_body = ElevationRequest,
    responses(
        (status = 201, body = Elevation),
        (status = 403, description = "`permission_denied` (not held), `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`not_sensitive` (`permission`), `length` (`reason`), `required`, `unknown_reason` or `no_reasons` (`reason_choice`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn open_elevation(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(request): Json<ElevationRequest>,
) -> ApiResult<(StatusCode, Json<Elevation>)> {
    let acl = state.ext::<Acl>();
    let permission = acl
        .specs()
        .into_iter()
        .find(|s| s.key == request.permission)
        .map(|s| s.key)
        .ok_or_else(|| {
            Error::invalid(
                "permission",
                "not_sensitive",
                "Name a sensitive permission.",
            )
        })?;
    if !acl.is_sensitive(permission) {
        return Err(Error::invalid(
            "permission",
            "not_sensitive",
            "Name a sensitive permission.",
        )
        .into());
    }
    acl.check(&viewer.roles, permission)?;
    if !crate::recently_confirmed(&state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required").into());
    }
    let settings = state.settings().get::<ElevationSettings>();
    let (reason, choice) = una_acl::elevation::check_reason(
        &settings,
        &request.reason,
        request.reason_choice.as_deref(),
    )?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let elevation = una_acl::elevation::open_in(
        &mut tx,
        state.ids(),
        reader(&viewer),
        &una_acl::elevation::Opening {
            permission,
            reason: &reason,
            reason_choice: choice.as_deref(),
            minutes: settings.minutes,
            ip: ip.0,
        },
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok((StatusCode::CREATED, Json(elevation)))
}

/// Ends one of this session's open elevations before its time, audited
/// (`elevation.close`). Ending one that isn't open changes nothing.
#[utoipa::path(
    delete, path = "/me/elevations/{id}", tag = "account", operation_id = "closeElevation",
    params(("id" = Id, Path)),
    responses((status = 204)),
)]
pub(crate) async fn close_elevation(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    una_acl::elevation::close_in(&mut tx, state.ids(), reader(&viewer), id, ip.0).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}
