//! What the realtime and notify modules tell the discovery document, kept
//! here so the HTTP application doesn't depend on them.

use serde::Serialize;
use utoipa::ToSchema;

/// The WebSocket's limits. A client that stays inside them is never refused
/// for size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct RealtimeLimits {
    /// Largest frame a client may send, in bytes.
    pub max_frame_bytes: u32,
    /// Entities one connection, or one `POST /sync`, may hold.
    pub max_holds: u32,
    /// Topics one connection may subscribe to at once.
    pub max_topics: u32,
    /// Changes one list sends in a round before asking for another.
    pub list_limit: u32,
    /// Longest sync cursor accepted, in bytes.
    pub max_cursor_bytes: u32,
    /// Seconds between the server's pings.
    pub ping_seconds: u32,
    /// Connections one profile may have open on one server; 0 for no
    /// limit. One more is closed at once with 1013.
    pub max_connections_per_profile: u32,
}

/// Registered by the realtime module with `Registrar::extension`.
#[derive(Debug, Clone, Copy)]
pub struct RealtimeInfo {
    /// The socket's path under the API prefix, `/realtime`.
    pub path: &'static str,
    /// Protocol versions spoken, oldest first.
    pub protocols: &'static [u32],
    pub limits: RealtimeLimits,
}

/// A service that delivers push notifications to devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushService {
    /// Apple Push Notification service: iOS, iPadOS and macOS apps.
    Apns,
    /// Firebase Cloud Messaging: Android apps, and others built on Firebase.
    Fcm,
    /// OneSignal, by the subscription id its SDK gives the app.
    Onesignal,
    /// Web Push (RFC 8030) to a browser's subscription, signed with the
    /// server's VAPID key.
    Webpush,
}

impl PushService {
    pub const ALL: [Self; 4] = [Self::Apns, Self::Fcm, Self::Onesignal, Self::Webpush];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Apns => "apns",
            Self::Fcm => "fcm",
            Self::Onesignal => "onesignal",
            Self::Webpush => "webpush",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == name)
    }
}

/// Registered by the notify module with `Registrar::extension`: the push
/// services this server delivers through, which devices may register
/// with. Discovery states them.
#[derive(Debug, Clone, Default)]
pub struct PushInfo {
    pub services: Vec<PushService>,
    /// The server's VAPID public key, base64url of the uncompressed point,
    /// which a browser subscribes with (`applicationServerKey`).
    pub vapid_public_key: Option<String>,
}

/// A kind of identity provider people may sign in with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInProviderKind {
    Google,
    Apple,
    Microsoft,
    /// Any other OpenID Connect provider, by its issuer.
    Oidc,
}

impl SignInProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Apple => "apple",
            Self::Microsoft => "microsoft",
            Self::Oidc => "oidc",
        }
    }
}

/// A provider a client offers as a sign-in button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SignInProvider {
    /// The provider's id on this site, as `una.toml` names it.
    pub id: String,
    pub kind: SignInProviderKind,
    /// The button's label: the provider's name as the site gives it.
    pub name: String,
    /// The client id the iOS app signs in with through the provider's own
    /// SDK; `null` without one.
    pub ios_client_id: Option<String>,
    /// The client id the Android app signs in with; `null` without one.
    pub android_client_id: Option<String>,
}

/// How people sign in to this site.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct SignIn {
    /// Whether email and password sign in (`POST /auth/login`).
    pub password: bool,
    /// Whether a code sent by email signs in (`POST /auth/email-code`), and
    /// makes an account for someone invited or, where `registration` is
    /// open to them, for anyone.
    pub email_code: bool,
    /// Whether a visitor may make an account with email and password
    /// (`POST /auth/register`).
    pub registration: bool,
    /// The identity providers offered, in the order to show them: each
    /// signs in through `POST /auth/external/{id}/start`.
    pub providers: Vec<SignInProvider>,
}

/// Registered by the identity module with `Registrar::extension`: what
/// discovery says about sign-in, read for each answer, since settings
/// change it.
#[derive(Clone)]
pub struct SignInInfo(std::sync::Arc<dyn Fn(&crate::AppState) -> SignIn + Send + Sync>);

impl SignInInfo {
    pub fn new(read: impl Fn(&crate::AppState) -> SignIn + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(read))
    }

    pub fn read(&self, state: &crate::AppState) -> SignIn {
        (self.0)(state)
    }
}

/// Site-wide bounded feature switches exposed to web, desktop and native clients
/// via `GET /configuration/client` and refreshed live on `config.changed`.
/// Each says what the server holds to now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ClientFeatures {
    /// Whether members may comment; `false`: writes answer `feature_off`.
    pub comments_enabled: bool,
    /// Whether members may react and vote; `false`: writes answer
    /// `feature_off`.
    pub reactions_enabled: bool,
    /// Whether members may upload; `false`: `POST /uploads` answers
    /// `feature_off`.
    pub uploads_enabled: bool,
    /// Whether members may report; `false`: writes answer `feature_off`.
    pub reports_enabled: bool,
    /// Whether the site's agents answer members now: the agents module is
    /// on and nobody has stopped it.
    pub member_agents_enabled: bool,
    /// Whether an account needs an invitation: the `invites` settings'
    /// `invite_only`.
    pub invite_only_signup: bool,
    /// Whether people may make workspaces, and whoever signs up gets one:
    /// the `workspaces` settings' `enabled`.
    pub workspaces_enabled: bool,
}

impl Default for ClientFeatures {
    fn default() -> Self {
        Self {
            comments_enabled: true,
            reactions_enabled: true,
            uploads_enabled: true,
            reports_enabled: true,
            member_agents_enabled: false,
            invite_only_signup: false,
            workspaces_enabled: false,
        }
    }
}

/// Lightweight summary of an active published zero-DDL runtime content type,
/// included in `GET /configuration/client` so native & web clients discover
/// custom types immediately on Hot Mode `config.changed` updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ClientTypeInfo {
    pub type_key: String,
    pub version: i32,
    pub label_en: String,
    pub label_ru: String,
    pub plural_en: String,
    pub plural_ru: String,
    pub icon: String,
    pub field_count: u32,
}

/// Registered by `una-admin` with `Registrar::extension`: tracks the current
/// published configuration revision in memory (updated on `admin.revisions`
/// notifications) and reads bounded site feature switches with zero DB queries.
#[derive(Clone)]
pub struct ClientConfigInfo {
    revision: std::sync::Arc<std::sync::atomic::AtomicI32>,
    features: std::sync::Arc<dyn Fn(&crate::AppState) -> ClientFeatures + Send + Sync>,
    /// What other modules say of their own part, over `features`.
    filled: std::sync::Arc<std::sync::RwLock<Vec<FillFeatures>>>,
}

type FillFeatures = std::sync::Arc<dyn Fn(&crate::AppState, &mut ClientFeatures) + Send + Sync>;

impl ClientConfigInfo {
    pub fn new(
        initial_revision: i32,
        features: impl Fn(&crate::AppState) -> ClientFeatures + Send + Sync + 'static,
    ) -> Self {
        Self {
            revision: std::sync::Arc::new(std::sync::atomic::AtomicI32::new(initial_revision)),
            features: std::sync::Arc::new(features),
            filled: std::sync::Arc::default(),
        }
    }

    /// A module's own part of [`ClientFeatures`], from what it enforces: a
    /// module calls it in `Registrar::install`.
    pub fn fill(
        &self,
        fill: impl Fn(&crate::AppState, &mut ClientFeatures) + Send + Sync + 'static,
    ) {
        self.filled
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(std::sync::Arc::new(fill));
    }

    pub fn revision(&self) -> i32 {
        self.revision.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn set_revision(&self, revision: i32) {
        self.revision
            .store(revision, std::sync::atomic::Ordering::Release);
    }

    pub fn features(&self, state: &crate::AppState) -> ClientFeatures {
        let mut features = (self.features)(state);
        for fill in self.filled.read().unwrap_or_else(|e| e.into_inner()).iter() {
            fill(state, &mut features);
        }
        features
    }
}

type ClientTypesReader =
    std::sync::Arc<dyn Fn(&crate::AppState) -> Vec<ClientTypeInfo> + Send + Sync>;

/// Registered by `una-types` with `Registrar::extension`: reads active
/// published runtime content types from `TypeRegistry` with zero DB queries.
#[derive(Clone)]
pub struct ClientTypesInfo(ClientTypesReader);

impl ClientTypesInfo {
    pub fn new(
        read: impl Fn(&crate::AppState) -> Vec<ClientTypeInfo> + Send + Sync + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(read))
    }

    pub fn read(&self, state: &crate::AppState) -> Vec<ClientTypeInfo> {
        (self.0)(state)
    }
}
