//! The `system` module: server information, discovery and message catalogs.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::http::{ApiError, ApiResult, Json, Path, Problem};
use una_kernel::i18n::Direction;
use una_kernel::{
    AppState, ClientConfigInfo, ClientFeatures, ClientTypeInfo, ClientTypesInfo, Manifest, Module,
    PushInfo, PushService, RealtimeInfo, RealtimeLimits, Registrar, SettingsGroup, SignIn,
    SignInInfo, SiteSettings,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{API_PREFIX, VERSION};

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
                .routes(routes!(discovery))
                .routes(routes!(client_configuration))
                .routes(routes!(languages))
                .routes(routes!(catalog)),
        );
        r.settings::<ClientSettings>();
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SystemInfo {
    /// Server software version.
    pub version: &'static str,
    /// The full hash of the commit the server was built from; `null` when
    /// the build wasn't told it.
    pub commit: Option<&'static str>,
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
        version: VERSION,
        commit: crate::commit(),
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
pub struct Discovery {
    /// The API prefixes this server speaks.
    pub api: Vec<ApiVersion>,
    /// Server software version, semver.
    pub server: &'static str,
    /// The enabled modules.
    pub modules: Vec<DiscoveryModule>,
    /// The WebSocket; `null` on a server without it.
    pub realtime: Option<DiscoveryRealtime>,
    /// Push notifications: the services devices may register with.
    pub push: DiscoveryPush,
    /// How people sign in: with a password, through which providers.
    pub sign_in: SignIn,
    /// Per client family (`neo-web`, `neo-ios`, ...), the oldest version
    /// this server still works with. A family not listed has no minimum.
    pub min_client: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ApiVersion {
    /// For example `/api/v1`.
    pub prefix: &'static str,
    pub status: ApiStatus,
    /// The day a deprecated prefix stops working, `YYYY-MM-DD`.
    #[schema(format = Date)]
    pub sunset: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApiStatus {
    Stable,
    /// No prefix is deprecated yet; clients are told the word in advance.
    #[allow(dead_code)]
    Deprecated,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiscoveryModule {
    pub name: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiscoveryRealtime {
    /// The socket's full path, for example `/api/v1/realtime`.
    pub path: String,
    /// Protocol versions spoken, oldest first.
    pub protocols: Vec<u32>,
    pub limits: RealtimeLimits,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiscoveryPush {
    /// The services this server delivers push notifications through, which
    /// a device registers with (`POST /me/push-devices`); empty when it
    /// sends none.
    pub providers: Vec<PushService>,
    /// The server's VAPID public key (base64url, the uncompressed P-256
    /// point), which a browser passes as `applicationServerKey` when it
    /// subscribes for `webpush`; `null` without one.
    pub vapid_public_key: Option<String>,
}

/// What a client reads first: the API prefixes this server speaks, its
/// version, the enabled modules, the WebSocket's limits, the push services
/// it delivers through, how people sign in, and the oldest client versions
/// it still works with.
#[utoipa::path(
    get,
    path = "/system/discovery",
    tag = "system",
    operation_id = "getDiscovery", security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = Discovery)),
)]
async fn discovery(State(state): State<AppState>) -> Json<Discovery> {
    let modules = state.modules();
    let realtime = state.try_ext::<RealtimeInfo>().map(|r| DiscoveryRealtime {
        path: format!("{API_PREFIX}{}", r.path),
        protocols: r.protocols.to_vec(),
        limits: r.limits,
    });
    Json(Discovery {
        api: vec![ApiVersion {
            prefix: API_PREFIX,
            status: ApiStatus::Stable,
            sunset: None,
        }],
        server: VERSION,
        modules: modules
            .manifests()
            .iter()
            .filter(|m| modules.is_enabled(m.name))
            .map(|m| DiscoveryModule {
                name: m.name,
                version: m.version,
            })
            .collect(),
        realtime,
        push: {
            let info = state.try_ext::<PushInfo>();
            DiscoveryPush {
                providers: info
                    .as_ref()
                    .map(|p| p.services.clone())
                    .unwrap_or_default(),
                vapid_public_key: info.and_then(|p| p.vapid_public_key.clone()),
            }
        },
        sign_in: state
            .try_ext::<SignInInfo>()
            .map(|info| info.read(&state))
            .unwrap_or_default(),
        min_client: state.settings().get::<ClientSettings>().min.clone(),
    })
}

/// Site identity shown in client chrome and boot configuration.
#[derive(Debug, Serialize, ToSchema)]
pub struct ClientSite {
    pub name: String,
    pub default_locale: String,
}

/// Unified client configuration snapshot for web, desktop, iOS and Android
/// `AppConfigStore`s. Clients cache this payload locally and refresh it live
/// whenever a `config.changed` realtime event arrives.
#[derive(Debug, Serialize, ToSchema)]
pub struct ClientConfiguration {
    /// Monotonic published site configuration revision (0 before first revision).
    pub revision: i32,
    /// Server software version, semver.
    pub server: &'static str,
    /// Site name and default served locale.
    pub site: ClientSite,
    /// Enabled modules.
    pub modules: Vec<DiscoveryModule>,
    /// Bounded site-wide feature switches.
    pub features: ClientFeatures,
    /// Active published zero-DDL runtime content types.
    pub types: Vec<ClientTypeInfo>,
    /// The WebSocket realtime endpoint and limits; `null` when disabled.
    pub realtime: Option<DiscoveryRealtime>,
    /// Push notification services supported by this server.
    pub push: DiscoveryPush,
    /// How people sign in: password and external providers.
    pub sign_in: SignIn,
    /// Per client family (`unars-ios`, `unars-android`, ...), oldest supported version.
    pub min_client: BTreeMap<String, String>,
}

/// Returns the versioned Hot Mode client configuration snapshot (zero database queries).
#[utoipa::path(
    get,
    path = "/configuration/client",
    tag = "system",
    operation_id = "getClientConfiguration",
    security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = ClientConfiguration)),
)]
async fn client_configuration(State(state): State<AppState>) -> Json<ClientConfiguration> {
    let modules = state.modules();
    let site = state.settings().get::<SiteSettings>();
    let realtime = state.try_ext::<RealtimeInfo>().map(|r| DiscoveryRealtime {
        path: format!("{API_PREFIX}{}", r.path),
        protocols: r.protocols.to_vec(),
        limits: r.limits,
    });
    let push_info = state.try_ext::<PushInfo>();
    let cfg_info = state.try_ext::<ClientConfigInfo>();
    Json(ClientConfiguration {
        revision: cfg_info.as_deref().map_or(0, ClientConfigInfo::revision),
        server: VERSION,
        site: ClientSite {
            name: site.name.clone(),
            default_locale: state.site_locale(),
        },
        modules: modules
            .manifests()
            .iter()
            .filter(|m| modules.is_enabled(m.name))
            .map(|m| DiscoveryModule {
                name: m.name,
                version: m.version,
            })
            .collect(),
        features: cfg_info.map(|c| c.features(&state)).unwrap_or_default(),
        types: state
            .try_ext::<ClientTypesInfo>()
            .map(|t| t.read(&state))
            .unwrap_or_default(),
        realtime,
        push: DiscoveryPush {
            providers: push_info
                .as_ref()
                .map(|p| p.services.clone())
                .unwrap_or_default(),
            vapid_public_key: push_info.and_then(|p| p.vapid_public_key.clone()),
        },
        sign_in: state
            .try_ext::<SignInInfo>()
            .map(|info| info.read(&state))
            .unwrap_or_default(),
        min_client: state.settings().get::<ClientSettings>().min.clone(),
    })
}

/// The oldest client versions this server still works with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct ClientSettings {
    /// Client family to its oldest supported version, for example
    /// `{"neo-ios": "1.2.0"}`. A family not listed has no minimum.
    pub min: BTreeMap<String, String>,
}

/// Families a site may set a minimum for.
const MAX_CLIENT_FAMILIES: usize = 32;
/// Longest family name and longest version, in bytes.
const MAX_CLIENT_WORD: usize = 40;

impl SettingsGroup for ClientSettings {
    const KEY: &'static str = "clients";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if self.min.len() > MAX_CLIENT_FAMILIES {
            errors.push(FieldError::new(
                "min",
                "too_many",
                "At most 32 client families.",
            ));
        }
        for (family, version) in &self.min {
            let named = (1..=MAX_CLIENT_WORD).contains(&family.len())
                && family
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            let versioned = (1..=MAX_CLIENT_WORD).contains(&version.len())
                && version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'));
            if !named {
                errors.push(FieldError::new(
                    "min",
                    "invalid_family",
                    "A client family is 1 to 40 of a-z, 0-9 and '-'.",
                ));
            } else if !versioned {
                errors.push(FieldError::new(
                    format!("min.{family}"),
                    "invalid_version",
                    "A version is 1 to 40 of letters, digits, '.', '+' and '-'.",
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// One of the languages a site serves.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteLanguage {
    /// Lower case, as catalogs are asked for: `pt-br`.
    pub locale: String,
    /// The language's own name, as its speakers write it: `Русский`. Shown
    /// as it is in every language. Plain text an admin wrote: escape it.
    pub title: String,
    pub direction: Direction,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SiteLanguages {
    /// The site's default language, one of `languages`: what a visitor is
    /// shown until they choose.
    pub default: String,
    /// The languages the site serves, the default first; never empty. At
    /// most 50 and the built-in ones the site switched on.
    pub languages: Vec<SiteLanguage>,
}

/// The languages the site serves, for a language switcher and for
/// choosing the catalog to ask for. English is served unless it is
/// switched off; a language the site added is, unless switched off; any
/// other language the server ships a catalog for (Russian) is served
/// once an admin switches it on or makes it the site's default, so a new
/// release adds no language to a site by itself. A signed-in member's own
/// choice is their account's `locale` (`PATCH /me`).
#[utoipa::path(
    get,
    path = "/i18n",
    tag = "system",
    operation_id = "listLanguages", security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = SiteLanguages)),
)]
async fn languages(State(state): State<AppState>) -> Json<SiteLanguages> {
    let configured = state
        .settings()
        .get::<SiteSettings>()
        .default_locale
        .clone();
    let served = state.i18n().served(&configured);
    Json(SiteLanguages {
        default: state.site_locale(),
        languages: served
            .into_iter()
            .map(|l| SiteLanguage {
                locale: l.locale,
                title: l.title,
                direction: l.direction,
            })
            .collect(),
    })
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageCatalog {
    /// The served language the request was answered in, in lower case:
    /// the tag asked for, or its language (`ru` for `ru-RU`).
    pub locale: String,
    /// The way that language is written.
    pub direction: Direction,
    /// Message key to message. Arguments are written `{name}`, and words
    /// that follow a number `{name, plural, one {…} other {…}}`; `{{` is
    /// a brace itself.
    pub messages: BTreeMap<String, String>,
    /// For each message in `messages` that has a plural and is borrowed
    /// from another language (the base language, or English, where this
    /// one has no message for the key), that language's tag. A plural's
    /// branch is chosen by the rules of the language its message is
    /// written in: `plurals[key]` where there is one, else `locale`.
    /// Empty when nothing with a plural is borrowed.
    pub plurals: BTreeMap<String, String>,
}

/// Every message for a language the site serves, with fallbacks to its
/// base language and to English already applied, and the site's own
/// wording (`/admin/i18n`) in place of the built-in messages it
/// overrides. The tag is answered as the language itself when the site
/// serves it, else as its base language (`ru-RU` as `ru`), and `locale`
/// says which. A message keeps the plural forms of the language it is
/// written in, so one borrowed from English is listed in `plurals`. The
/// `ETag` changes when the wording does.
#[utoipa::path(
    get,
    path = "/i18n/{locale}",
    tag = "system",
    operation_id = "getMessageCatalog", security((), ("session" = []), ("bearer" = [])),
    params(("locale" = String, Path, description = "BCP 47 language tag, for example `en` or `pt-BR`.")),
    responses(
        (status = 200, body = MessageCatalog),
        (status = 404, description = "The tag is malformed, or the site serves neither that language nor its base language (`GET /i18n` lists those it does).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn catalog(
    State(state): State<AppState>,
    Path(locale): Path<String>,
) -> ApiResult<Json<MessageCatalog>> {
    let i18n = state.i18n();
    let Some(served) = state.resolve_locale(&locale) else {
        return Err(ApiError::not_found().with_detail("No messages for that locale."));
    };
    let (messages, plurals) = i18n.catalog_with_plurals(&served);
    Ok(Json(MessageCatalog {
        direction: i18n.direction(&served),
        messages,
        plurals,
        locale: served,
    }))
}
