//! Process configuration, layered as: compiled defaults, then `una.toml` (or
//! the file given on the command line), then environment variables.
//!
//! Environment variables use the `UNA_` prefix with `__` between sections,
//! for example `UNA_DATABASE__URL` or `UNA_HTTP__BIND`. `DATABASE_URL` is
//! honored too, since sqlx tooling expects it.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;

use anyhow::{Context, bail};
use axum::http::Uri;
use axum::http::uri::Authority;
use figment::Figment;
use figment::providers::{Env, Format, Serialized, Toml};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use una_core::id::IMPORT_NODES;
use una_db::DbConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    #[default]
    Development,
    Test,
    Production,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub environment: Environment,
    /// The node id this process stamps into the ids it makes, when it must
    /// be a particular one. Unset, the process takes a free one itself.
    pub node_id: Option<u16>,
    pub http: HttpConfig,
    pub database: DbConfig,
    pub telemetry: TelemetryConfig,
    pub worker: WorkerConfig,
    pub cache: CacheConfig,
    /// Server secret for signing and encrypting (CSRF tokens, 2FA secrets).
    /// At least 32 characters in production; rotating it signs everyone out
    /// of 2FA setup in progress and invalidates CSRF tokens.
    pub secret_key: String,
    /// Configuration owned by modules, keyed by section name (`[mail]`, ...).
    #[serde(flatten)]
    pub sections: BTreeMap<String, serde_json::Value>,
}

/// A server that misses a change notification lags by at most this long.
const MAX_SESSION_CACHE_SECS: u64 = 300;
const MAX_ITEM_CACHE_SECS: u64 = 3_600;
/// A job's lease is renewed at a third of its length, by tries a second long
/// at least.
const MIN_LEASE_SECS: u64 = 3;
/// Ids start this long after a process does and come back this long after
/// it was frozen or lost its node id, and queueing a job or an event waits
/// that long for them: more would hold requests and their connections.
pub const MAX_LOST_WRITE_MARGIN_MS: u64 = 10_000;

/// How long servers answer from memory. Every change to cached data
/// reaches every server through the database at once; these bound how long
/// a server that lost that connection could lag. 0 turns a cache off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheConfig {
    /// Signed-in sessions: who is asking and what they may do.
    pub sessions_seconds: u64,
    /// What every viewer sees the same way: feed cards, items' media and
    /// link previews, profiles.
    pub items_seconds: u64,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            sessions_seconds: 30,
            items_seconds: 60,
        }
    }
}

impl CacheConfig {
    pub fn sessions(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.sessions_seconds)
    }

    pub fn items(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.items_seconds)
    }
}

/// A module's section of the configuration file, as declared with
/// `Registrar::config`: its name, the values it has when the file says
/// nothing, and a check that a value fits it.
#[derive(Debug, Clone)]
pub struct SectionSpec {
    pub name: &'static str,
    pub module: &'static str,
    /// Every key the section has, with its default (`null` for one that's
    /// unset by default).
    pub defaults: serde_json::Value,
    /// Keys of the section that are tables of tables keyed by a name the
    /// site picks (`[sign_in.providers.google]`), declared with
    /// `Registrar::config_entries`.
    pub entries: Vec<EntriesSpec>,
    check: fn(&serde_json::Value) -> anyhow::Result<()>,
}

/// A key of a section whose value is a table of named entries of one type:
/// the keys an entry has, with their defaults (`null` for one that's unset
/// by default, or required).
#[derive(Debug, Clone)]
pub struct EntriesSpec {
    pub key: &'static str,
    pub defaults: serde_json::Value,
}

impl SectionSpec {
    pub(crate) fn of<T>(name: &'static str, module: &'static str) -> anyhow::Result<Self>
    where
        T: DeserializeOwned + Default + Serialize,
    {
        Ok(Self {
            name,
            module,
            defaults: serde_json::to_value(T::default())
                .with_context(|| format!("the defaults of [{name}]"))?,
            entries: Vec::new(),
            check: |value| {
                serde_json::from_value::<T>(value.clone())?;
                Ok(())
            },
        })
    }

    /// Whether `value` is a valid `[name]` table.
    pub fn check(&self, value: &serde_json::Value) -> anyhow::Result<()> {
        (self.check)(value).with_context(|| format!("invalid [{}] configuration", self.name))
    }
}

const DEV_SECRET: &str = "una-development-secret-do-not-use-in-production";

impl Default for Config {
    fn default() -> Self {
        Self {
            environment: Environment::default(),
            node_id: None,
            http: HttpConfig::default(),
            database: DbConfig::default(),
            telemetry: TelemetryConfig::default(),
            worker: WorkerConfig::default(),
            cache: CacheConfig::default(),
            secret_key: DEV_SECRET.into(),
            sections: BTreeMap::new(),
        }
    }
}

impl Config {
    /// A module's configuration section, or its defaults when absent. The
    /// module declares it with `Registrar::config`, which is how
    /// `una.example.toml` is held to list its keys.
    pub fn section<T: DeserializeOwned + Default>(&self, name: &str) -> anyhow::Result<T> {
        match self.sections.get(name) {
            Some(value) => serde_json::from_value(value.clone())
                .with_context(|| format!("invalid [{name}] configuration")),
            None => Ok(T::default()),
        }
    }

    pub fn load(path: Option<&Path>) -> anyhow::Result<Self> {
        let mut figment = Figment::from(Serialized::defaults(Self::default()));
        figment = match path {
            Some(path) if !path.exists() => bail!("config file {} not found", path.display()),
            Some(path) => figment.merge(Toml::file(path)),
            None => figment.merge(Toml::file("una.toml")),
        };
        let config: Self = figment
            .merge(
                Env::raw()
                    .only(&["DATABASE_URL"])
                    .map(|_| "database.url".into()),
            )
            .merge(Env::prefixed("UNA_").split("__"))
            .extract()
            .context("invalid configuration")?;
        let mut config = config;
        // Platforms and dev tools that assign a port pass it as `PORT`.
        if std::env::var_os("UNA_HTTP__BIND").is_none()
            && let Some(port) = std::env::var("PORT")
                .ok()
                .and_then(|p| p.parse::<u16>().ok())
        {
            config.http.bind.set_port(port);
        }
        config.validate()?;
        Ok(config)
    }

    /// Reads the raw keys written in the configuration file (without merging
    /// defaults or environment variables), or `None` when no file is present.
    pub fn load_raw(
        path: Option<&Path>,
    ) -> anyhow::Result<Option<(std::path::PathBuf, serde_json::Value)>> {
        let file = match path {
            Some(path) if !path.exists() => bail!("config file {} not found", path.display()),
            Some(path) => path.to_path_buf(),
            None => {
                let default = std::path::PathBuf::from("una.toml");
                if !default.exists() {
                    return Ok(None);
                }
                default
            }
        };
        let raw: serde_json::Value = Figment::from(Toml::file(&file))
            .extract()
            .with_context(|| format!("reading {}", file.display()))?;
        Ok(Some((file, raw)))
    }

    /// Defaults suitable for tests.
    pub fn for_tests() -> Self {
        Self {
            environment: Environment::Test,
            // Tests don't run the change listener, so each request reads
            // from the database; the caches have their own tests.
            cache: CacheConfig {
                sessions_seconds: 0,
                items_seconds: 0,
            },
            // The test database loses no write, and a second per kernel
            // adds up.
            database: DbConfig {
                lost_write_margin_ms: 0,
                ..DbConfig::default()
            },
            ..Self::default()
        }
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if let Some(node_id) = self.node_id.filter(|id| *id >= IMPORT_NODES) {
            bail!(
                "node_id must be below {IMPORT_NODES} (higher ids are reserved for imports), got {node_id}"
            );
        }
        if self.database.lost_write_margin_ms > MAX_LOST_WRITE_MARGIN_MS {
            bail!("database.lost_write_margin_ms must be at most {MAX_LOST_WRITE_MARGIN_MS}");
        }
        self.telemetry.validate()?;
        if self.cache.sessions_seconds > MAX_SESSION_CACHE_SECS {
            bail!("cache.sessions_seconds must be at most {MAX_SESSION_CACHE_SECS}");
        }
        if self.cache.items_seconds > MAX_ITEM_CACHE_SECS {
            bail!("cache.items_seconds must be at most {MAX_ITEM_CACHE_SECS}");
        }
        // A client sends a write again with its key for up to a week; a key
        // forgotten sooner would have it done twice.
        if self.http.idempotency_key_days < crate::idempotency::MIN_KEY_DAYS {
            bail!(
                "http.idempotency_key_days must be at least {}: clients send a write again with its key for up to a week",
                crate::idempotency::MIN_KEY_DAYS
            );
        }
        if self.http.idempotency_key_days > crate::idempotency::MAX_KEY_DAYS {
            bail!(
                "http.idempotency_key_days must be at most {}",
                crate::idempotency::MAX_KEY_DAYS
            );
        }
        self.http.validate_redirect_hosts()?;
        if self.worker.concurrency == 0 {
            bail!("worker.concurrency must be at least 1");
        }
        if self.worker.heavy_concurrency == 0 {
            bail!("worker.heavy_concurrency must be at least 1");
        }
        if self.worker.lease_secs < MIN_LEASE_SECS {
            bail!(
                "worker.lease_secs must be at least {MIN_LEASE_SECS}: \
                 a shorter lease ends before a running job can renew it"
            );
        }
        if self.database.url.is_empty() {
            bail!("database.url is required");
        }
        // A pooler in transaction mode delivers no notifications and keeps
        // no session locks, so listeners, cron and migrations need a way
        // around it.
        if self.database.pgbouncer && self.database.direct_url().is_none() {
            bail!(
                "database.direct_url is required with database.pgbouncer = true: \
                 set it to the primary's own address, past the pooler"
            );
        }
        let weak_secret = self.secret_key.len() < 32 || self.secret_key == DEV_SECRET;
        if self.environment == Environment::Production && weak_secret {
            bail!("secret_key must be set to at least 32 random characters in production");
        }
        // The built-in key is public: it signs CSRF tokens and media URLs and seals 2FA
        // secrets, so a server other machines can reach must not run on it.
        if self.environment == Environment::Development
            && weak_secret
            && !self.http.bind.ip().is_loopback()
        {
            bail!(
                "secret_key must be set to at least 32 random characters to listen on {} \
                 (the built-in development key only serves 127.0.0.1 or [::1])",
                self.http.bind
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpConfig {
    pub bind: SocketAddr,
    /// Listener for `/metrics`. Keep it off the public network.
    pub admin_bind: Option<SocketAddr>,
    /// Externally visible base URL, used to build absolute links.
    pub public_url: String,
    /// Other host names that reach this server, such as `www.example.com`:
    /// a request to one is redirected to `app_url`.
    pub redirect_hosts: Vec<String>,
    /// Origins allowed to call the API from a browser with credentials.
    pub cors_origins: Vec<String>,
    pub request_timeout_ms: u64,
    /// The most requests answered at once; one more is refused with `503
    /// overloaded` rather than queued behind them. 0 means no limit.
    pub max_in_flight: usize,
    /// The most of them one client address may hold, so that no single
    /// client fills the process: one more from it is refused with `429
    /// rate_limited`. 0 means no limit.
    pub max_in_flight_per_client: usize,
    /// The most connections held at once, whatever they are doing; one more
    /// is closed unanswered. An open WebSocket isn't one of them. 0 means no
    /// limit.
    pub max_connections: usize,
    /// How long a new connection has to send its first request's headers.
    /// 0 means no limit.
    pub header_timeout_ms: u64,
    /// How long a connection is kept after an answer for the next request's
    /// headers. 0 means no limit.
    pub idle_timeout_ms: u64,
    pub body_limit_bytes: usize,
    /// Days an `Idempotency-Key`'s record and answer are kept, per account:
    /// a write sent again with its key within them is answered as the first
    /// time, from any session of the account. At least 7: clients send a
    /// write again by themselves for up to a week.
    pub idempotency_key_days: u32,
    /// Serve the interactive API reference at `/docs`. Defaults to on outside production.
    pub docs: Option<bool>,
    /// Base URL of the web app, for links in emails. Defaults to `public_url`.
    pub app_url: Option<String>,
    /// Reverse proxies in front of this server that append to
    /// `X-Forwarded-For`. 0 means the header is ignored.
    pub trusted_proxy_hops: usize,
    /// Mark cookies `Secure`. Defaults to on when `public_url` is https.
    pub secure_cookies: Option<bool>,
}

impl HttpConfig {
    pub fn docs_enabled(&self, environment: Environment) -> bool {
        self.docs.unwrap_or(environment != Environment::Production)
    }

    pub fn app_url(&self) -> &str {
        self.app_url
            .as_deref()
            .unwrap_or(&self.public_url)
            .trim_end_matches('/')
    }

    /// Whether a browser `Origin` may make unsafe or WebSocket requests:
    /// the server itself, the web app or a CORS origin.
    pub fn is_trusted_origin(&self, origin: &str) -> bool {
        let origin = origin.to_ascii_lowercase();
        [self.public_url.as_str(), self.app_url()]
            .into_iter()
            .chain(self.cors_origins.iter().map(String::as_str))
            .filter_map(origin_of)
            .any(|trusted| trusted == origin)
    }

    /// The site's own names can't be among `redirect_hosts`: a request to
    /// one would be redirected to itself for ever, or never reach the API.
    fn validate_redirect_hosts(&self) -> anyhow::Result<()> {
        for host in &self.redirect_hosts {
            let bare = host
                .parse::<Authority>()
                .is_ok_and(|a| a.host() == host && !host.ends_with('.'));
            if !bare {
                bail!(
                    "http.redirect_hosts takes bare host names such as www.example.com, got {host:?}"
                );
            }
            let own = [self.public_url.as_str(), self.app_url()]
                .into_iter()
                .filter_map(|url| url.parse::<Uri>().ok())
                .any(|url| url.host().is_some_and(|own| own.eq_ignore_ascii_case(host)));
            if own {
                bail!(
                    "http.redirect_hosts can't hold {host}, the host of http.public_url or http.app_url"
                );
            }
        }
        Ok(())
    }

    pub fn secure_cookies(&self) -> bool {
        self.secure_cookies
            .unwrap_or_else(|| self.public_url.starts_with("https://"))
    }
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 8080)),
            admin_bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 9464))),
            public_url: "http://localhost:8080".into(),
            redirect_hosts: Vec::new(),
            cors_origins: Vec::new(),
            request_timeout_ms: 30_000,
            max_in_flight: 512,
            max_in_flight_per_client: 64,
            max_connections: 8192,
            header_timeout_ms: 30_000,
            idle_timeout_ms: 130_000,
            body_limit_bytes: 2 * 1024 * 1024,
            idempotency_key_days: 7,
            docs: None,
            app_url: None,
            trusted_proxy_hops: 0,
            secure_cookies: None,
        }
    }
}

fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split('/').next()?;
    Some(format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        authority.to_ascii_lowercase()
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    Json,
    Pretty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TelemetryConfig {
    /// `tracing` filter directives; `RUST_LOG` overrides it when set.
    pub log_filter: String,
    /// Defaults to JSON in production and pretty output elsewhere.
    pub log_format: Option<LogFormat>,
    /// The OpenTelemetry collector traces go to, over OTLP/HTTP:
    /// `http://localhost:4318`, to which `/v1/traces` is added. Unset, no
    /// traces. `OTEL_EXPORTER_OTLP_ENDPOINT` overrides it when set.
    pub otlp_endpoint: Option<String>,
    /// The share of requests, and of jobs no request queued, that are
    /// traced, from 0 to 1. What a traced request causes is traced with it.
    /// `OTEL_TRACES_SAMPLER` overrides it when set.
    pub trace_sample_ratio: f64,
}

impl TelemetryConfig {
    /// Whether traces are to be exported: an endpoint is set here or by
    /// OpenTelemetry's own variables, and those don't turn them off.
    pub fn traces(&self) -> bool {
        use crate::telemetry::env;
        let exporter = env("OTEL_TRACES_EXPORTER");
        let off = env("OTEL_SDK_DISABLED").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || exporter.as_deref() == Some("none");
        !off && (self.otlp_endpoint.is_some()
            || exporter.as_deref() == Some("otlp")
            || env("OTEL_EXPORTER_OTLP_ENDPOINT").is_some()
            || env("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT").is_some())
    }

    fn validate(&self) -> anyhow::Result<()> {
        if !(0.0..=1.0).contains(&self.trace_sample_ratio) {
            bail!(
                "telemetry.trace_sample_ratio must be from 0 to 1, got {}",
                self.trace_sample_ratio
            );
        }
        if let Some(endpoint) = &self.otlp_endpoint {
            // The URL isn't repeated: it may hold a key.
            let url = reqwest::Url::parse(endpoint).context("telemetry.otlp_endpoint")?;
            if !matches!(url.scheme(), "http" | "https") {
                bail!("telemetry.otlp_endpoint must be http or https");
            }
            if url.query().is_some() || url.fragment().is_some() {
                bail!("telemetry.otlp_endpoint can't have a query: /v1/traces is added to it");
            }
        }
        Ok(())
    }
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            log_filter: "info,una=debug,sqlx=warn".into(),
            log_format: None,
            otlp_endpoint: None,
            trace_sample_ratio: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerConfig {
    /// Jobs run concurrently by one worker process.
    pub concurrency: usize,
    /// How many of those may be heavy jobs (video and image processing).
    pub heavy_concurrency: usize,
    /// Fallback polling interval; new work normally wakes the worker at once.
    pub poll_interval_ms: u64,
    /// How long a claimed job is reserved before another worker may retry it.
    /// Running jobs renew their lease, so this bounds recovery after a crash,
    /// and a run that can't renew it for this long is stopped.
    pub lease_secs: u64,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            concurrency: 16,
            heavy_concurrency: 2,
            poll_interval_ms: 1_000,
            lease_secs: 300,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_key_serves_this_machine_only() {
        let mut config = Config::default();
        config.validate().expect("loopback with the built-in key");

        config.http.bind = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 8080));
        assert!(config.validate().is_err());

        config.secret_key = "0123456789abcdef0123456789abcdef".into();
        config
            .validate()
            .expect("a public address with its own key");

        // Tests bind where they like.
        let mut tests = Config::for_tests();
        tests.http.bind = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        tests.validate().expect("test environment");
    }

    /// Clients send a write again with its key for up to a week, so keys are
    /// kept that long at least.
    #[test]
    fn idempotency_keys_are_kept_a_week_at_least() {
        assert_eq!(Config::default().http.idempotency_key_days, 7);
        let mut config = Config::default();
        config.http.idempotency_key_days = 30;
        config.validate().expect("longer is fine");
        config.http.idempotency_key_days = 6;
        assert!(config.validate().is_err());
        config.http.idempotency_key_days = 366;
        assert!(config.validate().is_err(), "a year at most");
    }

    #[test]
    fn redirect_hosts_are_bare_names_other_than_the_sites_own() {
        let with = |host: &str| {
            let mut config = Config::default();
            config.http.public_url = "https://api.example.com".into();
            config.http.app_url = Some("https://example.com".into());
            config.http.redirect_hosts = vec![host.into()];
            config.validate()
        };
        with("www.example.com").expect("another name of the site");
        for refused in [
            "",
            "https://www.example.com",
            "www.example.com:8080",
            "www.example.com/",
            "someone@www.example.com",
            "www.example.com.",
            "example.com",
            "API.example.com",
        ] {
            assert!(with(refused).is_err(), "{refused:?}");
        }
    }

    /// A lease is renewed at a third of its length, and tries that fail are
    /// a second apart: a shorter one couldn't be held.
    #[test]
    fn a_job_lease_is_three_seconds_at_least() {
        let mut config = Config::default();
        config.worker.lease_secs = 3;
        config.validate().expect("the shortest there is");
        config.worker.lease_secs = 2;
        assert!(config.validate().is_err());
    }

    /// A file written for 0.5 sets `node_id`; it still means that id.
    #[test]
    fn node_id_is_optional_and_bounded() {
        assert_eq!(Config::default().node_id, None);
        let pinned: Config = Figment::from(Serialized::defaults(Config::default()))
            .merge(Toml::string("node_id = 3"))
            .extract()
            .expect("a configured node id");
        assert_eq!(pinned.node_id, Some(3));
        pinned.validate().expect("an id servers may use");

        let mut config = Config {
            node_id: Some(IMPORT_NODES),
            ..Config::default()
        };
        assert!(config.validate().is_err(), "ids kept for imports");
        config.node_id = None;
        config.database.lost_write_margin_ms = MAX_LOST_WRITE_MARGIN_MS + 1;
        assert!(config.validate().is_err());
    }

    #[derive(Debug, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Knobs {
        size: u32,
        label: Option<String>,
    }

    struct Declares(&'static str);

    impl crate::Module for Declares {
        fn manifest(&self) -> crate::Manifest {
            crate::Manifest {
                name: self.0,
                version: "0",
                core: true,
                depends_on: &[],
            }
        }

        fn register(&self, r: &mut crate::Registrar<'_>) {
            r.config::<Knobs>("knobs");
        }
    }

    #[test]
    fn a_declared_section_lists_its_keys_and_checks_values() {
        let registry =
            crate::Registry::build(&[std::sync::Arc::new(Declares("one"))]).expect("a registry");
        let [section] = registry.config_sections() else {
            panic!("one section");
        };
        assert_eq!((section.name, section.module), ("knobs", "one"));
        // An unset key is listed too, or the example could leave it out.
        assert_eq!(
            section.defaults,
            serde_json::json!({ "size": 0, "label": null })
        );
        section
            .check(&serde_json::json!({ "size": 3 }))
            .expect("a table that fits");
        let error = section
            .check(&serde_json::json!({ "size": "large" }))
            .expect_err("a string where a number goes");
        assert!(format!("{error:#}").contains("invalid [knobs] configuration"));
    }

    #[test]
    fn a_section_has_one_owner() {
        let error = crate::Registry::build(&[
            std::sync::Arc::new(Declares("one")),
            std::sync::Arc::new(Declares("two")),
        ])
        .err()
        .expect("two modules declaring one section");
        assert!(
            error
                .to_string()
                .contains("configuration section `knobs` is declared twice"),
            "{error}"
        );
    }

    #[test]
    fn a_pooler_needs_a_direct_url() {
        let mut config = Config::default();
        config.database.pgbouncer = true;
        let error = config.validate().expect_err("no way around the pooler");
        assert!(error.to_string().contains("database.direct_url"));

        config.database.direct_url = Some(String::new());
        assert!(config.validate().is_err(), "an empty URL is none");

        config.database.direct_url = Some("postgres://una:una@db:5432/una".into());
        config.validate().expect("a pooler with a direct URL");

        config.database.pgbouncer = false;
        config.validate().expect("a direct URL without a pooler");
    }
}
