//! The sign-in providers `una.toml` configures, and how the server is
//! getting on with each: for an admin checking a new provider before
//! switching it on. Secrets are never part of it.

use axum::extract::State;
use serde::Serialize;
use una_identity::{ExternalProviders, SignInSettings, Viewer};
use una_kernel::http::{ApiResult, Json};
use una_kernel::{AppState, SignInProviderKind};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{permissions, require_admin_any};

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
    OpenApiRouter::new().routes(routes!(list_sign_in_providers))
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
