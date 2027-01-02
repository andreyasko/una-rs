use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use metrics_exporter_prometheus::PrometheusHandle;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::warn;
use una_core::{Clock, IdGenerator, SystemClock};
use una_db::Db;
use utoipa_axum::router::OpenApiRouter;

use crate::config::Config;
use crate::cron::{CronSpec, Scheduler};
use crate::events::{AnySubscriber, Dispatcher, Subscriber};
use crate::extension::Extensions;
use crate::http::ApiError;
use crate::i18n::{DEFAULT_LOCALE, I18n};
use crate::jobs::{Enqueue, JobEntry, Worker};
use crate::listener::{self, Signals};
use crate::module::{BackgroundTask, GaugeSampler, Modules, Registry};
use crate::node::{IdSource, Keeper, Node};
use crate::settings::Settings;
use crate::state::{AppState, Inner};

/// Upper bound on `run_pending` rounds, to stop jobs that keep queueing jobs.
const MAX_PENDING_ROUNDS: usize = 1_000;

#[derive(Default)]
pub struct KernelOptions {
    /// Defaults to the system clock.
    pub clock: Option<Arc<dyn Clock>>,
    pub metrics: Option<PrometheusHandle>,
    /// `run_pending` runs every job that succeeds a second time with the
    /// same payload, as at-least-once delivery may, and fails if that run
    /// fails. Tests turn it on so every handler proves it's idempotent.
    pub redeliver: bool,
    /// Where the node id comes from: a claim, unless a test says otherwise.
    pub ids: IdSource,
}

/// The clock and the ids stamped from it, with the claim on the node id
/// when the process holds one.
struct Stamping<'a> {
    clock: Arc<dyn Clock>,
    ids: Arc<IdGenerator>,
    node: Option<&'a Node>,
}

/// What a process runs besides HTTP.
#[derive(Debug, Clone, Copy, Default)]
pub struct Roles {
    /// Jobs, event dispatch and cron.
    pub worker: bool,
}

/// A registry wired to a database: the running core of a `una` process.
pub struct Kernel {
    state: AppState,
    routes: Vec<(&'static str, OpenApiRouter<AppState>)>,
    jobs: Arc<HashMap<String, JobEntry>>,
    subscribers: Arc<HashMap<&'static str, Vec<Subscriber>>>,
    any_subscribers: Arc<Vec<AnySubscriber>>,
    cron: Arc<Vec<CronSpec>>,
    background: Vec<(&'static str, BackgroundTask)>,
    gauges: Arc<Vec<(&'static str, GaugeSampler)>>,
    signals: Signals,
    redeliver: bool,
    /// The claim on this process's node id; `None` with a fixed one.
    node: Option<Node>,
}

impl Kernel {
    /// Fails if any of the registry's migrations, the platform's or a
    /// module's own, is pending: schema changes are a release step.
    pub async fn new(
        config: Config,
        registry: Registry,
        db: Db,
        options: KernelOptions,
    ) -> anyhow::Result<Self> {
        config.validate()?;
        check_sections(&config, &registry)?;
        if options.metrics.is_some() {
            crate::telemetry::describe(registry.metrics());
        }
        let pending = db.pending_migrations(registry.migrator()).await?;
        if !pending.is_empty() {
            bail!(
                "{} database migration(s) pending; run `una migrate` first",
                pending.len()
            );
        }

        let clock = options.clock.unwrap_or_else(|| Arc::new(SystemClock));
        // Taken first, so that it settles while the rest loads.
        let (ids, node) = match options.ids {
            IdSource::Fixed(node) => (Arc::new(IdGenerator::new(node, clock.clone())), None),
            IdSource::Claimed => {
                let ids = Arc::new(IdGenerator::unclaimed(clock.clone()));
                let keeper = Keeper::new(
                    db.clone(),
                    clock.clone(),
                    ids.clone(),
                    config.node_id,
                    Duration::from_millis(config.database.lost_write_margin_ms),
                );
                (ids, Some(Node::spawn(keeper)))
            }
        };

        let stamping = Stamping {
            clock,
            ids,
            node: node.as_ref(),
        };
        let built = Self::assemble(
            config,
            registry,
            db,
            stamping,
            options.metrics,
            options.redeliver,
        )
        .await;
        match built {
            Ok(mut kernel) => {
                kernel.node = node;
                Ok(kernel)
            }
            Err(e) => {
                // A start that fails after it took a node id gives it back,
                // whatever failed: the next start, a moment later, would
                // otherwise wait for the row to look abandoned.
                if let Some(node) = &node {
                    node.release().await;
                }
                Err(e)
            }
        }
    }

    /// Everything a start does once its node id is being taken. The claim
    /// stays with the caller, which gives it back if this fails.
    async fn assemble(
        config: Config,
        registry: Registry,
        db: Db,
        stamping: Stamping<'_>,
        metrics: Option<PrometheusHandle>,
        redeliver: bool,
    ) -> anyhow::Result<Self> {
        let Stamping { clock, ids, node } = stamping;
        let modules = Modules::new(registry.manifests.clone());
        modules.sync(&db).await?;
        let settings = Settings::new(registry.settings)?;
        settings.load_all(&db).await?;
        let i18n = I18n::new(DEFAULT_LOCALE, &registry.translations)?
            .with_labels(registry.label_prefixes.clone());
        i18n.reload_all(&db).await?;
        i18n.reload_languages(&db).await?;
        let mut job_kinds: Vec<String> = registry.jobs.keys().cloned().collect();
        job_kinds.sort();
        let mut workflow_kinds: Vec<String> = registry.workflows.keys().cloned().collect();
        workflow_kinds.sort();
        let state = AppState::new(Inner {
            config,
            primary: db.reading_primary(),
            db,
            clock,
            ids,
            settings,
            modules,
            i18n,
            permissions: registry.permissions,
            blocks: registry.blocks,
            forms: registry.forms,
            notifications: registry.notifications,
            sync_types: registry.sync_types,
            problem_codes: registry.problem_codes,
            profile_types: registry.profile_types,
            job_kinds: job_kinds.into(),
            workflows: Arc::new(registry.workflows),
            workflow_kinds: workflow_kinds.into(),
            extensions: Extensions::new(registry.change_hooks),
            metrics,
            internal_api: arc_swap::ArcSwapOption::empty(),
        });
        // Before anything that can make an id.
        if let Some(node) = node {
            node.ready().await?;
        }
        for extension in registry.extensions {
            let value = (extension.init)(state.clone())
                .await
                .with_context(|| format!("initializing {}", extension.type_name))?;
            if let Some(type_id) = extension.type_id {
                state.extensions().insert(type_id, value);
            }
        }

        Ok(Self {
            state,
            routes: registry.routes,
            jobs: Arc::new(registry.jobs),
            subscribers: Arc::new(registry.subscribers),
            any_subscribers: Arc::new(registry.any_subscribers),
            cron: Arc::new(registry.cron),
            background: registry.background,
            gauges: Arc::new(registry.gauges),
            signals: Signals::default(),
            redeliver,
            node: None,
        })
    }

    /// Gives the node id back, so the next process to start can use it at
    /// once. Call it last, after everything that makes ids has stopped: no
    /// id is made afterwards. A process that ends without it only leaves
    /// its id unusable for a moment.
    pub async fn release_node(&self) {
        if let Some(node) = &self.node {
            node.release().await;
        }
    }

    /// Cancelled when this process should stop because it can't have the
    /// node id it was configured with: another process took it and kept it
    /// (`node::Node::gave_up`). Never with an id it chose itself.
    pub fn node_given_up(&self) -> CancellationToken {
        self.node
            .as_ref()
            .map_or_else(CancellationToken::new, Node::gave_up)
    }

    /// Why this process makes no ids, when it doesn't.
    pub fn node_status(&self) -> Option<String> {
        self.node.as_ref().map(Node::status)
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Whether `kind` is registered as a job handler on this site.
    pub fn has_job_kind(&self, kind: &str) -> bool {
        self.jobs.contains_key(kind)
    }

    /// Every registered job kind on this site, sorted alphabetically.
    pub fn job_kinds(&self) -> Vec<&str> {
        let mut kinds: Vec<&str> = self.jobs.keys().map(String::as_str).collect();
        kinds.sort_unstable();
        kinds
    }

    /// The modules' routes, each answering 404 while its module is disabled.
    /// Mount them under `/api/v1`.
    pub fn take_routes(&mut self) -> OpenApiRouter<AppState> {
        let mut merged = OpenApiRouter::new();
        for (module, routes) in self.routes.drain(..) {
            if routes.get_openapi().paths.paths.is_empty() {
                warn!(
                    module,
                    "module registered routes without OpenAPI paths; skipping them"
                );
                continue;
            }
            let gated = routes.route_layer(middleware::from_fn_with_state(
                self.state.clone(),
                move |State(state): State<AppState>, request: Request, next: Next| async move {
                    if state.modules().is_enabled(module) {
                        next.run(request).await
                    } else {
                        ApiError::not_found().into_response()
                    }
                },
            ));
            merged = merged.merge(gated);
        }
        let secrets = Arc::new(crate::idempotency::Secrets::of(merged.get_openapi()));
        merged.layer(middleware::from_fn_with_state(
            (self.state.clone(), secrets),
            crate::idempotency::check,
        ))
    }

    /// Starts background tasks. They stop when `shutdown` is cancelled.
    pub fn spawn(&self, roles: Roles, shutdown: CancellationToken) -> JoinSet<()> {
        let mut tasks = JoinSet::new();
        tasks.spawn(listener::run(
            self.state.clone(),
            self.signals.clone(),
            shutdown.clone(),
        ));
        for (name, task) in &self.background {
            tracing::debug!(task = name, "starting background task");
            tasks.spawn(task(self.state.clone(), shutdown.clone()));
        }
        // Without a recorder nothing would read them: tests and one-off
        // commands make none of these queries.
        if self.state.metrics().is_some() {
            tasks.spawn(sample_gauges(
                self.state.clone(),
                self.gauges.clone(),
                shutdown.clone(),
            ));
        }
        if roles.worker {
            tasks.spawn(self.worker().run(shutdown.clone()));
            tasks.spawn(self.dispatcher().run(shutdown.clone()));
            tasks.spawn(
                Scheduler {
                    state: self.state.clone(),
                    specs: self.cron.clone(),
                }
                .run(shutdown),
            );
        }
        tasks
    }

    /// Dispatches pending events and runs ready jobs, in this task, until
    /// nothing is left. A deterministic stand-in for the background worker
    /// in tests and one-off tools. Returns how many jobs ran.
    pub async fn run_pending(&self) -> anyhow::Result<usize> {
        let dispatcher = self.dispatcher();
        let worker = self.worker();
        let mut ran = 0;
        for _ in 0..MAX_PENDING_ROUNDS {
            let dispatched = dispatcher.dispatch_batch().await?;
            let executed = worker.run_ready(100).await?;
            ran += executed;
            if dispatched == 0 && executed == 0 {
                return Ok(ran);
            }
        }
        bail!("jobs were still producing work after {MAX_PENDING_ROUNDS} rounds")
    }

    /// Reads every gauge once, as the background task does on its
    /// interval: for tests, which can't wait for it.
    pub async fn sample_metrics(&self) -> anyhow::Result<()> {
        sample_once(&self.state, &self.gauges).await
    }

    fn worker(&self) -> Worker {
        // Jobs and event subscribers read from the primary. Nearly every
        // one reads rows and writes from what it read (fan-out reads the
        // item it delivers, a moderation hook the item it announces, a
        // notification its recipient's access), and each runs a moment
        // after the write that queued it: a replica that hasn't replayed
        // that write would have it skip or undo work, and nothing would
        // run it again.
        let mut worker = Worker::new(
            self.state.reading_primary(),
            self.jobs.clone(),
            self.signals.jobs.clone(),
        );
        worker.redeliver = self.redeliver;
        worker
    }

    fn dispatcher(&self) -> Dispatcher {
        Dispatcher {
            state: self.state.clone(),
            subscribers: self.subscribers.clone(),
            any_subscribers: self.any_subscribers.clone(),
            wake: self.signals.outbox.clone(),
        }
    }

    /// What a running server does as time passes from `from` to `to`, for a
    /// test that jumps between them: caches whose time ran out are read
    /// again, and each cron entry that came due is queued, once however
    /// often it did.
    #[doc(hidden)]
    pub async fn time_passed(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> anyhow::Result<()> {
        listener::catch_up(&self.state, &self.signals).await;
        let due = self
            .cron
            .iter()
            .filter_map(|spec| {
                let fire_at = spec.next_after(from).filter(|at| *at <= to)?;
                Some(spec.job_for(fire_at))
            })
            .collect();
        let mut conn = self.state.db().rw().acquire().await?;
        Enqueue::send_all(due, &mut conn, self.state.ids()).await?;
        Ok(())
    }

    #[doc(hidden)]
    /// Runs the cron scheduler; exposed for integration tests.
    pub async fn run_scheduler(&self, shutdown: CancellationToken) {
        Scheduler {
            state: self.state.clone(),
            specs: self.cron.clone(),
        }
        .run(shutdown)
        .await;
    }
}

/// Reads each declared section that the configuration has into its type, so
/// a value of the wrong type stops the process at start rather than when
/// its module first reads it, which may be in a job hours later. A key the
/// type doesn't have would be ignored without a word; it is logged, not
/// refused, so a configuration that still names a key a release removed
/// keeps starting.
fn check_sections(config: &Config, registry: &Registry) -> anyhow::Result<()> {
    for section in registry.config_sections() {
        let Some(value) = config.sections.get(section.name) else {
            continue;
        };
        section.check(value)?;
        if let (Some(given), Some(known)) = (value.as_object(), section.defaults.as_object()) {
            for key in given.keys().filter(|key| !known.contains_key(*key)) {
                warn!(
                    section = section.name,
                    key = key.as_str(),
                    module = section.module,
                    "configuration key is not one the module reads; it is ignored"
                );
            }
        }
    }
    Ok(())
}

/// The kernel's gauges, then each module's. One that fails doesn't stop
/// the others; the first failure is returned.
async fn sample_once(
    state: &AppState,
    gauges: &[(&'static str, GaugeSampler)],
) -> anyhow::Result<()> {
    let mut result = crate::telemetry::sample(state)
        .await
        .context("sampling kernel gauges");
    for (name, sample) in gauges {
        let sampled = sample(state.clone())
            .await
            .with_context(|| format!("sampling {name} gauges"));
        if result.is_ok() {
            result = sampled;
        }
    }
    result
}

async fn sample_gauges(
    state: AppState,
    gauges: Arc<Vec<(&'static str, GaugeSampler)>>,
    shutdown: CancellationToken,
) {
    let mut tick = tokio::time::interval(crate::telemetry::SAMPLE_EVERY);
    // A database that was slow to answer isn't asked twice to catch up.
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = shutdown.cancelled() => return,
        }
        if let Err(e) = sample_once(&state, &gauges).await {
            warn!(
                error = format!("{e:#}"),
                "failed to read gauges; they keep their last values"
            );
        }
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        // The internal router holds a clone of the state; without this the
        // state, its pool and its connections would never be freed.
        self.state.clear_internal_api();
    }
}
