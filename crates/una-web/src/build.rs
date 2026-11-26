//! A build of the web app, read into memory once: the shell, the hashed
//! assets, its other files, and the headers each is answered with.
//!
//! Requests are answered from these maps alone. No path a client sends is
//! ever joined to a directory, so there is nothing to traverse: a name
//! that isn't one of the build's files, `..` and its encodings included,
//! is simply not found.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context as _, bail};
use axum::http::HeaderValue;
use bytes::Bytes;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::csp;

/// The shell, served for every page.
pub(crate) const SHELL: &str = "index.html";
/// What the build says about itself beyond its files (`web/vite.config.ts`
/// writes it): the hashes of the inline scripts its pages may run.
pub(crate) const MANIFEST: &str = "una-web.json";
/// Where the hashed files are, under the build and in URLs.
pub(crate) const ASSETS: &str = "assets";
/// What `scripts/build-sync-core.sh` says of the sync core it put in the
/// build (docs/web-offline.md, "The build"): never served, as nothing under
/// `.vite/` is, and read for the name of the worker's script.
pub(crate) const SYNC_CORE: &str = ".vite/sync-core.json";

/// Where files that sites publish for others to find live (RFC 8615):
/// the one directory starting with `.` that a build's files are served
/// from. Other such names (`.vite/`, a stray `.env`) are never served.
pub(crate) const WELL_KNOWN: &str = ".well-known";

/// The most a directory may hold: a build is a few hundred files and a
/// few megabytes; more is the wrong directory.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) depth: usize,
}

const LIMITS: Limits = Limits {
    files: 10_000,
    bytes: 256 * 1024 * 1024,
    depth: 16,
};

/// One file of the build, ready to answer with.
#[derive(Debug, Clone)]
pub(crate) struct File {
    pub(crate) body: Bytes,
    pub(crate) content_type: HeaderValue,
    /// `W/"…"`, of its bytes; weak because compression changes them.
    pub(crate) tag: HeaderValue,
    /// Whether the stack's compression may change it, so its answers vary
    /// with `Accept-Encoding`: everything but images other than SVG.
    pub(crate) compressible: bool,
    /// A policy of its own in place of the build's: the sync core's worker
    /// script alone has one ([`csp::worker_policy`]).
    pub(crate) csp: Option<HeaderValue>,
}

impl File {
    /// This file with `body` in its place, tagged by the bytes and the
    /// build: the shell once it carries what the configuration says.
    pub(crate) fn carrying(&self, body: String, build: &str) -> Self {
        let mut digest = Sha256::new();
        digest.update(build.as_bytes());
        digest.update([0]);
        digest.update(body.as_bytes());
        Self {
            tag: weak_tag(&hex(&digest.finalize()[..12])),
            body: Bytes::from(body),
            ..self.clone()
        }
    }
}

/// A build of the web app.
#[derive(Debug)]
pub struct Build {
    source: String,
    /// Of every file's name and bytes, so any change to the build changes
    /// it: the shell's `ETag`.
    tag: String,
    pub(crate) shell: File,
    pub(crate) csp: HeaderValue,
    /// By path under `assets/`.
    pub(crate) assets: HashMap<String, File>,
    /// The build's other files, by path: what Vite copies from `public/`
    /// (`sw.js`, `icons/192.png`, `.well-known/assetlinks.json`). Not the
    /// shell, the manifest, or anything under a name starting with `.`
    /// but `.well-known`.
    pub(crate) files: HashMap<String, File>,
    /// The shell cut where a page puts its title, markup and data: none
    /// for a shell without `<title>` and `<div id="app">…</div>`, which
    /// then answers every page as it is.
    pub(crate) page: Option<ShellPage>,
}

/// The shell, with the places a rendered page fills.
#[derive(Debug)]
pub(crate) struct ShellPage {
    shell: String,
    /// The value of `<html lang="…">`, if it has one.
    lang: Option<std::ops::Range<usize>>,
    /// `<title>…</title>`.
    title: std::ops::Range<usize>,
    /// The app's element, `<div id="app">…</div>`, with what the build
    /// drew in it (the frame's outline, shown until the app draws): a
    /// rendered page takes its place.
    app: std::ops::Range<usize>,
}

const APP_OPEN: &str = "<div id=\"app\">";

/// Where the `<div>` opened just before `from` closes: the end of its
/// `</div>`, counting the `<div>`s inside it.
fn div_end(shell: &str, from: usize) -> Option<usize> {
    let (mut at, mut depth) = (from, 1usize);
    loop {
        let close = shell[at..].find("</div>")? + at;
        let open = shell[at..close]
            .match_indices("<div")
            .find(|(i, _)| {
                matches!(
                    shell.as_bytes().get(at + i + 4),
                    Some(b'>' | b' ' | b'\n' | b'\t' | b'/')
                )
            })
            .map(|(i, _)| at + i);
        match open {
            Some(open) => {
                depth += 1;
                at = open + 4;
            }
            None => {
                depth -= 1;
                at = close + "</div>".len();
                if depth == 0 {
                    return Some(at);
                }
            }
        }
    }
}

impl ShellPage {
    fn parse(shell: &[u8]) -> Option<Self> {
        let shell = std::str::from_utf8(shell).ok()?.to_owned();
        let title_start = shell.find("<title>")?;
        let title_end = shell[title_start..].find("</title>")? + title_start + "</title>".len();
        let app_start = shell.find(APP_OPEN)?;
        let app_end = div_end(&shell, app_start + APP_OPEN.len())?;
        if app_start < title_end {
            return None;
        }
        let lang = shell.find("<html lang=\"").and_then(|at| {
            let start = at + "<html lang=\"".len();
            let end = shell[start..].find('"')? + start;
            (end < title_start).then_some(start..end)
        });
        Some(Self {
            lang,
            title: title_start..title_end,
            app: app_start..app_end,
            shell,
        })
    }

    /// The shell in `lang` with `head` for its title, `markup` in the app's
    /// element and `data` after it.
    pub(crate) fn fill(&self, lang: &str, head: &str, markup: &str, data: &str) -> String {
        let s = &self.shell;
        let mut out = String::with_capacity(s.len() + head.len() + markup.len() + data.len());
        let mut at = 0;
        if let Some(range) = &self.lang
            && !lang.is_empty()
            && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            out.push_str(&s[..range.start]);
            out.push_str(lang);
            at = range.end;
        }
        out.push_str(&s[at..self.title.start]);
        out.push_str(head);
        out.push_str(&s[self.title.end..self.app.start]);
        out.push_str("<div id=\"app\">");
        out.push_str(markup);
        out.push_str("</div>");
        out.push_str(data);
        out.push_str(&s[self.app.end..]);
        out
    }

    /// The shell as it is, with `data` after the app's element.
    pub(crate) fn with_data(&self, data: &str) -> String {
        let s = &self.shell;
        format!("{}{data}{}", &s[..self.app.end], &s[self.app.end..])
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BuildManifest {
    /// CSP source expressions, `sha256-<base64>`.
    script_hashes: Vec<String>,
}

/// [`SYNC_CORE`]: the files of the sync core, by path in the build.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SyncCoreManifest {
    /// The script a page starts the worker from (`sync-worker.js`); none in a
    /// build of stage 5.0, which put only the core in.
    worker: Option<String>,
    /// The service worker's script, [`SERVICE_WORKER`] (docs/web-offline.md,
    /// "The service worker"); none in a build of stage 5.1.
    sw: Option<String>,
}

/// Where the service worker's script is, in every build that has one: its
/// scope is the whole site, so it is at the top, at one path, and a page
/// registers it there without knowing the build.
pub(crate) const SERVICE_WORKER: &str = "sw.js";

impl Build {
    /// A build from its files, by path relative to the build with `/`
    /// between names. `public_url` is where clients reach the server, for
    /// the realtime socket's origin in the CSP.
    pub fn from_files(
        source: impl Into<String>,
        files: impl IntoIterator<Item = (String, Bytes)>,
        public_url: &str,
    ) -> anyhow::Result<Self> {
        let source = source.into();
        let files: BTreeMap<String, Bytes> = files.into_iter().collect();
        let Some(shell) = files.get(SHELL) else {
            bail!(
                "{source} has no {SHELL}: it isn't a build of the web app (npm run build in web/)"
            );
        };
        let manifest: BuildManifest = match files.get(MANIFEST) {
            Some(bytes) => serde_json::from_slice(bytes)
                .with_context(|| format!("{source}: {MANIFEST} is not what the build writes"))?,
            None => BuildManifest::default(),
        };
        let csp = csp::policy(public_url, &manifest.script_hashes)
            .with_context(|| format!("{source}: {MANIFEST}"))?;
        let sync: SyncCoreManifest = match files.get(SYNC_CORE) {
            Some(bytes) => serde_json::from_slice(bytes)
                .with_context(|| format!("{source}: {SYNC_CORE} is not what the build writes"))?,
            None => SyncCoreManifest::default(),
        };

        let mut whole = Sha256::new();
        let mut assets = HashMap::new();
        let mut public = HashMap::new();
        for (path, body) in &files {
            let digest = Sha256::digest(body);
            whole.update(path.as_bytes());
            whole.update([0]);
            whole.update(digest);
            if let Some(asset) = path.strip_prefix(ASSETS).and_then(|p| p.strip_prefix('/')) {
                assets.insert(asset.to_owned(), file(path, body.clone(), &digest));
            } else if path != SHELL && path != MANIFEST && served(path) {
                public.insert(path.clone(), file(path, body.clone(), &digest));
            }
        }
        // The worker's script, and it alone, may compile WebAssembly.
        if let Some(worker) = &sync.worker {
            let found = match worker
                .strip_prefix(ASSETS)
                .and_then(|p| p.strip_prefix('/'))
            {
                Some(asset) => assets.get_mut(asset),
                None => public.get_mut(worker.as_str()),
            };
            let Some(found) = found.filter(|_| worker.ends_with(".js")) else {
                bail!("{source}: {SYNC_CORE} names {worker:?}, which isn't a script of the build");
            };
            found.csp = Some(
                csp::worker_policy(public_url).with_context(|| format!("{source}: {SYNC_CORE}"))?,
            );
        }
        // The service worker is answered as the build's other top files are (`no-cache`, the pages' policy): it is
        // there, at its one path.
        if let Some(sw) = &sync.sw
            && (sw != SERVICE_WORKER || !public.contains_key(SERVICE_WORKER))
        {
            bail!(
                "{source}: {SYNC_CORE} names {sw:?} as the service worker, not the build's {SERVICE_WORKER}"
            );
        }
        let tag = hex(&whole.finalize()[..16]);
        // The shell says where the worker is, so a page of a build without one never asks for it.
        let shell = match &sync.worker {
            Some(worker) => with_worker(shell, worker),
            None => shell.clone(),
        };
        let page = ShellPage::parse(&shell);
        let shell = File {
            body: shell,
            content_type: HeaderValue::from_static("text/html; charset=utf-8"),
            tag: weak_tag(&tag),
            compressible: true,
            csp: None,
        };
        Ok(Self {
            source,
            tag,
            shell,
            csp,
            assets,
            files: public,
            page,
        })
    }

    /// The build in `dir`.
    pub fn from_dir(dir: &Path, public_url: &str) -> anyhow::Result<Self> {
        Self::from_dir_within(dir, public_url, LIMITS)
    }

    pub(crate) fn from_dir_within(
        dir: &Path,
        public_url: &str,
        limits: Limits,
    ) -> anyhow::Result<Self> {
        let mut files = Vec::new();
        let mut bytes = 0;
        read_dir(dir, "", 0, &limits, &mut files, &mut bytes)
            .with_context(|| format!("reading the web app's build in {}", dir.display()))?;
        Self::from_files(dir.display().to_string(), files, public_url)
    }

    /// The build in the binary, if it was built with one.
    #[cfg(feature = "embed")]
    pub fn embedded(public_url: &str) -> anyhow::Result<Option<Self>> {
        static DIST: include_dir::Dir<'static> =
            include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../web/dist");
        fn walk(dir: &'static include_dir::Dir<'static>, into: &mut Vec<(String, Bytes)>) {
            for entry in dir.entries() {
                match entry {
                    include_dir::DirEntry::Dir(dir) => walk(dir, into),
                    include_dir::DirEntry::File(file) => {
                        if let Some(path) = file.path().to_str() {
                            into.push((
                                path.replace('\\', "/"),
                                Bytes::from_static(file.contents()),
                            ));
                        }
                    }
                }
            }
        }
        let mut files = Vec::new();
        walk(&DIST, &mut files);
        Self::from_files("the binary", files, public_url).map(Some)
    }

    /// The build in the binary: none, without the `embed` feature.
    #[cfg(not(feature = "embed"))]
    pub fn embedded(_public_url: &str) -> anyhow::Result<Option<Self>> {
        Ok(None)
    }

    /// Where it was read from.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Changes with any file of the build.
    pub fn tag(&self) -> &str {
        &self.tag
    }

    /// The `Content-Security-Policy` of its pages.
    pub fn csp(&self) -> &str {
        self.csp.to_str().unwrap_or_default()
    }
}

/// The meta element that names the sync worker's script (`<meta
/// name="una-sync-worker" content="/sync-worker.js">`), put just before the
/// shell's `</head>`: the app starts the worker from it, and a shell without
/// one starts none (docs/web-offline.md, "The build"). A shell without
/// `</head>` is left as it is.
pub(crate) const WORKER_META: &str = "una-sync-worker";

fn with_worker(shell: &Bytes, worker: &str) -> Bytes {
    let Some(text) = std::str::from_utf8(shell).ok() else {
        return shell.clone();
    };
    let Some(at) = text.find("</head>") else {
        return shell.clone();
    };
    // The name is checked to be one of the build's .js files; it is quoted all the same.
    let path = worker.replace('&', "&amp;").replace('"', "&quot;");
    let meta = format!("<meta name=\"{WORKER_META}\" content=\"/{path}\">");
    Bytes::from(format!("{}{meta}{}", &text[..at], &text[at..]))
}

fn read_dir(
    dir: &Path,
    prefix: &str,
    depth: usize,
    limits: &Limits,
    files: &mut Vec<(String, Bytes)>,
    bytes: &mut u64,
) -> anyhow::Result<()> {
    if depth > limits.depth {
        bail!("{} is nested too deep", dir.display());
    }
    for entry in std::fs::read_dir(dir).with_context(|| format!("{}", dir.display()))? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = entry.path();
        // Followed, so a build may be a link to one.
        let meta = std::fs::metadata(&path).with_context(|| format!("{}", path.display()))?;
        let relative = format!("{prefix}{name}");
        if meta.is_dir() {
            read_dir(
                &path,
                &format!("{relative}/"),
                depth + 1,
                limits,
                files,
                bytes,
            )?;
        } else if meta.is_file() {
            *bytes += meta.len();
            if files.len() >= limits.files || *bytes > limits.bytes {
                bail!(
                    "{} holds more than {} files or {} MB: not a build of the web app",
                    dir.display(),
                    limits.files,
                    limits.bytes / 1024 / 1024
                );
            }
            let body = std::fs::read(&path).with_context(|| format!("{}", path.display()))?;
            files.push((relative, Bytes::from(body)));
        }
    }
    Ok(())
}

/// Whether a file outside `assets/` is one the build serves: no name in
/// its path starts with `.`, but `.well-known`.
fn served(path: &str) -> bool {
    path.split('/')
        .all(|name| !name.starts_with('.') || name == WELL_KNOWN)
}

fn file(path: &str, body: Bytes, digest: &[u8]) -> File {
    let content_type = content_type(path);
    File {
        content_type: HeaderValue::from_static(content_type),
        tag: weak_tag(&hex(&digest[..12])),
        compressible: !content_type.starts_with("image/") || content_type == "image/svg+xml",
        body,
        csp: None,
    }
}

fn weak_tag(hex: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("W/\"{hex}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("W/\"\""))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// By extension: what a Vite build and its `public/` folder hold.
pub(crate) fn content_type(path: &str) -> &'static str {
    let extension = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Vec<(String, Bytes)> {
        list.iter()
            .map(|(p, b)| ((*p).to_owned(), Bytes::from((*b).to_owned())))
            .collect()
    }

    #[test]
    fn a_page_fills_the_shells_title_language_and_app() {
        let shell = "<!doctype html><html lang=\"en\"><head><title>una</title><link rel=\"stylesheet\" href=\"/a.css\"></head><body><div id=\"app\"></div><script src=\"/a.js\"></script></body></html>";
        let page = ShellPage::parse(shell.as_bytes()).unwrap();
        assert_eq!(
            page.fill(
                "pt-BR",
                "<title>T</title>",
                "<main>M</main>",
                "<script>D</script>"
            ),
            "<!doctype html><html lang=\"pt-BR\"><head><title>T</title><link rel=\"stylesheet\" href=\"/a.css\"></head><body><div id=\"app\"><main>M</main></div><script>D</script><script src=\"/a.js\"></script></body></html>"
        );
        // A language that isn't a tag leaves the shell's.
        assert!(
            page.fill("x\"y", "", "", "")
                .starts_with("<!doctype html><html lang=\"en\">")
        );
        assert_eq!(
            page.with_data("<script>F</script>"),
            shell.replace(
                "<div id=\"app\"></div>",
                "<div id=\"app\"></div><script>F</script>"
            )
        );
        // The frame's outline the build drew in the app's element goes when
        // a page is rendered, and stays in the shell that only carries data.
        let drawn = shell.replace(
            "<div id=\"app\"></div>",
            "<div id=\"app\"><header class=\"bar\"></header><div class=\"shell\"><div class=\"rail\"></div><main></main></div></div>",
        );
        let outline = ShellPage::parse(drawn.as_bytes()).unwrap();
        assert_eq!(
            outline.fill(
                "pt-BR",
                "<title>T</title>",
                "<main>M</main>",
                "<script>D</script>"
            ),
            page.fill(
                "pt-BR",
                "<title>T</title>",
                "<main>M</main>",
                "<script>D</script>"
            )
        );
        assert_eq!(
            outline.with_data("<script>F</script>"),
            drawn.replace(
                "</main></div></div>",
                "</main></div></div><script>F</script>"
            )
        );
        // An app element that never closes isn't one.
        assert!(
            ShellPage::parse(b"<html><head><title>x</title></head><body><div id=\"app\"><div></div></body></html>")
                .is_none()
        );
        // Without a title or the app's element, nothing is rendered into it.
        assert!(ShellPage::parse(b"<html><body><div id=\"app\"></div></body></html>").is_none());
        assert!(
            ShellPage::parse(b"<html><head><title>x</title></head><body></body></html>").is_none()
        );
    }

    #[test]
    fn a_build_is_sorted_into_shell_assets_and_top_files() {
        let build = Build::from_files(
            "test",
            files(&[
                ("index.html", "<!doctype html>"),
                ("una-web.json", "{}"),
                ("sw.js", "self"),
                ("icons/192.png", "png"),
                (".well-known/assetlinks.json", "[]"),
                ("assets/app-1a2b.js", "x"),
                ("assets/fonts/a-1.woff2", "f"),
                (".vite/manifest.json", "{}"),
                (".env", "SECRET=1"),
                ("icons/.DS_Store", "x"),
            ]),
            "http://localhost:8080",
        )
        .unwrap();
        let mut assets: Vec<_> = build.assets.keys().cloned().collect();
        assets.sort();
        assert_eq!(assets, ["app-1a2b.js", "fonts/a-1.woff2"]);
        let mut public: Vec<_> = build.files.keys().cloned().collect();
        public.sort();
        assert_eq!(
            public,
            [".well-known/assetlinks.json", "icons/192.png", "sw.js"]
        );
        assert!(!build.files["icons/192.png"].compressible);
        assert!(build.files["sw.js"].compressible);
        assert_eq!(build.shell.body, "<!doctype html>");
        assert_eq!(build.tag().len(), 32);
    }

    #[test]
    fn the_sync_workers_script_alone_may_compile_webassembly() {
        let build = Build::from_files(
            "test",
            files(&[
                (
                    "index.html",
                    "<!doctype html><html><head><title>t</title></head><body></body></html>",
                ),
                ("sw.js", "self"),
                ("sync-worker.js", "import('/assets/sync-core-1.js')"),
                ("assets/sync-core-1.js", "glue"),
                ("assets/sync-core-1.wasm", "wasm"),
                ("assets/app-1.js", "app"),
                (
                    ".vite/sync-core.json",
                    r#"{"variant": "lean", "js": "assets/sync-core-1.js", "wasm": "assets/sync-core-1.wasm", "worker": "sync-worker.js", "sw": "sw.js"}"#,
                ),
            ]),
            "https://una.example",
        )
        .unwrap();
        let worker = build.files["sync-worker.js"].csp.as_ref().unwrap();
        assert!(
            worker
                .to_str()
                .unwrap()
                .contains("script-src 'self' 'wasm-unsafe-eval';"),
            "{worker:?}"
        );
        // The pages, and every other file, the glue it imports included: the build's own policy.
        assert!(!build.csp().contains("wasm"), "{}", build.csp());
        assert!(build.shell.csp.is_none());
        assert!(build.files["sw.js"].csp.is_none());
        for asset in ["sync-core-1.js", "sync-core-1.wasm", "app-1.js"] {
            assert!(build.assets[asset].csp.is_none(), "{asset}");
        }
        // The shell names the worker's script, before </head>, for the app to start it from.
        let shell = std::str::from_utf8(&build.shell.body).unwrap();
        assert_eq!(
            shell,
            "<!doctype html><html><head><title>t</title><meta name=\"una-sync-worker\" content=\"/sync-worker.js\"></head><body></body></html>"
        );
        // A build of stage 5.0 named no worker: nothing has a policy of its own, and the shell names none.
        let core_only = Build::from_files(
            "test",
            files(&[
                (
                    "index.html",
                    "<!doctype html><html><head><title>t</title></head><body></body></html>",
                ),
                ("sync-worker.js", "x"),
                (
                    ".vite/sync-core.json",
                    r#"{"variant": "lean", "js": "assets/a.js", "wasm": "assets/a.wasm"}"#,
                ),
            ]),
            "https://una.example",
        )
        .unwrap();
        assert!(core_only.files["sync-worker.js"].csp.is_none());
        assert!(
            !std::str::from_utf8(&core_only.shell.body)
                .unwrap()
                .contains("una-sync-worker")
        );
    }

    #[test]
    fn a_sync_core_manifest_naming_no_script_of_the_build_is_refused() {
        for (manifest, extra) in [
            (r#"{"worker": "sync-worker.js"}"#, None),
            (r#"{"worker": "index.html"}"#, None),
            (
                r#"{"worker": "una-web.json"}"#,
                Some(("una-web.json", "{}")),
            ),
            (
                r#"{"worker": "assets/x.wasm"}"#,
                Some(("assets/x.wasm", "w")),
            ),
            // A service worker the build hasn't, or anywhere but at its one path.
            (r#"{"sw": "sw.js"}"#, None),
            (r#"{"sw": "assets/sw-1.js"}"#, Some(("assets/sw-1.js", "s"))),
            ("nope", None),
        ] {
            let mut list = vec![("index.html", "a"), (".vite/sync-core.json", manifest)];
            list.extend(extra);
            assert!(
                Build::from_files("dist", files(&list), "http://x").is_err(),
                "{manifest}"
            );
        }
    }

    #[test]
    fn any_change_to_a_file_changes_the_builds_tag() {
        let one = [("index.html", "a"), ("assets/x.js", "1")];
        let other = [("index.html", "a"), ("assets/x.js", "2")];
        let tag = |list: &[(&str, &str)]| {
            Build::from_files("t", files(list), "http://x")
                .unwrap()
                .tag()
                .to_owned()
        };
        assert_eq!(tag(&one), tag(&one));
        assert_ne!(tag(&one), tag(&other));
    }

    #[test]
    fn a_build_needs_its_shell() {
        let error =
            Build::from_files("dist", files(&[("assets/x.js", "1")]), "http://x").unwrap_err();
        assert!(error.to_string().contains("index.html"), "{error}");
    }

    #[test]
    fn a_manifest_that_isnt_one_is_refused() {
        for manifest in ["nope", r#"{"script_hashes": ["'unsafe-inline'"]}"#] {
            let result = Build::from_files(
                "dist",
                files(&[("index.html", "a"), ("una-web.json", manifest)]),
                "http://x",
            );
            assert!(result.is_err(), "{manifest}");
        }
    }

    #[test]
    fn content_types_follow_the_extension() {
        assert_eq!(
            content_type("assets/a.JS"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type("assets/a.css"), "text/css; charset=utf-8");
        assert_eq!(content_type("assets/a.woff2"), "font/woff2");
        assert_eq!(
            content_type("assets/noextension"),
            "application/octet-stream"
        );
    }

    #[test]
    fn a_directory_is_read_with_its_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("assets/deep")).unwrap();
        std::fs::write(dir.path().join("index.html"), "shell").unwrap();
        std::fs::write(dir.path().join("assets/deep/a-1.js"), "a").unwrap();
        let build = Build::from_dir(dir.path(), "http://x").unwrap();
        assert!(build.assets.contains_key("deep/a-1.js"));
        assert_eq!(build.shell.body, "shell");
    }

    #[test]
    fn a_directory_past_the_limits_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("index.html"), "shell").unwrap();
        std::fs::write(dir.path().join("one.js"), "1234").unwrap();
        std::fs::write(dir.path().join("a/b/two.js"), "5678").unwrap();
        let within = Limits {
            files: 3,
            bytes: 13,
            depth: 2,
        };
        assert!(Build::from_dir_within(dir.path(), "http://x", within).is_ok());
        for limits in [
            Limits { files: 2, ..within },
            Limits {
                bytes: 12,
                ..within
            },
            Limits { depth: 1, ..within },
        ] {
            assert!(
                Build::from_dir_within(dir.path(), "http://x", limits).is_err(),
                "{limits:?}"
            );
        }
    }
}
