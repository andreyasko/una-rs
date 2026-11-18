//! Push notifications.
//!
//! A signed-in session registers the device it runs on with a provider's
//! token ([`devices`]); the device belongs to the session and goes with it.
//! A notification that goes out by push ([`crate::prefs`]: the kind offers
//! it, the profile wants it, and its account has a device) queues a job for
//! each of the account's devices in the transaction that writes it, without
//! a hold ([`send`]). Every profile of an account sends to every device of
//! the account, with `profile_id` in the push's data so the app can switch
//! to it.
//!
//! The services ([`PushService`]) and their credentials come from the
//! `[push]` configuration section and the environment, never from settings
//! an admin edits, and are never logged. `transport` decides where pushes
//! go: to the providers (`send`), to the log (`log`, for development), or
//! to memory (`capture`, for tests).

mod apns;
pub(crate) mod devices;
mod fcm;
mod jwt;
mod onesignal;
pub(crate) mod send;
pub mod webpush;

pub use apns::Apns;
pub use fcm::Fcm;
pub use onesignal::OneSignal;
pub use webpush::{Subscription, WebPush, WebPushPolicy};

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use una_kernel::{Environment, PushService};

/// Where pushes go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushTransport {
    /// Written to the log instead of sent. For development.
    #[default]
    Log,
    /// Sent to the providers.
    Send,
    /// Kept in memory. For tests.
    Capture,
}

/// The `[push]` configuration section. The keys are secrets: give each
/// through the environment (`UNA_PUSH__APNS_KEY`,
/// `UNA_PUSH__FCM_SERVICE_ACCOUNT`, `UNA_PUSH__ONESIGNAL_API_KEY`,
/// `UNA_PUSH__VAPID_PRIVATE_KEY`) or as the path of a file holding it
/// (`apns_key_path`, `fcm_service_account_path`, `onesignal_api_key_path`,
/// `vapid_private_key_path`).
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PushConfig {
    pub transport: PushTransport,
    /// The services devices may register with and pushes go out through.
    pub providers: Vec<PushService>,
    /// The most pushes one device is sent in a minute; more are dropped.
    pub per_minute: u32,
    /// The most devices one account keeps; registering one more removes
    /// those registered or sent to longest ago.
    pub max_devices: u32,
    /// The ten-character id of the APNs signing key.
    pub apns_key_id: Option<String>,
    /// The Apple Developer team the key belongs to.
    pub apns_team_id: Option<String>,
    /// The `.p8` key file.
    pub apns_key_path: Option<String>,
    /// The key itself, PEM, in place of the file.
    pub apns_key: Option<String>,
    /// The app's bundle id, which pushes are addressed to.
    pub apns_topic: Option<String>,
    /// Apple's development service, for tokens of development builds.
    pub apns_sandbox: bool,
    /// Another address for the service than Apple's. For tests.
    pub apns_url: Option<String>,
    /// The Firebase project; the service account's when unset.
    pub fcm_project_id: Option<String>,
    /// The Firebase service account's JSON key file.
    pub fcm_service_account_path: Option<String>,
    /// The JSON key itself, in place of the file.
    pub fcm_service_account: Option<String>,
    /// Another address for FCM than Google's. For tests.
    pub fcm_url: Option<String>,
    /// Another address to get access tokens from than the service
    /// account's. For tests.
    pub fcm_token_url: Option<String>,
    /// The OneSignal app the subscriptions belong to.
    pub onesignal_app_id: Option<String>,
    /// The app's REST API key.
    pub onesignal_api_key: Option<String>,
    /// A file holding it, in place of the key.
    pub onesignal_api_key_path: Option<String>,
    /// Another address for OneSignal than its own. For tests.
    pub onesignal_url: Option<String>,
    /// The server's VAPID key: PEM (PKCS#8 or SEC1), or the 32-byte private
    /// scalar in base64url as web push tools print it.
    pub vapid_private_key: Option<String>,
    /// A file holding it, in place of the key.
    pub vapid_private_key_path: Option<String>,
    /// Who push services may contact about this server's pushes: a
    /// `mailto:` or `https:` URL.
    pub vapid_subject: Option<String>,
    /// The hosts a browser's subscription endpoint may be on, exact or
    /// `*.` and a domain for any name under it.
    pub webpush_hosts: Vec<String>,
    /// Lets endpoints be on private addresses, on any port and over plain
    /// HTTP. Only for tests and closed installations.
    pub webpush_allow_private_networks: bool,
}

impl Default for PushConfig {
    fn default() -> Self {
        Self {
            transport: PushTransport::Log,
            providers: Vec::new(),
            per_minute: 10,
            max_devices: 10,
            apns_key_id: None,
            apns_team_id: None,
            apns_key_path: None,
            apns_key: None,
            apns_topic: None,
            apns_sandbox: false,
            apns_url: None,
            fcm_project_id: None,
            fcm_service_account_path: None,
            fcm_service_account: None,
            fcm_url: None,
            fcm_token_url: None,
            onesignal_app_id: None,
            onesignal_api_key: None,
            onesignal_api_key_path: None,
            onesignal_url: None,
            vapid_private_key: None,
            vapid_private_key_path: None,
            vapid_subject: None,
            webpush_hosts: webpush::DEFAULT_HOSTS
                .iter()
                .map(|h| (*h).to_owned())
                .collect(),
            webpush_allow_private_networks: false,
        }
    }
}

/// Without the keys, which never reach a log.
impl fmt::Debug for PushConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |v: &Option<String>| v.as_ref().map(|_| "<set>");
        f.debug_struct("PushConfig")
            .field("transport", &self.transport)
            .field("providers", &self.providers)
            .field("per_minute", &self.per_minute)
            .field("max_devices", &self.max_devices)
            .field("apns_key_id", &self.apns_key_id)
            .field("apns_team_id", &self.apns_team_id)
            .field("apns_key_path", &self.apns_key_path)
            .field("apns_key", &set(&self.apns_key))
            .field("apns_topic", &self.apns_topic)
            .field("apns_sandbox", &self.apns_sandbox)
            .field("apns_url", &self.apns_url)
            .field("fcm_project_id", &self.fcm_project_id)
            .field("fcm_service_account_path", &self.fcm_service_account_path)
            .field("fcm_service_account", &set(&self.fcm_service_account))
            .field("fcm_url", &self.fcm_url)
            .field("fcm_token_url", &self.fcm_token_url)
            .field("onesignal_app_id", &self.onesignal_app_id)
            .field("onesignal_api_key", &set(&self.onesignal_api_key))
            .field("onesignal_api_key_path", &self.onesignal_api_key_path)
            .field("onesignal_url", &self.onesignal_url)
            .field("vapid_private_key", &set(&self.vapid_private_key))
            .field("vapid_private_key_path", &self.vapid_private_key_path)
            .field("vapid_subject", &self.vapid_subject)
            .field("webpush_hosts", &self.webpush_hosts)
            .field(
                "webpush_allow_private_networks",
                &self.webpush_allow_private_networks,
            )
            .finish()
    }
}

/// A secret given inline or as a file, inline first.
fn secret(inline: &Option<String>, path: &Option<String>, what: &str) -> anyhow::Result<String> {
    optional_secret(inline, path, what)?
        .with_context(|| format!("push.{what} or push.{what}_path is required to send through it"))
}

/// [`secret`], or `None` when neither is given.
fn optional_secret(
    inline: &Option<String>,
    path: &Option<String>,
    what: &str,
) -> anyhow::Result<Option<String>> {
    match (inline, path) {
        (Some(value), _) if !value.trim().is_empty() => Ok(Some(value.clone())),
        (_, Some(path)) if !path.trim().is_empty() => std::fs::read_to_string(path)
            .map(Some)
            .with_context(|| format!("reading push.{what}_path")),
        _ => Ok(None),
    }
}

/// Where a push goes.
#[derive(Clone)]
pub struct Device {
    pub provider: PushService,
    /// The provider's token for the device. Never logged.
    pub token: String,
    /// The app that registered it.
    pub app: Option<String>,
    /// The device's language as it registered it (else its account's):
    /// a provider that files text by language files it under this. The
    /// text itself is in the served language the tag resolves to
    /// (`AppState::wording_locale`).
    pub locale: String,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Device")
            .field("provider", &self.provider)
            .field("app", &self.app)
            .field("locale", &self.locale)
            .finish_non_exhaustive()
    }
}

/// A push, worded for its device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushMessage {
    pub title: String,
    pub body: String,
    /// The number on the app's icon: the unread notifications of every
    /// profile of the account.
    pub badge: Option<i64>,
    /// Pushes with the same one replace each other on the device: the
    /// notification's id, so one that gathers more actors replaces itself.
    pub collapse_id: String,
    /// What the app reads when it's opened from the push: `notification_id`,
    /// `kind`, `profile_id`, `object_id` when it's about content, `path`.
    pub data: BTreeMap<String, String>,
}

/// What a provider did with a push.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    /// The provider doesn't know the device any more (the app was removed,
    /// or the token replaced): its row is removed.
    InvalidToken,
    /// The provider asked to be tried again, after at least this long.
    Retry(Duration),
    /// The provider refused this push because of the device's token (one
    /// it can't read). Counted against the device, which is removed after
    /// enough of them in a row. A refusal about anything else (our
    /// credentials or configuration, the provider failing) is an error.
    Failed,
    /// Not sent, for nothing the device or the provider did: a push that
    /// can't be made to fit. Logged, and not tried again.
    Dropped,
}

/// Sends pushes through one service.
pub trait PushProvider: Send + Sync {
    /// Sends `msg` to `device`. An error is about us or the provider, not
    /// the device: the provider couldn't be reached, refused our
    /// credentials or configuration, or failed. The job tries again later.
    /// Its text never carries the device's token.
    fn send(
        &self,
        device: &Device,
        msg: &PushMessage,
    ) -> impl Future<Output = anyhow::Result<Outcome>> + Send;
}

/// Writes pushes to the log. For development.
pub struct LogProvider {
    /// Their words too; never in production.
    show: bool,
}

impl PushProvider for LogProvider {
    async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        let provider = device.provider.as_str();
        if self.show {
            tracing::info!(
                provider,
                title = msg.title,
                body = msg.body,
                "push not sent (log transport)"
            );
        } else {
            tracing::info!(provider, "push not sent (log transport)");
        }
        Ok(Outcome::Delivered)
    }
}

/// A push as the capture transport keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentPush {
    pub provider: PushService,
    pub token: String,
    pub message: PushMessage,
}

/// Keeps pushes in memory. For tests.
#[derive(Default)]
pub struct CaptureProvider(Mutex<Vec<SentPush>>);

impl PushProvider for CaptureProvider {
    async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(SentPush {
                provider: device.provider,
                token: device.token.clone(),
                message: msg.clone(),
            });
        Ok(Outcome::Delivered)
    }
}

enum Transport {
    Log(LogProvider),
    Capture(CaptureProvider),
    Send {
        apns: Option<Box<Apns>>,
        fcm: Option<Box<Fcm>>,
        onesignal: Option<Box<OneSignal>>,
        webpush: Option<Box<WebPush>>,
    },
}

/// The push services this server sends through, as configured.
pub struct Pusher {
    services: Vec<PushService>,
    per_minute: u32,
    max_devices: u32,
    webpush: WebPushPolicy,
    vapid_public_key: Option<String>,
    transport: Transport,
}

impl Pusher {
    /// Checks the credentials of each service `config` names, so a server
    /// that can't send through one refuses to start.
    pub fn new(config: &PushConfig, environment: Environment) -> anyhow::Result<Self> {
        let mut services = Vec::new();
        for service in &config.providers {
            if !services.contains(service) {
                services.push(*service);
            }
        }
        let transport = match config.transport {
            PushTransport::Log => {
                if environment == Environment::Production && !services.is_empty() {
                    tracing::warn!(
                        "push.transport is `log`: push notifications are not being sent"
                    );
                }
                Transport::Log(LogProvider {
                    show: environment != Environment::Production,
                })
            }
            PushTransport::Capture => Transport::Capture(CaptureProvider::default()),
            PushTransport::Send => Transport::Send {
                apns: services
                    .contains(&PushService::Apns)
                    .then(|| Apns::new(config).map(Box::new))
                    .transpose()
                    .context("push through APNs")?,
                fcm: services
                    .contains(&PushService::Fcm)
                    .then(|| Fcm::new(config).map(Box::new))
                    .transpose()
                    .context("push through FCM")?,
                onesignal: services
                    .contains(&PushService::Onesignal)
                    .then(|| OneSignal::new(config).map(Box::new))
                    .transpose()
                    .context("push through OneSignal")?,
                webpush: services
                    .contains(&PushService::Webpush)
                    .then(|| WebPush::new(config).map(Box::new))
                    .transpose()
                    .context("push through Web Push")?,
            },
        };
        Ok(Self {
            services,
            per_minute: config.per_minute,
            max_devices: config.max_devices.max(1),
            webpush: WebPushPolicy::new(config),
            vapid_public_key: webpush::vapid_public_key(config)?,
            transport,
        })
    }

    /// Where a browser's subscription may point.
    pub fn webpush_policy(&self) -> &WebPushPolicy {
        &self.webpush
    }

    /// The server's VAPID public key, base64url, when it has one.
    pub fn vapid_public_key(&self) -> Option<&str> {
        self.vapid_public_key.as_deref()
    }

    /// The services devices may register with.
    pub fn services(&self) -> &[PushService] {
        &self.services
    }

    pub(crate) fn service_names(&self) -> Vec<String> {
        self.services
            .iter()
            .map(|s| s.as_str().to_owned())
            .collect()
    }

    /// Pushes one device is sent in a minute at most.
    pub fn per_minute(&self) -> u32 {
        self.per_minute
    }

    /// Devices one account keeps at most.
    pub fn max_devices(&self) -> u32 {
        self.max_devices
    }

    pub async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        anyhow::ensure!(
            self.services.contains(&device.provider),
            "push through {} isn't configured",
            device.provider.as_str()
        );
        match &self.transport {
            Transport::Log(log) => log.send(device, msg).await,
            Transport::Capture(capture) => capture.send(device, msg).await,
            Transport::Send {
                apns,
                fcm,
                onesignal,
                webpush,
            } => match device.provider {
                PushService::Apns => match apns {
                    Some(apns) => apns.send(device, msg).await,
                    None => anyhow::bail!("push through APNs isn't configured"),
                },
                PushService::Fcm => match fcm {
                    Some(fcm) => fcm.send(device, msg).await,
                    None => anyhow::bail!("push through FCM isn't configured"),
                },
                PushService::Onesignal => match onesignal {
                    Some(onesignal) => onesignal.send(device, msg).await,
                    None => anyhow::bail!("push through OneSignal isn't configured"),
                },
                PushService::Webpush => match webpush {
                    Some(webpush) => webpush.send(device, msg).await,
                    None => anyhow::bail!("push through Web Push isn't configured"),
                },
            },
        }
    }

    /// Pushes kept by the capture transport, oldest first.
    pub fn captured(&self) -> Vec<SentPush> {
        match &self.transport {
            Transport::Capture(capture) => {
                capture.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
            }
            _ => Vec::new(),
        }
    }
}

/// How long to wait before trying again when a provider asked to without
/// saying how long: its `Retry-After` in seconds when it sent one, else a
/// minute.
fn retry_after(headers: &reqwest::header::HeaderMap) -> Duration {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(Duration::from_secs(60), |s| {
            Duration::from_secs(s.clamp(1, 3_600))
        })
}

/// An HTTP client for a provider.
fn client(http2_only: bool) -> anyhow::Result<reqwest::Client> {
    let builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("una-rs/", env!("CARGO_PKG_VERSION")));
    let builder = if http2_only {
        builder.http2_prior_knowledge()
    } else {
        builder
    };
    Ok(builder.build()?)
}
