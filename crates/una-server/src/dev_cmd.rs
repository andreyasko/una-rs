//! Local developer supervisor (`una dev`):
//!
//! Runs pending migrations, starts the HTTP API + background worker in-process,
//! and optionally supervises the local `web/` Vite dev server — refusing any
//! non-local database URL unless `--allow-remote-db` is explicitly passed.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{Context as _, bail};
use tokio::process::{Child, Command as TokioCommand};
use tracing::{info, warn};
use una_kernel::{Module, Roles};

pub(crate) struct DevArgs {
    pub config: Option<PathBuf>,
    pub web_dir: Option<PathBuf>,
    pub web_port: u16,
    pub no_web: bool,
    pub no_migrate: bool,
    pub allow_remote_db: bool,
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

pub(crate) async fn run(modules: &[Arc<dyn Module>], args: DevArgs) -> anyhow::Result<()> {
    let config = crate::init(args.config.as_deref())?;
    if !args.allow_remote_db && !is_local_database_url(&config.database.url) {
        bail!(
            "`una dev` refuses to run against a non-local database URL ({}); pass --allow-remote-db to override",
            redact_url(&config.database.url)
        );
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

    let result = crate::run_loaded(
        config,
        modules,
        Roles { worker: true },
        true,
        !args.no_migrate,
    )
    .await;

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
