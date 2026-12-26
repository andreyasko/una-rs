//! Local developer supervisor (`una dev`):
//!
//! Runs pending migrations and the HTTP API with the background worker, builds
//! and restarts them when their sources change ([`crate::dev_watch`]), and
//! optionally supervises the local `web/` Vite dev server, which stays up
//! meanwhile. It refuses any non-local database URL unless
//! `--allow-remote-db` is explicitly passed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, bail};
use tokio::process::Command as TokioCommand;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use una_kernel::{Config, Module, Roles};

use crate::dev_watch::{Build, Held, Watch};

#[derive(clap::Args)]
pub(crate) struct DevArgs {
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
    // Started by a watching `una dev`, which holds this one's input open for
    // as long as it should run.
    #[arg(long, hide = true)]
    supervised: bool,
}

/// Checks whether a PostgreSQL connection URL targets a local machine
/// (`localhost`, `127.0.0.1`, `::1`, or a local Unix socket with no host).
pub(crate) fn is_local_database_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed
        .strip_prefix("postgres://")
        .or_else(|| trimmed.strip_prefix("postgresql://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if host_port.is_empty() {
        // Local Unix domain socket URL (e.g. `postgres:///una`).
        return true;
    }
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | ""
    )
}

fn resolve_web_dir(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = explicit {
        return Some(dir.to_path_buf());
    }
    let candidate = PathBuf::from("web");
    if candidate.join("package.json").is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Vite, for as long as `una dev` runs. It doesn't stop when its input ends,
/// and killing npm leaves it running, so a shell waits for that end and then
/// asks npm to stop, which passes it on.
const WEB_DEV: &str = r#"npm run dev -- --host localhost --port "$0" & cat; kill $!"#;

fn start_web_dev(web_dir: &Path, api_bind: &str, web_port: u16) -> anyhow::Result<Held> {
    let api_url = format!("http://{api_bind}");
    info!(dir = %web_dir.display(), port = web_port, api = %api_url, "starting Vite web dev server");
    let mut command = TokioCommand::new("sh");
    command
        .current_dir(web_dir)
        .args(["-c", WEB_DEV, &web_port.to_string()])
        .env("UNA_API", &api_url)
        .env("UNA_HTTP__PUBLIC_URL", &api_url);
    Held::start(&mut command)
        .with_context(|| format!("starting `npm run dev` in {}", web_dir.display()))
}

/// The server as this process, until `stop` or a signal.
async fn serve(
    config: Config,
    modules: &[Arc<dyn Module>],
    args: &DevArgs,
    stop: CancellationToken,
) -> anyhow::Result<()> {
    let roles = Roles { worker: true };
    crate::run_loaded(config, modules, roles, true, !args.no_migrate, stop).await
}

/// How to build this binary again; none, saying why, when it can't be.
async fn build(args: &DevArgs) -> Option<(PathBuf, Build)> {
    if args.no_watch {
        return None;
    }
    let found = async {
        let exe = std::env::current_exe()?;
        let build = Build::of(&exe, std::env::current_dir()?, args.features.clone()).await?;
        anyhow::Ok((exe, build))
    };
    found
        .await
        .inspect_err(|e| println!("  Not watching for changes: {e:#}"))
        .ok()
}

/// What a watching `una dev` starts the server with.
fn server_args(config: Option<&Path>, args: &DevArgs) -> Vec<OsString> {
    let mut server: Vec<OsString> = vec!["dev".into(), "--supervised".into(), "--no-web".into()];
    if let Some(config) = config {
        server.extend(["--config".into(), config.into()]);
    }
    if args.no_migrate {
        server.push("--no-migrate".into());
    }
    if args.allow_remote_db {
        server.push("--allow-remote-db".into());
    }
    server
}

/// Cancelled when this process's input ends: `una dev` stopped the server,
/// or is gone.
fn input_ends() -> CancellationToken {
    let ended = CancellationToken::new();
    std::thread::spawn({
        let ended = ended.clone();
        move || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            ended.cancel();
        }
    });
    ended
}

pub(crate) async fn run(
    modules: &[Arc<dyn Module>],
    config_file: Option<PathBuf>,
    args: DevArgs,
) -> anyhow::Result<()> {
    let config = crate::init(config_file.as_deref())?;
    if !args.allow_remote_db && !is_local_database_url(&config.database.url) {
        bail!(
            "`una dev` refuses to run against a non-local database URL ({}); pass --allow-remote-db to override",
            redact_url(&config.database.url)
        );
    }

    if args.supervised {
        return serve(config, modules, &args, input_ends()).await;
    }

    let web = if args.no_web {
        None
    } else if let Some(dir) = resolve_web_dir(args.web_dir.as_deref()) {
        match start_web_dev(&dir, &config.http.bind.to_string(), args.web_port) {
            Ok(child) => Some(child),
            Err(err) => {
                warn!(error = %err, "continuing without Vite dev server");
                None
            }
        }
    } else {
        None
    };

    println!("una dev running:");
    println!("  API + worker: http://{}", config.http.bind);
    if web.is_some() {
        println!("  Web + Studio: http://localhost:{}", args.web_port);
    }

    let stop = CancellationToken::new();
    let result = match build(&args).await {
        Some((exe, build)) => {
            println!(
                "  Watching: {} is built and started again on a change",
                build.bin
            );
            crate::cancel_on_signal(stop.clone());
            let watch = Watch {
                build,
                exe,
                args: server_args(config_file.as_deref(), &args),
                config: config_file.unwrap_or_else(|| "una.toml".into()),
            };
            watch.run(stop).await
        }
        None => serve(config, modules, &args, stop).await,
    };

    if let Some(web) = web {
        web.stop().await;
    }
    result
}

fn redact_url(url: &str) -> String {
    if let Some((scheme_and_creds, rest)) = url.split_once('@') {
        let scheme = scheme_and_creds.split("://").next().unwrap_or("postgres");
        format!("{scheme}://***@{rest}")
    } else {
        url.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_non_local_database_urls() {
        assert!(is_local_database_url(
            "postgres://una:una@localhost:55432/una"
        ));
        assert!(is_local_database_url("postgresql://una@127.0.0.1:5432/una"));
        assert!(is_local_database_url("postgres://una@[::1]:5432/una"));
        assert!(is_local_database_url("postgres:///una"));

        assert!(!is_local_database_url(
            "postgres://una:secret@db.prod.example.com:5432/una"
        ));
        assert!(!is_local_database_url(
            "postgres://una:secret@10.0.0.5:5432/una"
        ));
        assert!(!is_local_database_url("mysql://localhost/una"));
        assert_eq!(
            redact_url("postgres://una:supersecret@db.prod.example.com/una"),
            "postgres://***@db.prod.example.com/una"
        );
    }
}
