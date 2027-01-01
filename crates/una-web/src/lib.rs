//! The web app, served beside the API on the same origin: its shell
//! (`index.html`) for every page, its content-hashed files under
//! `/assets/`, and its other files at their own paths (`/sw.js`).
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
//! configuration; only a process that answers pages reads the build
//! ([`serve`], which `una serve` and `TestApp` call), so a worker or a
//! command never needs the files and never holds them in memory.
//! `una_api::app` mounts what was read as the API's fallback, so its
//! answers go through the same middleware stack.
//!
//! The page routes are this crate's, not modules': `Module::register`
//! stays API-only. A `Registrar` hook for page routes waits until a module
//! outside the repository needs one.
//!
//! Pages guests may see are rendered here as HTML, from the same data the
//! app reads, with meta for search engines and link previews, a sitemap,
//! `robots.txt`, redirects from UNA's addresses and purges of a CDN by tag
//! (docs/web-public.md).

mod build;
mod cdn;
mod csp;
mod embed;
mod gate;
mod messenger;
mod og;
mod public;
mod redirect;
mod seo;
mod serve;
mod settings;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use axum::Router;
use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::{AppState, Config, Manifest, Module, Registrar, SettingsGroup};
use utoipa::ToSchema;

pub use build::Build;
pub use cdn::{
    Cdn, CdnConfig, DrainPurges, EVERYTHING_AT, PagesChanged, PruneSent, Purger, announce_build,
    retire_build,
};
pub use embed::{json_script, script_json};
pub use gate::WEB_DATA;
pub use redirect::profile_url_entity;

/// The element id of the data a page for guests carries: `{ path, page }`,
/// `page` being what `GET /layout/resolve` answered a guest.
pub const PAGE_DATA: &str = "una-page";
/// The element id of the first answers the shell carries for a signed-in
/// browser: `{ path, me, page }`.
pub const FIRST_DATA: &str = "una-first";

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
    /// The pages the web app answers for signed-in members, as the
    /// layout's patterns (`/posts/{id}`); on any other page a member is
    /// sent to `neo_url`, or told the page isn't here yet
    /// (docs/web-member.md, "The gate"). Guests' pages and the app's own
    /// (sign-in, Studio) aren't gated.
    pub member_routes: Vec<String>,
    /// The other web client (NEO web), where a member on a page outside
    /// `member_routes` is sent, at the same path. Empty: nowhere.
    pub neo_url: String,
    /// The CDN guests' pages are purged from (`[web.cdn]`).
    pub cdn: CdnConfig,
}

/// The pages the app answers for members when the configuration doesn't
/// say: the feeds, the item views and each kind's list with its header's
/// tabs (web client stage 4a; a tab, `/posts/popular`, is one segment
/// deeper, as an item is),
/// notifications with their settings (4b), People and a person's or an
/// organization's page with its sections (4d, at their types' paths since
/// 4g: `/profiles/{id}` redirects to them before the gate), and groups:
/// the list, a new one, a group's sections, its invite link's landing
/// (4e) and its threads, and the threads of all of one's groups, each at
/// its own address (docs/web-member-threads.md), and the messenger: the inbox (and its search), a new
/// conversation, saved messages, a conversation and its details (4h),
/// and search, every kind under one address with `?kind=` (4j), and
/// settings: the list and its checkup, Account, Sign-in and security, and
/// `/confirm`, the mailed confirmation's link (4k); the sections 4l builds
/// join it then (docs/web-member-settings.md, "Addresses and the gate"),
/// with payments': the roles on sale and an order, where the provider sends
/// the buyer back (docs/payments.md, "The pages"), and inviting people,
/// asking for an invitation, writing to the site and an email's unsubscribe link
/// (docs/web-member-forms.md, "Forms with an outcome"), and the pages every
/// site has about itself: About, Terms and Privacy. A
/// module's own type of profile adds its paths to `[web] member_routes`
/// (docs/web-member-profiles.md, "Types of profile").
pub const MEMBER_ROUTES: &[&str] = &[
    "/",
    "/home",
    "/feed",
    "/dashboard",
    "/updates",
    "/trends",
    "/people",
    "/people/{id}",
    "/people/{id}/about",
    "/people/{id}/content",
    "/people/{id}/followers",
    "/people/{id}/following",
    "/people/{id}/friends",
    "/people/{id}/tabs/{tab}",
    "/organizations/{id}",
    "/organizations/{id}/about",
    "/organizations/{id}/content",
    "/organizations/{id}/followers",
    "/organizations/{id}/following",
    "/organizations/{id}/friends",
    "/organizations/{id}/tabs/{tab}",
    "/groups",
    "/groups/new",
    "/groups/{id}",
    "/groups/{id}/about",
    "/groups/{id}/members",
    "/groups/{id}/content",
    "/groups/{id}/tabs/{tab}",
    "/groups/{id}/edit",
    "/groups/{id}/join",
    "/groups/{id}/threads",
    "/groups/{id}/threads/{channel}",
    "/groups/{id}/threads/{channel}/{message}",
    "/threads",
    "/threads/new",
    "/threads/{id}",
    "/feed-posts/{id}",
    "/posts",
    "/posts/new",
    "/posts/{id}",
    "/posts/{id}/edit",
    "/discussions",
    "/discussions/new",
    "/discussions/{id}",
    "/discussions/{id}/edit",
    "/photos",
    "/photos/new",
    "/photos/{id}",
    "/photos/{id}/edit",
    "/videos",
    "/videos/new",
    "/videos/{id}",
    "/videos/{id}/edit",
    "/files",
    "/files/new",
    "/files/{id}",
    "/files/{id}/edit",
    "/albums",
    "/albums/new",
    "/albums/{id}",
    "/albums/{id}/edit",
    "/events",
    "/events/new",
    "/events/{id}",
    "/events/{id}/attendees",
    "/events/{id}/comments",
    "/events/{id}/edit",
    "/notifications",
    "/settings",
    "/settings/account",
    "/settings/security",
    "/settings/profiles",
    "/settings/profiles/new",
    "/settings/data",
    "/settings/privacy",
    "/settings/notifications",
    "/settings/blocked",
    "/settings/payments",
    "/payments/roles",
    "/payments/orders/{id}",
    "/invite",
    "/request-invite",
    "/contact",
    "/unsubscribe",
    "/confirm",
    "/messages",
    "/messages/new",
    "/messages/saved",
    "/messages/search",
    "/messages/{id}",
    "/messages/{id}/details",
    "/search",
    "/about",
    "/terms",
    "/privacy",
];

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: None,
            member_routes: MEMBER_ROUTES.iter().map(|r| (*r).to_owned()).collect(),
            neo_url: String::new(),
            cdn: CdnConfig::default(),
        }
    }
}

/// What search engines are told (`web` settings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct WebSettings {
    /// `/robots.txt`. The sitemap's address is added after it while the
    /// sitemap is on.
    pub robots_txt: String,
    /// Serve `/sitemap.xml`: the home page, and the items and profiles
    /// guests may see.
    pub sitemap: bool,
    /// Addresses in one sitemap of the index, up to 50,000.
    pub sitemap_urls: u32,
}

impl Default for WebSettings {
    fn default() -> Self {
        Self {
            robots_txt: "User-agent: *\nDisallow: /api/\nDisallow: /studio\nDisallow: /sign-in\n"
                .into(),
            sitemap: true,
            sitemap_urls: 50_000,
        }
    }
}

/// The longest `robots.txt`, in bytes.
const MAX_ROBOTS: usize = 64 * 1024;

impl SettingsGroup for WebSettings {
    const KEY: &'static str = "web";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if self.robots_txt.len() > MAX_ROBOTS {
            errors.push(FieldError::new("robots_txt", "too_long", "At most 64 KB."));
        }
        if !(1..=50_000).contains(&self.sitemap_urls) {
            errors.push(FieldError::new(
                "sitemap_urls",
                "out_of_range",
                "Must be 1 to 50,000.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Declares `[web]`. The build is read by [`serve`], in the processes
/// that answer pages.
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
        r.settings::<WebSettings>();
        // The app's own words (`web.*`), served with every module's in
        // `GET /i18n/{locale}`: the server sends no prose, and the app
        // words its frame, its dialogs and the problems no module words.
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.extension(|state: AppState| async move { Web::new(state.config()) });
        r.extension(|state: AppState| async move {
            Cdn::new(&state.config().section::<WebConfig>("web")?.cdn)
        });
        r.extension(|_: AppState| async move { Ok(redirect::Redirects::new()) });
        r.extension(|_: AppState| async move { Ok(seo::Held::default()) });
        r.on_change("web.redirects", |state: AppState| async move {
            state.ext::<redirect::Redirects>().clear();
            Ok(())
        });
        r.job::<DrainPurges>();
        r.job::<PruneSent>();
        r.cron("web.drain_purges", "*/10 * * * * *", DrainPurges);
        r.cron("web.prune_purges", "0 17 3 * * *", PruneSent);
        r.on::<PagesChanged, _, _>("purge", cdn::purge);
    }
}

/// This process answers pages: reads the app's build, if the
/// configuration names one, so `una_api::app` mounts it. Call it before
/// `una_api::app`. A directory that isn't a build is an error, which
/// stops the server from starting. Without [`WebModule`] it does nothing.
pub fn serve(state: &AppState) -> anyhow::Result<()> {
    match state.try_ext::<Web>() {
        Some(web) => web.load(),
        None => Ok(()),
    }
}

/// The app this process serves, once [`Web::load`] has read it.
pub struct Web {
    config: WebConfig,
    public_url: String,
    build: OnceLock<Option<Arc<Build>>>,
}

impl Web {
    /// What `config` says to serve, not yet read: this never touches the
    /// files.
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        let web = config.section::<WebConfig>("web")?;
        // Checked wherever the configuration is read: a list or an address
        // that isn't one stops every process, not only the one that serves.
        gate::Gate::new(&web, &una_kernel::ProfileTypes::default())?;
        Ok(Self {
            config: web,
            public_url: config.http.public_url.clone(),
            build: OnceLock::new(),
        })
    }

    /// Reads the build the configuration names: `[web] dir`, else the
    /// embedded one, else none. Once; a second call keeps the first's.
    pub fn load(&self) -> anyhow::Result<()> {
        if self.build.get().is_some() {
            return Ok(());
        }
        let build = if !self.config.enabled {
            None
        } else {
            match &self.config.dir {
                Some(dir) => Some(Build::from_dir(dir, &self.public_url)?),
                None => Build::embedded(&self.public_url)?,
            }
        };
        if let Some(build) = &build {
            tracing::info!(
                source = build.source(),
                build = build.tag(),
                "serving the web app"
            );
        }
        // Two loads at once read the same files; the first one set wins.
        let _ = self.build.set(build.map(Arc::new));
        Ok(())
    }

    /// Serves nothing.
    pub fn none() -> Self {
        Self::with(None)
    }

    /// Serves `build`.
    pub fn of(build: Build) -> Self {
        Self::with(Some(Arc::new(build)))
    }

    fn with(build: Option<Arc<Build>>) -> Self {
        Self {
            config: WebConfig::default(),
            public_url: String::new(),
            build: OnceLock::from(build),
        }
    }

    /// The router that answers every request the API's routes don't, or
    /// `None` when there is no app to serve or it hasn't been read. It
    /// renders guests' pages with `state`, asking the API's routes in the
    /// request's `ApiRouter` extension, which `una_api::app` adds.
    pub fn router(&self, state: AppState) -> anyhow::Result<Option<Router>> {
        match self.build.get().cloned().flatten() {
            Some(build) => Ok(Some(serve::router(build, state)?)),
            None => Ok(None),
        }
    }

    pub fn build(&self) -> Option<&Build> {
        self.build.get().and_then(|build| build.as_deref())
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
                dir: None,
                member_routes: MEMBER_ROUTES.iter().map(|r| (*r).to_owned()).collect(),
                neo_url: String::new(),
                cdn: CdnConfig::default(),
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
        let web = Web::new(&config).unwrap();
        web.load().unwrap();
        assert!(web.build().is_none());
    }

    #[test]
    fn a_gate_that_isnt_one_stops_every_process() {
        for section in [
            serde_json::json!({ "member_routes": ["posts"] }),
            serde_json::json!({ "neo_url": "javascript:alert(1)" }),
            serde_json::json!({ "neo_url": "https://neo.example/?x=1" }),
        ] {
            let mut config = Config::default();
            config.sections.insert("web".into(), section.clone());
            assert!(Web::new(&config).is_err(), "{section}");
        }
        let mut config = Config::default();
        config.sections.insert(
            "web".into(),
            serde_json::json!({ "member_routes": [], "neo_url": "https://neo.example" }),
        );
        assert!(Web::new(&config).is_ok());
    }

    #[test]
    fn a_directory_that_isnt_there_stops_the_server() {
        let mut config = Config::default();
        config.sections.insert(
            "web".into(),
            serde_json::json!({ "dir": "/nonexistent/una-web" }),
        );
        // Read only when asked to serve: a worker with the same
        // configuration starts.
        let web = Web::new(&config).unwrap();
        assert!(web.build().is_none());
        let error = web.load().err().unwrap();
        assert!(
            format!("{error:#}").contains("/nonexistent/una-web"),
            "{error:#}"
        );
    }
}
