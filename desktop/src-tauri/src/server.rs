//! Which una-rs server the app shows (docs/desktop.md, "Reaching a server"). The window loads the server's own
//! pages, so the web app is the server's build, its session is the server's cookie in the system web view's store,
//! and its service worker opens it offline, as in a browser. Only that origin is granted the store's commands.
//!
//! The server is, first found: `--server <url>` on the command line, `UNA_SERVER_URL`, or the one chosen in the
//! app (saved as `server.json` in its configuration directory). With none, the app shows its own page to choose.
use std::path::Path;

use url::Url;

/// A server's origin: scheme, host and port, nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server(Url);

impl Server {
    /// An `http` or `https` origin from what someone typed: a path, query or fragment is dropped, and anything but
    /// a web address refused. `localhost:8093` is taken as `http://localhost:8093`.
    pub fn parse(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        let with_scheme = if typed.contains("://") {
            typed.to_owned()
        } else {
            format!("http://{typed}")
        };
        let url = Url::parse(&with_scheme).ok()?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
            return None;
        }
        if !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        Url::parse(&url.origin().ascii_serialization())
            .ok()
            .map(Self)
    }

    /// The origin, as `http://localhost:8093` (no trailing slash).
    pub fn origin(&self) -> String {
        self.0.origin().ascii_serialization()
    }

    /// The server's home page, which the window opens.
    pub fn home(&self) -> Url {
        self.0.clone()
    }

    /// What the capability for its pages matches: every page of that origin.
    pub fn pages(&self) -> String {
        format!("{}/*", self.origin())
    }

    /// Whether `url` is one of the server's pages.
    pub fn owns(&self, url: &Url) -> bool {
        url.origin() == self.0.origin()
    }

    /// A directory name for this server's stores: account ids are a server's own, so two servers' never mix. The
    /// scheme, the host and the port, apart by `_`, which no scheme or host name has (an IPv6 address's `[`, `]` and
    /// `:` become `_` too, which only another IPv6 address could meet).
    pub fn key(&self) -> String {
        let host = self
            .0
            .host_str()
            .unwrap_or_default()
            .replace(['[', ']', ':'], "_");
        let port = self.0.port_or_known_default().unwrap_or_default();
        format!("{}_{host}_{port}", self.0.scheme())
    }

    /// The page an `una-rs:` link names on this server (`una-rs://open/notifications`,
    /// `una-rs://auth/callback?code=...`, `una-rs:/people/5`): its path and query on this
    /// origin, never another's. A link with none opens the home.
    pub fn link(&self, link: &Url) -> Option<Url> {
        if link.scheme() != "una-rs" {
            return None;
        }
        let path = match link.host_str() {
            Some("open") | None => link.path().trim_start_matches('/').to_owned(),
            Some("auth") => {
                let rest = link.path().trim_start_matches('/');
                if rest.is_empty() {
                    return None;
                }
                format!("auth/external/{rest}")
            }
            Some(_) => return None,
        };
        let mut target = self.0.clone();
        target.set_path(&format!("/{path}"));
        target.set_query(link.query());
        target.set_fragment(None);
        self.owns(&target).then_some(target)
    }

    /// Resolves a relative `/auth/...` path on this server's origin for opening in the
    /// system browser (OAuth / passkey / external sign-in). Rejects cross-origin URLs,
    /// scheme-relative paths, parent directory traversal, and non-auth paths.
    pub fn external_sign_in_url(&self, path: &str) -> Option<Url> {
        let trimmed = path.trim();
        if !trimmed.starts_with("/auth/") || trimmed.starts_with("//") || trimmed.contains("..") {
            return None;
        }
        let target = self.0.join(trimmed).ok()?;
        (self.owns(&target) && target.path().starts_with("/auth/")).then_some(target)
    }
}

/// The command line to start the app again with `server`: what it was started with, its `--server` replaced.
pub fn restart_args(args: &[std::ffi::OsString], server: &Server) -> Vec<std::ffi::OsString> {
    let mut kept = Vec::with_capacity(args.len() + 2);
    let mut skip = false;
    for (i, arg) in args.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        if i > 0 && arg == "--server" {
            skip = true;
            continue;
        }
        if i > 0 && arg.to_string_lossy().starts_with("--server=") {
            continue;
        }
        kept.push(arg.clone());
    }
    kept.push("--server".into());
    kept.push(server.origin().into());
    kept
}

/// The server chosen in the app, kept in `server.json` beside the app's other settings.
pub fn saved(config_dir: &Path) -> Option<Server> {
    let text = std::fs::read_to_string(config_dir.join("server.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Server::parse(value.get("url")?.as_str()?)
}

pub fn save(config_dir: &Path, server: &Server) -> std::io::Result<()> {
    std::fs::create_dir_all(config_dir)?;
    let text = serde_json::json!({ "url": server.origin() }).to_string();
    std::fs::write(config_dir.join("server.json"), text)
}

/// The server to show: the command line's, the environment's, or the one saved.
pub fn chosen(args: &[String], env: Option<String>, config_dir: &Path) -> Option<Server> {
    let from_args = args
        .windows(2)
        .find(|w| w[0] == "--server")
        .map(|w| w[1].clone())
        .or_else(|| {
            args.iter()
                .find_map(|a| a.strip_prefix("--server=").map(str::to_owned))
        });
    from_args
        .or(env)
        .and_then(|typed| Server::parse(&typed))
        .or_else(|| saved(config_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_address_is_an_origin() {
        let s = Server::parse("localhost:8093").expect("parsed");
        assert_eq!(s.origin(), "http://localhost:8093");
        assert_eq!(s.pages(), "http://localhost:8093/*");
        assert_eq!(s.home().as_str(), "http://localhost:8093/");
        let s = Server::parse(" https://una.example/some/page?x=1#y ").expect("parsed");
        assert_eq!(s.origin(), "https://una.example");
        assert_eq!(s.key(), "https_una.example_443");
        let key = |a: &str| Server::parse(a).expect("parsed").key();
        assert_eq!(key("http://127.0.0.1:8480"), "http_127.0.0.1_8480");
        assert_eq!(key("http://localhost:8093"), "http_localhost_8093");
        assert_ne!(key("http://a-b.example"), key("http://a.b.example"));
        assert_ne!(key("http://example"), key("https://example"));
        assert_eq!(key("http://[::1]:8480"), "http____1__8480");
        for bad in [
            "",
            "ftp://x",
            "javascript:alert(1)",
            "file:///etc",
            "http://",
            "http://u:p@host",
        ] {
            assert_eq!(Server::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_link_opens_a_page_of_the_server_alone() {
        let s = Server::parse("http://localhost:8093").expect("parsed");
        let open = |l: &str| s.link(&Url::parse(l).expect("url")).map(|u| u.to_string());
        assert_eq!(
            open("una-rs://open/notifications").as_deref(),
            Some("http://localhost:8093/notifications")
        );
        assert_eq!(
            open("una-rs:/people/5?tab=posts").as_deref(),
            Some("http://localhost:8093/people/5?tab=posts")
        );
        assert_eq!(
            open("una-rs://open").as_deref(),
            Some("http://localhost:8093/")
        );
        assert_eq!(
            open("una-rs://open//evil.example/x").as_deref(),
            Some("http://localhost:8093/evil.example/x"),
            "a path that looks like another host stays a path here"
        );
        assert_eq!(
            open("una-rs://auth/callback?code=xyz&state=s1").as_deref(),
            Some("http://localhost:8093/auth/external/callback?code=xyz&state=s1")
        );
        assert_eq!(open("una-rs://auth"), None);
        assert_eq!(open("una-rs://evil.example/x"), None);
        assert_eq!(open("https://evil.example/x"), None);
    }

    #[test]
    fn external_sign_in_url_only_allows_same_origin_auth_paths() {
        let s = Server::parse("https://una.example").expect("parsed");
        assert_eq!(
            s.external_sign_in_url("/auth/external/apple/start?client=desktop")
                .map(|u| u.to_string())
                .as_deref(),
            Some("https://una.example/auth/external/apple/start?client=desktop")
        );
        for bad in [
            "",
            "/messages",
            "//evil.example/auth/login",
            "https://evil.example/auth/login",
            "/auth/../settings",
            "javascript:alert(1)",
        ] {
            assert_eq!(s.external_sign_in_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_server_chosen_in_the_app_replaces_the_one_started_with() {
        let args = |a: &[&str]| a.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let s = Server::parse("http://new:1").expect("parsed");
        assert_eq!(
            restart_args(&args(&["app"]), &s),
            args(&["app", "--server", "http://new:1"])
        );
        assert_eq!(
            restart_args(
                &args(&["app", "--server", "http://old:2", "--x", "--server=old:3"]),
                &s
            ),
            args(&["app", "--x", "--server", "http://new:1"])
        );
    }

    #[test]
    fn the_command_line_comes_before_the_environment_and_the_saved_server() {
        let dir = tempfile::tempdir().expect("dir");
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(chosen(&args(&["app"]), None, dir.path()), None);
        save(
            dir.path(),
            &Server::parse("http://saved:1").expect("parsed"),
        )
        .expect("save");
        assert_eq!(
            chosen(&args(&["app"]), None, dir.path())
                .map(|s| s.origin())
                .as_deref(),
            Some("http://saved:1")
        );
        assert_eq!(
            chosen(&args(&["app"]), Some("http://env:2".into()), dir.path())
                .map(|s| s.origin())
                .as_deref(),
            Some("http://env:2")
        );
        assert_eq!(
            chosen(
                &args(&["app", "--server", "http://arg:3"]),
                Some("http://env:2".into()),
                dir.path()
            )
            .map(|s| s.origin())
            .as_deref(),
            Some("http://arg:3")
        );
        assert_eq!(
            chosen(&args(&["app", "--server=arg:4"]), None, dir.path())
                .map(|s| s.origin())
                .as_deref(),
            Some("http://arg:4")
        );
    }
}
