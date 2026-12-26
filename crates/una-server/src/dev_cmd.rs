//! Local developer supervisor (`una dev`):
//!
//! Runs pending migrations and the HTTP API with the background worker, builds
//! and restarts them when their sources change ([`crate::dev_watch`]), and
//! optionally supervises the local `web/` Vite dev server, which stays up
//! meanwhile. It refuses any non-local database URL unless
//! `--allow-remote-db` is explicitly passed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{Context as _, bail};
use tokio::process::{Child, Command as TokioCommand};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use una_kernel::{Config, Module, Roles};

use crate::dev_watch::{Build, Watch};

pub(crate) struct DevArgs {
    pub config: Option<PathBuf>,
    pub web_dir: Option<PathBuf>,
    pub web_port: u16,
    pub no_web: bool,
    pub no_migrate: bool,
    pub allow_remote_db: bool,
    pub no_watch: bool,
    pub features: Option<String>,
    /// Started by a watching `una dev`, which holds this one's input open
    /// for as long as it should run.
    pub supervised: bool,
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

fn spawn_web_dev(web_dir: &Path, api_bind: &str, web_port: u16) -> anyhow::Result<Child> {
    let api_url = format!("http://{api_bind}");
    info!(dir = %web_dir.display(), port = web_port, api = %api_url, "starting Vite web dev server");
    TokioCommand::new("npm")
        .current_dir(web_dir)
        .args([
            "run",
            "dev",
            "--",
            "--host",
            "localhost",
            "--port",
            &web_port.to_string(),
        ])
        .env("UNA_API", &api_url)
        .env("UNA_HTTP__PUBLIC_URL", &api_url)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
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
fn server_args(args: &DevArgs) -> Vec<OsString> {
    let mut server: Vec<OsString> = vec!["dev".into(), "--supervised".into(), "--no-web".into()];
    if let Some(config) = &args.config {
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

pub(crate) async fn run(modules: &[Arc<dyn Module>], args: DevArgs) -> anyhow::Result<()> {
    let config = crate::init(args.config.as_deref())?;
    if !args.allow_remote_db && !is_local_database_url(&config.database.url) {
        bail!(
            "`una dev` refuses to run against a non-local database URL ({}); pass --allow-remote-db to override",
            redact_url(&config.database.url)
        );
    }

    if args.supervised {
        return serve(config, modules, &args, input_ends()).await;
    }

    let mut web_child = if args.no_web {
        None
    } else if let Some(dir) = resolve_web_dir(args.web_dir.as_deref()) {
        match spawn_web_dev(&dir, &config.http.bind.to_string(), args.web_port) {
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
    if web_child.is_some() {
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
                args: server_args(&args),
                config: args.config.unwrap_or_else(|| "una.toml".into()),
            };
            watch.run(stop).await
        }
        None => serve(config, modules, &args, stop).await,
    };

    if let Some(child) = web_child.as_mut() {
        let _ = child.kill().await;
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
