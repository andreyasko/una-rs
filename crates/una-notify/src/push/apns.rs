//! Apple Push Notification service, over HTTP/2 with a provider token
//! (`.p8` key, ES256) as Apple documents it in "Sending notification
//! requests to APNs".

use std::time::Duration;

use anyhow::Context;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use una_kernel::outbound;

use super::jwt::{Cached, Key};
use super::{Device, Outcome, PushConfig, PushMessage, PushProvider};

const PRODUCTION: &str = "https://api.push.apple.com";
const SANDBOX: &str = "https://api.sandbox.push.apple.com";
/// Apple refuses a provider token older than an hour, and one made again
/// more often than every twenty minutes.
const TOKEN_LIFETIME: Duration = Duration::from_mins(50);

pub struct Apns {
    client: reqwest::Client,
    base: String,
    key_id: String,
    team_id: String,
    topic: String,
    key: Key,
    token: Cached,
}

fn required(value: &Option<String>, key: &str) -> anyhow::Result<String> {
    value
        .clone()
        .filter(|v| !v.trim().is_empty())
        .with_context(|| format!("push.{key} is required to send through APNs"))
}

impl Apns {
    pub fn new(config: &PushConfig) -> anyhow::Result<Self> {
        let pem = super::secret(&config.apns_key, &config.apns_key_path, "apns_key")?;
        let base = match &config.apns_url {
            Some(url) => url.trim_end_matches('/').to_owned(),
            None if config.apns_sandbox => SANDBOX.to_owned(),
            None => PRODUCTION.to_owned(),
        };
        Ok(Self {
            // APNs speaks only HTTP/2.
            client: super::client(true)?,
            base,
            key_id: required(&config.apns_key_id, "apns_key_id")?,
            team_id: required(&config.apns_team_id, "apns_team_id")?,
            topic: required(&config.apns_topic, "apns_topic")?,
            key: Key::es256(&pem).context("push.apns_key")?,
            token: Cached::default(),
        })
    }

    /// The provider token, made again every fifty minutes.
    fn bearer(&self) -> anyhow::Result<String> {
        if let Some(token) = self.token.get() {
            return Ok(token);
        }
        let token = self.key.token(
            Some(&self.key_id),
            &json!({ "iss": self.team_id, "iat": super::jwt::now() }),
        )?;
        self.token.set(token.clone(), TOKEN_LIFETIME);
        Ok(token)
    }

    /// The notification's JSON: the alert and badge under `aps`, the data
    /// beside it.
    pub fn payload(msg: &PushMessage) -> Value {
        let mut aps = Map::new();
        aps.insert(
            "alert".into(),
            json!({ "title": msg.title, "body": msg.body }),
        );
        if let Some(badge) = msg.badge {
            aps.insert("badge".into(), json!(badge));
        }
        aps.insert("sound".into(), json!("default"));
        let mut payload = Map::new();
        payload.insert("aps".into(), Value::Object(aps));
        for (key, value) in &msg.data {
            payload.insert(key.clone(), json!(value));
        }
        Value::Object(payload)
    }
}

#[derive(Deserialize)]
struct Refusal {
    #[serde(default)]
    reason: String,
}

impl PushProvider for Apns {
    /// A token Apple doesn't take for the app (`410`, `BadDeviceToken`,
    /// `DeviceTokenNotForTopic`) removes the device; `429` is tried again
    /// after a while. Anything else is ours or Apple's (a topic, a key or
    /// an environment that doesn't match, a path, Apple failing), not the
    /// device's: an error, which the job tries again.
    async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        // The token is part of the URL, which reqwest's errors quote:
        // they lose it (`without_url`) before they go anywhere.
        let url = format!("{}/3/device/{}", self.base, device.token);
        let request = self
            .client
            .post(url)
            .bearer_auth(self.bearer()?)
            .header("apns-topic", &self.topic)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .header("apns-collapse-id", &msg.collapse_id)
            .json(&Self::payload(msg));
        let response = outbound::send(request)
            .await
            .map_err(reqwest::Error::without_url)
            .context("APNs couldn't be reached")?;
        let status = response.status();
        if status.is_success() {
            return Ok(Outcome::Delivered);
        }
        let headers = response.headers().clone();
        // A body that isn't Apple's JSON (a proxy's page) has no reason.
        let reason = response
            .json::<Refusal>()
            .await
            .map(|r| r.reason)
            .unwrap_or_default();
        Ok(match (status, reason.as_str()) {
            (StatusCode::GONE, _)
            | (StatusCode::BAD_REQUEST, "BadDeviceToken" | "DeviceTokenNotForTopic") => {
                Outcome::InvalidToken
            }
            (StatusCode::TOO_MANY_REQUESTS, _) => Outcome::Retry(super::retry_after(&headers)),
            (StatusCode::FORBIDDEN, _) => {
                // Our token: made again on the next try.
                self.token.clear();
                anyhow::bail!("APNs refused the provider token: {reason}");
            }
            _ => anyhow::bail!("APNs refused the push ({}): {reason}", status.as_u16()),
        })
    }
}
