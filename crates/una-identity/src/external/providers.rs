//! The configured providers and what the server learned of each: its
//! discovery document, fetched when first needed and kept a day, and its
//! keys (JWKS), kept as long as the provider's `Cache-Control` says (5
//! minutes to a day) and fetched again once when a token names a key they
//! lack, at most once a minute. Every call goes through the shared pinned
//! client (`una_kernel::outbound`), so an issuer on a private address is
//! refused unless `sign_in.allow_private_networks`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use una_kernel::SignInProviderKind as Kind;
use una_kernel::jose::{self, Alg, Claims, Expected, JoseError, Jwks};
use una_kernel::outbound::{self, CallError, Url};

use super::config::{CONSUMERS_TID, ClientAuth, Issuer, Provider, SignInConfig};

/// How long a discovery document is kept.
pub const METADATA_TTL: Duration = Duration::from_secs(24 * 3600);
/// Bounds on how long keys are kept, whatever `Cache-Control` says.
pub const MIN_KEYS_TTL: Duration = Duration::from_secs(5 * 60);
pub const MAX_KEYS_TTL: Duration = Duration::from_secs(24 * 3600);
/// How long keys are kept when the provider doesn't say.
pub const DEFAULT_KEYS_TTL: Duration = Duration::from_secs(3600);
/// The least time between two fetches of keys for an unknown `kid`.
pub const REFETCH_INTERVAL: Duration = Duration::from_secs(60);
/// How long a failed fetch is answered with its error before trying again,
/// so a provider that is down isn't called for every sign-in.
pub const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(10);
/// The largest discovery document or JWKS read.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;

/// What a provider's `/.well-known/openid-configuration` says, as far as
/// the server uses it.
#[derive(Debug, Clone, Deserialize)]
pub struct Metadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    #[serde(default)]
    pub userinfo_endpoint: Option<String>,
    #[serde(default)]
    pub id_token_signing_alg_values_supported: Vec<String>,
    #[serde(default)]
    pub code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    pub token_endpoint_auth_methods_supported: Vec<String>,
}

/// Why the server couldn't use a provider, or refused a token of one.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ExternalError {
    #[error("no provider has that id")]
    UnknownProvider,
    #[error("{step}: {message}")]
    Call {
        step: Step,
        code: &'static str,
        message: String,
    },
    /// The discovery document names another issuer than the configured one.
    #[error("the discovery document names another issuer")]
    WrongIssuer,
    /// An endpoint of the discovery document isn't https (and private
    /// networks aren't allowed), or isn't a URL.
    #[error("an endpoint isn't https")]
    Insecure,
    #[error("the token: {0}")]
    Token(#[from] JoseError),
    /// A Microsoft token of a tenant not in `allowed_tenants`.
    #[error("the token's tenant isn't allowed")]
    TenantNotAllowed,
    /// The token endpoint refused the code (`invalid_grant`: used, expired
    /// or not this client's), or answered without an id token.
    #[error("the token endpoint refused the code")]
    CodeRefused,
    /// What this server can't do yet with the provider's kind (Apple's
    /// signed client secret comes with its own slice).
    #[error("not supported for this kind of provider")]
    Unsupported,
}

impl ExternalError {
    /// One word, for metrics, logs and the admin's status page.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownProvider => "unknown_provider",
            Self::Call { code, .. } => code,
            Self::WrongIssuer => "wrong_issuer",
            Self::Insecure => "insecure",
            Self::Token(e) => e.code(),
            Self::TenantNotAllowed => "tenant_not_allowed",
            Self::CodeRefused => "code_refused",
            Self::Unsupported => "unsupported",
        }
    }
}

/// What a call to a provider was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Metadata,
    Keys,
    /// Exchanging a sign-in's code for its tokens.
    Token,
    /// Reading the person's claims from the userinfo endpoint.
    Userinfo,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Keys => "keys",
            Self::Token => "token",
            Self::Userinfo => "userinfo",
        }
    }
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

fn count(kind: Kind, step: Step, outcome: &'static str) {
    metrics::counter!(
        "una_identity_external_requests_total",
        "kind" => kind.as_str(),
        "step" => step.as_str(),
        "outcome" => outcome,
    )
    .increment(1);
}

struct Held<T> {
    value: Arc<T>,
    until: Instant,
}

/// A failure, answered again until `until`.
struct Failed {
    error: ExternalError,
    until: Instant,
}

#[derive(Default)]
struct Cached {
    metadata: Option<Held<Metadata>>,
    keys: Option<Held<Jwks>>,
    /// When keys were last fetched for a `kid` they lacked.
    refetched: Option<Instant>,
    metadata_failed: Option<Failed>,
    keys_failed: Option<Failed>,
    last_error: Option<&'static str>,
}

/// One provider and what is known of it.
struct Entry {
    provider: Provider,
    cached: Mutex<Cached>,
    /// Held while fetching, so concurrent sign-ins make one call.
    fetching: tokio::sync::Mutex<()>,
}

impl Entry {
    fn cached(&self) -> std::sync::MutexGuard<'_, Cached> {
        self.cached.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a token endpoint answers, as far as the server reads it. Never
/// printed: it holds the tokens.
#[derive(Deserialize)]
pub struct TokenAnswer {
    #[serde(default)]
    pub id_token: Option<String>,
    #[serde(default)]
    pub access_token: Option<String>,
}

/// The largest token endpoint or userinfo answer read.
pub const MAX_TOKEN_ANSWER_BYTES: usize = 64 * 1024;

/// What the admin's status page shows of a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderStatus {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub metadata_fetched: bool,
    pub keys_fetched: bool,
    /// The code of the last failure, until a call succeeds.
    pub last_error: Option<&'static str>,
}

/// The configured providers. An extension of the identity module.
pub struct ExternalProviders {
    allow_private: bool,
    entries: BTreeMap<String, Entry>,
}

impl ExternalProviders {
    /// The providers `config` sets, checked; an error stops the start.
    pub fn new(config: &SignInConfig) -> anyhow::Result<Self> {
        let entries = config
            .providers()?
            .into_iter()
            .map(|provider| {
                (
                    provider.id.clone(),
                    Entry {
                        provider,
                        cached: Mutex::default(),
                        fetching: tokio::sync::Mutex::new(()),
                    },
                )
            })
            .collect();
        Ok(Self {
            allow_private: config.allow_private_networks,
            entries,
        })
    }

    /// Every provider, by id.
    pub fn providers(&self) -> impl Iterator<Item = &Provider> {
        self.entries.values().map(|e| &e.provider)
    }

    pub fn get(&self, id: &str) -> Option<&Provider> {
        self.entries.get(id).map(|e| &e.provider)
    }

    fn entry(&self, id: &str) -> Result<&Entry, ExternalError> {
        self.entries.get(id).ok_or(ExternalError::UnknownProvider)
    }

    pub fn status(&self) -> Vec<ProviderStatus> {
        self.entries
            .values()
            .map(|entry| {
                let cached = entry.cached();
                ProviderStatus {
                    id: entry.provider.id.clone(),
                    kind: entry.provider.kind,
                    name: entry.provider.name.clone(),
                    metadata_fetched: cached.metadata.is_some(),
                    keys_fetched: cached.keys.is_some(),
                    last_error: cached.last_error,
                }
            })
            .collect()
    }

    fn url(&self, text: &str) -> Result<Url, ExternalError> {
        let url = Url::parse(text).map_err(|_| ExternalError::Insecure)?;
        match url.scheme() {
            "https" => Ok(url),
            "http" if self.allow_private => Ok(url),
            _ => Err(ExternalError::Insecure),
        }
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        step: Step,
        url: &Url,
    ) -> Result<outbound::JsonAnswer<T>, ExternalError> {
        match outbound::get_json(url, self.allow_private, MAX_DOCUMENT_BYTES).await {
            Ok(answer) => Ok(answer),
            Err(e) => Err(call_error(step, &e)),
        }
    }

    /// The provider's discovery document, from memory when it was fetched
    /// within a day.
    pub async fn metadata(&self, id: &str) -> Result<Arc<Metadata>, ExternalError> {
        let entry = self.entry(id)?;
        if let Some(held) = fresh(&entry.cached().metadata) {
            return Ok(held);
        }
        let _fetching = entry.fetching.lock().await;
        {
            let cached = entry.cached();
            if let Some(held) = fresh(&cached.metadata) {
                return Ok(held);
            }
            if let Some(failed) = cached
                .metadata_failed
                .as_ref()
                .filter(|f| Instant::now() < f.until)
            {
                return Err(failed.error.clone());
            }
        }
        let fetched = self.fetch_metadata(&entry.provider).await;
        let mut cached = entry.cached();
        match fetched {
            Ok(metadata) => {
                let metadata = Arc::new(metadata);
                cached.metadata = Some(Held {
                    value: metadata.clone(),
                    until: Instant::now() + METADATA_TTL,
                });
                cached.metadata_failed = None;
                cached.last_error = None;
                Ok(metadata)
            }
            Err(error) => {
                tracing::warn!(provider = id, error = %error, "a sign-in provider's discovery document");
                cached.last_error = Some(error.code());
                cached.metadata_failed = Some(Failed {
                    error: error.clone(),
                    until: Instant::now() + RETRY_AFTER_FAILURE,
                });
                Err(error)
            }
        }
    }

    async fn fetch_metadata(&self, provider: &Provider) -> Result<Metadata, ExternalError> {
        let url = self.url(&format!(
            "{}/.well-known/openid-configuration",
            provider.discovery_base
        ))?;
        let step = Step::Metadata;
        let checked = async {
            let metadata: Metadata = self.get_json(step, &url).await?.value;
            check_metadata(provider, &metadata, self.allow_private)?;
            Ok(metadata)
        }
        .await;
        count(
            provider.kind,
            step,
            match &checked {
                Ok(_) => "ok",
                Err(e) => outcome(e),
            },
        );
        checked
    }

    /// The provider's keys. `kid` is the key a token names: keys held
    /// without it are fetched again, unless that was done in the last
    /// minute.
    pub async fn keys(&self, id: &str, kid: Option<&str>) -> Result<Arc<Jwks>, ExternalError> {
        let entry = self.entry(id)?;
        let wanted = |jwks: &Jwks| jwks.may_verify(kid);
        let usable = |cached: &Cached| fresh(&cached.keys).filter(|k| wanted(k));
        if let Some(keys) = usable(&entry.cached()) {
            return Ok(keys);
        }
        let metadata = self.metadata(id).await?;
        let _fetching = entry.fetching.lock().await;
        {
            let mut cached = entry.cached();
            if let Some(keys) = usable(&cached) {
                return Ok(keys);
            }
            if let Some(held) = fresh(&cached.keys) {
                // Held and current, but without this kid: fetch again at
                // most once a minute; otherwise the token's key is unknown.
                let recently = cached
                    .refetched
                    .is_some_and(|at| at.elapsed() < REFETCH_INTERVAL);
                if recently {
                    return Ok(held);
                }
                cached.refetched = Some(Instant::now());
            } else if let Some(failed) = cached
                .keys_failed
                .as_ref()
                .filter(|f| Instant::now() < f.until)
            {
                return Err(failed.error.clone());
            }
        }
        let fetched = self.fetch_keys(&entry.provider, &metadata).await;
        let mut cached = entry.cached();
        match fetched {
            Ok((jwks, ttl)) => {
                let jwks = Arc::new(jwks);
                cached.keys = Some(Held {
                    value: jwks.clone(),
                    until: Instant::now() + ttl,
                });
                cached.keys_failed = None;
                cached.last_error = None;
                Ok(jwks)
            }
            Err(error) => {
                tracing::warn!(provider = id, error = %error, "a sign-in provider's keys");
                cached.last_error = Some(error.code());
                cached.keys_failed = Some(Failed {
                    error: error.clone(),
                    until: Instant::now() + RETRY_AFTER_FAILURE,
                });
                // Keys still held serve those they have.
                match fresh(&cached.keys) {
                    Some(held) => Ok(held),
                    None => Err(error),
                }
            }
        }
    }

    async fn fetch_keys(
        &self,
        provider: &Provider,
        metadata: &Metadata,
    ) -> Result<(Jwks, Duration), ExternalError> {
        let step = Step::Keys;
        let fetched = async {
            let url = self.url(&metadata.jwks_uri)?;
            let answer = self.get_json::<serde_json::Value>(step, &url).await?;
            let jwks = Jwks::parse(&answer.value).map_err(|e| ExternalError::Call {
                step,
                code: "malformed",
                message: e.to_string(),
            })?;
            Ok((jwks, keys_ttl(&answer.headers)))
        }
        .await;
        count(
            provider.kind,
            step,
            match &fetched {
                Ok(_) => "ok",
                Err(e) => outcome(e),
            },
        );
        fetched
    }

    /// Exchanges a sign-in's `code` at the provider's token endpoint, with
    /// the PKCE `verifier` and the `redirect_uri` the sign-in was started
    /// with, proving the client by its secret: HTTP Basic, unless the
    /// provider's document lists only `client_secret_post`.
    pub async fn exchange_code(
        &self,
        id: &str,
        code: &str,
        verifier: &str,
        redirect_uri: &str,
    ) -> Result<TokenAnswer, ExternalError> {
        let entry = self.entry(id)?;
        let provider = &entry.provider;
        let metadata = self.metadata(id).await?;
        let step = Step::Token;
        let answer = async {
            let ClientAuth::Secret(secret) = &provider.auth else {
                return Err(ExternalError::Unsupported);
            };
            let url = self.url(&metadata.token_endpoint)?;
            let methods = &metadata.token_endpoint_auth_methods_supported;
            let post = !methods.is_empty()
                && !methods.iter().any(|m| m == "client_secret_basic")
                && methods.iter().any(|m| m == "client_secret_post");
            let mut form = vec![
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("code_verifier", verifier),
                ("client_id", provider.client_id.as_str()),
            ];
            let mut headers = axum::http::HeaderMap::new();
            if post {
                form.push(("client_secret", secret.expose()));
            } else {
                headers.insert(
                    axum::http::header::AUTHORIZATION,
                    basic_auth(&provider.client_id, secret.expose())?,
                );
            }
            match outbound::post_form::<TokenAnswer>(
                &url,
                self.allow_private,
                &form,
                headers,
                MAX_TOKEN_ANSWER_BYTES,
            )
            .await
            {
                Ok(answer) if answer.value.id_token.is_some() => Ok(answer.value),
                Ok(_) => Err(ExternalError::CodeRefused),
                // `invalid_grant` and its kin: the code, not the provider.
                Err(CallError::Status(400 | 401)) => Err(ExternalError::CodeRefused),
                Err(e) => Err(call_error(step, &e)),
            }
        }
        .await;
        count(
            provider.kind,
            step,
            match &answer {
                Ok(_) => "ok",
                Err(e) => outcome(e),
            },
        );
        answer
    }

    /// The person's claims from the provider's userinfo endpoint, read with
    /// the access token of their sign-in; `None` when the provider has no
    /// such endpoint.
    pub async fn userinfo(
        &self,
        id: &str,
        access_token: &str,
    ) -> Result<Option<serde_json::Map<String, serde_json::Value>>, ExternalError> {
        let entry = self.entry(id)?;
        let metadata = self.metadata(id).await?;
        let Some(endpoint) = &metadata.userinfo_endpoint else {
            return Ok(None);
        };
        let step = Step::Userinfo;
        let answer = async {
            let url = self.url(endpoint)?;
            let mut headers = axum::http::HeaderMap::new();
            let mut bearer = axum::http::HeaderValue::from_str(&format!("Bearer {access_token}"))
                .map_err(|_| ExternalError::CodeRefused)?;
            bearer.set_sensitive(true);
            headers.insert(axum::http::header::AUTHORIZATION, bearer);
            outbound::get_json_with::<serde_json::Map<String, serde_json::Value>>(
                &url,
                self.allow_private,
                headers,
                MAX_TOKEN_ANSWER_BYTES,
            )
            .await
            .map(|answer| answer.value)
            .map_err(|e| call_error(step, &e))
        }
        .await;
        count(
            entry.provider.kind,
            step,
            match &answer {
                Ok(_) => "ok",
                Err(e) => outcome(e),
            },
        );
        answer.map(Some)
    }

    /// Checks an id token of provider `id`: its signature by a key of the
    /// provider's JWKS (fetched again once for a key it lacks), and its
    /// claims: the issuer (for Microsoft, of the token's tenant, which
    /// must be allowed, and the one the signing key's `issuer` names;
    /// for Google, also without its scheme), the site's client ids, the
    /// times within a minute's leeway and `nonce`. `now` is seconds since
    /// the epoch.
    pub async fn verify_id_token(
        &self,
        id: &str,
        token: &str,
        nonce: Option<&str>,
        now: i64,
    ) -> Result<Claims, ExternalError> {
        let entry = self.entry(id)?;
        let provider = &entry.provider;
        let metadata = self.metadata(id).await?;
        let header = jose::header(token)?;
        let keys = self.keys(id, header.kid.as_deref()).await?;
        let allowed = allowed_algs(&metadata);
        let verified = jose::verify_compact(token, &keys, &allowed)?;
        let claims = verified.claims;
        let tid = claims.all.get("tid").and_then(serde_json::Value::as_str);
        let per_tenant = |issuer: &str| {
            if issuer.contains("{tenantid}") {
                Issuer::PerTenant(issuer.to_owned())
            } else {
                Issuer::Exact(issuer.to_owned())
            }
        };
        let mut issuer = per_tenant(&metadata.issuer)
            .for_tenant(tid)
            .ok_or(ExternalError::Token(JoseError::WrongIssuer))?;
        if let Some(alias) = provider
            .token_issuer_aliases()
            .iter()
            .find(|alias| claims.iss.as_deref() == Some(**alias))
        {
            issuer = (*alias).to_owned();
        }
        // A key that says whom it signs for (Microsoft's shared keys, by
        // tenant) signs for no one else: a key of personal accounts or of
        // another tenant can't vouch for a token naming this tenant.
        if let Some(signs_for) = &verified.key.issuer {
            let signs_for = per_tenant(signs_for).for_tenant(tid);
            if signs_for.is_none() || signs_for.as_deref() != claims.iss.as_deref() {
                return Err(ExternalError::Token(JoseError::WrongIssuer));
            }
        }
        let audiences = provider.audiences();
        claims.check(&Expected {
            issuer: &issuer,
            audiences: &audiences,
            now,
            leeway: jose::LEEWAY_SECS,
            nonce,
        })?;
        if provider.kind == Kind::Microsoft {
            let listed = provider.allowed_tenants.is_empty()
                || tid.is_some_and(|tid| provider.allowed_tenants.iter().any(|t| t == tid));
            // `organizations` is work and school accounts: never a
            // personal account, whatever the app registration allows.
            let personal = provider.tenant.as_deref() == Some("organizations")
                && tid.is_none_or(|tid| tid.eq_ignore_ascii_case(CONSUMERS_TID));
            if !listed || personal {
                return Err(ExternalError::TenantNotAllowed);
            }
        }
        Ok(claims)
    }
}

/// Holds a discovery document to the provider: it names the configured
/// issuer exactly (or one [`Provider::accepted_issuers`] allows), and its
/// endpoints are https URLs (plain http too when private networks are
/// allowed).
fn check_metadata(
    provider: &Provider,
    metadata: &Metadata,
    allow_private: bool,
) -> Result<(), ExternalError> {
    if !provider.accepted_issuers().contains(&metadata.issuer) {
        return Err(ExternalError::WrongIssuer);
    }
    for endpoint in [
        Some(&metadata.authorization_endpoint),
        Some(&metadata.token_endpoint),
        Some(&metadata.jwks_uri),
        metadata.userinfo_endpoint.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        let url = Url::parse(endpoint).map_err(|_| ExternalError::Insecure)?;
        match url.scheme() {
            "https" => {}
            "http" if allow_private => {}
            _ => return Err(ExternalError::Insecure),
        }
    }
    Ok(())
}

fn fresh<T>(held: &Option<Held<T>>) -> Option<Arc<T>> {
    held.as_ref()
        .filter(|h| Instant::now() < h.until)
        .map(|h| h.value.clone())
}

fn call_error(step: Step, error: &CallError) -> ExternalError {
    ExternalError::Call {
        step,
        code: error.code(),
        message: error.to_string(),
    }
}

/// The metric's outcome for a failure: a word from a short list.
fn outcome(error: &ExternalError) -> &'static str {
    match error {
        ExternalError::Call { code, .. } => code,
        ExternalError::WrongIssuer => "wrong_issuer",
        ExternalError::Insecure => "refused",
        ExternalError::CodeRefused => "code_refused",
        ExternalError::Unsupported => "unsupported",
        _ => "malformed",
    }
}

/// `Authorization: Basic` for a client id and secret, each form-encoded
/// first as RFC 6749 2.3.1 says.
fn basic_auth(client_id: &str, secret: &str) -> Result<axum::http::HeaderValue, ExternalError> {
    use base64::Engine;
    let encode = |text: &str| form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
    let pair = format!("{}:{}", encode(client_id), encode(secret));
    let mut value = axum::http::HeaderValue::from_str(&format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(pair)
    ))
    .map_err(|_| ExternalError::Unsupported)?;
    value.set_sensitive(true);
    Ok(value)
}

/// The algorithms a provider's id tokens may be signed with: those its
/// document lists that this server verifies, RS256 when it lists none (as
/// OpenID Connect Discovery says).
fn allowed_algs(metadata: &Metadata) -> Vec<Alg> {
    let listed: Vec<Alg> = metadata
        .id_token_signing_alg_values_supported
        .iter()
        .filter_map(|name| Alg::parse(name))
        .collect();
    if metadata.id_token_signing_alg_values_supported.is_empty() {
        vec![Alg::Rs256]
    } else {
        listed
    }
}

/// How long keys are kept: `Cache-Control`'s `max-age`, within bounds.
fn keys_ttl(headers: &axum::http::HeaderMap) -> Duration {
    let max_age = headers
        .get_all(axum::http::header::CACHE_CONTROL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|directive| directive.trim().strip_prefix("max-age="))
        .find_map(|seconds| seconds.trim_matches('"').parse::<u64>().ok());
    match max_age {
        Some(seconds) => Duration::from_secs(seconds).clamp(MIN_KEYS_TTL, MAX_KEYS_TTL),
        None => DEFAULT_KEYS_TTL,
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderMap;
    use axum::http::header::{CACHE_CONTROL, HeaderValue};

    use super::*;

    #[test]
    fn keys_are_kept_as_long_as_the_provider_says_within_bounds() {
        let ttl = |value: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(CACHE_CONTROL, HeaderValue::from_static(value));
            keys_ttl(&headers)
        };
        assert_eq!(
            ttl("public, max-age=21600, must-revalidate"),
            Duration::from_secs(21600)
        );
        assert_eq!(ttl("max-age=10"), MIN_KEYS_TTL);
        assert_eq!(ttl("max-age=9999999"), MAX_KEYS_TTL);
        assert_eq!(ttl("no-store"), DEFAULT_KEYS_TTL);
        assert_eq!(keys_ttl(&HeaderMap::new()), DEFAULT_KEYS_TTL);
    }

    fn document(issuer: &str) -> Metadata {
        Metadata {
            issuer: issuer.into(),
            authorization_endpoint: format!("{issuer}/authorize"),
            token_endpoint: format!("{issuer}/token"),
            jwks_uri: format!("{issuer}/jwks"),
            userinfo_endpoint: None,
            id_token_signing_alg_values_supported: Vec::new(),
            code_challenge_methods_supported: Vec::new(),
            token_endpoint_auth_methods_supported: Vec::new(),
        }
    }

    fn provider(providers: serde_json::Value) -> Provider {
        let config: SignInConfig =
            serde_json::from_value(serde_json::json!({ "providers": providers })).unwrap();
        config.providers().unwrap().remove(0)
    }

    #[test]
    fn a_document_names_the_issuer_and_https_endpoints() {
        let idp = provider(serde_json::json!({
            "idp": { "kind": "oidc", "issuer": "https://idp.example", "client_id": "c", "client_secret": "s" },
        }));
        check_metadata(&idp, &document("https://idp.example"), false).unwrap();
        assert!(matches!(
            check_metadata(&idp, &document("https://idp.example/"), false),
            Err(ExternalError::WrongIssuer)
        ));
        for change in [
            (|m: &mut Metadata| m.jwks_uri = "http://idp.example/jwks".into()) as fn(&mut Metadata),
            |m| m.token_endpoint = "http://idp.example/token".into(),
            |m| m.authorization_endpoint = "not a url".into(),
            |m| m.userinfo_endpoint = Some("ftp://idp.example/me".into()),
        ] {
            let mut metadata = document("https://idp.example");
            change(&mut metadata);
            assert!(matches!(
                check_metadata(&idp, &metadata, false),
                Err(ExternalError::Insecure)
            ));
        }
        // Plain http only where private networks are allowed.
        let mut plain = document("https://idp.example");
        plain.jwks_uri = "http://10.0.0.5/jwks".into();
        check_metadata(&idp, &plain, true).unwrap();
    }

    #[test]
    fn algorithms_are_the_documents_that_this_server_verifies() {
        let metadata = |algs: &[&str]| Metadata {
            id_token_signing_alg_values_supported: algs.iter().map(|a| (*a).into()).collect(),
            ..document("https://idp.example")
        };
        assert_eq!(allowed_algs(&metadata(&[])), [Alg::Rs256]);
        assert_eq!(
            allowed_algs(&metadata(&["RS256", "ES256", "HS256", "none"])),
            [Alg::Rs256, Alg::Es256]
        );
        assert!(allowed_algs(&metadata(&["HS256"])).is_empty());
    }
}
