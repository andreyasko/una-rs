use std::fmt;
use std::sync::Arc;

use metrics_exporter_prometheus::PrometheusHandle;
use una_core::{Clock, Id, IdGenerator};
use una_db::Db;

use crate::config::Config;
use crate::extension::Extensions;
use crate::i18n::I18n;
use crate::layout::{BlockSpec, FormSpec};
use crate::module::Modules;
use crate::permission::PermissionSpec;
use crate::settings::Settings;

/// Shared, cheaply cloneable handle to everything a request or job needs.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub(crate) struct Inner {
    pub(crate) config: Config,
    pub(crate) db: Db,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) ids: IdGenerator,
    pub(crate) settings: Settings,
    pub(crate) modules: Modules,
    pub(crate) i18n: I18n,
    pub(crate) permissions: Vec<PermissionSpec>,
    pub(crate) blocks: Vec<BlockSpec>,
    pub(crate) forms: Vec<FormSpec>,
    pub(crate) extensions: Extensions,
    pub(crate) metrics: Option<PrometheusHandle>,
}

impl AppState {
    pub(crate) fn new(inner: Inner) -> Self {
        Self(Arc::new(inner))
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }

    pub fn db(&self) -> &Db {
        &self.0.db
    }

    pub fn clock(&self) -> &dyn Clock {
        self.0.clock.as_ref()
    }

    pub fn ids(&self) -> &IdGenerator {
        &self.0.ids
    }

    pub fn new_id(&self) -> Id {
        self.0.ids.next_id()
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

    /// Every permission the compiled-in modules declare.
    pub fn permissions(&self) -> &[PermissionSpec] {
        &self.0.permissions
    }

    /// Every block type the compiled-in modules offer.
    pub fn blocks(&self) -> &[BlockSpec] {
        &self.0.blocks
    }

    /// Every form the compiled-in modules describe.
    pub fn forms(&self) -> &[FormSpec] {
        &self.0.forms
    }

    pub fn metrics(&self) -> Option<&PrometheusHandle> {
        self.0.metrics.as_ref()
    }

    /// A module's extension, or `None` if no module registered one of type `T`.
    pub fn try_ext<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.0.extensions.get::<T>()
    }

    /// A module's extension.
    ///
    /// # Panics
    /// If no module registered an extension of type `T`: a missing module
    /// dependency, which `Registry::build` should have reported.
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
            .field("node_id", &self.0.config.node_id)
            .finish_non_exhaustive()
    }
}
