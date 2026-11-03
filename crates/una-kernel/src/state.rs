use std::fmt;
use std::sync::Arc;

use metrics_exporter_prometheus::PrometheusHandle;
use una_core::{Clock, Id, IdGenerator};
use una_db::Db;

use crate::config::Config;
use crate::i18n::I18n;
use crate::module::Modules;
use crate::settings::Settings;

/// Shared, cheaply cloneable handle to everything a request or job needs.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    config: Config,
    db: Db,
    clock: Arc<dyn Clock>,
    ids: IdGenerator,
    settings: Settings,
    modules: Modules,
    i18n: I18n,
    metrics: Option<PrometheusHandle>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        config: Config,
        db: Db,
        clock: Arc<dyn Clock>,
        ids: IdGenerator,
        settings: Settings,
        modules: Modules,
        i18n: I18n,
        metrics: Option<PrometheusHandle>,
    ) -> Self {
        Self(Arc::new(Inner {
            config,
            db,
            clock,
            ids,
            settings,
            modules,
            i18n,
            metrics,
        }))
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

    pub fn metrics(&self) -> Option<&PrometheusHandle> {
        self.0.metrics.as_ref()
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
