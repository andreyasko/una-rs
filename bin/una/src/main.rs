//! `una`: the UNA server binary.

mod modules;
mod seed;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use una_core::SystemClock;
use una_db::{Db, MigrationState, MigrationStatus};
use una_kernel::{Config, IdSource, Kernel, KernelOptions, Registry, Roles, telemetry};

const SHUTDOWN_GRACE: Duration = Duration::from_secs(35);

#[derive(Parser)]
#[command(name = "una", version, about = "UNA community platform server")]
struct Cli {
    /// Configuration file. Defaults to `una.toml` when it exists.
    #[arg(long, short, global = true, env = "UNA_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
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
    /// Write the OpenAPI document.
    Openapi {
        #[arg(long, short, default_value = "openapi.json")]
        out: PathBuf,
    },
    /// Operator tasks.
    #[command(subcommand)]
    Admin(AdminCommand),
    /// Fill the database with synthetic people, follows, groups and posts,
    /// for load tests. Every password is `password`.
    Seed {
        #[arg(long, default_value_t = 10_000)]
        people: i64,
        /// Follows per person, skewed towards a few popular profiles.
        #[arg(long, default_value_t = 30)]
        follows: i64,
        /// Feed posts per person.
        #[arg(long, default_value_t = 5)]
        posts: i64,
        #[arg(long, default_value_t = 100)]
        groups: i64,
    },
    /// Import a UNA site's database. Safe to run again: later runs bring
    /// over what was added or changed since.
    Import {
        /// The UNA database, `mysql://user:password@host:port/database`.
        #[arg(long, env = "UNA_IMPORT_SOURCE")]
        source: String,
        /// Read everything, and remove what the source no longer has.
        #[arg(long)]
        full: bool,
        /// UNA's `storage/` directory, for the files of photos, videos,
        /// files and albums.
        #[arg(long, env = "UNA_IMPORT_FILES")]
        files: Option<std::path::PathBuf>,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
        /// Leave fan-out into home feeds to a running `una worker`.
        #[arg(long)]
        no_drain: bool,
    },
}

#[derive(Subcommand)]
enum AdminCommand {
    /// Give an account a role, for example the first `admin`.
    GrantRole {
        email: String,
        role: String,
        /// Also mark the account's email as verified.
        #[arg(long)]
        verify_email: bool,
    },
    /// Take a role away from an account.
    RevokeRole { email: String, role: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Openapi { out } => write_openapi(&out),
        Command::Migrate { status, dry_run } => {
            let config = init(cli.config.as_deref())?;
            let db = Db::connect(&config.database, "una-migrate").await?;
            if status {
                return migration_status(&db).await;
            }
            if dry_run {
                return migration_plan(&db).await;
            }
            db.migrate().await?;
            info!("migrations applied");
            Ok(())
        }
        Command::Serve {
            with_worker,
            migrate,
        } => {
            run(
                cli.config.as_deref(),
                Roles {
                    worker: with_worker,
                },
                true,
                migrate,
            )
            .await
        }
        Command::Worker => run(cli.config.as_deref(), Roles { worker: true }, false, false).await,
        Command::Seed {
            people,
            follows,
            posts,
            groups,
        } => {
            let kernel = tool_kernel(cli.config.as_deref(), "una-seed").await?;
            let options = seed::SeedOptions {
                people,
                follows,
                posts,
                groups,
            };
            let seeded = seed::seed(kernel.state(), &options).await;
            kernel.release_node().await;
            seeded
        }
        Command::Import {
            source,
            full,
            files,
            json,
            no_drain,
        } => {
            let options = una_importer::Options {
                source,
                full,
                files,
            };
            import(cli.config.as_deref(), options, json, no_drain).await
        }
        Command::Admin(command) => {
            let config = init(cli.config.as_deref())?;
            let db = Db::connect(&config.database, "una-admin").await?;
            admin(&db, command).await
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

async fn run(
    path: Option<&std::path::Path>,
    roles: Roles,
    http: bool,
    migrate: bool,
) -> anyhow::Result<()> {
    let config = init(path)?;
    info!(
        version = una_api::VERSION,
        commit = una_api::commit().unwrap_or("unknown"),
        "starting"
    );
    let metrics = telemetry::install_metrics()?;
    let application_name = if http { "una-serve" } else { "una-worker" };
    let db = Db::connect(&config.database, application_name).await?;
    if migrate {
        db.migrate().await?;
    }
    let registry = Registry::build(&modules::all())?;
    let options = options(Some(metrics));
    let mut kernel = Kernel::new(config.clone(), registry, db, options).await?;

    // Built before jobs start, also in workers: jobs call the API in-process
    // (agents' tools).
    let app = una_api::app(&mut kernel);

    let shutdown = CancellationToken::new();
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
        tasks.spawn(serve_admin(addr, admin, shutdown.clone()));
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
    // Last: what was still draining needed ids until now.
    let node = kernel.node_status();
    kernel.release_node().await;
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
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown.cancelled_owned())
    .await?;
    Ok(())
}

async fn import(
    path: Option<&std::path::Path>,
    options: una_importer::Options,
    json: bool,
    no_drain: bool,
) -> anyhow::Result<()> {
    let kernel = tool_kernel(path, "una-import").await?;
    let imported = import_with(&kernel, &options, json, no_drain).await;
    kernel.release_node().await;
    imported
}

async fn import_with(
    kernel: &Kernel,
    options: &una_importer::Options,
    json: bool,
    no_drain: bool,
) -> anyhow::Result<()> {
    let report = una_importer::run(kernel.state(), options).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{report}");
    }
    if !no_drain {
        info!("filling home feeds");
        let ran = kernel.run_pending().await?;
        info!(jobs = ran, "home feeds filled");
    }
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

async fn migration_status(db: &Db) -> anyhow::Result<()> {
    let status = db.migration_status().await?;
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

async fn migration_plan(db: &Db) -> anyhow::Result<()> {
    let status = db.migration_status().await?;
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
async fn tool_kernel(path: Option<&std::path::Path>, name: &str) -> anyhow::Result<Kernel> {
    let config = for_command(init(path)?);
    let db = Db::connect(&config.database, name).await?;
    let registry = Registry::build(&modules::all())?;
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

async fn serve_admin(addr: SocketAddr, app: axum::Router, shutdown: CancellationToken) {
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(e) => {
            warn!(%addr, error = %e, "admin listener unavailable; metrics won't be served");
            return;
        }
    };
    info!(%addr, "serving metrics");
    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await
    {
        warn!(error = %e, "admin listener failed");
    }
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

async fn admin(db: &Db, command: AdminCommand) -> anyhow::Result<()> {
    let account = |email: String| async move {
        una_identity::find_account_by_email(db, &email)
            .await?
            .with_context(|| format!("no account uses {email}"))
    };
    match command {
        AdminCommand::GrantRole {
            email,
            role,
            verify_email,
        } => {
            let account = account(email).await?;
            una_acl::assign_role(db, account.id, &role, None, None).await?;
            if verify_email {
                una_identity::mark_email_verified(db, account.id).await?;
            }
            println!("granted {role} to {}", account.email);
        }
        AdminCommand::RevokeRole { email, role } => {
            let account = account(email).await?;
            una_acl::revoke_role(db, account.id, &role).await?;
            println!("revoked {role} from {}", account.email);
        }
    }
    Ok(())
}

fn write_openapi(out: &std::path::Path) -> anyhow::Result<()> {
    let registry = Registry::build(&modules::all())?;
    let doc = una_api::openapi(registry);
    let mut json = serde_json::to_string_pretty(&doc)?;
    json.push('\n');
    std::fs::write(out, json).with_context(|| format!("writing {}", out.display()))?;
    println!("wrote {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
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

    /// The documents carry the release's version: `openapi.json` is
    /// generated with it, `docs/realtime.asyncapi.yaml` is written by hand.
    #[test]
    fn documents_carry_the_workspace_version() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = una_api::openapi(registry);
        assert_eq!(doc["info"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(doc["info"]["version"], una_api::VERSION);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let asyncapi = std::fs::read_to_string(root.join("docs/realtime.asyncapi.yaml")).unwrap();
        assert!(
            asyncapi.contains(&format!("\n  version: {}\n", env!("CARGO_PKG_VERSION"))),
            "docs/realtime.asyncapi.yaml: info.version is not the workspace version"
        );
    }

    /// Every `$ref` in the API document points at a schema it defines;
    /// client generators refuse documents that don't.
    #[test]
    fn openapi_references_resolve() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = serde_json::to_value(una_api::openapi(registry)).unwrap();
        let defined: std::collections::HashSet<String> = doc["components"]["schemas"]
            .as_object()
            .map(|s| s.keys().cloned().collect())
            .unwrap_or_default();
        let text = doc.to_string();
        let missing: Vec<&str> = text
            .split("\"#/components/schemas/")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .filter(|name| !defined.contains(*name))
            .collect();
        assert!(missing.is_empty(), "undefined schemas: {missing:?}");
    }

    /// Every block type in `x-una-blocks` names a GET route of the document,
    /// so clients can type block data from it.
    #[test]
    fn block_endpoints_are_documented() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = serde_json::to_value(una_api::openapi(registry)).unwrap();
        let blocks = doc["x-una-blocks"].as_object().unwrap();
        assert!(!blocks.is_empty());
        for (kind, block) in blocks {
            let endpoint = block["endpoint"].as_str().unwrap();
            assert!(
                doc["paths"][endpoint]["get"].is_object(),
                "{kind}: no GET {endpoint}"
            );
        }
    }

    /// No two `ToSchema` types share a schema name. utoipa keeps one of
    /// them silently, so the other's routes are documented with the wrong
    /// shape. Rename one with `#[schema(as = …)]`.
    #[test]
    fn schema_names_are_unique() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut seen: std::collections::HashMap<String, String> = Default::default();
        let mut clashes = Vec::new();
        for dir in ["crates", "modules", "bin"] {
            for file in rust_files(&root.join(dir)) {
                let text = std::fs::read_to_string(&file).unwrap();
                for name in schema_names(&text) {
                    let at = file.strip_prefix(&root).unwrap().display().to_string();
                    if let Some(first) = seen.insert(name.clone(), at.clone()) {
                        clashes.push(format!("{name}: {first} and {at}"));
                    }
                }
            }
        }
        assert!(clashes.is_empty(), "schema names used twice: {clashes:#?}");
    }

    /// Every problem `code` the source returns is in `una_api::PROBLEM_CODES`,
    /// so the document's `ProblemCode` enum names all of them. Codes passed
    /// through a variable aren't seen; list those by hand.
    #[test]
    fn problem_codes_are_listed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut missing = std::collections::BTreeSet::new();
        for dir in ["crates", "modules", "bin"] {
            for file in rust_files(&root.join(dir)) {
                let text = std::fs::read_to_string(&file).unwrap();
                for code in problem_codes(&text) {
                    if !una_api::PROBLEM_CODES.contains(&code.as_str()) {
                        missing.insert(code);
                    }
                }
            }
        }
        assert!(missing.is_empty(), "add to PROBLEM_CODES: {missing:?}");
    }

    /// The socket's own error codes and close codes are published in
    /// `docs/realtime.asyncapi.yaml` exactly as the server has them, so a
    /// client written from the document knows every one.
    #[test]
    fn realtime_codes_are_published() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/realtime.asyncapi.yaml");
        let document = std::fs::read_to_string(path).unwrap();
        // The values of a schema's `enum`, one `- value` line each.
        let listed = |schema: &str| -> std::collections::BTreeSet<String> {
            let (_, after) = document
                .split_once(&format!("\n    {schema}:\n"))
                .unwrap_or_else(|| panic!("{schema} is missing from the AsyncAPI document"));
            let (_, values) = after.split_once("enum:\n").unwrap();
            values
                .lines()
                .map_while(|line| line.trim().strip_prefix("- "))
                .map(|value| value.trim().to_owned())
                .collect()
        };
        let errors: std::collections::BTreeSet<String> = una_realtime::ERROR_CODES
            .iter()
            .map(|code| (*code).to_owned())
            .collect();
        assert_eq!(listed("RealtimeErrorCode"), errors);
        let closes: std::collections::BTreeSet<String> = una_realtime::CLOSE_CODES
            .iter()
            .map(u16::to_string)
            .collect();
        assert_eq!(listed("RealtimeCloseCode"), closes);
        // Each close code is explained where clients read about closing.
        for code in &closes {
            assert!(
                document.contains(&format!("| `{code}` |")),
                "say what close code {code} means under \"Close codes\""
            );
        }
    }

    /// Types in the API document send every `Option` field, as `null` when
    /// there's nothing, so a client can tell "nothing" from "not included"
    /// by the schema alone: the document marks those fields required. Only
    /// empty lists and default designs may be left out.
    #[test]
    fn documented_options_are_always_sent() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut skipped = Vec::new();
        for dir in ["crates", "modules", "bin"] {
            for file in rust_files(&root.join(dir)) {
                let text = std::fs::read_to_string(&file).unwrap();
                let lines: Vec<&str> = text.lines().collect();
                for (at, line) in lines.iter().enumerate() {
                    if !line.contains("skip_serializing_if") {
                        continue;
                    }
                    let field = lines[at + 1..]
                        .iter()
                        .find(|l| !l.trim_start().starts_with("#["))
                        .unwrap_or(&"");
                    let derive = lines[..at]
                        .iter()
                        .rev()
                        .find(|l| l.contains("#[derive("))
                        .unwrap_or(&"");
                    if field.contains(": Option<") && derive.contains("ToSchema") {
                        skipped.push(format!("{}:{}", file.display(), at + 1));
                    }
                }
            }
        }
        assert!(
            skipped.is_empty(),
            "an `Option` field of a documented type skips serializing; send `null` instead: {skipped:#?}"
        );
    }

    /// The literal codes in `text`: the reasons given to `forbidden`,
    /// `conflict`, `unauthenticated_because` and `taken`, and the codes of
    /// `ApiError::new(StatusCode::…, "…")`.
    fn problem_codes(text: &str) -> Vec<String> {
        let mut codes = Vec::new();
        let literal = |rest: &str| -> Option<String> {
            let rest = rest.trim_start().strip_prefix('"')?;
            let code = rest.split('"').next()?;
            code.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                .then(|| code.to_owned())
        };
        for call in [
            "forbidden(",
            "conflict(",
            "unauthenticated_because(",
            "reason: ",
        ] {
            for (at, _) in text.match_indices(call) {
                codes.extend(literal(&text[at + call.len()..]));
            }
        }
        for (at, _) in text.match_indices("taken(") {
            let rest = &text[at + "taken(".len()..];
            if let Some((_, after)) = rest.split_once(',') {
                codes.extend(literal(after));
            }
        }
        for (at, _) in text.match_indices("StatusCode::") {
            let rest = &text[at + "StatusCode::".len()..];
            let name_len = rest
                .find(|c: char| !c.is_ascii_uppercase() && c != '_')
                .unwrap_or(0);
            if let Some(after) = rest[name_len..].trim_start().strip_prefix(',') {
                codes.extend(literal(after));
            }
        }
        codes
    }

    fn rust_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path
                    .file_name()
                    .is_some_and(|n| n != "target" && n != "tests")
                {
                    out.extend(rust_files(&path));
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
        out
    }

    /// The schema name of each type deriving `ToSchema` in `text`: its
    /// `#[schema(as = …)]` name, or the type's own.
    fn schema_names(text: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut pending = false;
        let mut renamed = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with("#[derive(") && line.contains("ToSchema") {
                pending = true;
                renamed = None;
            } else if pending && line.starts_with("#[schema(as = ") {
                renamed = line["#[schema(as = ".len()..]
                    .split(')')
                    .next()
                    .map(str::to_owned);
            } else if pending && !line.starts_with("#[") && !line.starts_with("///") {
                let item = line
                    .trim_start_matches("pub ")
                    .trim_start_matches("pub(crate) ");
                let ident = item
                    .strip_prefix("struct ")
                    .or_else(|| item.strip_prefix("enum "))
                    .and_then(|rest| {
                        rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                    });
                if let Some(ident) = ident {
                    names.push(renamed.take().unwrap_or_else(|| ident.to_owned()));
                }
                pending = false;
            }
        }
        names
    }
}
