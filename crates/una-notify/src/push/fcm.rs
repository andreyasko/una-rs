//! Firebase Cloud Messaging's HTTP v1 API, authorized by a service account:
//! an RS256 assertion exchanged at Google's token endpoint for an access
//! token, which is kept until shortly before it expires.

use std::time::Duration;

use anyhow::Context;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use una_kernel::outbound;

use super::jwt::{Cached, Key};
use super::{Device, Outcome, PushConfig, PushMessage, PushProvider};

const API: &str = "https://fcm.googleapis.com";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";

/// The fields of a service account's JSON key that are used.
#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default)]
    private_key_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    token_uri: Option<String>,
}

pub struct Fcm {
    client: reqwest::Client,
    send_url: String,
    token_url: String,
    client_email: String,
    key_id: Option<String>,
    key: Key,
    token: Cached,
}

#[derive(Deserialize)]
struct AccessToken {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
}

impl Fcm {
    pub fn new(config: &PushConfig) -> anyhow::Result<Self> {
        let json = super::secret(
            &config.fcm_service_account,
            &config.fcm_service_account_path,
            "fcm_service_account",
        )?;
        // Never the error's text: it could quote the key.
        let account: ServiceAccount = serde_json::from_str(&json).map_err(|_| {
            anyhow::anyhow!("push.fcm_service_account isn't a service account's JSON key")
        })?;
        let project = config
            .fcm_project_id
            .clone()
            .or(account.project_id.clone())
            .filter(|p| !p.trim().is_empty())
            .context("push.fcm_project_id is required to send through FCM")?;
        let api = config
            .fcm_url
            .as_deref()
            .unwrap_or(API)
            .trim_end_matches('/');
        Ok(Self {
            client: super::client(false)?,
            send_url: format!("{api}/v1/projects/{project}/messages:send"),
            token_url: config
                .fcm_token_url
                .clone()
                .or(account.token_uri.clone())
                .unwrap_or_else(|| TOKEN_URL.to_owned()),
            key: Key::rs256(&account.private_key).context("push.fcm_service_account")?,
            client_email: account.client_email,
            key_id: account.private_key_id,
            token: Cached::default(),
        })
    }

    /// An access token, from the cache or Google.
    async fn bearer(&self) -> anyhow::Result<String> {
        if let Some(token) = self.token.get() {
            return Ok(token);
        }
        let now = super::jwt::now();
        let assertion = self.key.token(
            self.key_id.as_deref(),
            &json!({
                "iss": self.client_email,
                "scope": SCOPE,
                "aud": self.token_url,
                "iat": now,
                "exp": now + 3_600,
            }),
        )?;
        let request = self.client.post(&self.token_url).form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", assertion.as_str()),
        ]);
        let response = outbound::send(request)
            .await
            .map_err(reqwest::Error::without_url)
            .context("Google's token endpoint couldn't be reached")?;
        let status = response.status();
        anyhow::ensure!(
            status.is_success(),
            "Google refused the service account ({})",
            status.as_u16()
        );
        let token: AccessToken = response
            .json()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Google's token endpoint answered something else than a token")?;
        let lifetime = token.expires_in.unwrap_or(3_600).saturating_sub(60).max(30);
        self.token
            .set(token.access_token.clone(), Duration::from_secs(lifetime));
        Ok(token.access_token)
    }

    /// The `message` FCM is sent: the notification, the data, and the tag
    /// (which replaces the notification shown with the same one) and badge
    /// for Android and for Apple devices FCM delivers to. No collapse key:
    /// a device that is offline keeps only four of them, and loses the
    /// rest.
    pub fn message(device: &Device, msg: &PushMessage) -> Value {
        let mut android_notification = json!({ "tag": msg.collapse_id });
        let mut aps = json!({});
        if let Some(badge) = msg.badge {
            android_notification["notification_count"] = json!(badge);
            aps["badge"] = json!(badge);
        }
        json!({
            "message": {
                "token": device.token,
                "notification": { "title": msg.title, "body": msg.body },
                "data": msg.data,
                "android": { "notification": android_notification },
                "apns": {
                    "headers": { "apns-collapse-id": msg.collapse_id },
                    "payload": { "aps": aps },
                },
            }
        })
    }
}

/// The parts of an error FCM answers that are read.
#[derive(Deserialize, Default)]
struct ErrorBody {
    #[serde(default)]
    error: ErrorDetail,
}

#[derive(Deserialize, Default)]
struct ErrorDetail {
    #[serde(default)]
    status: String,
    #[serde(default)]
    details: Vec<Value>,
}

impl ErrorDetail {
    /// FCM's own code (`UNREGISTERED` ...), else the API's status.
    fn code(&self) -> String {
        self.details
            .iter()
            .find_map(|d| d.get("errorCode").and_then(Value::as_str))
            .unwrap_or(&self.status)
            .to_owned()
    }
}

impl PushProvider for Fcm {
    /// A `404` with `UNREGISTERED` removes the device, and a `400`
    /// `INVALID_ARGUMENT` (a token FCM can't read) counts against it; `429`
    /// is tried again after a while. Anything else is ours or Google's (our
    /// credentials, a project the token isn't of, a path, Google failing):
    /// an error, which the job tries again.
    async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        let request = self
            .client
            .post(&self.send_url)
            .bearer_auth(self.bearer().await?)
            .json(&Self::message(device, msg));
        let response = outbound::send(request)
            .await
            .map_err(reqwest::Error::without_url)
            .context("FCM couldn't be reached")?;
        let status = response.status();
        if status.is_success() {
            return Ok(Outcome::Delivered);
        }
        let headers = response.headers().clone();
        // A body that isn't Google's JSON (a proxy's page) has no code.
        let code = response
            .json::<ErrorBody>()
            .await
            .unwrap_or_default()
            .error
            .code();
        Ok(match (status, code.as_str()) {
            (StatusCode::NOT_FOUND, "UNREGISTERED") => Outcome::InvalidToken,
            (StatusCode::BAD_REQUEST, "INVALID_ARGUMENT") => {
                tracing::warn!(code, "FCM refused a push for its device");
                Outcome::Failed
            }
            (StatusCode::TOO_MANY_REQUESTS, _) => Outcome::Retry(super::retry_after(&headers)),
            (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, _) => {
                self.token.clear();
                anyhow::bail!("FCM refused our credentials ({}): {code}", status.as_u16());
            }
            _ => anyhow::bail!("FCM refused the push ({}): {code}", status.as_u16()),
        })
    }
}
