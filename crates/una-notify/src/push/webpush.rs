//! Web Push (RFC 8030) to a browser's subscription: the push encrypted for
//! the browser (RFC 8291, `aes128gcm` of RFC 8188) and the request signed
//! with the server's VAPID key (RFC 8292).
//!
//! The subscription's endpoint comes from the browser, so it's held to
//! the push services a site allows (`push.webpush_hosts`), when it's
//! registered and again when it's sent to. Every name the one client
//! resolves goes through `una_kernel::outbound` ([`Pinned`]): it must be
//! public, and the connection, pooled or new, is made to the addresses
//! that were checked, so DNS can't point it elsewhere. The endpoint
//! identifies the device: it's never logged, and errors lose their URL.
//!
//! A subscription that can't be used any more removes its device: one that
//! can't be read or whose key isn't a point on the curve, one whose
//! endpoint the site no longer allows, and one the push service answers
//! `404` or `410` for. A refusal of the push itself (`400`, `401`, `403`,
//! `413`: a browser subscribed with another VAPID key, say) counts against
//! the device, which goes after three in a row.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use aws_lc_rs::agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::{aead, hkdf};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use una_kernel::outbound;

use super::jwt::{Key, pem_der};
use super::{Device, Outcome, PushConfig, PushMessage, PushProvider};

/// The push services of the browsers people use.
pub const DEFAULT_HOSTS: [&str; 4] = [
    "fcm.googleapis.com",
    "updates.push.services.mozilla.com",
    "*.push.apple.com",
    "*.notify.windows.com",
];

/// One record of this size holds the whole push.
const RECORD_SIZE: u32 = 4096;
/// The longest push every push service takes (RFC 8291, section 4): what
/// fits in 4096 bytes with the header and one record's overhead.
pub const MAX_PLAINTEXT: usize = 3993;
/// How long a push service keeps a push for a browser that's away.
const TTL_SECONDS: u32 = 24 * 3600;
/// How long a VAPID token is valid; RFC 8292 allows at most a day.
const VAPID_LIFETIME: Duration = Duration::from_hours(12);

/// A browser's push subscription, as `PushSubscription.toJSON()` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionKeys {
    /// The browser's P-256 public key, base64url.
    pub p256dh: String,
    /// The browser's 16-byte authentication secret, base64url.
    pub auth: String,
}

fn base64url(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

/// Whether `point` is a P-256 public key a shared secret can be agreed
/// with: tried once with a key made for it and thrown away.
fn is_point(point: &[u8]) -> bool {
    let Ok(key) = PrivateKey::generate(&ECDH_P256) else {
        return false;
    };
    agreement::agree(&key, UnparsedPublicKey::new(&ECDH_P256, point), (), |_| {
        Ok(())
    })
    .is_ok()
}

impl Subscription {
    /// Reads a subscription as a client registers it (its JSON, as a
    /// string): its endpoint a URL, written as the URL writes itself (a
    /// host in small letters, no default port), and its keys a point on
    /// the curve and a 16-byte secret. `None` when it isn't one.
    pub fn parse(token: &str) -> Option<Self> {
        let sub: Self = serde_json::from_str(token).ok()?;
        let endpoint = Url::parse(&sub.endpoint).ok()?;
        let p256dh = base64url(&sub.keys.p256dh)?;
        let auth = base64url(&sub.keys.auth)?;
        if p256dh.len() != 65 || p256dh[0] != 4 || auth.len() != 16 || !is_point(&p256dh) {
            return None;
        }
        Some(Self {
            endpoint: endpoint.as_str().to_owned(),
            keys: SubscriptionKeys {
                p256dh: URL_SAFE_NO_PAD.encode(p256dh),
                auth: URL_SAFE_NO_PAD.encode(auth),
            },
        })
    }

    /// The one way it's kept, so the same subscription is the same token.
    pub fn token(&self) -> String {
        json!({
            "endpoint": self.endpoint,
            "keys": { "p256dh": self.keys.p256dh, "auth": self.keys.auth },
        })
        .to_string()
    }
}

/// Where subscriptions may point.
#[derive(Debug, Clone)]
pub struct WebPushPolicy {
    hosts: Vec<String>,
    allow_private: bool,
}

/// Why an endpoint is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not an `https` URL on the usual port, or with credentials in it.
    NotHttps,
    /// Its host isn't one of `push.webpush_hosts` (or ends with a dot).
    HostNotAllowed,
    /// Its host is, or resolves to, a private address.
    NotPublic,
    /// Its host didn't resolve, now.
    Unresolved,
}

impl WebPushPolicy {
    pub fn new(config: &PushConfig) -> Self {
        Self {
            hosts: config
                .webpush_hosts
                .iter()
                .map(|h| h.trim().to_ascii_lowercase())
                .filter(|h| !h.is_empty())
                .collect(),
            allow_private: config.webpush_allow_private_networks,
        }
    }

    fn allows_host(&self, host: &str) -> bool {
        // `push.example.` and `push.example` are one host: one is refused,
        // so a subscription has one way to be written.
        if host.ends_with('.') {
            return false;
        }
        let host = host.to_ascii_lowercase();
        self.hosts
            .iter()
            .any(|pattern| match pattern.strip_prefix("*.") {
                Some(domain) => {
                    host.len() > domain.len() + 1 && host.ends_with(&format!(".{domain}"))
                }
                None => *pattern == host,
            })
    }

    /// The endpoint's URL, if it's one this server sends to: `https` on
    /// port 443, on an allowed host, not a private address. With private
    /// networks allowed (tests), `http`, any port and any address too.
    pub fn check(&self, endpoint: &str) -> Result<Url, Refused> {
        let url = Url::parse(endpoint).map_err(|_| Refused::NotHttps)?;
        let scheme_ok = url.scheme() == "https" || (self.allow_private && url.scheme() == "http");
        let port_ok = self.allow_private || url.port_or_known_default() == Some(443);
        if !scheme_ok || !port_ok || !url.username().is_empty() || url.password().is_some() {
            return Err(Refused::NotHttps);
        }
        let host = url.host_str().ok_or(Refused::NotHttps)?;
        if !self.allows_host(host) {
            return Err(Refused::HostNotAllowed);
        }
        // An address is connected to as it is, without a lookup.
        let literal = host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .ok();
        if !self.allow_private && literal.is_some_and(|ip| !outbound::is_public(ip)) {
            return Err(Refused::NotPublic);
        }
        Ok(url)
    }

    /// The addresses `url`'s host resolves to now, all public unless
    /// private networks are allowed.
    pub async fn resolve(&self, url: &Url) -> Result<Vec<SocketAddr>, Refused> {
        let host = url.host_str().ok_or(Refused::NotHttps)?;
        let port = url.port_or_known_default().ok_or(Refused::NotHttps)?;
        outbound::resolve(host, port, self.allow_private)
            .await
            .map_err(|why| match why {
                outbound::Refusal::Lookup => Refused::Unresolved,
                outbound::Refusal::NotPublic => Refused::NotPublic,
            })
    }
}

/// The web push client's resolver: every name through
/// `una_kernel::outbound`, so a connection only ever goes to an address
/// that was checked to be public (unless private networks are allowed).
struct Pinned {
    allow_private: bool,
}

impl reqwest::dns::Resolve for Pinned {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let allow_private = self.allow_private;
        Box::pin(async move {
            // The port is the URL's; reqwest sets it.
            let addrs = outbound::resolve(&host, 0, allow_private).await.map_err(
                |why| -> Box<dyn std::error::Error + Send + Sync> {
                    format!("the push service's address was refused: {why:?}").into()
                },
            )?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The VAPID key, from PEM (PKCS#8 or SEC1) or a base64url private scalar,
/// given inline or in a file. Its errors never quote it.
fn vapid_key(config: &PushConfig) -> anyhow::Result<Option<Key>> {
    let Some(text) = super::optional_secret(
        &config.vapid_private_key,
        &config.vapid_private_key_path,
        "vapid_private_key",
    )?
    else {
        return Ok(None);
    };
    let text = text.trim();
    let refused = || anyhow::anyhow!("push.vapid_private_key isn't a P-256 private key");
    let key = if text.contains("-----BEGIN") {
        Key::es256_der(&pem_der(text).map_err(|_| refused())?).map_err(|_| refused())?
    } else {
        let scalar = base64url(text).ok_or_else(refused)?;
        Key::es256_raw(&scalar).map_err(|_| refused())?
    };
    Ok(Some(key))
}

/// The VAPID public key a configuration's private key makes, base64url of
/// the uncompressed point, as discovery states it. Read only when the
/// site sends web push: otherwise there is none.
pub fn vapid_public_key(config: &PushConfig) -> anyhow::Result<Option<String>> {
    if !config.providers.contains(&una_kernel::PushService::Webpush) {
        return Ok(None);
    }
    Ok(vapid_key(config)?
        .and_then(|k| k.es256_public())
        .map(|p| URL_SAFE_NO_PAD.encode(p)))
}

pub struct WebPush {
    policy: WebPushPolicy,
    client: reqwest::Client,
    key: Key,
    public: String,
    subject: String,
    /// VAPID tokens by the origin they're for.
    tokens: Mutex<HashMap<String, (String, Instant)>>,
}

impl WebPush {
    pub fn new(config: &PushConfig) -> anyhow::Result<Self> {
        let key = vapid_key(config)?
            .context("push.vapid_private_key is required to send through Web Push")?;
        let public = key
            .es256_public()
            .map(|p| URL_SAFE_NO_PAD.encode(p))
            .context("push.vapid_private_key isn't a P-256 private key")?;
        let subject = config
            .vapid_subject
            .clone()
            .filter(|s| s.starts_with("mailto:") || s.starts_with("https:"))
            .context(
                "push.vapid_subject must be a mailto: or https: URL to send through Web Push",
            )?;
        let policy = WebPushPolicy::new(config);
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .dns_resolver(Arc::new(Pinned {
                allow_private: policy.allow_private,
            }))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("una-rs/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            policy,
            client,
            key,
            public,
            subject,
            tokens: Mutex::new(HashMap::new()),
        })
    }

    /// The VAPID token for push service `origin`, made again each half day.
    fn vapid(&self, origin: &str) -> anyhow::Result<String> {
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((token, until)) = tokens.get(origin)
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let exp = super::jwt::now() + VAPID_LIFETIME.as_secs() as i64;
        let token = self.key.token(
            None,
            &json!({ "aud": origin, "exp": exp, "sub": self.subject }),
        )?;
        // There are a handful of push services; a long list is stale.
        if tokens.len() > 64 {
            tokens.clear();
        }
        tokens.insert(
            origin.to_owned(),
            (
                token.clone(),
                Instant::now() + VAPID_LIFETIME - Duration::from_hours(1),
            ),
        );
        Ok(token)
    }

    /// What the browser's service worker gets, as JSON: the text, the
    /// badge, the tag that replaces one shown before, and the data. Within
    /// [`MAX_PLAINTEXT`]: the body is shortened first, then the title, at a
    /// character's end and with an ellipsis. `None` when even without them
    /// it's too long.
    pub fn payload(msg: &PushMessage) -> Option<Vec<u8>> {
        let mut title = Shortened::new(&msg.title);
        let mut body = Shortened::new(&msg.body);
        loop {
            let bytes = json!({
                "title": title.text,
                "body": body.text,
                "badge": msg.badge,
                "tag": msg.collapse_id,
                "data": msg.data,
            })
            .to_string()
            .into_bytes();
            let Some(over) = bytes.len().checked_sub(MAX_PLAINTEXT).filter(|o| *o > 0) else {
                return Some(bytes);
            };
            if !body.cut(over) && !title.cut(over) {
                return None;
            }
        }
    }
}

/// A text cut down from its end until a push fits.
struct Shortened<'a> {
    whole: &'a str,
    /// Bytes of it kept.
    kept: usize,
    text: String,
}

impl<'a> Shortened<'a> {
    fn new(whole: &'a str) -> Self {
        Self {
            whole,
            kept: whole.len(),
            text: whole.to_owned(),
        }
    }

    /// Keeps `over` bytes fewer, at a character's end, with an ellipsis;
    /// `false` once there's nothing left to cut.
    fn cut(&mut self, over: usize) -> bool {
        if self.text.is_empty() {
            return false;
        }
        let mut kept = self.kept.saturating_sub(over.max(1));
        while !self.whole.is_char_boundary(kept) {
            kept -= 1;
        }
        self.kept = kept;
        self.text = if kept == 0 {
            String::new()
        } else {
            format!("{}…", self.whole[..kept].trim_end())
        };
        true
    }
}

/// The `Topic` a push is replaced by: its notification's id, base64url
/// (RFC 8030 allows at most 32 characters of that alphabet).
fn topic(collapse_id: &str) -> String {
    match collapse_id.parse::<i64>() {
        Ok(id) => URL_SAFE_NO_PAD.encode(id.to_be_bytes()),
        Err(_) => URL_SAFE_NO_PAD.encode(Sha256::digest(collapse_id.as_bytes()))[..32].to_owned(),
    }
}

impl PushProvider for WebPush {
    /// A subscription that can't be used any more (unreadable, a key off
    /// the curve, an endpoint the site doesn't allow, `404` or `410`)
    /// removes the device; a refusal of the push (`400`, `401`, `403`,
    /// `413`) counts against it; `429` is tried again after a while; the
    /// service failing, or its name not resolving to a public address, is
    /// an error, which the job tries again.
    async fn send(&self, device: &Device, msg: &PushMessage) -> anyhow::Result<Outcome> {
        let Some(sub) = Subscription::parse(&device.token) else {
            return Ok(Outcome::InvalidToken);
        };
        let url = match self.policy.check(&sub.endpoint) {
            Ok(url) => url,
            Err(Refused::HostNotAllowed | Refused::NotHttps) => return Ok(Outcome::InvalidToken),
            Err(why) => anyhow::bail!("the subscription's endpoint is refused: {why:?}"),
        };
        let Some(payload) = Self::payload(msg) else {
            tracing::warn!("a push too long for web push even without its text was dropped");
            return Ok(Outcome::Dropped);
        };
        let origin = url.origin().ascii_serialization();
        let body = encrypt(
            &base64url(&sub.keys.p256dh).context("p256dh")?,
            &base64url(&sub.keys.auth).context("auth")?,
            &payload,
        )?;
        let request = self
            .client
            .post(url)
            .header("TTL", TTL_SECONDS.to_string())
            .header("Urgency", "normal")
            .header("Topic", topic(&msg.collapse_id))
            .header(reqwest::header::CONTENT_ENCODING, "aes128gcm")
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .header(
                reqwest::header::AUTHORIZATION,
                format!("vapid t={}, k={}", self.vapid(&origin)?, self.public),
            )
            .body(body);
        let response = outbound::send(request)
            .await
            .map_err(reqwest::Error::without_url)
            .context("the push service couldn't be reached")?;
        let status = response.status();
        Ok(match status {
            s if s.is_success() => Outcome::Delivered,
            StatusCode::NOT_FOUND | StatusCode::GONE => Outcome::InvalidToken,
            StatusCode::TOO_MANY_REQUESTS => Outcome::Retry(super::retry_after(response.headers())),
            StatusCode::BAD_REQUEST
            | StatusCode::UNAUTHORIZED
            | StatusCode::FORBIDDEN
            | StatusCode::PAYLOAD_TOO_LARGE => {
                tracing::warn!(status = status.as_u16(), "a push service refused a push");
                Outcome::Failed
            }
            _ => anyhow::bail!("the push service refused the push ({})", status.as_u16()),
        })
    }
}

struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand(prk: &hkdf::Prk, info: &[&[u8]], len: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = vec![0; len];
    prk.expand(info, Len(len))
        .map_err(|_| anyhow::anyhow!("HKDF failed"))?
        .fill(&mut out)
        .map_err(|_| anyhow::anyhow!("HKDF failed"))?;
    Ok(out)
}

/// `plaintext` encrypted for the browser whose public key is `ua_public`
/// and authentication secret `auth`, with a fresh key and salt.
pub fn encrypt(ua_public: &[u8], auth: &[u8], plaintext: &[u8]) -> anyhow::Result<Vec<u8>> {
    let private = PrivateKey::generate(&ECDH_P256).map_err(|_| anyhow::anyhow!("no ECDH key"))?;
    let mut salt = [0_u8; 16];
    aws_lc_rs::rand::fill(&mut salt).map_err(|_| anyhow::anyhow!("no salt"))?;
    encrypt_with(&private, salt, ua_public, auth, plaintext)
}

/// RFC 8291 section 3.4, in one `aes128gcm` record of RFC 8188.
pub fn encrypt_with(
    as_private: &PrivateKey,
    salt: [u8; 16],
    ua_public: &[u8],
    auth: &[u8],
    plaintext: &[u8],
) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        plaintext.len() + 17 <= RECORD_SIZE as usize,
        "the push is too long for one record"
    );
    let as_public = as_private
        .compute_public_key()
        .map_err(|_| anyhow::anyhow!("no public key"))?;
    let as_public = as_public.as_ref();
    let ecdh_secret = agreement::agree(
        as_private,
        UnparsedPublicKey::new(&ECDH_P256, ua_public),
        anyhow::anyhow!("the subscription's key isn't a P-256 key"),
        |secret| Ok(secret.to_vec()),
    )?;
    // The key the browser and server share, from the ECDH secret and the
    // browser's authentication secret.
    let prk_key = hkdf::Salt::new(hkdf::HKDF_SHA256, auth).extract(&ecdh_secret);
    let ikm = expand(&prk_key, &[b"WebPush: info\0", ua_public, as_public], 32)?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(&ikm);
    let cek = expand(&prk, &[b"Content-Encoding: aes128gcm\0"], 16)?;
    let nonce = expand(&prk, &[b"Content-Encoding: nonce\0"], 12)?;

    // The last (and only) record ends with the delimiter 2.
    let mut record = plaintext.to_vec();
    record.push(2);
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| anyhow::anyhow!("AES key"))?,
    );
    let nonce =
        aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| anyhow::anyhow!("nonce"))?;
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record)
        .map_err(|_| anyhow::anyhow!("AES-GCM failed"))?;

    let mut body = Vec::with_capacity(21 + as_public.len() + record.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(as_public.len())?);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&record);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> Vec<u8> {
        base64url(text).unwrap()
    }

    /// RFC 8291, Appendix A.
    #[test]
    fn encryption_matches_the_rfc_example() {
        let as_private = PrivateKey::from_private_key(
            &ECDH_P256,
            &b64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(as_private.compute_public_key().unwrap().as_ref()),
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
        );
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let body = encrypt_with(
            &as_private,
            salt,
            &b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
            &b64("BTBZMqHH6r4Tts7J_aSIgg"),
            b"When I grow up, I want to be a watermelon",
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn hosts_are_matched_exactly_or_under_a_domain() {
        let policy = WebPushPolicy::new(&PushConfig::default());
        for ok in [
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://web.push.apple.com/QGuQyavXut",
            "https://wns2-by3p.notify.windows.com/w/?token=x",
            "https://updates.push.services.mozilla.com/wpush/v2/x",
        ] {
            assert!(policy.check(ok).is_ok(), "{ok}");
        }
        for (refused, why) in [
            ("http://fcm.googleapis.com/fcm/send/abc", Refused::NotHttps),
            ("https://fcm.googleapis.com:8443/x", Refused::NotHttps),
            ("https://user:pw@fcm.googleapis.com/x", Refused::NotHttps),
            ("https://push.apple.com/x", Refused::HostNotAllowed),
            (
                "https://evilpush.apple.com.example/x",
                Refused::HostNotAllowed,
            ),
            (
                "https://fcm.googleapis.com.evil.example/x",
                Refused::HostNotAllowed,
            ),
            ("https://127.0.0.1/x", Refused::HostNotAllowed),
            ("https://fcm.googleapis.com./x", Refused::HostNotAllowed),
            ("not a url", Refused::NotHttps),
        ] {
            assert_eq!(policy.check(refused).err(), Some(why), "{refused}");
        }
    }

    fn subscription(endpoint: &str, p256dh: &[u8]) -> String {
        json!({
            "endpoint": endpoint,
            "keys": { "p256dh": URL_SAFE_NO_PAD.encode(p256dh), "auth": URL_SAFE_NO_PAD.encode([1_u8; 16]) },
        })
        .to_string()
    }

    #[test]
    fn a_subscription_is_kept_one_way_with_a_key_on_the_curve() {
        let key = PrivateKey::generate(&ECDH_P256).unwrap();
        let point = key.compute_public_key().unwrap();
        let a = Subscription::parse(&subscription(
            "https://FCM.googleapis.com:443/fcm/send/x",
            point.as_ref(),
        ))
        .unwrap();
        let b = Subscription::parse(&subscription(
            "https://fcm.googleapis.com/fcm/send/x",
            point.as_ref(),
        ))
        .unwrap();
        assert_eq!(a.endpoint, "https://fcm.googleapis.com/fcm/send/x");
        assert_eq!(a.token(), b.token());
        // 65 bytes that start as a point does, off the curve.
        let mut off = vec![4_u8];
        off.extend([7_u8; 64]);
        assert!(Subscription::parse(&subscription("https://fcm.googleapis.com/x", &off)).is_none());
    }

    fn message(title: &str, body: &str) -> PushMessage {
        PushMessage {
            title: title.to_owned(),
            body: body.to_owned(),
            badge: Some(3),
            collapse_id: "7123456789012345678".to_owned(),
            data: [("path".to_owned(), "/posts/1".to_owned())].into(),
        }
    }

    #[test]
    fn a_long_push_is_shortened_to_fit() {
        // Two-byte characters, so a cut can land inside one.
        let body = "é".repeat(5_000);
        let bytes = WebPush::payload(&message("A title", &body)).unwrap();
        assert!(bytes.len() <= MAX_PLAINTEXT, "{}", bytes.len());
        let fitted: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(fitted["title"], "A title");
        let shortened = fitted["body"].as_str().unwrap();
        assert!(shortened.ends_with('…'));
        assert!(body.starts_with(shortened.trim_end_matches('…')));
        assert!(shortened.len() > 3_000, "cut no more than needed");
        // Encrypted, it's within the 4096 bytes every service takes.
        let key = PrivateKey::generate(&ECDH_P256).unwrap();
        let point = key.compute_public_key().unwrap();
        assert!(encrypt(point.as_ref(), &[1; 16], &bytes).unwrap().len() <= 4096);

        // The title goes next, once the body is gone.
        let bytes = WebPush::payload(&message(&"t".repeat(5_000), &"b".repeat(5_000))).unwrap();
        let fitted: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(bytes.len() <= MAX_PLAINTEXT);
        assert_eq!(fitted["body"], "");
        assert!(fitted["title"].as_str().unwrap().ends_with('…'));

        // A short one is as it was.
        let bytes = WebPush::payload(&message("Hi", "there")).unwrap();
        let fitted: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (fitted["title"].as_str(), fitted["body"].as_str()),
            (Some("Hi"), Some("there"))
        );

        // Data too long by itself can't be made to fit.
        let mut huge = message("Hi", "there");
        huge.data.insert("path".into(), "x".repeat(5_000));
        assert!(WebPush::payload(&huge).is_none());
    }

    #[test]
    fn a_topic_is_short_base64url() {
        let t = topic("7123456789012345678");
        assert!(
            t.len() <= 32
                && t.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_eq!(topic("x").len(), 32);
    }
}
