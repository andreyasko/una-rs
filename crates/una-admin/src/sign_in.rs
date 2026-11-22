//! The sign-in providers `una.toml` configures, and how the server is
//! getting on with each: for an admin checking a new provider before
//! switching it on. Secrets are never part of it. And an account's links
//! to them, which the staff may remove for its owner
//! (docs/sign-in-providers.md, O4).

use axum::extract::State;
use axum::http::StatusCode;
use serde::Serialize;
use serde_json::json;
use una_core::{Error, Id};
use una_identity::{ExternalProviders, SignInSettings, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem};
use una_kernel::{AppState, SignInProviderKind};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{audit_about_in, permissions, require_admin, require_admin_any, require_admin_change};

/// Refuses sign-in settings that turn passwords off when the admin making
/// the change couldn't then sign in another way: no provider offered, or
/// none of those offered linked to their account
/// (`una_identity::external::other_way_in`).
pub(crate) async fn check_settings(
    state: &AppState,
    account: una_core::Id,
    key: &str,
    value: &serde_json::Value,
) -> Result<(), una_core::Error> {
    if key != <SignInSettings as una_kernel::SettingsGroup>::KEY {
        return Ok(());
    }
    // Malformed values are the settings' own to refuse.
    let Ok(settings) = serde_json::from_value::<SignInSettings>(value.clone()) else {
        return Ok(());
    };
    if !settings.password
        && !una_identity::external::other_way_in(state, &settings, account).await?
    {
        return Err(una_core::Error::invalid(
            "password",
            "no_other_way_in",
            "Passwords can be turned off only while a sign-in provider is offered and your account is linked to it.",
        ));
    }
    Ok(())
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_sign_in_providers))
        .routes(routes!(list_account_external_identities))
        .routes(routes!(remove_account_external_identity))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SignInProviderState {
    /// Its id in `una.toml`.
    pub id: String,
    pub kind: SignInProviderKind,
    pub name: String,
    /// Offered, by the sign-in settings.
    pub enabled: bool,
    /// Whether the server holds its discovery document.
    pub metadata_fetched: bool,
    /// Whether the server holds its keys.
    pub keys_fetched: bool,
    /// What went wrong the last time the server called it, until a call
    /// succeeds: `refused`, `network`, `timeout`, `status`, `too_large`,
    /// `malformed`, `wrong_issuer` or `insecure`; `null` when nothing did.
    pub last_error: Option<&'static str>,
}

/// The sign-in providers this server is configured with, in the order of
/// their ids, and whether it has reached each.
#[utoipa::path(
    get, path = "/admin/sign-in/providers", tag = "admin", operation_id = "listSignInProviders",
    extensions(("x-una-permission" = json!(["studio.integrations", "studio.configuration"]))),
    responses((status = 200, body = Vec<SignInProviderState>)),
)]
async fn list_sign_in_providers(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<SignInProviderState>>> {
    require_admin_any(
        &state,
        &viewer,
        &[permissions::INTEGRATIONS, permissions::CONFIGURATION],
    )
    .await?;
    let Some(providers) = state.try_ext::<ExternalProviders>() else {
        return Ok(Json(Vec::new()));
    };
    let settings = state.settings().get::<SignInSettings>();
    Ok(Json(
        providers
            .status()
            .into_iter()
            .map(|p| SignInProviderState {
                enabled: settings.switches(&p.id, p.kind).enabled,
                id: p.id,
                kind: p.kind,
                name: p.name,
                metadata_fetched: p.metadata_fetched,
                keys_fetched: p.keys_fetched,
                last_error: p.last_error,
            })
            .collect(),
    ))
}

/// A link between an account and a person at a sign-in provider, as the
/// staff see it: which provider and whether it vouches for the account's
/// address, never whom the provider names, the address it gave, or when
/// the link was made or last used.
#[derive(Debug, Serialize, ToSchema)]
pub struct AccountExternalIdentity {
    /// The provider's id in `una.toml`.
    pub provider: String,
    /// The provider's name; its id when the site no longer configures it.
    pub name: String,
    /// `null` when the site no longer configures the provider.
    pub kind: Option<SignInProviderKind>,
    /// Whether the site offers the provider now: the account signs in
    /// through this link only while it does.
    pub offered: bool,
    /// Whether the link vouches for the account's address: the provider
    /// verified that very address and the site takes its word. One that
    /// doesn't goes when the account is reset or recovered by mail.
    pub vouches: bool,
}

/// The sign-in providers an account is linked to, in the order of their
/// ids: at most one link for each provider the site has configured.
#[utoipa::path(
    get, path = "/admin/accounts/{id}/external-identities", tag = "admin", operation_id = "listAccountExternalIdentities",
    extensions(("x-una-permission" = json!(["studio.users"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = Vec<AccountExternalIdentity>),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_account_external_identities(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Vec<AccountExternalIdentity>>> {
    require_admin(&state, &viewer, permissions::USERS).await?;
    let mut conn = state.db().ro().acquire().await.map_err(Error::from)?;
    let links = una_identity::external::links_of(&mut conn, &state, id).await?;
    Ok(Json(
        links
            .into_iter()
            .map(|l| AccountExternalIdentity {
                provider: l.provider,
                name: l.name,
                kind: l.kind,
                offered: l.offered,
                vouches: l.vouches,
            })
            .collect(),
    ))
}

/// Removes an account's link to a sign-in provider, for its owner who
/// can't (a link the wrong person holds, a provider account lost). Unlike
/// the owner's own removal it may take the account's last way in: its
/// owner then gets back in by a mail to its address (a password reset or,
/// where passwords are off, a recovery). Every session of the account
/// ends, its address is mailed that the site's staff removed the link,
/// and the audit log gets `external_identity.remove` about the account,
/// with the provider's id and whether it was the last way in.
#[utoipa::path(
    delete, path = "/admin/accounts/{id}/external-identities/{provider}", tag = "admin", operation_id = "removeAccountExternalIdentity",
    extensions(("x-una-permission" = json!(["studio.users"]))),
    params(("id" = Id, Path), ("provider" = String, Path, description = "The provider's id, as `listAccountExternalIdentities` gives it.")),
    responses(
        (status = 204),
        (status = 403, description = "`permission_denied`, `two_factor_required` or `confirmation_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such account, or it has no link to that provider.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn remove_account_external_identity(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((id, provider)): Path<(Id, String)>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::USERS).await?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let Some(removed) =
        una_identity::external::remove_by_staff_in(&mut tx, &state, id, &provider).await?
    else {
        return Err(Error::not_found("external_identity").into());
    };
    audit_about_in(
        &mut tx,
        &state,
        (by, ip),
        "external_identity.remove",
        &id.to_string(),
        json!({ "provider": provider, "last_way_in": removed.last_way_in }),
        una_acl::Subject::account(id),
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    una_identity::forget_sessions(&state, id);
    Ok(StatusCode::NO_CONTENT)
}
