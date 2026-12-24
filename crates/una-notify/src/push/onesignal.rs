//! OneSignal's REST API (`POST /notifications`), to one subscription by its
//! id: what an app built with OneSignal's SDK registers (`provider:
//! "onesignal"`), so apps already shipped with it keep working.

use std::collections::BTreeMap;

use anyhow::Context;
use reqwest::StatusCode;
use serde_json::{Value, json};
use una_kernel::outbound;

use super::{Device, Outcome, PushConfig, PushMessage, PushProvider};

const API: &str = "https://api.onesignal.com";
/// OneSignal's longest collapse id.
const MAX_COLLAPSE_ID: usize = 64;

pub struct OneSignal {
    client: reqwest::Client,
    url: String,
    app_id: String,
    api_key: String,
}

/// Whether `id` is a UUID, as OneSignal's app and subscription ids are.
pub(crate) fn is_uuid(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// The language OneSignal keys a text by: `pt` for `pt-br`, `zh-Hans` and
/// `zh-Hant` for Chinese.
fn language(locale: &str) -> String {
    let locale = locale.to_ascii_lowercase();
    match locale.as_str() {
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" => "zh-Hant".into(),
        l if l.starts_with("zh") => "zh-Hans".into(),
        l => l.split('-').next().unwrap_or("en").to_owned(),
    }
}

impl OneSignal {
    pub fn new(config: &PushConfig) -> anyhow::Result<Self> {
        let app_id = config
            .onesignal_app_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .context("push.onesignal_app_id is required to send through OneSignal")?;
        anyhow::ensure!(
            is_uuid(&app_id),
            "push.onesignal_app_id isn't a OneSignal app id (a UUID)"
        );
        let api_key = super::secret(
            &config.onesignal_api_key,
            &config.onesignal_api_key_path,
            "onesignal_api_key",
        )?
        .trim()
        .to_owned();
        anyhow::ensure!(
            api_key.bytes().all(|b| b.is_ascii_graphic()),
            "push.onesignal_api_key isn't a OneSignal REST API key"
        );
        Ok(Self {
            client: super::client(false)?,
            url: format!(
                "{}/notifications",
                config
                    .onesignal_url
                    .as_deref()
                    .unwrap_or(API)
                    .trim_end_matches('/')
            ),
            app_id,
            api_key,
        })
    }

    /// The notification OneSignal is sent: the text in the device's
    /// language and in English, the data, the badge, and the collapse id.
    pub fn body(app_id: &str, device: &Device, msg: &PushMessage) -> Value {
        let mut headings = BTreeMap::from([("en".to_owned(), msg.title.clone())]);
        let mut contents = BTreeMap::from([("en".to_owned(), msg.body.clone())]);
        let language = language(&device.locale);
        headings.insert(language.clone(), msg.title.clone());
        contents.insert(language, msg.body.clone());
        let mut body = json!({
            "app_id": app_id,
            "target_channel": "push",
            "include_subscription_ids": [device.token],
            "headings": headings,
            "contents": contents,
            "data": msg.data,
            "collapse_id": msg.collapse_id.chars().take(MAX_COLLAPSE_ID).collect::<String>(),
        });
        if let Some(badge) = msg.badge {
            body["ios_badgeType"] = json!("SetTo");
            body["ios_badgeCount"] = json!(badge);
        }
        body
    }
}

/// What OneSignal's `errors` say about the subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    /// Nothing about it.
    Nothing,
    /// The id is dead: `invalid_player_ids` or `invalid_subscription_ids`.
    Invalid,
    /// "All included players are not subscribed": the person turned
    /// notifications off for now, or the app id is wrong. A strike, not
    /// the end of the device.
    NotSubscribed,
}

fn said(errors: &Value) -> Said {
    match errors {
        Value::Object(map)
            if ["invalid_player_ids", "invalid_subscription_ids"]
                .iter()
                .any(|k| {
                    map.get(*k)
                        .and_then(Value::as_array)
                        .is_some_and(|ids| !ids.is_empty())
                }) =>
        {
            Said::Invalid
        }
        Value::Array(list)
            if list
                .iter()
                .filter_map(Value::as_str)
                .any(|e| e.contains("not subscribed")) =>
        {
            Said::NotSubscribed
        }
        _ => Said::Nothing,
    }
}

impl PushProvider for OneSignal {
    /// A subscription id OneSignal says is invalid removes the device, and
    /// one it says isn't subscribed counts against it; `429` is tried
    /// again after a while. Anything else (our app
    /// id or key, OneSignal failing) is an error, which the job tries
    /// again, and never counts against the device.
    async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        let request = self
            .client
            .post(&self.url)
            .header(
                reqwest::header::AUTHORIZATION,
                format!("Key {}", self.api_key),
            )
            .json(&Self::body(&self.app_id, device, msg));
        let response = outbound::send(request)
            .await
            .map_err(reqwest::Error::without_url)
            .context("OneSignal couldn't be reached")?;
        let status = response.status();
        let headers = response.headers().clone();
        // A body that isn't OneSignal's JSON (a proxy's page) has no errors.
        let body: Value = response.json().await.unwrap_or(Value::Null);
        let errors = body.get("errors").cloned().unwrap_or(Value::Null);
        if status.is_success() || status == StatusCode::BAD_REQUEST {
            match said(&errors) {
                Said::Invalid => return Ok(Outcome::InvalidToken),
                Said::NotSubscribed => return Ok(Outcome::Failed),
                Said::Nothing => {}
            }
        }
        if status.is_success() {
            return Ok(Outcome::Delivered);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Ok(Outcome::Retry(super::retry_after(&headers)));
        }
        // Their words about our app id or key, never the key itself.
        let said: Vec<String> = match &errors {
            Value::Array(list) => list
                .iter()
                .filter_map(Value::as_str)
                .map(|e| e.chars().take(200).collect())
                .collect(),
            _ => Vec::new(),
        };
        anyhow::bail!(
            "OneSignal refused the push ({}): {}",
            status.as_u16(),
            said.join("; ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_languages() {
        assert!(is_uuid("1dd608f2-c6a1-11e3-851d-000c2940e62c"));
        assert!(!is_uuid("1dd608f2c6a111e3851d000c2940e62c"));
        assert!(!is_uuid("1dd608f2-c6a1-11e3-851d-000c2940e62g"));
        assert_eq!(language("pt-br"), "pt");
        assert_eq!(language("de"), "de");
        assert_eq!(language("zh-tw"), "zh-Hant");
        assert_eq!(language("zh-cn"), "zh-Hans");
    }

    #[test]
    fn what_is_said_of_a_subscription() {
        assert_eq!(
            said(&json!(["All included players are not subscribed"])),
            Said::NotSubscribed
        );
        assert_eq!(said(&json!({ "invalid_player_ids": ["x"] })), Said::Invalid);
        assert_eq!(
            said(&json!({ "invalid_subscription_ids": ["x"] })),
            Said::Invalid
        );
        assert_eq!(said(&json!({ "invalid_player_ids": [] })), Said::Nothing);
        assert_eq!(said(&json!(["app_id not found"])), Said::Nothing);
        assert_eq!(said(&Value::Null), Said::Nothing);
    }
}
