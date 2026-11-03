//! `una`: the UNA server binary.

mod modules;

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
use una_db::Db;
use una_kernel::{Config, Kernel, KernelOptions, Registry, Roles, telemetry};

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
    Migrate,
    /// Write the OpenAPI document.
    Openapi {
        #[arg(long, short, default_value = "openapi.json")]
        out: PathBuf,
    },
    /// Operator tasks.
    #[command(subcommand)]
    Admin(AdminCommand),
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
        Command::Migrate => {
            let config = init(cli.config.as_deref())?;
            let db = Db::connect(&config.database, "una-migrate").await?;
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
        Command::Admin(command) => {
            let config = init(cli.config.as_deref())?;
            let db = Db::connect(&config.database, "una-admin").await?;
            admin(&db, command).await
        }
    }
}

fn init(path: Option<&std::path::Path>) -> anyhow::Result<Config> {
    let config = Config::load(path)?;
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
    let metrics = telemetry::install_metrics()?;
    let application_name = if http { "una-serve" } else { "una-worker" };
    let db = Db::connect(&config.database, application_name).await?;
    if migrate {
        db.migrate().await?;
    }
    let registry = Registry::build(&modules::all())?;
    let options = KernelOptions {
        clock: Some(Arc::new(SystemClock)),
        metrics: Some(metrics),
    };
    let mut kernel = Kernel::new(config.clone(), registry, db, options).await?;

    let shutdown = CancellationToken::new();
    tokio::spawn(cancel_on_signal(shutdown.clone()));
    let mut tasks = kernel.spawn(roles, shutdown.clone());

    if let Some(addr) = config.http.admin_bind {
        let admin = una_api::admin_app(kernel.state().clone());
        tasks.spawn(serve_admin(addr, admin, shutdown.clone()));
    }

    if http {
        let app = una_api::app(&mut kernel);
        let listener = TcpListener::bind(config.http.bind)
            .await
            .with_context(|| format!("binding {}", config.http.bind))?;
        info!(addr = %config.http.bind, worker = roles.worker, "serving the API");
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown.clone().cancelled_owned())
        .await?;
    } else {
        info!("worker running");
        shutdown.cancelled().await;
    }

    shutdown.cancel();
    stop(tasks).await;
    info!("stopped");
    Ok(())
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

async fn cancel_on_signal(shutdown: CancellationToken) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    info!("shutting down");
    shutdown.cancel();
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
