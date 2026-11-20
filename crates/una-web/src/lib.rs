//! The web app, served beside the API on the same origin: its shell
//! (`index.html`) for every page, its content-hashed files under
//! `/assets/`, and the few files at the top of its build (`/sw.js`).
//!
//! The app is a build of `web/` (Solid, made by Vite): static files, so no
//! Node runs in production. They come from one of two places, read once
//! when the server starts:
//!
//! - built into the binary, with the `embed` feature, which the release
//!   image turns on (`include_dir!` of `web/dist`);
//! - a directory, `[web] dir`, which is how a site ships a build of its own
//!   and wins over the embedded one.
//!
//! With neither, nothing is mounted and every path outside the API answers
//! as it did before: a problem `404`. [`WebModule`] declares the
//! configuration and loads the build; `una_api::app` mounts it as the
//! API's fallback, so its answers go through the same middleware stack.
//!
//! The page routes are this crate's, not modules': `Module::register`
//! stays API-only. A `Registrar` hook for page routes waits until a module
//! outside the repository needs one.

mod build;
mod csp;
mod embed;
mod serve;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use serde::{Deserialize, Serialize};
use una_kernel::{AppState, Config, Manifest, Module, Registrar};

pub use build::Build;
pub use embed::{json_script, script_json};

/// Paths the server answers itself, whatever the app's router would make
/// of them: the API, its reference and the probes. A path is the server's
/// when it is one of these or starts with one and a `/`. Everything else a
/// browser asks for with GET or HEAD is the app's.
pub const SERVER_PATHS: &[&str] = &["/api", "/docs", "/healthz", "/readyz"];

/// Whether `path` belongs to the server rather than the app.
pub fn is_server_path(path: &str) -> bool {
    SERVER_PATHS.iter().any(|owned| {
        path.strip_prefix(owned)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// The `[web]` section of `una.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebConfig {
    /// Serve the web app, when there is one to serve. Off, paths outside
    /// the API answer `404` even in a binary that embeds the app.
    pub enabled: bool,
    /// A build of the app (what `vite build` writes) to serve instead of
    /// the one built into the binary. Relative to the working directory.
    pub dir: Option<PathBuf>,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: None,
        }
    }
}

/// Declares `[web]` and loads the app's build when the server starts.
pub struct WebModule;

impl Module for WebModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "web",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.config::<WebConfig>("web");
        r.extension(|state: AppState| async move { Web::load(state.config()) });
    }
}

/// The app this process serves, if any.
pub struct Web {
    build: Option<Arc<Build>>,
}

impl Web {
    /// The build `config` names: `[web] dir`, else the embedded one, else
    /// none. A directory that isn't a build stops the server from starting.
    pub fn load(config: &Config) -> anyhow::Result<Self> {
        let web = config.section::<WebConfig>("web")?;
        if !web.enabled {
            return Ok(Self::none());
        }
        let public_url = &config.http.public_url;
        let build = match &web.dir {
            Some(dir) => Some(Build::from_dir(dir, public_url)?),
            None => Build::embedded(public_url)?,
        };
        if let Some(build) = &build {
            tracing::info!(
                source = build.source(),
                build = build.tag(),
                "serving the web app"
            );
        }
        Ok(Self {
            build: build.map(Arc::new),
        })
    }

    /// Serves nothing.
    pub fn none() -> Self {
        Self { build: None }
    }

    /// Serves `build`.
    pub fn of(build: Build) -> Self {
        Self {
            build: Some(Arc::new(build)),
        }
    }

    /// The router that answers every request the API's routes don't, or
    /// `None` when there is no app to serve.
    pub fn router(&self) -> Option<Router> {
        self.build.clone().map(serve::router)
    }

    pub fn build(&self) -> Option<&Build> {
        self.build.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_paths_are_its_own_and_no_others() {
        for path in [
            "/api",
            "/api/",
            "/api/v1/nothing",
            "/api/v2",
            "/docs",
            "/docs/x",
            "/healthz",
            "/readyz",
        ] {
            assert!(is_server_path(path), "{path}");
        }
        for path in ["/", "/apis", "/api-docs", "/healthzz", "/posts/1", "/docsy"] {
            assert!(!is_server_path(path), "{path}");
        }
    }

    #[test]
    fn the_app_is_served_by_default() {
        assert_eq!(
            WebConfig::default(),
            WebConfig {
                enabled: true,
                dir: None
            }
        );
    }

    #[test]
    fn switched_off_nothing_is_mounted() {
        let mut config = Config::default();
        config.sections.insert(
            "web".into(),
            serde_json::json!({ "enabled": false, "dir": "/nonexistent" }),
        );
        assert!(Web::load(&config).unwrap().router().is_none());
    }

    #[test]
    fn a_directory_that_isnt_there_stops_the_server() {
        let mut config = Config::default();
        config.sections.insert(
            "web".into(),
            serde_json::json!({ "dir": "/nonexistent/una-web" }),
        );
        let error = Web::load(&config).err().unwrap();
        assert!(
            format!("{error:#}").contains("/nonexistent/una-web"),
            "{error:#}"
        );
    }
}
