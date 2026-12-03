//! The `[sign_in]` section of `una.toml`: the identity providers a site
//! signs people in with, each under an id the site picks
//! (`[sign_in.providers.google]`). Secrets live here or in files it names,
//! and in the environment (`UNA_SIGN_IN__PROVIDERS__GOOGLE__CLIENT_SECRET`);
//! never in settings, and never in the log.
//!
//! [`SignInConfig::providers`] checks it all when the server starts,
//! without the network: a provider it can't use stops the start.

use std::collections::BTreeMap;
use std::fmt;

use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};
use una_kernel::SignInProviderKind as Kind;
use una_kernel::jose::SigningKey;

/// The most providers one site configures.
pub const MAX_PROVIDERS: usize = 16;

/// The `[sign_in]` section.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignInConfig {
    /// Let providers' issuers be plain http, on this machine or a private
    /// network: for tests and closed installations with their own
    /// identity server.
    pub allow_private_networks: bool,
    /// The providers, by the id the site gives each.
    pub providers: BTreeMap<String, ProviderConfig>,
}

/// One provider, as `[sign_in.providers.<id>]` sets it.
#[derive(Clone, Serialize, Deserialize)]
// Unlike a section, an entry with a key it doesn't have is refused: a
// misspelled `allowed_tenants` would let in every tenant without a word.
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    pub kind: Kind,
    /// The button's label; unset, the kind's name (`Google`), or the id
    /// for `oidc`.
    #[serde(default)]
    pub name: Option<String>,
    /// The issuer's URL, exactly as the provider names itself (a trailing
    /// `/` included, as Auth0's has): tokens' `iss` must be it, and
    /// `/.well-known/openid-configuration` is read under it. Required for
    /// `oidc`; the others know theirs (Microsoft's has `{tenant}` in it),
    /// so set it there only for tests.
    #[serde(default)]
    pub issuer: Option<String>,
    /// Microsoft only: the directory people sign in from, a tenant id (a
    /// GUID: a domain's directory names itself by its id, which tokens
    /// couldn't be held to) or `common` (any work, school or personal
    /// account), `organizations` (work and school accounts) or `consumers`
    /// (personal accounts). Unset, `common`.
    #[serde(default)]
    pub tenant: Option<String>,
    /// Microsoft only: the tenant ids (`tid`) accepted; empty, any.
    #[serde(default)]
    pub allowed_tenants: Vec<String>,
    /// The client id the provider gave the site.
    #[serde(default, deserialize_with = "text")]
    pub client_id: Option<String>,
    /// Its secret; or `client_secret_path`, a file holding it.
    #[serde(default, deserialize_with = "text")]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub client_secret_path: Option<String>,
    /// Client ids of the site's apps, whose tokens are accepted too: what
    /// the provider's iOS and Android SDKs sign in with. Discovery states
    /// them.
    #[serde(default)]
    pub ios_client_id: Option<String>,
    #[serde(default)]
    pub android_client_id: Option<String>,
    /// The scopes asked for; unset, `openid email profile` (Apple:
    /// `openid email name`).
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    /// The claim that names a person at the provider; unset, `sub`
    /// (Microsoft: `oid`, the object id, as UNA's Azure module kept).
    #[serde(default)]
    pub subject_claim: Option<String>,
    /// Whether an email the provider calls verified (`email_verified`;
    /// Microsoft's `xms_edov`, since its email claim anyone may set) is
    /// taken as verified here; unset, yes.
    #[serde(default)]
    pub trust_email: Option<bool>,
    /// Apple only: the team, the key's id and the key (a `.p8`, or a file
    /// holding it) the client secret is signed with.
    #[serde(default, deserialize_with = "text")]
    pub team_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub key_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub key: Option<String>,
    #[serde(default)]
    pub key_path: Option<String>,
}

/// Text, or none. The environment's values are parsed (a secret of digits
/// arrives as a number), and serde's error for one would quote it, so
/// anything but text is refused without saying what it was.
fn text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    struct Text;
    impl<'de> serde::de::Visitor<'de> for Text {
        type Value = Option<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("text")
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
        }

        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
            Err(not_text())
        }

        fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
            Err(not_text())
        }

        fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
            Err(not_text())
        }

        fn visit_i128<E: serde::de::Error>(self, _: i128) -> Result<Self::Value, E> {
            Err(not_text())
        }

        fn visit_u128<E: serde::de::Error>(self, _: u128) -> Result<Self::Value, E> {
            Err(not_text())
        }

        fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
            Err(not_text())
        }

        fn visit_char<E: serde::de::Error>(self, v: char) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
    }
    fn not_text<E: serde::de::Error>() -> E {
        // Converting it back could lose what the number parsing dropped
        // (`0123`), so it is refused.
        E::custom(
            "expected text, got a number or a boolean (its value isn't shown); \
             quote it (in the environment, UNA_...='\"0123\"') or give it in a file",
        )
    }
    deserializer.deserialize_option(Text)
}

impl Default for ProviderConfig {
    /// Every key, for the example's check: a provider has no defaults of
    /// its own but its kind's.
    fn default() -> Self {
        Self {
            kind: Kind::Oidc,
            name: None,
            issuer: None,
            tenant: None,
            allowed_tenants: Vec::new(),
            client_id: None,
            client_secret: None,
            client_secret_path: None,
            ios_client_id: None,
            android_client_id: None,
            scopes: None,
            subject_claim: None,
            trust_email: None,
            team_id: None,
            key_id: None,
            key: None,
            key_path: None,
        }
    }
}

/// Secrets left out.
impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("kind", &self.kind)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// A secret: never printed.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// Apple's key, which signs the client secret.
pub struct AppleKey {
    pub team_id: String,
    pub key_id: String,
    pub key: SigningKey,
}

impl fmt::Debug for AppleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleKey")
            .field("team_id", &self.team_id)
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

/// How the server proves to the token endpoint that it is the client.
#[derive(Debug)]
pub enum ClientAuth {
    Secret(Secret),
    /// Apple: a client secret signed for each exchange.
    Apple(AppleKey),
}

/// What tokens' issuer must be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issuer {
    Exact(String),
    /// Microsoft's for every tenant: `{tenantid}` stands for the token's
    /// `tid`.
    PerTenant(String),
}

impl Issuer {
    /// The issuer for a token of tenant `tid`.
    pub fn for_tenant(&self, tid: Option<&str>) -> Option<String> {
        match self {
            Self::Exact(issuer) => Some(issuer.clone()),
            Self::PerTenant(template) => Some(template.replace("{tenantid}", tid?)),
        }
    }
}

/// A provider as the server uses it, its configuration checked.
#[derive(Debug)]
pub struct Provider {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// The issuer as configured (Microsoft's with its tenant), which the
    /// discovery document must name exactly.
    pub issuer: String,
    /// The issuer without a trailing `/`, which
    /// `/.well-known/openid-configuration` is read under.
    pub discovery_base: String,
    pub client_id: String,
    pub auth: ClientAuth,
    pub ios_client_id: Option<String>,
    pub android_client_id: Option<String>,
    pub scopes: Vec<String>,
    pub subject_claim: String,
    pub trust_email: bool,
    pub tenant: Option<String>,
    pub allowed_tenants: Vec<String>,
}

impl Provider {
    /// The client ids its tokens may be for.
    pub fn audiences(&self) -> Vec<&str> {
        let mut audiences = vec![self.client_id.as_str()];
        audiences.extend(self.ios_client_id.as_deref());
        audiences.extend(self.android_client_id.as_deref());
        audiences
    }

    /// The issuers a discovery document may name: the configured one,
    /// exactly; for Microsoft's `common` and `organizations` the
    /// per-tenant template; for `consumers` the personal accounts'
    /// directory by its id.
    pub fn accepted_issuers(&self) -> Vec<String> {
        let mut accepted = vec![self.issuer.clone()];
        if self.kind == Kind::Microsoft
            && let Some(tenant) = &self.tenant
        {
            let segment = format!("/{tenant}/");
            let named = |instead: &str| {
                let at = self.issuer.find(&segment)?;
                let mut issuer = self.issuer.clone();
                issuer.replace_range(at..at + segment.len(), &format!("/{instead}/"));
                Some(issuer)
            };
            match tenant.as_str() {
                "common" | "organizations" => accepted.extend(named("{tenantid}")),
                // Personal accounts' directory names itself by its id
                // (general knowledge, unchecked against Microsoft).
                "consumers" => accepted.extend(named(CONSUMERS_TID)),
                _ => {}
            }
        }
        accepted
    }

    /// The issuers a token may name besides the document's: Google's
    /// tokens may name it without its scheme, as its documents say.
    pub fn token_issuer_aliases(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Google => &[GOOGLE_ISSUER_ALIAS],
            _ => &[],
        }
    }
}

/// Whether `tenant` is a Microsoft tenant id: a GUID.
fn is_tenant_id(tenant: &str) -> bool {
    let groups: Vec<&str> = tenant.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The tenant id of Microsoft's personal accounts.
pub const CONSUMERS_TID: &str = "9188040d-6c67-4c5b-b112-36a304b66dad";

const GOOGLE_ISSUER: &str = "https://accounts.google.com";
const GOOGLE_ISSUER_ALIAS: &str = "accounts.google.com";
const APPLE_ISSUER: &str = "https://appleid.apple.com";
const MICROSOFT_ISSUER: &str = "https://login.microsoftonline.com/{tenant}/v2.0";

/// Whether `id` may name a provider: what an environment variable's name
/// can carry, lowercased, as the configuration reads it.
pub fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn given(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// A secret given inline or as a file, one of the two.
fn secret(
    inline: &Option<String>,
    path: &Option<String>,
    what: &str,
) -> anyhow::Result<Option<String>> {
    match (given(inline), given(path)) {
        (Some(_), Some(_)) => bail!("{what} is given twice: inline and as a file"),
        (Some(value), None) => Ok(Some(value.to_owned())),
        (None, Some(path)) => {
            let value = std::fs::read_to_string(path)
                .with_context(|| format!("reading {what} from {path}"))?;
            let value = value.trim();
            ensure!(!value.is_empty(), "{path} is empty");
            Ok(Some(value.to_owned()))
        }
        (None, None) => Ok(None),
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Google => "Google",
        Kind::Apple => "Apple",
        Kind::Microsoft => "Microsoft",
        Kind::Oidc => "OpenID Connect",
    }
}

impl SignInConfig {
    /// Every provider checked, or why the server can't use one.
    pub fn providers(&self) -> anyhow::Result<Vec<Provider>> {
        ensure!(
            self.providers.len() <= MAX_PROVIDERS,
            "sign_in has more than {MAX_PROVIDERS} providers"
        );
        self.providers
            .iter()
            .map(|(id, config)| {
                self.provider(id, config)
                    .with_context(|| format!("sign_in.providers.{id}"))
            })
            .collect()
    }

    fn provider(&self, id: &str, config: &ProviderConfig) -> anyhow::Result<Provider> {
        ensure!(
            valid_id(id),
            "a provider's id is 1 to 32 of a-z, 0-9 and '_'"
        );
        let kind = config.kind;
        let client_id = given(&config.client_id)
            .context("client_id is required")?
            .to_owned();
        let microsoft = kind == Kind::Microsoft;
        if !microsoft {
            ensure!(
                config.tenant.is_none() && config.allowed_tenants.is_empty(),
                "tenant and allowed_tenants are Microsoft's"
            );
        }
        let tenant = microsoft.then(|| given(&config.tenant).unwrap_or("common").to_owned());
        if let Some(tenant) = &tenant {
            ensure!(
                matches!(tenant.as_str(), "common" | "organizations" | "consumers")
                    || is_tenant_id(tenant),
                "tenant is a tenant id (a GUID, not a domain), common, organizations or consumers"
            );
        }
        let issuer = match (kind, given(&config.issuer)) {
            (_, Some(issuer)) => issuer.to_owned(),
            (Kind::Google, None) => GOOGLE_ISSUER.to_owned(),
            (Kind::Apple, None) => APPLE_ISSUER.to_owned(),
            (Kind::Microsoft, None) => MICROSOFT_ISSUER.to_owned(),
            (Kind::Oidc, None) => bail!("issuer is required for an oidc provider"),
        };
        let issuer = match &tenant {
            Some(tenant) => issuer.replace("{tenant}", tenant),
            None => issuer,
        };
        let url = una_kernel::outbound::Url::parse(&issuer).context("issuer isn't a URL")?;
        match url.scheme() {
            "https" => {}
            "http" if self.allow_private_networks => {}
            _ => bail!("issuer must be https (http only with allow_private_networks)"),
        }
        ensure!(
            url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "issuer is a URL with a host and no credentials, query or fragment"
        );
        let auth = client_auth(config, kind)?;
        let scopes = scopes(config, kind)?;
        let name = given(&config.name)
            .map(str::to_owned)
            .unwrap_or_else(|| match kind {
                Kind::Oidc => id.to_owned(),
                other => kind_name(other).to_owned(),
            });
        ensure!(name.chars().count() <= 64, "name is at most 64 characters");
        Ok(Provider {
            id: id.to_owned(),
            kind,
            name,
            discovery_base: issuer.trim_end_matches('/').to_owned(),
            issuer,
            client_id,
            auth,
            ios_client_id: given(&config.ios_client_id).map(str::to_owned),
            android_client_id: given(&config.android_client_id).map(str::to_owned),
            scopes,
            subject_claim: given(&config.subject_claim)
                .unwrap_or(if microsoft { "oid" } else { "sub" })
                .to_owned(),
            trust_email: config.trust_email.unwrap_or(true),
            tenant,
            allowed_tenants: config.allowed_tenants.clone(),
        })
    }
}

/// How the server proves itself to the provider: Apple's signed key, or a
/// client secret.
fn client_auth(config: &ProviderConfig, kind: Kind) -> anyhow::Result<ClientAuth> {
    Ok(if kind == Kind::Apple {
        ensure!(
            config.client_secret.is_none() && config.client_secret_path.is_none(),
            "Apple's client secret is signed with key, not given"
        );
        let team_id = given(&config.team_id).context("team_id is required for Apple")?;
        let key_id = given(&config.key_id).context("key_id is required for Apple")?;
        let pem = secret(&config.key, &config.key_path, "key")?
            .context("key or key_path is required for Apple")?;
        ClientAuth::Apple(AppleKey {
            team_id: team_id.to_owned(),
            key_id: key_id.to_owned(),
            key: SigningKey::es256(&pem).context("key isn't Apple's .p8")?,
        })
    } else {
        ensure!(
            config.team_id.is_none()
                && config.key_id.is_none()
                && config.key.is_none()
                && config.key_path.is_none(),
            "team_id, key_id, key and key_path are Apple's"
        );
        let secret = secret(
            &config.client_secret,
            &config.client_secret_path,
            "client_secret",
        )?
        .context("client_secret or client_secret_path is required")?;
        ClientAuth::Secret(Secret(secret))
    })
}

fn scopes(config: &ProviderConfig, kind: Kind) -> anyhow::Result<Vec<String>> {
    Ok(match &config.scopes {
        Some(scopes) => {
            ensure!(
                scopes.iter().any(|s| s == "openid"),
                "scopes must include openid"
            );
            ensure!(
                scopes.iter().all(|s| !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')),
                "a scope is a word"
            );
            scopes.clone()
        }
        None if kind == Kind::Apple => vec!["openid".into(), "email".into(), "name".into()],
        None => vec!["openid".into(), "email".into(), "profile".into()],
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn config(providers: Value) -> SignInConfig {
        serde_json::from_value(json!({ "providers": providers })).unwrap()
    }

    fn refused(providers: Value) -> String {
        format!("{:#}", config(providers).providers().unwrap_err())
    }

    #[test]
    fn each_kind_gets_its_defaults() {
        let providers = config(json!({
            "google": { "kind": "google", "client_id": "g", "client_secret": "gs", "ios_client_id": "g-ios" },
            "work": { "kind": "microsoft", "client_id": "m", "client_secret": "ms" },
            "okta": { "kind": "oidc", "issuer": "https://example.okta.com", "client_id": "o", "client_secret": "os" },
        }))
        .providers()
        .unwrap();
        let [google, okta, work] = providers.as_slice() else {
            panic!("{providers:?}")
        };
        assert_eq!(google.discovery_base, "https://accounts.google.com");
        assert_eq!(google.name, "Google");
        assert_eq!(google.audiences(), ["g", "g-ios"]);
        assert!(google.trust_email);
        assert_eq!(google.subject_claim, "sub");
        assert_eq!(google.scopes, ["openid", "email", "profile"]);
        assert_eq!(okta.name, "okta");
        assert_eq!(
            work.discovery_base,
            "https://login.microsoftonline.com/common/v2.0"
        );
        assert_eq!(work.subject_claim, "oid");
        // Its word is `xms_edov`, which only the tenant's own domains get.
        assert!(work.trust_email);
        assert_eq!(
            work.accepted_issuers(),
            [
                "https://login.microsoftonline.com/common/v2.0",
                "https://login.microsoftonline.com/{tenantid}/v2.0"
            ]
        );
        assert_eq!(
            Issuer::PerTenant(work.accepted_issuers()[1].clone()).for_tenant(Some("t-1")),
            Some("https://login.microsoftonline.com/t-1/v2.0".into())
        );
        assert_eq!(google.token_issuer_aliases(), ["accounts.google.com"]);
        assert!(okta.token_issuer_aliases().is_empty());
        assert_eq!(okta.accepted_issuers(), ["https://example.okta.com"]);
    }

    #[test]
    fn an_issuer_is_held_to_exactly_as_configured() {
        let providers = config(json!({
            "auth0": { "kind": "oidc", "issuer": "https://acme.auth0.com/", "client_id": "a", "client_secret": "s" },
        }))
        .providers()
        .unwrap();
        // The document is read without a doubled slash, and must name the
        // issuer with its slash.
        assert_eq!(providers[0].discovery_base, "https://acme.auth0.com");
        assert_eq!(providers[0].issuer, "https://acme.auth0.com/");
        assert_eq!(providers[0].accepted_issuers(), ["https://acme.auth0.com/"]);
    }

    #[test]
    fn microsoft_tenants_are_ids_or_the_shared_directories() {
        let microsoft = |tenant: &str| {
            config(json!({ "m": { "kind": "microsoft", "tenant": tenant, "client_id": "m", "client_secret": "s" } }))
                .providers()
        };
        let base = "https://login.microsoftonline.com";
        let one = "72f988bf-86f1-41af-91ab-2d7cd011db47";
        // One tenant: its own issuer only, no template.
        assert_eq!(
            microsoft(one).unwrap()[0].accepted_issuers(),
            [format!("{base}/{one}/v2.0")]
        );
        assert_eq!(
            microsoft("organizations").unwrap()[0].accepted_issuers(),
            [
                format!("{base}/organizations/v2.0"),
                format!("{base}/{{tenantid}}/v2.0")
            ]
        );
        assert_eq!(
            microsoft("consumers").unwrap()[0].accepted_issuers(),
            [
                format!("{base}/consumers/v2.0"),
                format!("{base}/{CONSUMERS_TID}/v2.0")
            ]
        );
        // A domain names a directory whose document gives its id.
        for refused in [
            "contoso.onmicrosoft.com",
            "contoso",
            "72f988bf-86f1-41af-91ab",
        ] {
            let error = format!("{:#}", microsoft(refused).unwrap_err());
            assert!(error.contains("GUID"), "{refused}: {error}");
        }
    }

    #[test]
    fn a_secret_that_isnt_text_is_refused_without_its_value() {
        for value in [json!(918273645), json!(1.5), json!(true)] {
            let error = serde_json::from_value::<SignInConfig>(json!({ "providers": {
                "g": { "kind": "google", "client_id": "g", "client_secret": value.clone() },
            } }))
            .unwrap_err()
            .to_string();
            assert!(error.contains("expected text"), "{error}");
            assert!(!error.contains(&value.to_string()), "{error}");
        }
        // Absent or null, none.
        let config: SignInConfig = serde_json::from_value(json!({ "providers": {
            "g": { "kind": "google", "client_id": "g", "client_secret": null },
        } }))
        .unwrap();
        assert_eq!(config.providers["g"].client_secret, None);
    }

    #[test]
    fn a_provider_the_server_cant_use_stops_the_start() {
        // No secret.
        let error = refused(json!({ "g": { "kind": "google", "client_id": "g" } }));
        assert!(error.contains("client_secret"), "{error}");
        // A kind that doesn't exist.
        let error = serde_json::from_value::<SignInConfig>(
            json!({ "providers": { "f": { "kind": "facebook", "client_id": "f", "client_secret": "s" } } }),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("facebook"), "{error}");
        // A key that doesn't exist.
        assert!(
            serde_json::from_value::<SignInConfig>(json!({
                "providers": { "g": { "kind": "google", "client_id": "g", "client_secert": "s" } }
            }))
            .is_err()
        );
        // Plain http, unless private networks are allowed.
        let http = json!({ "o": { "kind": "oidc", "issuer": "http://127.0.0.1:9000", "client_id": "o", "client_secret": "s" } });
        let error = refused(http.clone());
        assert!(error.contains("https"), "{error}");
        let mut allowed = config(http);
        allowed.allow_private_networks = true;
        allowed.providers().unwrap();
        // An oidc provider names its issuer.
        let error =
            refused(json!({ "o": { "kind": "oidc", "client_id": "o", "client_secret": "s" } }));
        assert!(error.contains("issuer"), "{error}");
        // Apple's key, and only Apple's.
        let error = refused(
            json!({ "a": { "kind": "apple", "client_id": "a", "team_id": "T", "key_id": "K" } }),
        );
        assert!(error.contains("key"), "{error}");
        let error = refused(
            json!({ "a": { "kind": "apple", "client_id": "a", "team_id": "T", "key_id": "K", "key": "not a key" } }),
        );
        assert!(error.contains(".p8"), "{error}");
        let error = refused(
            json!({ "g": { "kind": "google", "client_id": "g", "client_secret": "s", "team_id": "T" } }),
        );
        assert!(error.contains("Apple"), "{error}");
        // A tenant is Microsoft's.
        let error = refused(
            json!({ "g": { "kind": "google", "client_id": "g", "client_secret": "s", "tenant": "x" } }),
        );
        assert!(error.contains("Microsoft"), "{error}");
        // Ids an environment variable can carry.
        let error = refused(
            json!({ "My-IdP": { "kind": "google", "client_id": "g", "client_secret": "s" } }),
        );
        assert!(error.contains("id"), "{error}");
        // A secret given twice.
        let error = refused(
            json!({ "g": { "kind": "google", "client_id": "g", "client_secret": "s", "client_secret_path": "/x" } }),
        );
        assert!(error.contains("twice"), "{error}");
    }

    #[test]
    fn secrets_are_never_printed() {
        let config = config(json!({
            "g": { "kind": "google", "client_id": "g", "client_secret": "very-secret-value" },
        }));
        let printed = format!("{config:?} {:?}", config.providers().unwrap());
        assert!(!printed.contains("very-secret-value"), "{printed}");
        assert!(printed.contains("Secret(..)"), "{printed}");
    }

    #[test]
    fn a_secret_may_come_from_a_file() {
        let path = std::env::temp_dir().join(format!("una-secret-{}", std::process::id()));
        std::fs::write(&path, "from-a-file\n").unwrap();
        let providers = config(json!({
            "g": { "kind": "google", "client_id": "g", "client_secret_path": path.to_string_lossy() },
        }))
        .providers()
        .unwrap();
        std::fs::remove_file(&path).unwrap();
        let ClientAuth::Secret(secret) = &providers[0].auth else {
            panic!()
        };
        assert_eq!(secret.expose(), "from-a-file");
    }
}
