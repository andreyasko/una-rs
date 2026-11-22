//! The account's links to sign-in providers, for its settings
//! (docs/sign-in-providers.md, O4): the list, and removing one. A link is
//! made through the provider (`startExternalSignIn` with `purpose: link`).

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use una_core::Error;
use una_kernel::http::{ApiResult, Json, Path, Problem};
use una_kernel::{AppState, rate};

use super::account::recently_confirmed;
use crate::external::{ExternalIdentityLink, config, links};
use crate::viewer::Viewer;

/// The sign-in providers the account is linked to, in the order of their
/// ids: at most one link for each provider the site has configured. A
/// link to a provider the site no longer offers (`offered: false`) signs
/// nobody in until it is offered again.
#[utoipa::path(
    get, path = "/me/external-identities", tag = "account", operation_id = "listExternalIdentities",
    responses((status = 200, body = Vec<ExternalIdentityLink>)),
)]
pub(crate) async fn list_external_identities(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<ExternalIdentityLink>>> {
    let mut conn = state.db().ro().acquire().await.map_err(Error::from)?;
    Ok(Json(
        links::links_of(&mut conn, &state, viewer.account_id).await?,
    ))
}

/// Removes the account's link to a provider, so it no longer signs in
/// through it. The session confirmed it's the account's owner in the last
/// ten minutes (`confirmIdentity`, or a confirmation through a provider).
/// The last way in stays: a link to a provider the site offers is removed
/// only from an account that has a password, where passwords sign in, or
/// a link to another provider the site offers. The account's other
/// sessions end, and its address is mailed.
#[utoipa::path(
    delete, path = "/me/external-identities/{provider}", tag = "account", operation_id = "removeExternalIdentity",
    params(("provider" = String, Path, description = "The provider's id, as `listExternalIdentities` gives it.")),
    responses(
        (status = 204),
        (status = 403, description = "`confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "The account has no link to that provider.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_sign_in_method`: nothing else would sign the account in. Set a password, or link another provider, first.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "More than five links removed in an hour.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn remove_external_identity(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(provider): Path<String>,
) -> ApiResult<StatusCode> {
    if !recently_confirmed(&state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required").into());
    }
    // An id no provider could have names no link.
    if !config::valid_id(&provider) {
        return Err(Error::not_found("external_identity").into());
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    links::remove_own(
        &mut tx,
        &state,
        viewer.account_id,
        viewer.session_id,
        &provider,
    )
    .await?;
    // Each removal mails the account's address, which nobody may have
    // verified: so many an hour, counted where one is made, and the one
    // past them isn't.
    rate::hit(
        state.db(),
        &format!("external-unlink:account:{}", viewer.account_id),
        links::CHANGES_AN_HOUR,
        Duration::from_secs(3600),
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    crate::forget_sessions(&state, viewer.account_id);
    Ok(StatusCode::NO_CONTENT)
}
