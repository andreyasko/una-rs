use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use arc_swap::ArcSwapOption;

use metrics_exporter_prometheus::PrometheusHandle;
use una_core::{Clock, Id, IdGenerator};
use una_db::Db;

use crate::config::Config;
use crate::extension::Extensions;
use crate::http::ApiRouter;
use crate::i18n::I18n;
use crate::layout::{BlockSpec, FormSpec};
use crate::module::Modules;
use crate::payload::PayloadSpec;
use crate::permission::PermissionSpec;
use crate::settings::Settings;
use crate::workflow::WorkflowEntry;

/// Shared, cheaply cloneable handle to everything a request or job needs.
#[derive(Clone)]
pub struct AppState(Arc<Inner>, Reads);

/// Where a state's reads through `Db::ro` go.
#[derive(Clone, Copy)]
enum Reads {
    /// The replica, when there is one.
    Replica,
    /// The primary ([`AppState::reading_primary`]).
    Primary,
}

pub(crate) struct Inner {
    pub(crate) config: Config,
    pub(crate) db: Db,
    /// `db` with its reads going to the primary.
    pub(crate) primary: Db,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) ids: Arc<IdGenerator>,
    pub(crate) settings: Settings,
    pub(crate) modules: Modules,
    pub(crate) i18n: I18n,
    pub(crate) permissions: Vec<PermissionSpec>,
    pub(crate) blocks: Vec<BlockSpec>,
    pub(crate) forms: Vec<FormSpec>,
    pub(crate) notifications: Vec<crate::notification::NotificationSpec>,
    pub(crate) sync_types: Vec<PayloadSpec>,
    pub(crate) problem_codes: Vec<&'static str>,
    pub(crate) profile_types: crate::ProfileTypes,
    pub(crate) job_kinds: Arc<[String]>,
    pub(crate) workflows: Arc<HashMap<String, WorkflowEntry>>,
    pub(crate) workflow_kinds: Arc<[String]>,
    pub(crate) extensions: Extensions,
    pub(crate) metrics: Option<PrometheusHandle>,
    /// Cleared when the kernel is dropped: the router holds this state.
    pub(crate) internal_api: ArcSwapOption<ApiRouter>,
}

impl AppState {
    pub(crate) fn new(inner: Inner) -> Self {
        Self(Arc::new(inner), Reads::Replica)
    }

    /// The API's routes, for calls made in-process as some viewer (layout
    /// blocks, forms, agents' tools). Set once the application is built,
    /// in servers and workers alike.
    pub fn internal_api(&self) -> Option<Arc<ApiRouter>> {
        self.0.internal_api.load_full()
    }

    pub fn set_internal_api(&self, router: ApiRouter) {
        self.0.internal_api.store(Some(Arc::new(router)));
    }

    /// Drops the router, which holds a clone of this state, so the state
    /// (and its database pool) can be freed.
    pub(crate) fn clear_internal_api(&self) {
        self.0.internal_api.store(None);
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }

    pub fn db(&self) -> &Db {
        match self.1 {
            Reads::Replica => &self.0.db,
            Reads::Primary => &self.0.primary,
        }
    }

    /// This state with every read through `Db::ro` going to the primary.
    /// Every request that writes is handed it by the HTTP layer
    /// (`una_api::app`), and the worker runs jobs and event subscribers
    /// with it: a write must check and build on what the primary has, and
    /// answer with what it committed, while a replica may not have
    /// replayed the latest writes yet. GET and HEAD requests keep the
    /// state that reads the replica (`docs/operations.md`, "A read
    /// replica"). Handlers don't call this themselves.
    pub fn reading_primary(&self) -> AppState {
        Self(self.0.clone(), Reads::Primary)
    }

    /// Whether this state's reads through `Db::ro` go to the primary: an
    /// in-process request made for it says so ([`crate::http::ReadsPrimary`]).
    pub fn reads_primary(&self) -> bool {
        matches!(self.1, Reads::Primary)
    }

    pub fn clock(&self) -> &dyn Clock {
        self.0.clock.as_ref()
    }

    pub fn ids(&self) -> &IdGenerator {
        &self.0.ids
    }

    /// A new id, or `ids_unavailable` in the rare moment this process has
    /// no reserved millisecond left to stamp (`crate::node`).
    pub fn new_id(&self) -> una_core::Result<Id> {
        Ok(self.0.ids.next_id()?)
    }

    pub fn settings(&self) -> &Settings {
        &self.0.settings
    }

    pub fn modules(&self) -> &Modules {
        &self.0.modules
    }

    pub fn i18n(&self) -> &I18n {
        &self.0.i18n
    }

    /// The site's default language, always one it serves:
    /// `site.default_locale` when the site serves it, else English, else
    /// the first language it serves ([`I18n::site_default`]).
    pub fn site_locale(&self) -> String {
        let site = self.settings().get::<crate::SiteSettings>();
        self.i18n().site_default(&site.default_locale)
    }

    /// Every language the site knows, served or not, in the order they
    /// are listed, each with whether the site serves it
    /// ([`I18n::languages`]).
    pub fn languages(&self) -> Vec<crate::i18n::Language> {
        let site = self.settings().get::<crate::SiteSettings>();
        self.i18n().languages(&site.default_locale)
    }

    /// One of the site's languages by its exact tag, served or not
    /// ([`I18n::language`]).
    pub fn language(&self, locale: &str) -> Option<crate::i18n::Language> {
        let site = self.settings().get::<crate::SiteSettings>();
        self.i18n().language(locale, &site.default_locale)
    }

    /// The served language a tag is read in: itself, else its language
    /// (`ru-RU` as `ru`); `None` when the tag is malformed or the site
    /// serves neither ([`I18n::resolve`]).
    pub fn resolve_locale(&self, locale: &str) -> Option<String> {
        let site = self.settings().get::<crate::SiteSettings>();
        self.i18n().resolve(locale, &site.default_locale)
    }

    /// The language text for someone is worded in, given the tag stored
    /// for them (an account's `locale`, a push device's): the served
    /// language it resolves to, else the site's default. Everything the
    /// server words for a person (emails, pushes) asks here, so nobody is
    /// worded in a language the site switched off or removed.
    pub fn wording_locale(&self, stored: &str) -> String {
        let site = self.settings().get::<crate::SiteSettings>();
        self.i18n().wording_locale(stored, &site.default_locale)
    }

    /// Every permission the compiled-in modules declare.
    pub fn permissions(&self) -> &[PermissionSpec] {
        &self.0.permissions
    }

    /// Every block type the compiled-in modules offer.
    pub fn blocks(&self) -> &[BlockSpec] {
        &self.0.blocks
    }

    /// Every notification kind with the `data` it carries.
    pub fn notifications(&self) -> &[crate::notification::NotificationSpec] {
        &self.0.notifications
    }

    /// Every type of entity the change stream carries.
    pub fn sync_types(&self) -> &[PayloadSpec] {
        &self.0.sync_types
    }

    /// The problem codes modules declared with `Registrar::problem_code`.
    pub fn problem_codes(&self) -> &[&'static str] {
        &self.0.problem_codes
    }

    /// Every type of profile, with where its pages are.
    pub fn profile_types(&self) -> &crate::ProfileTypes {
        &self.0.profile_types
    }

    /// Every form the compiled-in modules describe.
    pub fn forms(&self) -> &[FormSpec] {
        &self.0.forms
    }

    /// Every registered background job kind on this site, sorted alphabetically.
    pub fn job_kinds(&self) -> &[String] {
        &self.0.job_kinds
    }

    /// Whether `kind` is registered as a job handler on this site.
    pub fn has_job_kind(&self, kind: &str) -> bool {
        self.0
            .job_kinds
            .binary_search_by(|k| k.as_str().cmp(kind))
            .is_ok()
    }

    /// Every registered durable workflow kind on this site, sorted alphabetically.
    pub fn workflow_kinds(&self) -> &[String] {
        &self.0.workflow_kinds
    }

    pub(crate) fn workflow_entry(&self, kind: &str) -> Option<WorkflowEntry> {
        self.0.workflows.get(kind).cloned()
    }

    pub fn metrics(&self) -> Option<&PrometheusHandle> {
        self.0.metrics.as_ref()
    }

    /// A module's extension, or `None` if no module registered one of type `T`.
    pub fn try_ext<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.0.extensions.get::<T>()
    }

    /// A module's extension. The module that reads it declares it with
    /// `Registrar::requires::<T>()`; a handler takes it as an argument
    /// ([`crate::http::Ext`]).
    ///
    /// # Panics
    /// If no module registered an extension of type `T`. `Registry::build`
    /// refuses that for every type a module declared, so this is a read
    /// that wasn't declared.
    pub fn ext<T: Send + Sync + 'static>(&self) -> Arc<T> {
        self.try_ext::<T>()
            .unwrap_or_else(|| panic!("extension {} is not registered", std::any::type_name::<T>()))
    }

    pub(crate) fn extensions(&self) -> &Extensions {
        &self.0.extensions
    }
}

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppState")
            .field("environment", &self.0.config.environment)
            .field("node_id", &self.0.ids.node())
            .finish_non_exhaustive()
    }
}
