//! How a build is answered with.
//!
//! - `/assets/…`: the build's hashed files, cached for a year and never
//!   revalidated. A name that isn't one is a problem `404`, never the
//!   shell: a page that asks for last week's chunk learns it is gone.
//! - Any other file of the build, at its own path (`/sw.js`,
//!   `/icons/192.png`, `/.well-known/assetlinks.json`): `no-cache` with
//!   its `ETag`, so a new service worker is seen at once.
//! - `/app-shell`: the bare shell, the same for everyone (no member's first
//!   answers, whatever cookie comes), `no-cache` with its `ETag`: what the
//!   service worker keeps for opening a member's pages offline.
//! - A path that names a file the build doesn't have (`/favicon.ico`,
//!   anything under `/.well-known/`): a problem `404`, not the shell.
//! - Every other GET or HEAD outside [`crate::SERVER_PATHS`]: the shell,
//!   `no-cache` with its `ETag`, `304` when the client holds it. It carries
//!   the pages the app answers for members (`una-web`, [`crate::gate`]),
//!   and a signed-in browser on any other page is sent to the other web
//!   client when the site has one (`302`, `private`).
//! - Anything else (another method, a path of the server's): the problem
//!   `404` the API answered before there was an app.
//!
//! Paths are looked up percent-decoded, once, so a file named
//! `assets/фото мое-Ab12.png` is found at the URL a browser sends for it;
//! the lookup stays an exact match against the build's names. Every answer
//! carries the build's CSP, but the sync core's worker script, whose own
//! allows WebAssembly ([`crate::csp`]). The API's middleware stack sits around all of
//! this (`una_api::app`): request ids, tracing, the security headers,
//! compression and the caps on requests in flight.

use std::borrow::Cow;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG,
    IF_NONE_MATCH, LOCATION, VARY,
};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use una_kernel::http::{ApiError, ApiRouter, if_none_match};
use una_kernel::{AppState, Environment};

use crate::build::{ASSETS, Build, File, WELL_KNOWN};
use crate::public::{self, Asked, Guest, Pages};
use crate::{messenger, og, redirect, seo, settings};

const IMMUTABLE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const NO_CACHE: HeaderValue = HeaderValue::from_static("no-cache");
/// On a missing file: a cache that kept the `404` for a hashed name would
/// keep answering it after the file is deployed (a rolling deploy, where
/// the new shell reaches a client before every replica has its chunks).
const NO_STORE: HeaderValue = HeaderValue::from_static("no-store");
/// Where an old address leads changes only with an import.
const MOVED: HeaderValue = HeaderValue::from_static("public, max-age=86400");

/// Extensions of the files a browser or a crawler asks a site for at its
/// top (`/favicon.ico`, `/robots.txt`, `/manifest.webmanifest`). A missing
/// one at the top is a `404`; deeper, such a name may be a page's
/// (`/tags/node.js`) and gets the shell.
const FILE_EXTENSIONS: &[&str] = &[
    "ico",
    "png",
    "svg",
    "txt",
    "xml",
    "json",
    "webmanifest",
    "js",
    "mjs",
    "css",
    "map",
];

/// What an answer was, for `una_web_answers_total`.
#[derive(Debug, Clone, Copy)]
enum Answer {
    Shell,
    Page,
    NotModified,
    Asset,
    File,
    Redirect,
    Seo,
    NotFound,
}

impl Answer {
    fn label(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Page => "page",
            Self::NotModified => "not_modified",
            Self::Asset => "asset",
            Self::File => "file",
            Self::Redirect => "redirect",
            Self::Seo => "seo",
            Self::NotFound => "not_found",
        }
    }
}

pub(crate) fn router(build: Arc<Build>, state: AppState) -> anyhow::Result<Router> {
    let pages = Arc::new(Pages::new(build, state)?);
    Ok(Router::new().fallback(answer).with_state(pages))
}

async fn answer(State(pages): State<Arc<Pages>>, request: Request) -> Response {
    let head = request.method() == Method::HEAD;
    let path = request.uri().path();
    if !(head || request.method() == Method::GET)
        || crate::is_server_path(path)
        || (is_ui(path) && pages.state.config().environment == Environment::Production)
    {
        return ApiError::not_found().into_response();
    }
    let (parts, _) = request.into_parts();
    let (answer, mut response) = dynamic(&pages, &parts, head).await;
    metrics::counter!("una_web_answers_total", "answer" => answer.label()).increment(1);
    if is_search(parts.uri.path()) || is_ui(parts.uri.path()) {
        response.headers_mut().insert(X_ROBOTS_TAG, NOINDEX);
    }
    response
}

/// The bare shell at a path of its own, which the app's service worker keeps to answer a member's pages with
/// when the network is gone (docs/web-offline.md, "The service worker"): the shell a page that is neither
/// rendered for guests nor a member's answers with, carrying the gate's list and nothing of anyone's, the same
/// bytes whoever asks, a session's cookie or not. `no-cache` with its `ETag`, like the shell.
pub(crate) const APP_SHELL: &str = "/app-shell";

/// `X-Robots-Tag`: what a search engine may do with a page.
const X_ROBOTS_TAG: HeaderName = HeaderName::from_static("x-robots-tag");
const NOINDEX: HeaderValue = HeaderValue::from_static("noindex");

/// Whether `path` is the search page (`/search?q=…`), whose answers for
/// every query are the site's search results: not pages of their own for a
/// search engine to keep (docs/web-member-search.md).
fn is_search(path: &str) -> bool {
    path.strip_prefix("/search")
        .is_some_and(|rest| rest.is_empty() || rest == "/")
}

/// Whether `path` is the non-production component showcase (`/ui`, `/ui/…`).
fn is_ui(path: &str) -> bool {
    path.strip_prefix("/ui")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// In order: what search engines read, the build's files, an old UNA
/// address, one of a page the app has under another name, a page guests
/// may see, the shell with a member's first answers, and the shell. An
/// address with no page is a `404` with the shell.
async fn dynamic(pages: &Pages, request: &Parts, head: bool) -> (Answer, Response) {
    let build = &pages.build;
    let (path, query, headers) = (request.uri.path(), request.uri.query(), &request.headers);
    if let Some(seo) = seo::parse(path, query) {
        return (Answer::Seo, seo::answer(&pages.state, seo).await);
    }
    if let Some(media) = og::parse(path) {
        return (Answer::Seo, og::answer(&pages.state, media).await);
    }
    if let Some(found) = file(build, path, headers, head) {
        return found;
    }
    if path == APP_SHELL {
        let (answer, mut response) =
            send(build, &pages.shell, NO_CACHE, headers, head, Answer::Shell);
        response.headers_mut().insert(X_ROBOTS_TAG, NOINDEX);
        return (answer, response);
    }
    match redirect::target(&pages.state, path, query).await {
        Ok(Some(to)) => return (Answer::Redirect, moved(&to)),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = format!("{e:#}"), "an old address wasn't looked up"),
    }
    // The messenger's addresses, where the app answers them: the old ones
    // lead to theirs, and a guest signs in first (no session to ask
    // about: an ended one finds the app's own sign-in).
    if pages.gate.answers("/messages") {
        if let Some(to) = messenger::old_address(path, query) {
            return (Answer::Redirect, moved(&to));
        }
        if !public::has_session_cookie(headers)
            && let Some(to) = messenger::sign_in_first(path, query)
        {
            return (Answer::Redirect, sign_in(&to));
        }
    }
    // Settings' addresses, each where the app answers it: NEO's pages
    // lead to the section their job went to, and a guest signs in first.
    if let Some(to) = settings::old_address(path)
        && pages.gate.answers(to)
    {
        return (Answer::Redirect, moved(to));
    }
    if !public::has_session_cookie(headers)
        && pages.gate.answers(path)
        && let Some(to) = settings::sign_in_first(path, query)
    {
        return (Answer::Redirect, sign_in(&to));
    }
    let asked = Asked {
        path,
        query,
        headers,
        head,
        api: request.extensions.get::<ApiRouter>(),
    };
    // A member on a page the app doesn't answer yet goes to the client
    // that does, when the site has one (docs/web-member.md, "The gate").
    if let Some(response) = public::member_elsewhere(pages, &asked).await {
        return (Answer::Redirect, response);
    }
    // The layout's sign-up and sign-in pages, which an invitation's email
    // names (`/register?invite=`), are pages of the app under other names.
    let page = path.strip_suffix('/').unwrap_or(path);
    let own = public::render::web_path(page);
    if own != page {
        return (Answer::Redirect, moved(&with_query(own, query)));
    }
    // On the app's own pages (the home above all) a member's view is never
    // the guests': their shell first, so they don't see the guest splash
    // until the app knows them. Elsewhere guests' HTML is what they see
    // until their own page arrives, which the app asks for.
    let member_first = public::is_app_path(path) && public::has_session_cookie(headers);
    if member_first && let Some(response) = public::member_shell(pages, &asked).await {
        return shell_or_missing(response);
    }
    let nothing_there = match public::guest_page(pages, &asked).await {
        Guest::Page(true, response) => return (Answer::NotModified, response),
        Guest::Page(false, response) => return (Answer::Page, response),
        Guest::Missing => true,
        Guest::Shell => false,
    };
    // What a guest doesn't find may be the member's to see.
    if !member_first && let Some(response) = public::member_shell(pages, &asked).await {
        return shell_or_missing(response);
    }
    if nothing_there {
        return shell_or_missing(public::missing(pages, head));
    }
    send(build, &pages.shell, NO_CACHE, headers, head, Answer::Shell)
}

/// The app's shell, or its `404` at an address with no page for the viewer,
/// which no search engine keeps.
fn shell_or_missing(mut response: Response) -> (Answer, Response) {
    if response.status() != StatusCode::NOT_FOUND {
        return (Answer::Shell, response);
    }
    response.headers_mut().insert(X_ROBOTS_TAG, NOINDEX);
    (Answer::NotFound, response)
}

/// `path` with the request's query after it.
fn with_query(path: &str, query: Option<&str>) -> String {
    match query.filter(|q| !q.is_empty()) {
        Some(query) => format!("{path}?{query}"),
        None => path.to_owned(),
    }
}

/// `302` to sign in, `to` being the sign-in page's path: for this browser
/// alone, as it has no session.
fn sign_in(to: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    let headers = response.headers_mut();
    if let Ok(location) = HeaderValue::from_str(to) {
        headers.insert(LOCATION, location);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    headers.insert(VARY, HeaderValue::from_static("cookie"));
    response
}

/// `301` to `to`, a path on this site.
fn moved(to: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::MOVED_PERMANENTLY;
    let headers = response.headers_mut();
    if let Ok(location) = HeaderValue::from_str(to) {
        headers.insert(LOCATION, location);
    }
    headers.insert(CACHE_CONTROL, MOVED);
    response
}

#[cfg(test)]
fn respond(build: &Build, path: &str, headers: &HeaderMap, head: bool) -> (Answer, Response) {
    file(build, path, headers, head)
        .unwrap_or_else(|| send(build, &build.shell, NO_CACHE, headers, head, Answer::Shell))
}

/// A file of the build at `path`, or a `404` for a path that names one it
/// doesn't have; `None` for a page's path.
fn file(build: &Build, path: &str, headers: &HeaderMap, head: bool) -> Option<(Answer, Response)> {
    let Some(path) = path.strip_prefix('/') else {
        return Some(not_found());
    };
    // On the path as sent: `/%61ssets/…` isn't the assets.
    let assets = path
        .strip_prefix(ASSETS)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    if let Some(rest) = assets {
        // `/assets/x.js` exactly: not `/assets//x.js`, not `/assets/`.
        let file = rest
            .strip_prefix('/')
            .and_then(decode)
            .and_then(|name| build.assets.get(name.as_ref()));
        return Some(match file {
            Some(file) => send(build, file, IMMUTABLE, headers, head, Answer::Asset),
            None => not_found(),
        });
    }
    let Some(name) = decode(path) else {
        return Some(not_found());
    };
    if let Some(file) = build.files.get(name.as_ref()) {
        return Some(send(build, file, NO_CACHE, headers, head, Answer::File));
    }
    if names_a_file(&name) {
        return Some(not_found());
    }
    None
}

/// `path` percent-decoded once; none when that isn't UTF-8.
fn decode(path: &str) -> Option<Cow<'_, str>> {
    percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()
}

/// Whether a path the build has no file for names a file rather than a
/// page: anything under `.well-known/`, or a name at the top with one of
/// [`FILE_EXTENSIONS`].
fn names_a_file(name: &str) -> bool {
    if name
        .strip_prefix(WELL_KNOWN)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    {
        return true;
    }
    !name.contains('/')
        && name.rsplit_once('.').is_some_and(|(stem, extension)| {
            !stem.is_empty()
                && FILE_EXTENSIONS
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

fn not_found() -> (Answer, Response) {
    let mut response = ApiError::not_found().into_response();
    response.headers_mut().insert(CACHE_CONTROL, NO_STORE);
    (Answer::NotFound, response)
}

/// A file with its headers, or `304` when the client holds it; for HEAD,
/// the headers alone.
fn send(
    build: &Build,
    file: &File,
    cache: HeaderValue,
    headers: &HeaderMap,
    head: bool,
    answer: Answer,
) -> (Answer, Response) {
    let held = headers
        .get(IF_NONE_MATCH)
        .is_some_and(|wanted| if_none_match(wanted, &file.tag));
    let (answer, mut response) = if held {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        (Answer::NotModified, response)
    } else {
        let body = if head {
            Body::empty()
        } else {
            Body::from(file.body.clone())
        };
        let mut response = Response::new(body);
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, file.content_type.clone());
        headers.insert(CONTENT_LENGTH, HeaderValue::from(file.body.len()));
        (answer, response)
    };
    let headers = response.headers_mut();
    headers.insert(ETAG, file.tag.clone());
    headers.insert(CACHE_CONTROL, cache);
    // The build's, but for the sync core's worker script (crate::csp).
    headers.insert(
        CONTENT_SECURITY_POLICY,
        file.csp.as_ref().unwrap_or(&build.csp).clone(),
    );
    // Also on a 304 and a HEAD, which compression leaves alone, so a cache
    // that refreshes what it stored from them keeps the `Vary`.
    if file.compressible {
        headers.insert(VARY, HeaderValue::from_name(ACCEPT_ENCODING));
    }
    (answer, response)
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;

    fn build() -> Build {
        Build::from_files(
            "test",
            [
                ("index.html", "shell"),
                ("sw.js", "worker"),
                (".env", "SECRET=1"),
                ("assets/a b-1.js", "spaced"),
                ("assets/шрифт-1.woff2", "font"),
            ]
            .map(|(p, b)| (p.to_owned(), Bytes::from(b))),
            "http://x",
        )
        .unwrap()
    }

    async fn body(path: &str) -> (StatusCode, String) {
        let (_, response) = respond(&build(), path, &HeaderMap::new(), false);
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn a_top_level_dotfile_is_never_served() {
        for path in ["/.env", "/%2eenv"] {
            let (status, text) = body(path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(text, "shell", "{path}");
        }
    }

    #[tokio::test]
    async fn names_are_found_as_browsers_send_them() {
        assert_eq!(body("/assets/a%20b-1.js").await.1, "spaced");
        assert_eq!(
            body("/assets/%D1%88%D1%80%D0%B8%D1%84%D1%82-1.woff2")
                .await
                .1,
            "font"
        );
        // Not UTF-8 once decoded: nothing.
        assert_eq!(body("/assets/%FF.js").await.0, StatusCode::NOT_FOUND);
        assert_eq!(body("/%FF").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_asset_has_one_url() {
        assert_eq!(body("/sw.js").await.1, "worker");
        for path in [
            "/assets//a%20b-1.js",
            "/assets/",
            "/assets",
            "/%61ssets/a%20b-1.js",
        ] {
            assert_ne!(body(path).await.1, "spaced", "{path}");
        }
        assert_eq!(body("/assets//a%20b-1.js").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn the_worker_script_alone_is_answered_with_wasm_allowed() {
        let build = Build::from_files(
            "test",
            [
                ("index.html", "shell"),
                ("sync-worker.js", "worker"),
                ("assets/sync-core-1.js", "glue"),
                ("assets/sync-core-1.wasm", "wasm"),
                (
                    ".vite/sync-core.json",
                    r#"{"variant":"lean","js":"assets/sync-core-1.js","wasm":"assets/sync-core-1.wasm","worker":"sync-worker.js"}"#,
                ),
            ]
            .map(|(p, b)| (p.to_owned(), Bytes::from(b))),
            "http://x",
        )
        .unwrap();
        let policy = |path: &str, held: bool| {
            let mut headers = HeaderMap::new();
            if held {
                let (_, first) = respond(&build, path, &HeaderMap::new(), false);
                headers.insert(IF_NONE_MATCH, first.headers()[ETAG].clone());
            }
            let (_, response) = respond(&build, path, &headers, false);
            assert_eq!(
                response.status(),
                if held {
                    StatusCode::NOT_MODIFIED
                } else {
                    StatusCode::OK
                },
                "{path}"
            );
            response.headers()[CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .to_owned()
        };
        for held in [false, true] {
            let worker = policy("/sync-worker.js", held);
            assert!(
                worker.contains("script-src 'self' 'wasm-unsafe-eval';"),
                "{worker}"
            );
            // Revalidated each time, as the build's other top files are: it names the hashed glue.
            let (_, response) = respond(&build, "/sync-worker.js", &HeaderMap::new(), false);
            assert_eq!(response.headers()[CACHE_CONTROL], "no-cache");
            for path in [
                "/",
                "/messages",
                "/assets/sync-core-1.js",
                "/assets/sync-core-1.wasm",
            ] {
                let page = policy(path, held);
                assert!(!page.contains("wasm"), "{path}: {page}");
                assert!(page.contains("script-src 'self';"), "{path}: {page}");
            }
        }
    }

    /// The service worker's script (docs/web-offline.md, "The service worker"): at `/sw.js` in every build, a
    /// script, revalidated on every check (so a deploy's new worker is seen at once), under the pages' own
    /// policy: it compiles no WebAssembly, and `worker-src` falls back to `script-src 'self'`, which allows it.
    #[tokio::test]
    async fn the_service_workers_script_is_revalidated_under_the_pages_policy() {
        let build = Build::from_files(
            "test",
            [
                ("index.html", "shell"),
                ("sw.js", "self.addEventListener('fetch', () => {})"),
                ("sync-worker.js", "worker"),
                ("assets/sync-core-1.js", "glue"),
                ("assets/sync-core-1.wasm", "wasm"),
                (
                    ".vite/sync-core.json",
                    r#"{"variant":"lean","js":"assets/sync-core-1.js","wasm":"assets/sync-core-1.wasm","worker":"sync-worker.js"}"#,
                ),
            ]
            .map(|(p, b)| (p.to_owned(), Bytes::from(b))),
            "http://x",
        )
        .unwrap();
        let (_, response) = respond(&build, "/sw.js", &HeaderMap::new(), false);
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers[CACHE_CONTROL], "no-cache");
        assert!(headers.contains_key(ETAG));
        assert!(
            headers[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .contains("javascript"),
            "{headers:?}"
        );
        let policy = headers[CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(policy.contains("script-src 'self';"), "{policy}");
        assert!(!policy.contains("wasm"), "{policy}");
        assert!(!policy.contains("worker-src"), "{policy}");
        let mut held = HeaderMap::new();
        held.insert(IF_NONE_MATCH, headers[ETAG].clone());
        let (_, again) = respond(&build, "/sw.js", &held, false);
        assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    }

    #[test]
    fn a_missing_file_at_the_top_is_not_the_shell() {
        for name in [
            "favicon.ico",
            "robots.txt",
            "manifest.webmanifest",
            "apple-touch-icon.png",
            ".well-known/assetlinks.json",
            ".well-known",
        ] {
            assert!(names_a_file(name), "{name}");
        }
        for name in [
            "",
            "login",
            "tags/node.js",
            "u/ana.png",
            ".hidden",
            "v1.2",
            "a.",
        ] {
            assert!(!names_a_file(name), "{name}");
        }
    }
}
