//! Compile-time modules and what they contribute to the server.
//!
//! A module is a Rust crate implementing [`Module`]. Its code is always
//! compiled in; a site enables or disables it at runtime through the
//! `modules` table. Nothing is loaded from class names or file paths stored
//! in the database.

use std::any::TypeId;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use anyhow::Context;
use arc_swap::ArcSwap;
use serde_json::Value;
use sqlx::migrate::Migrator;
use una_db::Db;
use utoipa::openapi::{PathItem, RefOr, Schema};
use utoipa_axum::router::OpenApiRouter;

use crate::builtin::KernelModule;
use crate::config::SectionSpec;
use crate::cron::CronSpec;
use crate::events::{AnyEvent, AnySubscriber, DomainEvent, Envelope, Subscriber, subscriber_entry};
use crate::extension::{self, ChangeHook, ExtensionInit, Requirement};
use crate::jobs::{Job, JobEntry};
use crate::layout::{BlockSpec, FormExtension, FormSpec};
use crate::listener;
use crate::notification::NotificationSpec;
use crate::payload::PayloadSpec;
use crate::permission::PermissionSpec;
use crate::settings::{SettingsEntry, SettingsGroup};
use crate::state::AppState;
use crate::telemetry::MetricSpec;
use crate::workflow::{Workflow, WorkflowEntry};
use futures::future::BoxFuture;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy)]
pub struct Manifest {
    /// Unique, stable name, for example `posts`.
    pub name: &'static str,
    pub version: &'static str,
    /// Core modules can't be disabled.
    pub core: bool,
    pub depends_on: &'static [&'static str],
}

pub trait Module: Send + Sync + 'static {
    fn manifest(&self) -> Manifest;

    /// Declares the module's routes, jobs, event subscribers, cron entries,
    /// settings and translations.
    fn register(&self, r: &mut Registrar<'_>);

    /// The module's own migrations, for a module outside this repository:
    /// `static MIGRATOR: Migrator = sqlx::migrate!();` and `Some(&MIGRATOR)`.
    /// The crate needs a `build.rs` printing `cargo:rerun-if-changed=migrations`:
    /// on stable Rust the macro watches only the files that exist when it
    /// expands, so a new one is left out until a source file changes.
    /// They are applied with the platform's, in one version order. A
    /// version another source has, or one in hour `00` (the platform's), is
    /// an error at startup. Modules in this repository keep theirs in its
    /// `migrations/` directory.
    fn migrations(&self) -> Option<&'static Migrator> {
        None
    }
}

/// The platform's migrations composed with those of `modules` that bring
/// their own: what `una migrate` applies and what a server checks for
/// pending ones. Fails when two sources share a version, and when a
/// module's version falls in hour `00`, which is the platform's.
pub fn migrator(modules: &[Arc<dyn Module>]) -> anyhow::Result<Migrator> {
    let own: Vec<(&'static str, &'static Migrator)> = modules
        .iter()
        .filter_map(|module| Some((module.manifest().name, module.migrations()?)))
        .collect();
    // The platform numbers its files by day, hour `00` and a running
    // number. A module's file in that hour could be taken by a later
    // platform file, and once both are applied somewhere neither can be
    // renamed, so the version is refused before it is ever applied.
    let in_platform_hour: Vec<String> = own
        .iter()
        .flat_map(|(name, migrator)| {
            migrator
                .iter()
                .filter(|m| m.version / 10_000 % 100 == 0)
                .map(move |m| format!("`{name}`'s migration {}", m.version))
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !in_platform_hour.is_empty() {
        anyhow::bail!(
            "{} is in hour 00, which the platform's migrations use; a module versions \
             its files with the UTC time they were written (`date -u +%Y%m%d%H%M%S`), \
             outside hour 00",
            in_platform_hour.join(", ")
        );
    }
    una_db::compose(
        std::iter::once((una_db::PLATFORM, &una_db::MIGRATOR)).chain(own.iter().copied()),
    )
}

pub(crate) type BackgroundTask =
    Arc<dyn Fn(AppState, CancellationToken) -> BoxFuture<'static, ()> + Send + Sync>;

pub(crate) type GaugeSampler =
    Arc<dyn Fn(AppState) -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync>;

/// What a module registers, collected before the server connects to anything.
pub struct Registry {
    pub(crate) manifests: Vec<Manifest>,
    pub(crate) routes: Vec<(&'static str, OpenApiRouter<AppState>)>,
    pub(crate) jobs: HashMap<String, JobEntry>,
    pub(crate) workflows: HashMap<String, WorkflowEntry>,
    pub(crate) subscribers: HashMap<&'static str, Vec<Subscriber>>,
    pub(crate) any_subscribers: Vec<AnySubscriber>,
    pub(crate) cron: Vec<CronSpec>,
    pub(crate) settings: Vec<SettingsEntry>,
    /// `(module, locale, json)`.
    pub(crate) translations: Vec<(&'static str, &'static str, &'static str)>,
    /// `(module, prefix)`: keys modules word through their own APIs.
    pub(crate) label_prefixes: Vec<(&'static str, &'static str)>,
    pub(crate) permissions: Vec<PermissionSpec>,
    pub(crate) extensions: Vec<ExtensionInit>,
    requirements: Vec<Requirement>,
    pub(crate) change_hooks: HashMap<&'static str, Vec<ChangeHook>>,
    pub(crate) background: Vec<(&'static str, BackgroundTask)>,
    pub(crate) gauges: Vec<(&'static str, GaugeSampler)>,
    pub(crate) blocks: Vec<BlockSpec>,
    pub(crate) forms: Vec<FormSpec>,
    pub(crate) notifications: Vec<NotificationSpec>,
    pub(crate) sync_types: Vec<PayloadSpec>,
    pub(crate) problem_codes: Vec<&'static str>,
    pub(crate) profile_types: crate::ProfileTypes,
    pub(crate) config_sections: Vec<SectionSpec>,
    pub(crate) metrics: Vec<MetricSpec>,
    /// Each schema name the routes' document has, with the module whose
    /// routes brought it first.
    schemas: HashMap<String, (&'static str, RefOr<Schema>)>,
    /// Each path the routes have, by its shape ([`path_shape`]).
    paths: HashMap<String, RoutedPath>,
    migrator: Migrator,
    errors: Vec<String>,
}

impl Registry {
    /// Collects the kernel's own module followed by `modules`, checking
    /// names, dependencies, the extensions modules require
    /// ([`Registrar::requires`]) and that no two routes answer one request.
    pub fn build(modules: &[Arc<dyn Module>]) -> anyhow::Result<Self> {
        let all: Vec<Arc<dyn Module>> = std::iter::once(Arc::new(KernelModule) as Arc<dyn Module>)
            .chain(modules.iter().cloned())
            .collect();
        let (migrator, migrations_error) = match migrator(&all) {
            Ok(migrator) => (migrator, None),
            Err(e) => (
                Migrator::with_migrations(Vec::new()),
                Some(format!("{e:#}")),
            ),
        };
        let mut registry = Self {
            manifests: Vec::new(),
            routes: Vec::new(),
            jobs: HashMap::new(),
            workflows: HashMap::new(),
            subscribers: HashMap::new(),
            any_subscribers: Vec::new(),
            cron: Vec::new(),
            settings: Vec::new(),
            translations: Vec::new(),
            label_prefixes: Vec::new(),
            permissions: Vec::new(),
            extensions: Vec::new(),
            requirements: Vec::new(),
            change_hooks: HashMap::new(),
            background: Vec::new(),
            gauges: Vec::new(),
            blocks: Vec::new(),
            forms: Vec::new(),
            notifications: Vec::new(),
            sync_types: Vec::new(),
            problem_codes: Vec::new(),
            profile_types: crate::ProfileTypes::default(),
            config_sections: Vec::new(),
            metrics: Vec::new(),
            schemas: HashMap::new(),
            paths: HashMap::new(),
            migrator,
            errors: migrations_error.into_iter().collect(),
        };

        let mut names = HashSet::new();
        for module in &all {
            let name = module.manifest().name;
            if !names.insert(name) {
                registry
                    .errors
                    .push(format!("module `{name}` is registered twice"));
            }
        }
        // Extensions initialize in registration order, so a module must come
        // after the modules it depends on.
        let mut registered = HashSet::new();
        for module in &all {
            let manifest = module.manifest();
            for dep in manifest.depends_on {
                if !names.contains(dep) {
                    registry.errors.push(format!(
                        "module `{}` depends on missing module `{dep}`",
                        manifest.name
                    ));
                } else if !registered.contains(dep) {
                    registry.errors.push(format!(
                        "module `{}` must be listed after its dependency `{dep}`",
                        manifest.name
                    ));
                }
            }
            registered.insert(manifest.name);
            registry.manifests.push(manifest);
            module.register(&mut Registrar {
                module: manifest.name,
                registry: &mut registry,
            });
        }

        registry.check_notification_strings();
        registry.errors.extend(extension::unmet(
            &registry.requirements,
            &registry.extensions,
            &registry.manifests,
        ));
        if registry.errors.is_empty() {
            Ok(registry)
        } else {
            anyhow::bail!("invalid module registry: {}", registry.errors.join("; "))
        }
    }

    pub fn manifests(&self) -> &[Manifest] {
        &self.manifests
    }

    /// The platform's migrations and every module's own, as [`migrator`]
    /// composes them.
    pub fn migrator(&self) -> &Migrator {
        &self.migrator
    }

    /// Every module's routes merged without runtime gates. Used to export the
    /// OpenAPI document without a database.
    /// Every block type, for describing them in the API document.
    pub fn blocks(&self) -> &[BlockSpec] {
        &self.blocks
    }

    /// Every notification kind with the `data` it carries.
    pub fn notifications(&self) -> &[NotificationSpec] {
        &self.notifications
    }

    /// Every declared permission, Studio ones too.
    pub fn permissions(&self) -> &[PermissionSpec] {
        &self.permissions
    }

    /// Every type of entity the change stream carries.
    pub fn sync_types(&self) -> &[PayloadSpec] {
        &self.sync_types
    }

    /// The keys of the settings groups modules declared.
    pub fn settings_keys(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.settings.iter().map(|entry| entry.key)
    }

    /// The built-in catalogs, as `(locale, json)`.
    pub fn catalogs(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        self.translations
            .iter()
            .map(|(_, locale, json)| (*locale, *json))
    }

    /// The problem codes modules declared, in the order they declared them.
    pub fn problem_codes(&self) -> &[&'static str] {
        &self.problem_codes
    }

    /// Every type of profile modules declared.
    pub fn profile_types(&self) -> &crate::ProfileTypes {
        &self.profile_types
    }

    /// Every section of the configuration file a module reads.
    pub fn config_sections(&self) -> &[SectionSpec] {
        &self.config_sections
    }

    /// The metrics modules declared with [`Registrar::metric`], besides the
    /// platform's `telemetry::METRICS`.
    pub fn metrics(&self) -> &[MetricSpec] {
        &self.metrics
    }

    pub fn into_routes(self) -> OpenApiRouter<AppState> {
        self.routes
            .into_iter()
            .fold(OpenApiRouter::new(), |all, (_, routes)| all.merge(routes))
    }

    /// Every declared kind's English strings are in some module's catalog.
    fn check_notification_strings(&mut self) {
        let mut english = HashSet::new();
        for (_, locale, json) in &self.translations {
            if *locale != "en" {
                continue;
            }
            if let Ok(serde_json::Value::Object(map)) = serde_json::from_str(json) {
                english.extend(map.into_iter().map(|(key, _)| key));
            }
        }
        for spec in &self.notifications {
            let missing: Vec<String> = spec
                .required_strings()
                .into_iter()
                .filter(|key| !english.contains(key))
                .collect();
            if !missing.is_empty() {
                self.errors.push(format!(
                    "notification kind `{}` lacks its English strings: {}",
                    spec.kind,
                    missing.join(", ")
                ));
            }
        }
    }

    /// Refuses a path another module already has, when a request could go to
    /// either: the same method, or the same shape with its parameters named
    /// differently, which the router can't hold. `/posts/categories` beside
    /// `/posts/{id}` is neither: the router prefers the literal segment.
    fn add_path(&mut self, module: &'static str, path: &str, item: &PathItem) {
        let methods = methods(item);
        match self.paths.entry(path_shape(path)) {
            Entry::Vacant(entry) => {
                entry.insert(RoutedPath {
                    path: path.to_owned(),
                    methods: methods.into_iter().map(|m| (m, module)).collect(),
                });
            }
            Entry::Occupied(mut entry) => {
                let known = entry.get_mut();
                if known.path != path {
                    let owners: BTreeSet<&str> = known.methods.values().copied().collect();
                    self.errors.push(format!(
                        "route {path} of module `{module}` is {} of module `{}` with its \
                         parameters named differently; name them alike",
                        known.path,
                        owners.into_iter().collect::<Vec<_>>().join("`, `"),
                    ));
                    return;
                }
                for method in methods {
                    if let Some(owner) = known.methods.insert(method, module) {
                        self.errors.push(format!(
                            "route {method} {path} of module `{module}` is already module \
                             `{owner}`'s"
                        ));
                    }
                }
            }
        }
    }

    fn add_job(&mut self, module: &str, kind: String, entry: JobEntry) {
        if self.jobs.insert(kind.clone(), entry).is_some() {
            self.errors.push(format!(
                "module `{module}` registers job kind `{kind}` twice"
            ));
        }
    }

    fn add_workflow(&mut self, module: &str, kind: String, entry: WorkflowEntry) {
        if self.workflows.insert(kind.clone(), entry).is_some() {
            self.errors.push(format!(
                "module `{module}` registers workflow kind `{kind}` twice"
            ));
        }
    }
}

/// A path of the API and which module answers each of its methods.
struct RoutedPath {
    path: String,
    methods: BTreeMap<&'static str, &'static str>,
}

/// `path` with its parameters' names left out: `/posts/{id}` and
/// `/posts/{slug}` are one shape, which the router holds once.
fn path_shape(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            let name = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}'));
            match name {
                Some(name) if name.starts_with('*') => "{*}",
                Some(_) => "{}",
                None => segment,
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The methods a path of the API document answers.
fn methods(item: &PathItem) -> Vec<&'static str> {
    [
        ("GET", &item.get),
        ("PUT", &item.put),
        ("POST", &item.post),
        ("DELETE", &item.delete),
        ("OPTIONS", &item.options),
        ("HEAD", &item.head),
        ("PATCH", &item.patch),
        ("TRACE", &item.trace),
    ]
    .into_iter()
    .filter_map(|(method, operation)| operation.is_some().then_some(method))
    .collect()
}

/// A module's view of the [`Registry`] while it registers.
pub struct Registrar<'a> {
    module: &'static str,
    registry: &'a mut Registry,
}

impl Registrar<'_> {
    pub fn module(&self) -> &'static str {
        self.module
    }

    /// Adds HTTP routes, mounted under `/api/v1`. Every route must be
    /// declared with `#[utoipa::path]` so it appears in the API document.
    /// A method and path another module has is an error at startup.
    ///
    /// A route's `x-una-deprecation` must be a [`Deprecation`]: the headers
    /// and the document are made from it, so a malformed one would
    /// silently announce nothing. Its `x-una-secret`, when it has one, must
    /// be `true` ([`SECRET_EXTENSION`]).
    ///
    /// [`SECRET_EXTENSION`]: crate::http::SECRET_EXTENSION
    ///
    /// [`Deprecation`]: crate::http::Deprecation
    pub fn routes(&mut self, routes: OpenApiRouter<AppState>) {
        use crate::http::Deprecation;
        for (path, item) in &routes.get_openapi().paths.paths {
            self.registry.add_path(self.module, path, item);
            for operation in [&item.get, &item.put, &item.post, &item.delete, &item.patch]
                .into_iter()
                .flatten()
            {
                if let Some(Err(e)) = Deprecation::of(operation) {
                    self.registry.errors.push(format!(
                        "module `{}`: `{}` on {path} is not a deprecation: {e}",
                        self.module,
                        Deprecation::EXTENSION,
                    ));
                }
                // `true` or nothing: any other value would record a secret
                // while the document seemed to say it doesn't.
                if let Some(marker) = operation
                    .extensions
                    .as_ref()
                    .and_then(|e| e.get(crate::http::SECRET_EXTENSION))
                    && marker != &serde_json::Value::Bool(true)
                {
                    self.registry.errors.push(format!(
                        "module `{}`: `{}` on {path} must be `true`, not {marker}",
                        self.module,
                        crate::http::SECRET_EXTENSION,
                    ));
                }
            }
        }
        // The document keeps one schema per name, so a second type of the
        // same name would describe the first one's routes with its shape.
        // Modules that share a type (a `Page_…`, `Id`) bring equal schemas.
        if let Some(components) = &routes.get_openapi().components {
            for (name, schema) in &components.schemas {
                match self.registry.schemas.get(name) {
                    Some((owner, first)) if first != schema => {
                        self.registry.errors.push(format!(
                            "schema `{name}` of module `{}` is not the one module `{owner}` \
                             documents by that name; rename one with `#[schema(as = …)]`",
                            self.module
                        ));
                    }
                    Some(_) => {}
                    None => {
                        self.registry
                            .schemas
                            .insert(name.clone(), (self.module, schema.clone()));
                    }
                }
            }
        }
        self.registry.routes.push((self.module, routes));
    }

    pub fn job<J: Job>(&mut self) {
        if !self.owns(J::KIND) {
            self.registry.errors.push(format!(
                "job kind `{}` must start with `{}.`",
                J::KIND,
                self.module
            ));
            return;
        }
        self.registry
            .add_job(self.module, J::KIND.to_owned(), JobEntry::of::<J>());
    }

    pub fn workflow<W: Workflow>(&mut self) {
        if !self.owns(W::KIND) {
            self.registry.errors.push(format!(
                "workflow kind `{}` must start with `{}.`",
                W::KIND,
                self.module
            ));
            return;
        }
        self.registry
            .add_workflow(self.module, W::KIND.to_owned(), WorkflowEntry::of::<W>());
    }

    /// Whether `name` is in this module's namespace: the module's name, or
    /// `<module>.<what>`.
    fn owns(&self, name: &str) -> bool {
        name == self.module
            || name
                .split_once('.')
                .is_some_and(|(module, rest)| module == self.module && !rest.is_empty())
    }

    /// Subscribes `handler` to events of type `E`. Each delivery runs as its
    /// own job, so a failing subscriber retries without affecting others.
    /// Delivery is at least once; use `Envelope::id` to deduplicate.
    pub fn on<E, F, Fut>(&mut self, handler: &'static str, f: F)
    where
        E: DomainEvent,
        F: Fn(AppState, Envelope<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let kind = format!("event:{}:{}.{handler}", E::TYPE, self.module);
        let entry = subscriber_entry(f);
        let subscriber = Subscriber {
            kind: kind.clone(),
            max_attempts: entry.max_attempts,
        };
        self.registry.add_job(self.module, kind, entry);
        self.registry
            .subscribers
            .entry(E::TYPE)
            .or_default()
            .push(subscriber);
    }

    /// Subscribes `handler` to every event `wants` accepts, for subscribers
    /// that choose their events at runtime (an agent set off by an event).
    /// `wants` runs for each event as it's dispatched, so keep it to a
    /// lookup in memory. Delivery is as for [`Registrar::on`].
    pub fn on_any<W, F, Fut>(&mut self, handler: &'static str, wants: W, f: F)
    where
        W: Fn(&AppState, &str) -> bool + Send + Sync + 'static,
        F: Fn(AppState, AnyEvent) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let kind = format!("event:*:{}.{handler}", self.module);
        let f = Arc::new(f);
        let entry = JobEntry {
            max_attempts: crate::events::SUBSCRIBER_MAX_ATTEMPTS,
            heavy: false,
            handler: Arc::new(move |state, payload| {
                let f = f.clone();
                Box::pin(async move {
                    let event: AnyEvent =
                        serde_json::from_value(payload).context("decoding event")?;
                    f(state, event).await
                })
            }),
        };
        self.registry.any_subscribers.push(AnySubscriber {
            subscriber: Subscriber {
                kind: kind.clone(),
                max_attempts: entry.max_attempts,
            },
            wants: Arc::new(wants),
        });
        self.registry.add_job(self.module, kind, entry);
    }

    /// Runs `job` on a schedule. `expression` has six fields, seconds first:
    /// `sec min hour day-of-month month day-of-week`, evaluated in UTC.
    pub fn cron<J: Job>(&mut self, name: &'static str, expression: &str, job: J) {
        if !self.owns(name) {
            self.registry.errors.push(format!(
                "cron entry `{name}` must start with `{}.`",
                self.module
            ));
            return;
        }
        if self.registry.cron.iter().any(|s| s.name == name) {
            self.registry
                .errors
                .push(format!("cron entry `{name}` is registered twice"));
            return;
        }
        match CronSpec::new(name, expression, &job) {
            Ok(spec) => self.registry.cron.push(spec),
            Err(e) => self
                .registry
                .errors
                .push(format!("cron entry `{name}`: {e:#}")),
        }
    }

    /// Declares a section of the configuration file this module reads with
    /// `Config::section`. Every key is a field of `T`, and each one has to
    /// be in `una.example.toml` (`bin/una/tests/example_config.rs`). A
    /// server reads the section into `T` when it starts.
    pub fn config<T>(&mut self, name: &'static str)
    where
        T: serde::de::DeserializeOwned + Default + serde::Serialize,
    {
        if self.registry.config_sections.iter().any(|s| s.name == name) {
            self.registry.errors.push(format!(
                "configuration section `{name}` is declared twice (again by module `{}`)",
                self.module
            ));
            return;
        }
        match SectionSpec::of::<T>(name, self.module) {
            Ok(spec) => self.registry.config_sections.push(spec),
            Err(e) => self.registry.errors.push(format!("{e:#}")),
        }
    }

    /// Says that `key` of this module's section `section` is a table of
    /// named entries of type `E` (`[sign_in.providers.<id>]`), so
    /// `una.example.toml` is held to name every key an entry has. Declare
    /// the section first.
    pub fn config_entries<E>(&mut self, section: &'static str, key: &'static str)
    where
        E: Default + serde::Serialize,
    {
        let Some(spec) = self
            .registry
            .config_sections
            .iter_mut()
            .find(|s| s.name == section && s.module == self.module)
        else {
            self.registry.errors.push(format!(
                "module `{}` declares entries of [{section}], which it hasn't declared",
                self.module
            ));
            return;
        };
        match serde_json::to_value(E::default()) {
            Ok(defaults) => spec
                .entries
                .push(crate::config::EntriesSpec { key, defaults }),
            Err(e) => self.registry.errors.push(format!(
                "the defaults of an entry of [{section}.{key}]: {e}"
            )),
        }
    }

    pub fn settings<S: SettingsGroup>(&mut self) {
        self.registry
            .settings
            .push(SettingsEntry::of::<S>(self.module));
    }

    /// Adds a flat JSON object of message keys to strings for `locale`.
    /// Keys should be prefixed with the module name, and never with
    /// `custom.`, which is for the keys a site makes up. A catalog in
    /// another language than English has only keys an English catalog
    /// has, with no argument the English message doesn't take; a server
    /// refuses to start otherwise, as it does for a message that can't
    /// be read or a plural without a form its language uses. A site knows
    /// every locale a catalog has and serves English; another language's
    /// catalog is offered, and served once an admin switches the language
    /// on or makes it `site.default_locale` (`i18n::languages`).
    pub fn translations(&mut self, locale: &'static str, json: &'static str) {
        self.registry.translations.push((self.module, locale, json));
    }

    /// Declares that this module words message keys under `prefix`
    /// through an API of its own, storing them as overrides no built-in
    /// catalog need define (`I18n::check_label`): the labels of custom
    /// profile fields under `form.fields.`, for example. The site's wording
    /// (`/admin/i18n`) lists such keys and leaves them to that API; a
    /// stored message under no declared prefix that is neither built in
    /// nor the site's own (`custom.`) is an orphan, which catalogs leave
    /// out and an admin deletes. `prefix` ends with a `.`.
    pub fn labels(&mut self, prefix: &'static str) {
        let well_formed = prefix.len() > 1
            && prefix.ends_with('.')
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
        if !well_formed || prefix.starts_with(crate::i18n::CUSTOM_PREFIX) {
            self.registry.errors.push(format!(
                "module `{}` declares the label prefix `{prefix}`: a prefix is letters, digits, `_`, `-` and `.`, ends with `.`, and isn't under `custom.`",
                self.module
            ));
            return;
        }
        self.registry.label_prefixes.push((self.module, prefix));
    }

    /// Declares a permission and the roles that hold it by default. Its key
    /// starts with the module's name, or with `studio.` for one of the
    /// Studio family ([`crate::permission::is_studio`]): a part of Studio,
    /// which Studio roles hold and member roles never do, so it names no
    /// default holders and no quota.
    pub fn permission(&mut self, spec: PermissionSpec) {
        let studio = crate::permission::is_studio(spec.key);
        if spec.key.split_once('.').map(|(module, _)| module) != Some(self.module) && !studio {
            self.registry.errors.push(format!(
                "permission `{}` must start with `{}.` or `studio.`",
                spec.key, self.module
            ));
            return;
        }
        if studio && (!spec.granted_to.is_empty() || spec.quota.is_some()) {
            self.registry.errors.push(format!(
                "Studio permission `{}` names default holders or a quota: only Studio roles hold it",
                spec.key
            ));
            return;
        }
        if spec.sensitive && (studio || !spec.granted_to.is_empty() || spec.quota.is_some()) {
            self.registry.errors.push(format!(
                "sensitive permission `{}` is of Studio or names default holders or a quota: a site grants it on purpose",
                spec.key
            ));
            return;
        }
        if self.registry.permissions.iter().any(|p| p.key == spec.key) {
            self.registry
                .errors
                .push(format!("permission `{}` is declared twice", spec.key));
            return;
        }
        self.registry.permissions.push(spec);
    }

    /// Provides a service other modules reach with the [`Ext`] extractor or
    /// `AppState::ext::<T>()`, having declared it with
    /// [`Registrar::requires`]. `init` runs once at startup, after the
    /// extensions of earlier modules.
    ///
    /// [`Ext`]: crate::http::Ext
    pub fn extension<T, F, Fut>(&mut self, init: F)
    where
        T: Send + Sync + 'static,
        F: FnOnce(AppState) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
    {
        let init = ExtensionInit::new(self.module, init);
        if self
            .registry
            .extensions
            .iter()
            .any(|e| e.type_id.is_some() && e.type_id == init.type_id)
        {
            self.registry
                .errors
                .push(format!("extension {} is registered twice", init.type_name));
            return;
        }
        self.registry.extensions.push(init);
    }

    /// Declares that this module reads another module's extension `T`, with
    /// the [`Ext`] extractor or `AppState::ext::<T>()`. A process whose
    /// modules don't register `T` refuses to start, naming both, instead of
    /// panicking on the request that reads it. So does one where `T` comes
    /// from a module that isn't core and isn't among this one's
    /// dependencies, or from a later one. One it can do without is read
    /// with `AppState::try_ext` and not declared.
    ///
    /// [`Ext`]: crate::http::Ext
    pub fn requires<T: Send + Sync + 'static>(&mut self) {
        self.registry.requirements.push(Requirement {
            module: self.module,
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        });
    }

    /// Runs `init` once at startup, in registration order among the
    /// extensions: for putting this module's pieces into the registries
    /// other modules provide (a card source, moderation hooks, a dashboard
    /// tile, a sync source).
    pub fn install<F, Fut>(&mut self, init: F)
    where
        F: FnOnce(AppState) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        self.registry
            .extensions
            .push(ExtensionInit::install(self.module, init));
    }

    /// Runs `hook` on every node when `una_kernel::notify(conn, topic)` is
    /// committed, and after a node reconnects to the database.
    pub fn on_change<F, Fut>(&mut self, topic: &'static str, hook: F)
    where
        F: Fn(AppState) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let hook: ChangeHook = Arc::new(move |state, _detail| Box::pin(hook(state)));
        self.registry
            .change_hooks
            .entry(topic)
            .or_default()
            .push(hook);
    }

    /// Like [`Registrar::on_change`], with what changed: the detail sent by
    /// `una_kernel::notify_detail` or a trigger's `ext:<topic>:<detail>`.
    /// The hook gets `None` when anything may have changed, after a node
    /// reconnects or when a change named no detail.
    pub fn on_change_detail<F, Fut>(&mut self, topic: &'static str, hook: F)
    where
        F: Fn(AppState, Option<String>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let hook: ChangeHook = Arc::new(move |state, detail| Box::pin(hook(state, detail)));
        self.registry
            .change_hooks
            .entry(topic)
            .or_default()
            .push(hook);
    }

    /// Offers a block type for pages. Its endpoint must be one of this
    /// module's GET routes.
    pub fn block(&mut self, mut spec: BlockSpec) {
        if self.registry.blocks.iter().any(|b| b.kind == spec.kind) {
            self.registry
                .errors
                .push(format!("block type `{}` is registered twice", spec.kind));
            return;
        }
        spec.module = self.module;
        self.registry.blocks.push(spec);
    }

    /// Declares a kind of notification: the `data` it carries, its group
    /// and the channels it may go out on. Kinds are in the module's
    /// namespace: `social.comment`. Its English strings (its label, and
    /// the wording of its email and push if it offers them; see
    /// [`NotificationSpec::required_strings`]) must be in the catalog,
    /// or the registry isn't built.
    pub fn notification(&mut self, mut spec: NotificationSpec) {
        if !self.owns(spec.kind) || spec.kind == self.module {
            self.registry.errors.push(format!(
                "notification kind `{}` must start with `{}.`",
                spec.kind, self.module
            ));
            return;
        }
        if self
            .registry
            .notifications
            .iter()
            .any(|n| n.kind == spec.kind)
        {
            self.registry.errors.push(format!(
                "notification kind `{}` is registered twice",
                spec.kind
            ));
            return;
        }
        spec.payload.module = self.module;
        self.registry.notifications.push(spec);
    }

    /// Declares a type of entity this module's `SyncSource` sends in the
    /// change stream, as its own endpoint answers it. Types are short and
    /// shared by clients (`activity`), so they aren't namespaced.
    pub fn sync_type(&mut self, mut spec: PayloadSpec) {
        if self.registry.sync_types.iter().any(|t| t.kind == spec.kind) {
            self.registry
                .errors
                .push(format!("sync type `{}` is registered twice", spec.kind));
            return;
        }
        spec.module = self.module;
        self.registry.sync_types.push(spec);
    }

    /// Declares a problem `code` this module's errors carry, so the API
    /// document's `ProblemCode` enum names it. The platform's own codes are
    /// listed in `una_api::PROBLEM_CODES`; this is for modules that can't
    /// edit that list. Codes are words clients share (`not_found`), so they
    /// aren't namespaced, and declaring one that's already known is allowed.
    /// A `TestApp` request answered with an undeclared code fails its test.
    pub fn problem_code(&mut self, code: &'static str) {
        let word = !code.is_empty()
            && code.starts_with(|c: char| c.is_ascii_lowercase())
            && code
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !word {
            self.registry.errors.push(format!(
                "problem code `{code}` of module `{}` must be lowercase letters, digits and `_`",
                self.module
            ));
            return;
        }
        if !self.registry.problem_codes.contains(&code) {
            self.registry.problem_codes.push(code);
        }
    }

    /// Declares a type of profile this module owns (its `kind`), with the
    /// first segment of its pages' paths and its page's sections: a
    /// person's page is `/people/{id}`, its followers
    /// `/people/{id}/followers`. Every address of a profile is made from
    /// these ([`crate::ProfileTypes`]); the old `/profiles/{id}` redirects
    /// to them. A kind or a segment declared twice, or a segment the server
    /// or the app keeps, isn't built.
    pub fn profile_type(&mut self, mut ty: crate::ProfileType) {
        ty.module = self.module;
        match self.registry.profile_types.check(&ty) {
            Ok(()) => self.registry.profile_types.push(ty),
            Err(e) => self.registry.errors.push(e),
        }
    }

    /// Describes one of this module's mutation endpoints as a form.
    pub fn form(&mut self, mut spec: FormSpec) {
        if self.registry.forms.iter().any(|f| f.name == spec.name) {
            self.registry
                .errors
                .push(format!("form `{}` is registered twice", spec.name));
            return;
        }
        spec.module = self.module;
        self.registry.forms.push(spec);
    }

    /// Adds fields to another module's form whenever it is served, such as
    /// a site's profile fields to the profile forms (see
    /// [`FormExtension`]). The form's module comes first in the registry.
    /// The fields are left out while this module is disabled.
    pub fn extend_form(&mut self, name: &str, extension: impl FormExtension) {
        let module = self.module;
        match self.registry.forms.iter_mut().find(|f| f.name == name) {
            Some(form) => form.extensions.push((module, Arc::new(extension))),
            None => self.registry.errors.push(format!(
                "module `{module}` extends form `{name}`, which no earlier module registers"
            )),
        }
    }

    /// Runs `task` in every `una` process until shutdown is requested. It
    /// should return promptly once `shutdown` is cancelled.
    pub fn background<F, Fut>(&mut self, name: &'static str, task: F)
    where
        F: Fn(AppState, CancellationToken) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let task: BackgroundTask = Arc::new(move |state, shutdown| Box::pin(task(state, shutdown)));
        self.registry.background.push((name, task));
    }

    /// Declares a metric this module records, for a module outside this
    /// repository, whose metrics can't be in `telemetry::METRICS`: the
    /// process describes it to the recorder, so `/metrics` gives it a
    /// `# HELP` line. Its name starts with `<module>_`, which keeps it
    /// apart from the platform's `una_` ones and other modules'.
    pub fn metric(&mut self, spec: MetricSpec) {
        let prefix = format!("{}_", self.module);
        let named = spec
            .name
            .strip_prefix(&prefix)
            .is_some_and(|rest| !rest.is_empty());
        if !named {
            self.registry.errors.push(format!(
                "metric `{}` of module `{}` must start with `{prefix}`",
                spec.name, self.module
            ));
            return;
        }
        let known = crate::telemetry::METRICS
            .iter()
            .chain(&self.registry.metrics)
            .any(|m| m.name == spec.name);
        if known {
            self.registry
                .errors
                .push(format!("metric `{}` is declared twice", spec.name));
            return;
        }
        self.registry.metrics.push(spec);
    }

    /// Sets this module's gauges each time the kernel reads its own, every
    /// few seconds in a process that exports metrics. `sample` reads what
    /// is in memory, or asks the primary one bounded question per table;
    /// the metrics it sets are listed in `telemetry::METRICS`, or declared
    /// with [`Registrar::metric`] by a module outside this repository.
    pub fn gauges<F, Fut>(&mut self, name: &'static str, sample: F)
    where
        F: Fn(AppState) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let sample: GaugeSampler = Arc::new(move |state| Box::pin(sample(state)));
        self.registry.gauges.push((name, sample));
    }
}

/// Installed modules and which of them are enabled on this site.
pub struct Modules {
    manifests: Vec<Manifest>,
    enabled: ArcSwap<HashSet<&'static str>>,
}

impl Modules {
    pub(crate) fn new(manifests: Vec<Manifest>) -> Self {
        let enabled = manifests.iter().map(|m| m.name).collect();
        Self {
            manifests,
            enabled: ArcSwap::from_pointee(enabled),
        }
    }

    pub fn manifests(&self) -> &[Manifest] {
        &self.manifests
    }

    pub fn is_enabled(&self, name: &str) -> bool {
        self.enabled.load().contains(name)
    }

    /// Records the compiled-in versions and loads the enabled flags.
    pub(crate) async fn sync(&self, db: &Db) -> anyhow::Result<()> {
        let names: Vec<String> = self.manifests.iter().map(|m| m.name.to_owned()).collect();
        let versions: Vec<String> = self
            .manifests
            .iter()
            .map(|m| m.version.to_owned())
            .collect();
        // By name, not in the binary's order: servers of two releases
        // starting at once lock the rows they share in the same order.
        sqlx::query!(
            "INSERT INTO modules (name, version)
             SELECT * FROM UNNEST($1::text[], $2::text[]) AS m(name, version) ORDER BY m.name
             ON CONFLICT (name) DO UPDATE
                 SET version = EXCLUDED.version, updated_at = now()
                 WHERE modules.version <> EXCLUDED.version",
            &names,
            &versions,
        )
        .execute(db.rw())
        .await?;
        self.reload(db).await
    }

    pub(crate) async fn reload(&self, db: &Db) -> anyhow::Result<()> {
        let disabled: HashSet<String> =
            sqlx::query_scalar!("SELECT name FROM modules WHERE NOT enabled")
                .fetch_all(db.rw())
                .await?
                .into_iter()
                .collect();
        let enabled = self
            .manifests
            .iter()
            .filter(|m| m.core || !disabled.contains(m.name))
            .map(|m| m.name)
            .collect();
        self.enabled.store(Arc::new(enabled));
        Ok(())
    }

    /// Enables or disables a module on every node.
    pub async fn set_enabled(&self, db: &Db, name: &str, enabled: bool) -> una_core::Result<()> {
        let mut tx = db.rw().begin().await?;
        self.set_enabled_in(&mut tx, name, enabled).await?;
        tx.commit().await?;
        self.reloaded(db).await
    }

    /// [`Modules::set_enabled`] in the caller's transaction, so that the
    /// change and its audit row commit together. Call
    /// [`Modules::reloaded`] after the commit.
    pub async fn set_enabled_in(
        &self,
        conn: &mut sqlx::PgConnection,
        name: &str,
        enabled: bool,
    ) -> una_core::Result<()> {
        let manifest = self
            .manifests
            .iter()
            .find(|m| m.name == name)
            .ok_or(una_core::Error::not_found("module"))?;
        if manifest.core && !enabled {
            return Err(una_core::Error::conflict("core_module"));
        }
        sqlx::query!(
            "UPDATE modules SET enabled = $2, updated_at = now() WHERE name = $1",
            name,
            enabled,
        )
        .execute(&mut *conn)
        .await?;
        listener::notify_change(conn, listener::MODULES_CHANGED).await?;
        Ok(())
    }

    /// Reads which modules are enabled again, after a change committed.
    pub async fn reloaded(&self, db: &Db) -> una_core::Result<()> {
        self.reload(db).await.map_err(una_core::Error::Internal)
    }
}

impl std::fmt::Debug for Modules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Modules")
            .field("enabled", &self.enabled.load())
            .finish()
    }
}

/// A JSON payload for a job, produced by registration-time code.
pub(crate) fn to_payload<T: serde::Serialize>(value: &T) -> anyhow::Result<Value> {
    Ok(serde_json::to_value(value)?)
}
