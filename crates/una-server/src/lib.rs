//! The UNA server as a library: its commands (`serve`, `worker`,
//! `migrate`, `upgrade`, `openapi`, `admin`, `jobs`) and run loop, for whatever list of
//! modules a binary passes. `bin/una` passes [`standard_modules`] and adds
//! `seed` and `import`; a site's own binary passes those modules and its
//! own, and may add commands of its own the same way.
//!
//! ```ignore
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let mut modules = una_server::standard_modules();
//!     modules.push(std::sync::Arc::new(booking::BookingModule));
//!     una_server::main(una_server::Site::new(modules)).await
//! }
//! ```

mod dev_cmd;
mod dev_watch;
mod docs_cmd;
mod generate;
mod jobs;
mod listen;
mod modules;
mod routes_cmd;
mod scaffold;
mod skills_cmd;
mod upgrade;

use std::future::Future;
use std::marker::PhantomData;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use una_core::SystemClock;
use una_db::sqlx::migrate::Migrator;
use una_db::{Db, MigrationState, MigrationStatus};
use una_kernel::{Config, IdSource, Kernel, KernelOptions, Module, Registry, Roles, telemetry};

use listen::Limits;
pub use modules::{ModuleSet, platform_modules, standard_modules};

const SHUTDOWN_GRACE: Duration = Duration::from_secs(35);

/// What a binary runs: its modules, in registration order, and the
/// commands it adds to the server's.
pub struct Site<C = NoCommands> {
    modules: Vec<Arc<dyn Module>>,
    commands: PhantomData<fn() -> C>,
}

impl Site {
    /// A site of `modules` with the server's commands and no others.
    pub fn new(modules: Vec<Arc<dyn Module>>) -> Self {
        Self {
            modules,
            commands: PhantomData,
        }
    }
}

impl<C> Site<C> {
    /// The same site with the commands of `D` after the server's.
    pub fn with_commands<D: Commands>(self) -> Site<D> {
        Site {
            modules: self.modules,
            commands: PhantomData,
        }
    }
}

/// Commands a binary adds to the server's: a `clap` subcommand enum, whose
/// variants are listed after `admin`, run with what a command needs to
/// build its kernel.
pub trait Commands: clap::Subcommand + 'static {
    fn run(self, context: Context) -> impl Future<Output = anyhow::Result<()>>;
}

/// No commands besides the server's.
#[derive(Debug, Clone, Copy)]
pub enum NoCommands {}

impl clap::FromArgMatches for NoCommands {
    fn from_arg_matches(_: &clap::ArgMatches) -> Result<Self, clap::Error> {
        Err(clap::Error::new(clap::error::ErrorKind::InvalidSubcommand))
    }

    fn update_from_arg_matches(&mut self, _: &clap::ArgMatches) -> Result<(), clap::Error> {
        match *self {}
    }
}

impl clap::Subcommand for NoCommands {
    fn augment_subcommands(command: clap::Command) -> clap::Command {
        command
    }

    fn augment_subcommands_for_update(command: clap::Command) -> clap::Command {
        command
    }

    fn has_subcommand(_: &str) -> bool {
        false
    }
}

impl Commands for NoCommands {
    async fn run(self, _: Context) -> anyhow::Result<()> {
        match self {}
    }
}

/// What a binary's own command runs with.
#[derive(Clone)]
pub struct Context {
    config: Option<PathBuf>,
    modules: Arc<[Arc<dyn Module>]>,
}

impl Context {
    /// The configuration file given with `--config` or `UNA_CONFIG`.
    pub fn config_path(&self) -> Option<&Path> {
        self.config.as_deref()
    }

    /// The site's modules.
    pub fn modules(&self) -> &[Arc<dyn Module>] {
        &self.modules
    }

    /// A kernel for a one-off command: no HTTP, no background tasks, and a
    /// free node id of its own, which the command gives back with
    /// `Kernel::release_node` when it ends. `name` is the database
    /// connections' application name.
    pub async fn tool_kernel(&self, name: &str) -> anyhow::Result<Kernel> {
        tool_kernel(self.config_path(), &self.modules, name).await
    }
}

#[derive(Parser)]
#[command(name = "una", version, about = "UNA community platform server")]
struct Cli<C: Commands> {
    /// Configuration file. Defaults to `una.toml` when it exists.
    #[arg(long, short, global = true, env = "UNA_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command<C>,
}

#[derive(Subcommand)]
enum Command<C: Commands> {
    /// Serve the HTTP API.
    Serve {
        /// Also run jobs, event dispatch and cron in this process.
        #[arg(long)]
        with_worker: bool,
        /// Apply pending migrations before starting. For development.
        #[arg(long)]
        migrate: bool,
    },
    /// Run jobs, event dispatch and cron.
    Worker,
    /// Apply pending database migrations.
    Migrate {
        /// List every migration and where it stands, and apply nothing.
        /// Exits non-zero when any is pending, failed or changed since it
        /// was applied, so a deploy can wait on it.
        #[arg(long, conflicts_with = "dry_run")]
        status: bool,
        /// Print what a run would apply, in order, and apply nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Inspect what upgrading to this binary requires before migrating.
    Upgrade {
        /// Report pending migrations, locked tables with row counts,
        /// applicable `docs/upgrade.md` sections and config issues. Exits
        /// non-zero when any step is manual.
        #[arg(long)]
        check: bool,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Write the OpenAPI document.
    Openapi {
        #[arg(long, short, default_value = "openapi.json")]
        out: PathBuf,
    },
    /// Inspect every HTTP route registered by this binary's modules (no database required).
    Routes {
        /// Filter by OpenAPI tag (e.g. `types`, `admin`, `posts`).
        #[arg(long)]
        tag: Option<String>,
        /// Filter by HTTP method (e.g. `GET`, `POST`).
        #[arg(long)]
        method: Option<String>,
        /// Filter to paths containing this substring.
        #[arg(long)]
        path: Option<String>,
        /// Show only guest-accessible routes.
        #[arg(long, conflicts_with = "admin_only")]
        guest_only: bool,
        /// Show only Studio admin routes.
        #[arg(long, conflicts_with = "guest_only")]
        admin_only: bool,
        /// Output routes as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Run a local development supervisor (migrations + API + worker + optional Vite dev server),
    /// which builds and restarts the server when its sources or configuration change.
    /// Refuses non-local database URLs unless `--allow-remote-db` is passed.
    Dev {
        /// Path to the web app directory (defaults to `./web` when present).
        #[arg(long)]
        web_dir: Option<PathBuf>,
        /// Port for the Vite web dev server.
        #[arg(long, default_value_t = 5173)]
        web_port: u16,
        /// Do not start the Vite web dev server.
        #[arg(long)]
        no_web: bool,
        /// Skip running pending migrations before starting.
        #[arg(long)]
        no_migrate: bool,
        /// Allow running `una dev` against a non-local database URL.
        #[arg(long)]
        allow_remote_db: bool,
        /// Run the server as it is, without building it again on a change.
        #[arg(long)]
        no_watch: bool,
        /// The features to build with, as given to `cargo run`.
        #[arg(long)]
        features: Option<String>,
        #[arg(long, hide = true)]
        supervised: bool,
    },
    /// Scaffold a new site workspace.
    #[command(subcommand)]
    New(scaffold::NewCommand),
    /// Generate a new component: a custom module crate, or a migration, a job
    /// or an event of a module.
    #[command(subcommand)]
    Make(scaffold::MakeCommand),
    /// The agent skills and rules this version ships into a site.
    #[command(subcommand)]
    Skills(skills_cmd::SkillsCommand),
    /// Print one of this version's guides, or list them.
    Docs {
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(
            docs_cmd::TOPICS.iter().map(|t| t.name),
        ))]
        topic: Option<String>,
    },
    /// Operator tasks.
    #[command(subcommand)]
    Admin(AdminCommand),
    /// Inspect and manage background jobs.
    #[command(subcommand)]
    Jobs(jobs::JobsCommand),
    #[command(flatten)]
    Site(C),
}

// The variants name the commands (`grant-role`, `grant-studio-role`).
#[allow(clippy::enum_variant_names)]
#[derive(Subcommand)]
enum AdminCommand {
    /// Give a member role, for example `moderator`, to one of an account's
    /// profiles, or to the account itself (whichever profile it acts as).
    GrantRole {
        email: String,
        role: String,
        /// The person or organization profile of the account to give it
        /// to, by handle or id. Without it the account itself holds the
        /// role, as UNA's account profile would.
        #[arg(long)]
        profile: Option<String>,
        /// Also mark the account's email as verified.
        #[arg(long)]
        verify_email: bool,
    },
    /// Take a role away from one of an account's profiles, or from the
    /// account itself.
    RevokeRole {
        email: String,
        role: String,
        /// The profile of the account to take it from, by handle or id; the
        /// account and its other profiles keep theirs. Without it (or
        /// `--account-only`) the role goes from the account and every
        /// profile of it.
        #[arg(long, conflicts_with = "account_only")]
        profile: Option<String>,
        /// Take only the account's own grant, which holds whichever profile
        /// it acts as; its profiles keep theirs.
        #[arg(long)]
        account_only: bool,
    },
    /// Give an account a Studio role, for example the first `owner`: how a
    /// site that has no owner it can reach gets one back.
    GrantStudioRole {
        email: String,
        role: String,
        /// Also mark the account's email as verified: where the site asks
        /// for it, an unverified account holds no Studio role.
        #[arg(long)]
        verify_email: bool,
    },
    /// Take a Studio role away from an account. The site's last owner keeps
    /// theirs.
    RevokeStudioRole { email: String, role: String },
    /// Turn email and password sign-in on or off (the `sign_in` settings'
    /// `password`): the way back in for a site that signs people in only
    /// through providers.
    PasswordSignIn {
        #[arg(value_enum)]
        switch: Switch,
    },
    /// Turn an account's two-factor authentication off: its authenticator
    /// and recovery codes go, and the address is mailed that they did. The
    /// way back in for an owner asked for a code someone else set up.
    ClearSecondFactor {
        /// The account's email address.
        #[arg(long)]
        email: String,
    },
    /// Remove an account's link to a sign-in provider, so nobody signs in
    /// to it through that provider: for a link the wrong person holds.
    /// Every session of the account ends and its address is mailed.
    UnlinkProvider {
        /// The account's email address.
        #[arg(long)]
        email: String,
        /// The provider's id in `una.toml` (`[sign_in.providers.<id>]`).
        #[arg(long)]
        provider: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Switch {
    On,
    Off,
}

/// Runs the command line it was started with against `site`.
pub async fn main<C: Commands>(site: Site<C>) -> anyhow::Result<()> {
    let cli = Cli::<C>::parse();
    let modules = site.modules;
    match cli.command {
        Command::Openapi { out } => write_openapi(&modules, &out),
        Command::Routes {
            tag,
            method,
            path,
            guest_only,
            admin_only,
            json,
        } => routes_cmd::run(
            &modules,
            &routes_cmd::RoutesFilter {
                tag,
                method,
                path,
                guest_only,
                admin_only,
                json,
            },
        ),
        Command::Migrate { status, dry_run } => {
            run_migrate(cli.config.as_deref(), &modules, status, dry_run).await
        }
        Command::Upgrade { check, json } => {
            run_upgrade(cli.config.as_deref(), &modules, check, json).await
        }
        Command::Serve {
            with_worker,
            migrate,
        } => {
            run(
                cli.config.as_deref(),
                &modules,
                Roles {
                    worker: with_worker,
                },
                true,
                migrate,
            )
            .await
        }
        Command::Worker => {
            run(
                cli.config.as_deref(),
                &modules,
                Roles { worker: true },
                false,
                false,
            )
            .await
        }
        Command::Dev {
            web_dir,
            web_port,
            no_web,
            no_migrate,
            allow_remote_db,
            no_watch,
            features,
            supervised,
        } => {
            dev_cmd::run(
                &modules,
                dev_cmd::DevArgs {
                    config: cli.config,
                    web_dir,
                    web_port,
                    no_web,
                    no_migrate,
                    allow_remote_db,
                    no_watch,
                    features,
                    supervised,
                },
            )
            .await
        }
        Command::New(cmd) => scaffold::run_new(cmd),
        Command::Make(cmd) => scaffold::run_make(cmd),
        Command::Skills(cmd) => skills_cmd::run(cmd),
        Command::Docs { topic } => docs_cmd::run(topic.as_deref()),
        Command::Admin(command) => run_admin(cli.config.as_deref(), &modules, command).await,
        Command::Jobs(command) => {
            let kernel = tool_kernel(cli.config.as_deref(), &modules, "una-jobs").await?;
            let done = jobs::run(&kernel, command).await;
            kernel.release_node().await;
            done
        }
        Command::Site(command) => {
            command
                .run(Context {
                    config: cli.config,
                    modules: modules.into(),
                })
                .await
        }
    }
}

fn init(path: Option<&std::path::Path>) -> anyhow::Result<Config> {
    let mut config = Config::load(path)?;
    // With Valkey, connections write realtime messages to the outbox.
    una_realtime::configure(&mut config);
    telemetry::init_tracing(&config.telemetry, config.environment)?;
    Ok(config)
}

async fn run_admin(
    config_path: Option<&Path>,
    modules: &[Arc<dyn Module>],
    command: AdminCommand,
) -> anyhow::Result<()> {
    // A kernel of its own for the ids of the audit rows it writes, given back
    // when it ends.
    let kernel = tool_kernel(config_path, modules, "una-admin").await?;
    let done = admin(kernel.state(), command).await;
    kernel.release_node().await;
    done
}

async fn run_migrate(
    config_path: Option<&Path>,
    modules: &[Arc<dyn Module>],
    status: bool,
    dry_run: bool,
) -> anyhow::Result<()> {
    let config = init(config_path)?;
    // Before connecting: two modules that claim one version are a
    // build to fix, whatever the database holds.
    let migrator = una_kernel::migrator(modules)?;
    let db = Db::connect(&config.database, "una-migrate").await?;
    if status {
        return migration_status(&db, &migrator).await;
    }
    if dry_run {
        return migration_plan(&db, &migrator).await;
    }
    db.migrate(&migrator).await?;
    info!("migrations applied");
    Ok(())
}

async fn run_upgrade(
    config_path: Option<&Path>,
    modules: &[Arc<dyn Module>],
    check: bool,
    json: bool,
) -> anyhow::Result<()> {
    if !check {
        anyhow::bail!(
            "pass --check to inspect a pending upgrade (run `una migrate` to apply migrations)"
        );
    }
    let config = init(config_path)?;
    let registry = Registry::build(modules)?;
    let migrator = una_kernel::migrator(modules)?;
    let db = Db::connect(&config.database, "una-upgrade-check").await?;
    upgrade::run(config_path, &db, &migrator, &registry, json).await
}

async fn run(
    path: Option<&std::path::Path>,
    modules: &[Arc<dyn Module>],
    roles: Roles,
    http: bool,
    migrate: bool,
) -> anyhow::Result<()> {
    let config = init(path)?;
    let shutdown = CancellationToken::new();
    run_loaded(config, modules, roles, http, migrate, shutdown).await
}

/// Runs until a signal stops the process or the caller cancels `shutdown`.
pub(crate) async fn run_loaded(
    config: Config,
    modules: &[Arc<dyn Module>],
    roles: Roles,
    http: bool,
    migrate: bool,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    info!(
        version = una_api::VERSION,
        commit = una_api::commit().unwrap_or("unknown"),
        "starting"
    );
    let metrics = telemetry::install_metrics()?;
    let application_name = if http { "una-serve" } else { "una-worker" };
    let registry = Registry::build(modules)?;
    let db = Db::connect(&config.database, application_name).await?;
    if migrate {
        db.migrate(registry.migrator()).await?;
    }
    let options = options(Some(metrics));
    let mut kernel = Kernel::new(config.clone(), registry, db, options).await?;

    // Only a process that answers pages reads the web app's build; a
    // worker never serves one, so it never needs the files.
    if http {
        una_web::serve(kernel.state())?;
        // A new build queues a purge of every page a CDN keeps: theirs
        // name the old build's chunks.
        una_web::announce_build(kernel.state()).await?;
    }
    // Built before jobs start, also in workers: jobs call the API in-process
    // (agents' tools).
    let app = una_api::app(&mut kernel);

    cancel_on_signal(shutdown.clone());
    // A process that can't get its configured node id back stops, as it
    // would have refused to start: whatever supervises it then sees why.
    let no_node = kernel.node_given_up();
    tokio::spawn({
        let (no_node, shutdown) = (no_node.clone(), shutdown.clone());
        async move {
            tokio::select! {
                () = no_node.cancelled() => shutdown.cancel(),
                () = shutdown.cancelled() => {}
            }
        }
    });
    let mut tasks = kernel.spawn(roles, shutdown.clone());

    if let Some(addr) = config.http.admin_bind {
        let admin = una_api::admin_app(kernel.state().clone());
        tasks.spawn(serve_admin(
            addr,
            admin,
            Limits::admin(&config.http),
            shutdown.clone(),
        ));
    }

    // Nothing between the kernel and the release below returns early: a
    // listener that can't bind or a server that fails still stops the
    // tasks and gives the node id back.
    let served = if http {
        serve_api(&config, app, roles, shutdown.clone()).await
    } else {
        info!("worker running");
        shutdown.cancelled().await;
        Ok(())
    };

    shutdown.cancel();
    stop(tasks).await;
    // A process of the old build stopping in a rolling deploy purges what
    // the CDN took from it since the new build's first purge.
    if http && let Err(e) = una_web::retire_build(kernel.state()).await {
        warn!(
            error = format!("{e:#}"),
            "couldn't queue the purge of the old build's pages"
        );
    }
    // Last: what was still draining needed ids until now.
    let node = kernel.node_status();
    kernel.release_node().await;
    una_kernel::trace::shutdown().await;
    served?;
    if no_node.is_cancelled() {
        anyhow::bail!(
            "stopped: this process lost its configured node_id and couldn't take it again ({}); \
             unset node_id to take a free one",
            node.unwrap_or_default()
        );
    }
    info!("stopped");
    Ok(())
}

/// Serves the API until `shutdown` is cancelled.
async fn serve_api(
    config: &Config,
    app: axum::Router,
    roles: Roles,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(config.http.bind)
        .await
        .with_context(|| format!("binding {}", config.http.bind))?;
    info!(addr = %config.http.bind, worker = roles.worker, "serving the API");
    listen::serve(listener, app, Limits::api(&config.http), shutdown).await;
    Ok(())
}

fn transaction_mode(no_tx: Option<bool>) -> &'static str {
    match no_tx {
        Some(false) => "transaction",
        Some(true) => "no transaction",
        None => "-",
    }
}

/// What stops a run before it applies anything, as the migrator itself
/// would refuse: it checks every applied row against its own files first.
fn refusals(status: &MigrationStatus) -> Vec<String> {
    [
        (
            MigrationState::Failed,
            "failed part-way and must be repaired by hand",
        ),
        (
            MigrationState::ChecksumMismatch,
            "changed after being applied",
        ),
        (
            MigrationState::Unknown,
            "applied by a newer binary; this one can't migrate its database",
        ),
    ]
    .into_iter()
    .filter_map(|(state, why)| {
        let versions: Vec<String> = status
            .in_state(state)
            .map(|m| m.version.to_string())
            .collect();
        (!versions.is_empty()).then(|| format!("{}: {why}", versions.join(", ")))
    })
    .collect()
}

async fn migration_status(db: &Db, migrator: &Migrator) -> anyhow::Result<()> {
    let status = db.migration_status(migrator).await?;
    println!(
        "{:<14}  {:<18}  {:<14}  {:<20}  {:>9}  description",
        "version", "state", "runs in", "installed", "took"
    );
    for m in &status.migrations {
        let installed = m
            .installed_on
            .map(|at| at.format("%Y-%m-%d %H:%M:%SZ").to_string())
            .unwrap_or_else(|| "-".into());
        let took = m
            .execution_time
            .map(|took| format!("{:.1} ms", took.as_secs_f64() * 1000.0))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<14}  {:<18}  {:<14}  {:<20}  {:>9}  {}",
            m.version,
            m.state.to_string(),
            transaction_mode(m.no_tx),
            installed,
            took,
            m.description
        );
    }
    println!();
    let count = |state| status.count(state);
    println!(
        "{} applied, {} pending, {} failed, {} with a checksum mismatch, {} not in this binary",
        count(MigrationState::Applied),
        count(MigrationState::Pending),
        count(MigrationState::Failed),
        count(MigrationState::ChecksumMismatch),
        count(MigrationState::Unknown),
    );
    if !status.invalid_indexes.is_empty() {
        println!();
        println!("invalid indexes (a concurrent build failed or is still running):");
        for index in &status.invalid_indexes {
            println!("  {}.{} on {}", index.schema, index.index, index.table);
        }
    }
    if !status.is_current() {
        anyhow::bail!("the database is not at this binary's schema");
    }
    Ok(())
}

async fn migration_plan(db: &Db, migrator: &Migrator) -> anyhow::Result<()> {
    let status = db.migration_status(migrator).await?;
    let refusals = refusals(&status);
    if !refusals.is_empty() {
        for refusal in &refusals {
            println!("{refusal}");
        }
        anyhow::bail!("`una migrate` would refuse to run; see `una migrate --status`");
    }
    let pending: Vec<_> = status.in_state(MigrationState::Pending).collect();
    if pending.is_empty() {
        println!("nothing to apply");
        return Ok(());
    }
    println!("would apply {} migration(s), in this order:", pending.len());
    for m in pending {
        println!(
            "  {:<14}  {:<14}  {}",
            m.version,
            transaction_mode(m.no_tx),
            m.description
        );
    }
    println!("nothing was applied");
    Ok(())
}

/// A kernel for one-off commands: no HTTP, no background tasks.
async fn tool_kernel(
    path: Option<&std::path::Path>,
    modules: &[Arc<dyn Module>],
    name: &str,
) -> anyhow::Result<Kernel> {
    let config = for_command(init(path)?);
    let db = Db::connect(&config.database, name).await?;
    let registry = Registry::build(modules)?;
    Kernel::new(config, registry, db, options(None)).await
}

/// A command reads the configuration its site's server does, and never
/// needs that server's node id: asking for it would only make the command
/// wait for an id the server holds, and then fail.
fn for_command(mut config: Config) -> Config {
    config.node_id = None;
    config
}

/// How every command of this binary builds its kernel. The node id is
/// always claimed: nothing in a configuration file can turn that off.
fn options(metrics: Option<telemetry::PrometheusHandle>) -> KernelOptions {
    KernelOptions {
        clock: Some(Arc::new(SystemClock)),
        metrics,
        redeliver: false,
        ids: IdSource::Claimed,
    }
}

async fn serve_admin(
    addr: SocketAddr,
    app: axum::Router,
    limits: Limits,
    shutdown: CancellationToken,
) {
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(e) => {
            warn!(%addr, error = %e, "admin listener unavailable; metrics won't be served");
            return;
        }
    };
    info!(%addr, "serving metrics");
    listen::serve(listener, app, limits, shutdown).await;
}

async fn stop(mut tasks: JoinSet<()>) {
    let drain = async { while tasks.join_next().await.is_some() {} };
    if tokio::time::timeout(SHUTDOWN_GRACE, drain).await.is_err() {
        warn!("background tasks didn't stop in time");
    }
}

/// Cancels `shutdown` at the first interrupt or terminate signal. The
/// handlers are in place when this returns, not when a task first runs: a
/// signal in between would end the process with its node id still held.
fn cancel_on_signal(shutdown: CancellationToken) {
    #[cfg(unix)]
    let signals = {
        use tokio::signal::unix::{SignalKind, signal};
        let received = |kind| {
            let registered = signal(kind);
            async move {
                match registered {
                    Ok(mut signal) => {
                        signal.recv().await;
                    }
                    Err(_) => std::future::pending().await,
                }
            }
        };
        let (interrupt, terminate) = (
            received(SignalKind::interrupt()),
            received(SignalKind::terminate()),
        );
        async move {
            tokio::select! {
                () = interrupt => {}
                () = terminate => {}
            }
        }
    };
    #[cfg(not(unix))]
    let signals = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    tokio::spawn(async move {
        signals.await;
        info!("shutting down");
        shutdown.cancel();
    });
}

/// Whom `una admin grant-role` and `revoke-role` change: the profile
/// `--profile` names (a person or organization of the account, by handle or
/// id), or else the account itself; with how to name it in what they print.
async fn grantee(
    db: &una_db::Db,
    account: una_core::Id,
    email: &str,
    profile: Option<&str>,
) -> anyhow::Result<(una_acl::Grantee, String)> {
    let Some(name) = profile else {
        return Ok((una_acl::Grantee::Account(account), email.to_owned()));
    };
    let id = una_identity::find_own_profile(db, account, name)
        .await?
        .with_context(|| format!("{email} has no person or organization profile {name}"))?;
    Ok((
        una_acl::Grantee::Profile(id),
        format!("the profile {name} of {email}"),
    ))
}

fn profile_id(grantee: una_acl::Grantee) -> Option<una_core::Id> {
    match grantee {
        una_acl::Grantee::Profile(id) => Some(id),
        una_acl::Grantee::Account(_) => None,
    }
}

/// Gives or takes a role or a Studio role, recorded in the audit log with
/// the change (as the command line's, `"by": "cli"`). The site's last
/// permanent admin keeps theirs (`last_admin`), and its last owner theirs
/// (`last_owner`); every owner is emailed when the owners change, as from
/// Studio. Clearing a second factor is recorded too, and mails the account.
async fn admin(state: &una_kernel::AppState, command: AdminCommand) -> anyhow::Result<()> {
    match command {
        AdminCommand::GrantRole {
            email,
            role,
            profile,
            verify_email,
        } => grant_role(state, email, role, profile, verify_email).await?,
        AdminCommand::RevokeRole {
            email,
            role,
            profile,
            account_only,
        } => revoke_role(state, email, role, profile, account_only).await?,
        AdminCommand::GrantStudioRole {
            email,
            role,
            verify_email,
        } => grant_studio_role(state, email, role, verify_email).await?,
        AdminCommand::RevokeStudioRole { email, role } => {
            revoke_studio_role(state, email, role).await?
        }
        AdminCommand::PasswordSignIn { switch } => password_sign_in(state, switch).await?,
        AdminCommand::ClearSecondFactor { email } => clear_second_factor(state, email).await?,
        AdminCommand::UnlinkProvider { email, provider } => {
            unlink_provider(state, email, provider).await?
        }
    }
    Ok(())
}

async fn account(db: &Db, email: String) -> anyhow::Result<una_identity::AccountRow> {
    una_identity::find_account_by_email(db, &email)
        .await?
        .with_context(|| format!("no account uses {email}"))
}

async fn grant_role(
    state: &una_kernel::AppState,
    email: String,
    role: String,
    profile: Option<String>,
    verify_email: bool,
) -> anyhow::Result<()> {
    let db = state.db();
    let account = account(db, email).await?;
    let (to, holder) = grantee(db, account.id, &account.email, profile.as_deref()).await?;
    let mut tx = db.rw().begin().await?;
    una_acl::grant_role_in(&mut tx, to, &role, None, None)
        .await
        .map_err(|e| match e {
            // Say which, rather than "invalid input".
            una_core::Error::Invalid(fields) => anyhow::anyhow!(
                "{}",
                fields
                    .iter()
                    .map(|f| format!("{} ({}): {}", f.field, f.code, f.message))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            e => e.into(),
        })?;
    let details =
        serde_json::json!({ "role": role, "expires_at": null, "profile": profile_id(to) });
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "role.grant",
        &account.id.to_string(),
        details,
    )
    .await?;
    tx.commit().await?;
    if verify_email {
        una_identity::mark_email_verified(db, account.id).await?;
    }
    println!("granted {role} to {holder}");
    Ok(())
}

async fn revoke_role(
    state: &una_kernel::AppState,
    email: String,
    role: String,
    profile: Option<String>,
    account_only: bool,
) -> anyhow::Result<()> {
    let db = state.db();
    let account = account(db, email).await?;
    let (from, holder) = grantee(db, account.id, &account.email, profile.as_deref()).await?;
    let mut tx = db.rw().begin().await?;
    let (taken, holder) = if profile.is_some() || account_only {
        (una_acl::take_role_in(&mut tx, from, &role).await?, holder)
    } else {
        (
            una_acl::take_role_everywhere_in(&mut tx, account.id, &role).await?,
            format!("{holder} and its profiles"),
        )
    };
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "role.revoke",
        &account.id.to_string(),
        serde_json::json!({
            "role": role, "profile": profile_id(from), "account_only": account_only,
        }),
    )
    .await?;
    tx.commit().await?;
    if taken == 0 {
        println!("{holder}: {role} wasn't held, nothing changed");
    } else {
        println!("revoked {role} from {holder}");
    }
    Ok(())
}

async fn grant_studio_role(
    state: &una_kernel::AppState,
    email: String,
    role: String,
    verify_email: bool,
) -> anyhow::Result<()> {
    let db = state.db();
    let account = account(db, email).await?;
    let mut tx = db.rw().begin().await?;
    let granted = una_acl::grant_studio_role_in(&mut tx, account.id, &role, None, None)
        .await
        .map_err(|e| match e {
            // Neither signs in nor counts as an owner: say so
            // rather than report a recovery that isn't one.
            una_core::Error::Conflict {
                reason: "account_not_active",
            } => anyhow::anyhow!(
                "account_not_active: {} is suspended or deleted, and Studio roles are \
                 given to active accounts only",
                account.email
            ),
            e => e.into(),
        })?;
    let details = serde_json::json!({ "role": role, "expires_at": null });
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "studio_role.grant",
        &account.id.to_string(),
        details,
    )
    .await?;
    if granted == una_acl::Granted::Added && role == una_acl::OWNER {
        una_acl::tell_owners_in(
            &mut tx,
            state.ids(),
            account.id,
            una_acl::OwnerChange::Added,
        )
        .await?;
    }
    tx.commit().await?;
    if verify_email {
        una_identity::mark_email_verified(db, account.id).await?;
    }
    println!("granted the Studio role {role} to {}", account.email);
    Ok(())
}

async fn revoke_studio_role(
    state: &una_kernel::AppState,
    email: String,
    role: String,
) -> anyhow::Result<()> {
    let db = state.db();
    let account = account(db, email).await?;
    let mut tx = db.rw().begin().await?;
    let held = una_acl::revoke_studio_role_in(&mut tx, account.id, &role).await?;
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "studio_role.revoke",
        &account.id.to_string(),
        serde_json::json!({ "role": role }),
    )
    .await?;
    if held && role == una_acl::OWNER {
        una_acl::tell_owners_in(
            &mut tx,
            state.ids(),
            account.id,
            una_acl::OwnerChange::Removed,
        )
        .await?;
    }
    tx.commit().await?;
    println!("revoked the Studio role {role} from {}", account.email);
    Ok(())
}

async fn password_sign_in(state: &una_kernel::AppState, switch: Switch) -> anyhow::Result<()> {
    let db = state.db();
    let mut settings = (*state.settings().get::<una_identity::SignInSettings>()).clone();
    settings.password = switch == Switch::On;
    let value = serde_json::to_value(&settings)?;
    let mut tx = db.rw().begin().await?;
    let written = state
        .settings()
        .write_json(&mut tx, "sign_in", value.clone())
        .await?;
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "settings.update",
        "sign_in",
        serde_json::json!({ "value": value }),
    )
    .await?;
    tx.commit().await?;
    written.committed();
    println!(
        "password sign-in is {}",
        if settings.password { "on" } else { "off" }
    );
    Ok(())
}

async fn clear_second_factor(state: &una_kernel::AppState, email: String) -> anyhow::Result<()> {
    let db = state.db();
    let account = account(db, email).await?;
    let mut tx = db.rw().begin().await?;
    if !una_identity::clear_second_factor_in(&mut tx, state, &account).await? {
        // Nothing changed: nothing is recorded or mailed.
        println!("{} has no second factor", account.email);
        return Ok(());
    }
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "two_factor.clear",
        &account.id.to_string(),
        serde_json::json!({}),
    )
    .await?;
    tx.commit().await?;
    println!("cleared the second factor of {}", account.email);
    Ok(())
}

async fn unlink_provider(
    state: &una_kernel::AppState,
    email: String,
    provider: String,
) -> anyhow::Result<()> {
    let db = state.db();
    let account = account(db, email).await?;
    let mut tx = db.rw().begin().await?;
    let Some(removed) =
        una_identity::external::remove_by_staff_in(&mut tx, state, account.id, &provider).await?
    else {
        // Nothing changed: nothing is recorded or mailed.
        println!("{} has no link to {provider}", account.email);
        return Ok(());
    };
    una_admin::audit_cli_in(
        &mut tx,
        state.ids(),
        "external_identity.remove",
        &account.id.to_string(),
        serde_json::json!({ "provider": provider, "last_way_in": removed.last_way_in }),
    )
    .await?;
    tx.commit().await?;
    println!("removed {}'s link to {provider}", account.email);
    if removed.last_way_in {
        println!(
            "nothing else signs the account in: its owner gets back in by a mail to its address"
        );
    }
    Ok(())
}

fn write_openapi(modules: &[Arc<dyn Module>], out: &std::path::Path) -> anyhow::Result<()> {
    let registry = Registry::build(modules)?;
    let doc = una_api::openapi(registry);
    let mut json = serde_json::to_string_pretty(&doc)?;
    json.push('\n');
    std::fs::write(out, json).with_context(|| format!("writing {}", out.display()))?;
    println!("wrote {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser, Subcommand};

    use super::{Cli, Command, Commands, Context, NoCommands};

    /// A server or a command that didn't claim its node id would share one
    /// with whatever else runs.
    #[test]
    fn a_command_takes_any_free_node_id() {
        let config = una_kernel::Config {
            node_id: Some(3),
            ..una_kernel::Config::default()
        };
        assert_eq!(super::for_command(config).node_id, None);
    }

    #[test]
    fn every_command_claims_its_node_id() {
        assert_eq!(super::options(None).ids, una_kernel::IdSource::Claimed);
        assert_eq!(
            una_kernel::KernelOptions::default().ids,
            una_kernel::IdSource::Claimed
        );
    }

    /// A site's own command, as `bin/una` adds `seed` and `import`.
    #[derive(Subcommand)]
    enum Extra {
        /// Count something.
        Count {
            #[arg(long, default_value_t = 1)]
            times: u32,
        },
    }

    impl Commands for Extra {
        async fn run(self, _: Context) -> anyhow::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_command_lines_are_well_formed() {
        Cli::<NoCommands>::command().debug_assert();
        Cli::<Extra>::command().debug_assert();
    }

    #[test]
    fn a_sites_commands_follow_the_servers() {
        let names: Vec<String> = Cli::<Extra>::command()
            .get_subcommands()
            .map(|c| c.get_name().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "serve", "worker", "migrate", "upgrade", "openapi", "routes", "dev", "new", "make",
                "skills", "docs", "admin", "jobs", "count"
            ]
        );
        let cli = Cli::<Extra>::try_parse_from(["una", "-c", "site.toml", "count", "--times", "3"])
            .unwrap();
        assert_eq!(
            cli.config.as_deref(),
            Some(std::path::Path::new("site.toml"))
        );
        assert!(matches!(
            cli.command,
            Command::Site(Extra::Count { times: 3 })
        ));
        let cli = Cli::<Extra>::try_parse_from(["una", "migrate", "--status"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Migrate {
                status: true,
                dry_run: false
            }
        ));
    }

    #[test]
    fn without_commands_of_its_own_a_site_has_only_the_servers() {
        let names: Vec<String> = Cli::<NoCommands>::command()
            .get_subcommands()
            .map(|c| c.get_name().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "serve", "worker", "migrate", "upgrade", "openapi", "routes", "dev", "new", "make",
                "skills", "docs", "admin", "jobs"
            ]
        );
        assert!(
            Cli::<NoCommands>::try_parse_from(["una", "routes", "--tag", "types", "--json"])
                .is_ok()
        );
        assert!(
            Cli::<NoCommands>::try_parse_from(["una", "dev", "--no-web", "--web-port", "5174"])
                .is_ok()
        );
        assert!(
            Cli::<NoCommands>::try_parse_from([
                "una",
                "new",
                "site",
                "my-site",
                "--with-module",
                "notes"
            ])
            .is_ok()
        );
        for made in [
            &["module", "notes"][..],
            &["migration", "notes", "titles", "--index", "notes (title)"],
            &["job", "notes", "send_reminder"],
            &["event", "notes", "item_shared"],
        ] {
            let line = ["una", "make"].iter().chain(made);
            assert!(Cli::<NoCommands>::try_parse_from(line).is_ok(), "{made:?}");
        }
        assert!(Cli::<NoCommands>::try_parse_from(["una", "upgrade", "--check"]).is_ok());
        assert!(Cli::<NoCommands>::try_parse_from(["una", "upgrade", "--check", "--json"]).is_ok());
        assert!(Cli::<NoCommands>::try_parse_from(["una", "seed"]).is_err());
        assert!(Cli::<NoCommands>::try_parse_from(["una", "worker"]).is_ok());
        assert!(
            Cli::<NoCommands>::try_parse_from(["una", "jobs", "list", "--status", "dead"]).is_ok()
        );
        assert!(Cli::<NoCommands>::try_parse_from(["una", "jobs", "retry", "--all-dead"]).is_ok());
        assert!(Cli::<NoCommands>::try_parse_from(["una", "jobs", "retry"]).is_err());
        assert!(
            Cli::<NoCommands>::try_parse_from(["una", "jobs", "retry", "123", "--all-dead"])
                .is_err()
        );
    }

    /// The way back in for a site that turned passwords off.
    #[test]
    fn password_sign_in_is_switched_on_or_off() {
        for (word, on) in [("on", true), ("off", false)] {
            let cli = Cli::<NoCommands>::try_parse_from(["una", "admin", "password-sign-in", word])
                .unwrap();
            let Command::Admin(super::AdminCommand::PasswordSignIn { switch }) = cli.command else {
                panic!("not password-sign-in");
            };
            assert_eq!(switch == super::Switch::On, on);
        }
        assert!(
            Cli::<NoCommands>::try_parse_from(["una", "admin", "password-sign-in", "maybe"])
                .is_err()
        );
    }

    /// The platform's modules come first, in the order the feature modules
    /// depend on them, and a standard site registers.
    #[test]
    fn the_standard_modules_are_the_platforms_and_then_the_features() {
        let names = |modules: Vec<std::sync::Arc<dyn una_kernel::Module>>| {
            modules
                .iter()
                .map(|m| m.manifest().name)
                .collect::<Vec<_>>()
        };
        let platform = names(super::platform_modules());
        let standard = names(super::standard_modules());
        assert_eq!(platform.len(), 17);
        #[cfg(feature = "full")]
        assert_eq!(standard.len(), 31);
        assert_eq!(standard[..17], platform[..]);
        assert!(una_kernel::Registry::build(&super::platform_modules()).is_ok());
        assert!(una_kernel::Registry::build(&super::standard_modules()).is_ok());
    }
}
