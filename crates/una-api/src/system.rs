//! The `system` module: server information and message catalogs.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use una_kernel::http::{ApiError, ApiResult, Json, Path, Problem};
use una_kernel::{AppState, Manifest, Module, Registrar};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub struct SystemModule;

impl Module for SystemModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "system",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(info))
                .routes(routes!(catalog)),
        );
        r.translations("en", include_str!("../i18n/en.json"));
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SystemInfo {
    /// Server software version.
    pub version: &'static str,
    pub modules: Vec<ModuleInfo>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ModuleInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub enabled: bool,
    /// Core modules are always enabled.
    pub core: bool,
}

/// Server version and the modules installed on this site.
#[utoipa::path(
    get,
    path = "/system/info",
    tag = "system",
    operation_id = "getSystemInfo", security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = SystemInfo)),
)]
async fn info(State(state): State<AppState>) -> Json<SystemInfo> {
    let modules = state.modules();
    Json(SystemInfo {
        version: env!("CARGO_PKG_VERSION"),
        modules: modules
            .manifests()
            .iter()
            .map(|m| ModuleInfo {
                name: m.name,
                version: m.version,
                enabled: modules.is_enabled(m.name),
                core: m.core,
            })
            .collect(),
    })
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageCatalog {
    /// The locale requested, normalized to lower case.
    pub locale: String,
    /// Message key to message. Arguments are written `{name}`.
    pub messages: BTreeMap<String, String>,
}

/// Every message for a locale, with fallbacks to its language and to the
/// default locale already applied.
#[utoipa::path(
    get,
    path = "/i18n/{locale}",
    tag = "system",
    operation_id = "getMessageCatalog", security((), ("session" = []), ("bearer" = [])),
    params(("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`.")),
    responses(
        (status = 200, body = MessageCatalog),
        (status = 404, description = "No messages for that locale.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn catalog(
    State(state): State<AppState>,
    Path(locale): Path<String>,
) -> ApiResult<Json<MessageCatalog>> {
    let well_formed = (2..=35).contains(&locale.len())
        && locale
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !well_formed || !state.i18n().has_locale(&locale) {
        return Err(ApiError::not_found().with_detail("No messages for that locale."));
    }
    let messages = state.i18n().catalog(&locale);
    Ok(Json(MessageCatalog {
        locale: locale.to_ascii_lowercase().replace('_', "-"),
        messages,
    }))
}
