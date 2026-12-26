//! Pages for guests, rendered by una-rs (docs/web-public.md).
//!
//! A path the site's layout has a page for is resolved in this process as
//! a guest (`GET /layout/resolve`, through the API's own routes): nothing
//! here reads the request's cookie, so the HTML is the same for everyone
//! and a CDN may keep it (`public, max-age=0, s-maxage=60,
//! stale-while-revalidate=600`, varying only on `Accept-Encoding`). The
//! page carries its data (`<script type="application/json"
//! id="una-page">`), which the app starts from when it takes the page
//! over, replacing the server's markup with its own components.
//!
//! A page a guest can't see (its item is private, a profile restricts who
//! sees it, the page is for members) answers the shell, as before, and
//! the app asks again as the viewer; with `404` when what a guest is told
//! is that nothing is there ([`missing`]). The shell for a signed-in browser
//! carries the first answers the app would ask for (`/me` and the page),
//! as `private` (`una-first`), which saves the round trips after the
//! script loads.

pub(crate) mod meta;
pub(crate) mod render;
#[cfg(test)]
mod snapshots;
pub(crate) mod subject;
#[cfg(test)]
mod tree;

use std::sync::Arc;

use axum::body::Body;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, ETAG,
    IF_NONE_MATCH, LOCATION, VARY,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use axum::response::Response;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;
use una_kernel::digest::hex;
use una_kernel::http::{ApiRouter, SESSION_COOKIE, if_none_match};
use una_kernel::layout::GuestPages;
use una_kernel::{AppState, SiteSettings};

use self::render::{
    BlockView, FooterLinkView, FooterView, FrameLayout, HeaderActionView, HeaderCrumbView,
    HeaderTabView, OWN_HEADING, PageHeaderView, Renderer, SPLASH, SUBJECTS, renderer,
};
use crate::build::{Build, File};
use crate::embed::json_script;
use crate::gate::Gate;

/// What a CDN and a browser may do with a page for guests.
const PUBLIC: HeaderValue =
    HeaderValue::from_static("public, max-age=0, s-maxage=60, stale-while-revalidate=600");
/// The shell carrying a member's first answers: theirs alone.
const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");
pub(crate) const CACHE_TAG: HeaderName = HeaderName::from_static("cache-tag");
/// The most tags a page names. A CDN takes a header of 16 KB; a page past
/// this many is a long feed, and keeps the tags of what's at its top.
const MAX_TAGS: usize = 64;
/// The largest answer read from a route in this process.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Query parameters a page ignores, which links carry to say where they
/// were shared: a page with any other answers the shell.
const TRACKING: &[&str] = &["fbclid", "gclid", "yclid", "mc_cid", "mc_eid", "ref"];
/// Paths the app answers with its own pages rather than the layout's.
const APP_PATHS: &[&str] = &[
    "/",
    "/sign-in",
    "/sign-up",
    "/forgot-password",
    "/reset-password",
    "/verify-email",
    "/studio",
    "/ui",
];

/// What answers pages: the build, the server's state and the templates.
pub(crate) struct Pages {
    pub(crate) build: Arc<Build>,
    pub(crate) state: AppState,
    /// Which pages the app answers for members, and where the others go.
    pub(crate) gate: Gate,
    /// The gate's list as every HTML answer carries it.
    gate_data: String,
    /// The shell carrying that list: what a page that is neither rendered
    /// nor a member's answers with.
    pub(crate) shell: File,
    renderer: Renderer,
    /// Signed media URLs change every second: a page's tag is made without
    /// their signatures and changes this often instead, a tenth of
    /// `media.url_ttl_secs`, so a browser holding a page never holds links
    /// that have stopped working.
    signed_step: i64,
}

impl Pages {
    pub(crate) fn new(build: Arc<Build>, state: AppState) -> anyhow::Result<Self> {
        let words = state.clone();
        let renderer = Renderer::new(
            Arc::new(move |key: &str| {
                let locale = words
                    .settings()
                    .get::<SiteSettings>()
                    .default_locale
                    .clone();
                words.i18n().message(&locale, key)
            }),
            state.profile_types().clone(),
        )?;
        let ttl = state
            .config()
            .section::<una_media::MediaConfig>("media")
            .map(|media| media.url_ttl_secs)
            .unwrap_or(3_600);
        let gate = Gate::new(
            &state.config().section::<crate::WebConfig>("web")?,
            state.profile_types(),
        )?;
        let gate_data = gate.script()?;
        let shell = match &build.page {
            Some(page) => build
                .shell
                .carrying(page.with_data(&gate_data), build.tag()),
            // A shell with nowhere to put data: as it is, and the app
            // answers every page.
            None => build.shell.clone(),
        };
        Ok(Self {
            build,
            state,
            gate,
            gate_data,
            shell,
            renderer,
            signed_step: i64::try_from(ttl / 10).unwrap_or(i64::MAX).max(1),
        })
    }
}

/// The request a page answers.
pub(crate) struct Asked<'a> {
    pub(crate) path: &'a str,
    pub(crate) query: Option<&'a str>,
    pub(crate) headers: &'a HeaderMap,
    pub(crate) head: bool,
    pub(crate) api: Option<&'a ApiRouter>,
}

/// What guests get at `asked.path`.
pub(crate) async fn guest_page(pages: &Pages, asked: &Asked<'_>) -> Guest {
    rendered(pages, asked).await.unwrap_or(Guest::Shell)
}

/// What a guest gets at a path.
pub(crate) enum Guest {
    /// The page as HTML, and whether it is a `304` for one the browser holds.
    Page(bool, Response),
    /// Nothing is there, as far as a guest may know: [`missing`].
    Missing,
    /// The shell, whose app asks: its own pages, those that wait for a sign-in.
    Shell,
}

/// Whether the layout says there is nothing at `path`: no page the viewer
/// may see, and none the app draws itself. `navigation`, the layout's
/// other answer, tells it from a server without the layout, where
/// `resolve` isn't a route and every page is the app's.
fn no_page(pages: &Pages, path: &str, resolved: StatusCode, navigation: &Value) -> bool {
    resolved == StatusCode::NOT_FOUND && !navigation.is_null() && !pages.gate.may_draw(path)
}

/// Whether no page a guest may see is at `path`, by what this process
/// holds in memory: for a page that is the app's to draw, with what its
/// query asks, so nothing is asked of the database only to say this.
fn unknown_path(pages: &Pages, path: &str) -> bool {
    pages
        .state
        .try_ext::<GuestPages>()
        .is_some_and(|may_have| !(may_have.0)(&pages.state, path) && !pages.gate.may_draw(path))
}

/// What a request in this process answered with `200`, or `null`.
fn answered(answer: Option<(StatusCode, Value)>) -> Value {
    match answer {
        Some((StatusCode::OK, value)) => value,
        _ => Value::Null,
    }
}

/// Whether what a page is about isn't there for the viewer: the block of
/// it answered `404`, for one that never was, one deleted and one that
/// isn't theirs to see alike. The app draws its not-found page then
/// (`refused` in `web/src/blocks/refused.ts`, by the same rule).
fn no_subject(resolved: &Value) -> bool {
    let named = resolved["params"]
        .as_object()
        .is_some_and(|p| !p.is_empty());
    let blocks: Vec<&Value> = resolved["cells"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|cell| cell["blocks"].as_array())
        .flatten()
        .collect();
    let drawn = |block: &Value| renderer(block["kind"].as_str().unwrap_or_default());
    let about = blocks
        .iter()
        .find(|block| drawn(block).is_some_and(|renderer| SUBJECTS.contains(&renderer)));
    // A page of one block, of a kind nothing here draws (an agent's chat),
    // is about what that block shows.
    let alone = match blocks.as_slice() {
        [block] if drawn(block).is_none() => Some(block),
        _ => None,
    };
    named
        && about
            .or(alone)
            .is_some_and(|block| block["error"]["status"] == 404)
}

/// `404` with the app's shell, which draws its frame and says so. Nothing
/// keeps it: a page made at the address, or a sign-in, changes the answer.
pub(crate) fn missing(pages: &Pages, head: bool) -> Response {
    let shell = &pages.shell;
    let mut response = Response::new(if head {
        Body::empty()
    } else {
        Body::from(shell.body.clone())
    });
    *response.status_mut() = StatusCode::NOT_FOUND;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, shell.content_type.clone());
    headers.insert(CONTENT_LENGTH, HeaderValue::from(shell.body.len()));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(VARY, HeaderValue::from_static("accept-encoding, cookie"));
    headers.insert(CONTENT_SECURITY_POLICY, pages.build.csp.clone());
    response
}

/// The page at a path as guests see it, rendered. `None` when the app is to
/// draw it.
async fn rendered(pages: &Pages, asked: &Asked<'_>) -> Option<Guest> {
    let api = asked.api?;
    // A shell with nowhere to put a page answers every page as itself.
    pages.build.page.as_ref()?;
    // The app's own pages are its own for guests too (sign-up and the pages a
    // mailed link opens), whatever the layout holds at the same path: the
    // home alone is a page of the layout's.
    if asked.path != "/" && is_app_path(asked.path) {
        return None;
    }
    if !plain_query(asked.query) {
        return unknown_path(pages, asked.path).then_some(Guest::Missing);
    }
    let started = std::time::Instant::now();
    let resolve = format!(
        "/api/v1/layout/resolve?platform=web&path={}",
        encode(asked.path)
    );
    let (resolved, branding, navigation) = tokio::join!(
        internal(api, &resolve, None),
        internal(api, "/api/v1/branding", None),
        internal(api, "/api/v1/layout/navigation?platform=web", None),
    );
    let (status, resolved) = resolved?;
    let branding = answered(branding);
    let navigation = answered(navigation);
    if no_page(pages, asked.path, status, &navigation) || no_subject(&resolved) {
        return Some(Guest::Missing);
    }
    if status != StatusCode::OK {
        return None;
    }
    let (nav, phone_bar) = nav_arrangement(&navigation);
    let resolved_in = started.elapsed();
    let shown = public_blocks(&resolved, asked.path, &pages.renderer)?;
    let site = pages.state.settings().get::<SiteSettings>();
    let mut frame = frame_layout(&resolved, &shown, nav, phone_bar);
    frame.header_width = match navigation["header_width"].as_str() {
        Some("contained") => "contained",
        _ => "full",
    };
    let mut blocks = render_header(pages, &resolved, &branding, asked.path)?;
    blocks.push_str(&render_columns(pages, &shown, frame.layout)?);
    let public_url = &pages.state.config().http.public_url;
    let meta = meta::of(
        &resolved,
        asked.path,
        &meta::Site {
            public_url,
            locale: &site.default_locale,
            branding: &branding,
        },
        &pages.renderer,
    );
    let rendered = pages.renderer.head(&meta).and_then(|head| {
        Ok((
            head,
            pages.renderer.frame(
                &meta.site_name,
                &frame,
                footer(&pages.renderer, &navigation).as_ref(),
                &blocks,
            )?,
        ))
    });
    let (head, markup) = match rendered {
        Ok(rendered) => rendered,
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "the page didn't render");
            return None;
        }
    };
    // The branding beside the page, which the app would ask for again.
    let mut data = pages.gate_data.clone();
    data.push_str(
        &json_script(
            crate::PAGE_DATA,
            &json!({ "path": asked.path, "page": resolved, "branding": branding, "navigation": navigation }),
        )
        .ok()?,
    );
    let html = pages
        .build
        .page
        .as_ref()?
        .fill(&site.default_locale, &head, &markup, &data);
    // What `load/results.md` reads: the page's data asked for in this
    // process, and the HTML made from it.
    tracing::debug!(
        path = asked.path,
        resolve_us = resolved_in.as_micros() as u64,
        render_us = (started.elapsed() - resolved_in).as_micros() as u64,
        "rendered a page for guests"
    );
    let (held, response) = answer(pages, asked, html, &resolved);
    Some(Guest::Page(held, response))
}

/// How guests' navigation runs on desktops, tablets and phones, and whether
/// phones have the bar at the bottom, from `GET /layout/navigation`'s answer.
fn nav_arrangement(navigation: &Value) -> ([&'static str; 3], bool) {
    let arrangement = &navigation["arrangement"];
    // An answer without arrangements: its one layout everywhere.
    let rail = navigation["layout"].as_str() == Some("rail");
    let orientation = |screen: &str| match arrangement[screen].as_str() {
        Some("vertical") => "vertical",
        Some(_) => "horizontal",
        None if rail => "vertical",
        None => "horizontal",
    };
    let nav = [
        orientation("desktop"),
        orientation("tablet"),
        orientation("phone"),
    ];
    (nav, arrangement["phone_bar"].as_bool().unwrap_or(rail))
}

/// The footer guests see under the page, from `GET /layout/navigation`'s
/// `footer` and `footer_style`: its links and words, the copyright line
/// with this year and the site's name, the theme and accessibility
/// tools, and the UNA logo's words. The language switcher needs the app,
/// which adds it as it takes over, as it adds the tools' menus.
fn footer(words: &Renderer, navigation: &Value) -> Option<FooterView> {
    use chrono::Datelike as _;
    let style = match navigation["footer_style"].as_str()? {
        "full" => "full",
        "compact" => "compact",
        _ => return None,
    };
    let label = |item: &Value| words.menu_label(item);
    let mut view = FooterView {
        style,
        label: words.t("web.footer.label"),
        links: Vec::new(),
        copyright: None,
        theme: words.t("web.display.theme"),
        accessibility: words.t("web.display.accessibility"),
        powered_by: None,
    };
    for item in navigation["footer"]["items"].as_array()? {
        let hidden_on = item["hidden_on"]
            .as_array()
            .map(|on| {
                on.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let link = |href: Option<String>, external: bool| FooterLinkView {
            label: label(item),
            href,
            external,
            hidden_on: hidden_on.clone(),
        };
        match item["target"]["type"].as_str() {
            Some("route" | "url") => {
                if let Some((href, external)) = menu_href(&item["target"]) {
                    view.links.push(link(Some(href), external));
                }
            }
            Some("text") => view.links.push(link(None, false)),
            Some("copyright") => {
                view.copyright = Some(
                    label(item)
                        .replace("{year}", &chrono::Utc::now().year().to_string())
                        .replace("{owner}", item["owner"].as_str().unwrap_or_default()),
                );
            }
            Some("powered_by") => view.powered_by = Some(label(item)),
            _ => {}
        }
    }
    Some(view)
}

/// Whether a block has something to show, as the app decides it
/// (web/src/blocks/shows.ts): who replied in a discussion is nobody until
/// someone does, and a side column of that alone isn't drawn.
fn shows_something(block: &BlockView<'_>) -> bool {
    block.kind != "discussions.participants" || block.data.as_array().is_none_or(|p| !p.is_empty())
}

fn frame_layout(
    resolved: &Value,
    shown: &[(&str, &'static str, BlockView<'_>)],
    nav: [&'static str; 3],
    phone_bar: bool,
) -> FrameLayout {
    let filled = |cells: &[&str]| {
        shown
            .iter()
            .any(|(cell, _, block)| cells.contains(cell) && shows_something(block))
    };
    let has_side = filled(&["side", "left", "right"]);
    let has_three = filled(&["left", "right"]);
    let raw = resolved["layout"].as_str().unwrap_or("single");
    let layout = match raw {
        "sidebar_left" if has_side => "sidebar_left",
        "sidebar_right" if has_side => "sidebar_right",
        "three_columns" if has_three => "three_columns",
        "three_columns" if has_side => "sidebar_right",
        _ => "single",
    };
    let design = &resolved["design"];
    let width = match design["width"].as_str().unwrap_or("auto") {
        "narrow" => "narrow",
        "standard" => "standard",
        "wide" => "wide",
        "full" => "full",
        // As the app has it (web/src/app/page-width.ts): columns take the wide page.
        _ if layout == "single" => "narrow",
        _ => "wide",
    };
    let sticky = if design["sticky_columns"] == false {
        "false"
    } else {
        "true"
    };
    let join = |key: &str| {
        design[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    };
    FrameLayout {
        nav_layout: if nav[0] == "vertical" { "rail" } else { "top" },
        nav,
        phone_bar,
        header_width: "full",
        layout,
        width,
        sticky,
        pad_hidden: join("padding_hidden_on"),
        gap_hidden: join("gap_hidden_on"),
    }
}

fn render_columns(
    pages: &Pages,
    shown: &[(&str, &'static str, BlockView<'_>)],
    layout: &str,
) -> Option<String> {
    let mut main = String::new();
    let mut side = String::new();
    let mut left = String::new();
    let mut right = String::new();
    for (cell, renderer, block) in shown {
        // A block beside the main column draws as the app draws it there.
        let block = BlockView {
            compact: layout != "single" && matches!(*cell, "side" | "left" | "right"),
            ..block.clone()
        };
        let html = match pages.renderer.block(renderer, &block) {
            Ok(html) => html,
            Err(e) => {
                tracing::error!(renderer, error = format!("{e:#}"), "a block didn't render");
                return None;
            }
        };
        if layout == "three_columns" {
            match *cell {
                "left" => left.push_str(&html),
                "right" | "side" => right.push_str(&html),
                _ => main.push_str(&html),
            }
        } else if layout != "single" && matches!(*cell, "side" | "left" | "right") {
            side.push_str(&html);
        } else {
            main.push_str(&html);
        }
    }
    let mut out = String::new();
    if !left.is_empty() {
        out.push_str("<aside class=\"layout-left\">");
        out.push_str(&left);
        out.push_str("</aside>");
    }
    out.push_str("<div class=\"layout-main\">");
    out.push_str(&main);
    out.push_str("</div>");
    if !side.is_empty() {
        out.push_str("<aside class=\"layout-side\">");
        out.push_str(&side);
        out.push_str("</aside>");
    }
    if !right.is_empty() {
        out.push_str("<aside class=\"layout-right\">");
        out.push_str(&right);
        out.push_str("</aside>");
    }
    Some(out)
}

/// Kinds of list that show as views (web/src/lists/views.tsx, `FACETS`).
const VIEW_KINDS: &[&str] = &[
    "discussions.list",
    "posts.list",
    "photos.list",
    "videos.list",
    "files.list",
    "albums.list",
];

/// Whether the list has a Display menu: a kind with views, whose address the
/// page may change.
fn has_views(block: &Value) -> bool {
    VIEW_KINDS.contains(&block["kind"].as_str().unwrap_or_default())
        && block["address"].as_array().is_some_and(|a| !a.is_empty())
}

/// The list the page's header is about, of its main column's: the one its
/// Search narrows (the header's own kind), else the first with a Display
/// menu. As the app picks it (`hostedList` in web/src/lists/views.tsx).
fn hosted_list(resolved: &Value) -> Option<&Value> {
    let header = resolved.get("header").filter(|h| h.is_object())?;
    let sought = header["search_scope"].as_str().map(|scope| match scope {
        "people" => "identity.people".to_owned(),
        kind => format!("{kind}.list"),
    });
    let lists: Vec<_> = resolved["cells"]
        .as_array()?
        .iter()
        .filter(|cell| !matches!(cell["name"].as_str(), Some("side" | "left" | "right")))
        .flat_map(|cell| cell["blocks"].as_array().into_iter().flatten())
        .collect();
    let searched =
        |block: &Value| block["searchable"] == true && block["kind"].as_str() == sought.as_deref();
    let first = |wanted: &dyn Fn(&Value) -> bool| lists.iter().copied().find(|b| wanted(b));
    first(&searched).or_else(|| first(&has_views))
}

fn render_header(pages: &Pages, resolved: &Value, branding: &Value, path: &str) -> Option<String> {
    let Some(view) = header_view(&pages.renderer, resolved, branding, path) else {
        return Some(String::new());
    };
    match pages.renderer.page_header(&view) {
        Ok(html) => Some(html),
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "the page header didn't render");
            None
        }
    }
}

/// The breadcrumbs in `list`, in words.
fn crumbs(words: &Renderer, list: &Value) -> Vec<HeaderCrumbView> {
    let Some(list) = list.as_array() else {
        return Vec::new();
    };
    list.iter()
        .map(|c| HeaderCrumbView {
            label: words.title(
                c["label"].as_str().unwrap_or_default(),
                c["label_key"].as_str(),
            ),
            path: c["path"].as_str().map(str::to_owned),
            icon: c["icon"].as_str().map(str::to_owned),
        })
        .collect()
}

/// The page's header: its section's, with an item's way back
/// (`ResolvedPage::up`) in the title's place, or what the page is about
/// ([`subject`]) there. An item's page has its way back alone; a page with
/// none of them has no header.
fn header_view<'a>(
    words: &Renderer,
    resolved: &'a Value,
    branding: &Value,
    path: &str,
) -> Option<PageHeaderView<'a>> {
    let up = crumbs(words, &resolved["up"]);
    let h = &resolved["header"];
    let subject = subject::view(words, resolved, path);
    if !h.is_object() && up.is_empty() && subject.is_none() {
        return None;
    }
    let join_screens = |key: &str| {
        h[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    };
    let (tabs, actions) = header_tabs_and_actions(words, h, path);
    Some(PageHeaderView {
        subject,
        up,
        section: h["section"].as_str().map(str::to_owned),
        title: words.title(
            h["title"].as_str().unwrap_or_default(),
            h["title_key"].as_str(),
        ),
        title_visible: h["title_visible"] == true,
        title_hidden: join_screens("title_hidden_on"),
        icon: h["icon"].as_str().map(str::to_owned),
        cover_visible: h["cover_visible"] == true,
        cover_image: h["cover_image"]
            .as_str()
            .or_else(|| branding["images"]["cover"].as_str())
            .map(str::to_owned),
        cover_hidden: join_screens("cover_hidden_on"),
        breadcrumbs: crumbs(words, &h["breadcrumbs"]),
        tabs,
        tabs_variant: h["tabs_variant"].as_str().unwrap_or("capsule").to_owned(),
        tabs_size: h["tabs_size"].as_str().unwrap_or("md").to_owned(),
        actions,
        search_scope: h["search_scope"].as_str().map(str::to_owned),
        views: hosted_list(resolved).is_some_and(has_views),
    })
}

/// The section's tabs and the buttons beside its title, as the app draws
/// them (web/src/member/page-header.tsx). Its More menu needs the app, so the
/// actions it would hold aren't on a page for guests until the app is in.
fn header_tabs_and_actions(
    words: &Renderer,
    h: &Value,
    path: &str,
) -> (Vec<HeaderTabView>, Vec<HeaderActionView>) {
    let icon = |item: &Value| item["icon"].as_str().map(str::to_owned);
    let items = |key: &str| h[key].as_array().into_iter().flatten();
    let tabs = items("tabs")
        .filter_map(|item| {
            let (href, external) = menu_href(&item["target"])?;
            Some(HeaderTabView {
                label: words.menu_label(item),
                icon: icon(item),
                // A tab with a query is a page's filter, which a page rendered here never has.
                current: path.trim_end_matches('/') == href.trim_end_matches('/'),
                href,
                external,
            })
        })
        .collect();
    let links: Vec<HeaderActionView> = items("actions")
        .filter_map(|item| {
            let (href, external) = menu_href(&item["target"])?;
            let emphasis = item["emphasis"].as_str().unwrap_or("default");
            Some(HeaderActionView {
                label: words.menu_label(item),
                icon: icon(item),
                href,
                class: match emphasis {
                    "primary" => "button primary small",
                    "icon" => "button small icon",
                    _ => "button small",
                },
                emphasis: emphasis.to_owned(),
                external,
            })
        })
        .collect();
    (
        tabs,
        shown_actions(
            links,
            h["actions_max_visible"].as_u64().unwrap_or(3) as usize,
        ),
    )
}

/// The actions outside the header's More menu, as the app's
/// `partitionHeaderActions` has them: at most `max`, the primary ones first
/// to be kept and last in the row.
fn shown_actions(links: Vec<HeaderActionView>, max: usize) -> Vec<HeaderActionView> {
    let (mut primary, mut rest): (Vec<_>, Vec<_>) = links
        .into_iter()
        .filter(|a| a.emphasis != "overflow")
        .partition(|a| a.emphasis == "primary");
    primary.truncate(max);
    rest.truncate(max - primary.len());
    rest.append(&mut primary);
    rest
}

fn menu_href(target: &Value) -> Option<(String, bool)> {
    match target["type"].as_str()? {
        "route" => Some((target["path"].as_str()?.to_owned(), false)),
        "url" => Some((target["href"].as_str()?.to_owned(), true)),
        _ => None,
    }
}

/// The page's response, or `304 Not Modified` when the asker holds it
/// already (`true`).
fn answer(pages: &Pages, asked: &Asked<'_>, html: String, resolved: &Value) -> (bool, Response) {
    let tag = page_tag(pages, &html);
    let mut headers = HeaderMap::new();
    headers.insert(ETAG, tag.clone());
    headers.insert(CACHE_CONTROL, PUBLIC);
    headers.insert(VARY, HeaderValue::from_static("accept-encoding"));
    headers.insert(CONTENT_SECURITY_POLICY, pages.build.csp.clone());
    if let Ok(value) = HeaderValue::from_str(&cache_tags(resolved).join(",")) {
        headers.insert(CACHE_TAG, value);
    }
    if asked
        .headers
        .get(IF_NONE_MATCH)
        .is_some_and(|wanted| if_none_match(wanted, &tag))
    {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        *response.headers_mut() = headers;
        return (true, response);
    }
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    // A HEAD is rendered too: its `ETag` and length are the HTML's.
    headers.insert(CONTENT_LENGTH, HeaderValue::from(html.len()));
    let body = if asked.head {
        Body::empty()
    } else {
        Body::from(html)
    };
    let mut response = Response::new(body);
    *response.headers_mut() = headers;
    (false, response)
}

/// Whether `path` is one of the app's own pages (`/`, sign-in and sign-up, Studio),
/// where a member's view is never the guests'.
pub(crate) fn is_app_path(path: &str) -> bool {
    APP_PATHS
        .iter()
        .any(|p| path == *p || path.starts_with("/studio/") || path.starts_with("/ui/"))
}

/// Whether the request carries a session cookie.
pub(crate) fn has_session_cookie(headers: &HeaderMap) -> bool {
    headers.get(COOKIE).is_some_and(has_session)
}

/// The shell for a browser with a session, carrying its first answers:
/// who is signed in and the page at `path` as they see it. `None` without
/// a session, or when it isn't one any more.
pub(crate) async fn member_shell(pages: &Pages, asked: &Asked<'_>) -> Option<Response> {
    let api = asked.api?;
    let cookie = asked.headers.get(COOKIE)?;
    if !has_session(cookie) {
        return None;
    }
    // The app's own pages need no page of the layout's, but the home: a
    // member's home is the layout's, with their feed.
    let app_path = is_app_path(asked.path) && asked.path != "/";
    let resolve = format!(
        "/api/v1/layout/resolve?platform=web&path={}",
        encode(asked.path)
    );
    let page = async {
        if app_path {
            None
        } else {
            internal(api, &resolve, Some(cookie)).await
        }
    };
    let (me, page, navigation) = tokio::join!(
        internal(api, "/api/v1/me", Some(cookie)),
        page,
        internal(api, "/api/v1/layout/navigation?platform=web", Some(cookie)),
    );
    let (StatusCode::OK, mut me) = me? else {
        return None;
    };
    // The app reads the token from the `una_csrf` cookie: the page carries
    // it nowhere, in case something keeps it.
    if let Some(me) = me.as_object_mut() {
        me.remove("csrf_token");
    }
    let navigation = answered(navigation);
    let (status, page) = match page {
        Some((StatusCode::OK, page)) if no_subject(&page) => (StatusCode::NOT_FOUND, page),
        Some((StatusCode::OK, page)) => (StatusCode::OK, page),
        Some((status, _)) if no_page(pages, asked.path, status, &navigation) => {
            (StatusCode::NOT_FOUND, Value::Null)
        }
        _ => (StatusCode::OK, Value::Null),
    };
    let mut data = pages.gate_data.clone();
    data.push_str(
        &json_script(
            crate::FIRST_DATA,
            &json!({ "path": asked.path, "me": me, "page": page, "navigation": navigation }),
        )
        .ok()?,
    );
    let html = pages.build.page.as_ref()?.with_data(&data);
    let mut response = Response::new(if asked.head {
        Body::empty()
    } else {
        Body::from(html.clone())
    });
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(html.len()));
    headers.insert(CACHE_CONTROL, PRIVATE);
    headers.insert(VARY, HeaderValue::from_static("accept-encoding, cookie"));
    headers.insert(CONTENT_SECURITY_POLICY, pages.build.csp.clone());
    Some(response)
}

/// Sends a signed-in browser to the other web client when the app doesn't
/// answer `asked.path` for members and the site has one (`[web] neo_url`).
/// `None` for a guest, a session that isn't one any more, a page the app
/// answers, and a site with no other client: the page goes on as before.
pub(crate) async fn member_elsewhere(pages: &Pages, asked: &Asked<'_>) -> Option<Response> {
    let to = pages.gate.elsewhere(asked.path, asked.query)?;
    let location = HeaderValue::from_str(&to).ok()?;
    let cookie = asked.headers.get(COOKIE).filter(|c| has_session(c))?;
    // Only for a session that is one: a guest with an old cookie keeps the
    // guests' page.
    let (StatusCode::OK, _) = internal(asked.api?, "/api/v1/me", Some(cookie)).await? else {
        return None;
    };
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    let headers = response.headers_mut();
    headers.insert(LOCATION, location);
    headers.insert(CACHE_CONTROL, PRIVATE);
    headers.insert(VARY, HeaderValue::from_static("cookie"));
    Some(response)
}

/// Whether the `Cookie` header names a session.
fn has_session(cookie: &HeaderValue) -> bool {
    cookie.to_str().is_ok_and(|cookies| {
        cookies.split(';').any(|pair| {
            pair.trim()
                .split_once('=')
                .is_some_and(|(name, value)| name == SESSION_COOKIE && !value.is_empty())
        })
    })
}

/// Whether a page may be rendered for a query string: none, or only the
/// parameters that say where a link was shared.
fn plain_query(query: Option<&str>) -> bool {
    let Some(query) = query.filter(|q| !q.is_empty()) else {
        return true;
    };
    form_urlencoded::parse(query.as_bytes())
        .all(|(name, _)| name.starts_with("utm_") || TRACKING.contains(&name.as_ref()))
}

/// A block in the cell that holds it, with the renderer that draws it.
type Placed<'a> = (&'a str, &'static str, BlockView<'a>);

/// The blocks guests get as HTML, with their renderers; `None` when the
/// page isn't one guests may see, or has nothing to render.
///
/// A page whose path names something (`/posts/{id}`) is about the block
/// that shows it: when that block refused the guest, or is a profile that
/// answers restricted, guests get the shell. Other blocks that failed are
/// left out, as are kinds no template renders (forms, a member's own
/// lists), which the app shows once it takes over.
///
/// What the page's header shows ([`subject`]) isn't a block of it again: a
/// person or a group is the header, an event is without its name, and only
/// the part of either that `path` names is there.
fn public_blocks<'a>(
    resolved: &'a Value,
    path: &'a str,
    words: &Renderer,
) -> Option<Vec<Placed<'a>>> {
    let mut shown = Vec::new();
    if let Some(splash) = resolved.get("splash").filter(|s| s.is_object()) {
        static EMPTY_DESIGN: Value = Value::Null;
        shown.push((
            "main",
            "splash",
            BlockView {
                kind: SPLASH,
                title: String::new(),
                data: splash,
                heading: false,
                design: &EMPTY_DESIGN,
                target: None,
                page: "",
                path: "",
                endpoint: None,
                address: &Value::Null,
                compact: false,
                hosted: false,
                headed: false,
            },
        ));
    }
    let about_something = resolved["params"]
        .as_object()
        .is_some_and(|params| !params.is_empty());
    let mut subject_seen = false;
    let head = subject::block(resolved);
    let tab = subject::tab(resolved);
    let hosted = hosted_list(resolved);
    if let Some(cells) = resolved["cells"].as_array() {
        for cell in cells {
            let cell_name = cell["name"].as_str().unwrap_or("main");
            let Some(blocks) = cell["blocks"].as_array() else {
                continue;
            };
            for block in blocks {
                let kind = block["kind"].as_str().unwrap_or_default();
                let Some(renderer) = renderer(kind) else {
                    continue;
                };
                let subject = SUBJECTS.contains(&renderer);
                let failed = !block["error"].is_null() || block["data"].is_null();
                if subject && !subject_seen {
                    subject_seen = true;
                    if failed || block["data"]["restricted"] == true {
                        return None;
                    }
                }
                let main = !subject::beside(cell_name);
                let headed = head
                    .filter(|(_, head)| std::ptr::eq(*head, block))
                    .map(|(kind, _)| kind);
                if failed
                    || matches!(headed, Some("profile" | "group"))
                    || main && (tab.is_some() || !subject::shows(resolved, path, kind))
                {
                    continue;
                }
                let hosted = hosted.is_some_and(|h| std::ptr::eq(h, block));
                shown.push((
                    cell_name,
                    renderer,
                    BlockView {
                        hosted,
                        headed: headed.is_some(),
                        ..block_view(words, resolved, path, kind, block)
                    },
                ));
            }
        }
    }
    // An added tab's list, in the place of what the page's own shows.
    let list = &resolved["profile_tabs"]["list"];
    let kind = list["kind"].as_str().unwrap_or_default();
    if let Some(renderer) = renderer(kind).filter(|_| tab.is_some() && !list["data"].is_null()) {
        let list = BlockView {
            title: String::new(),
            ..block_view(words, resolved, path, kind, list)
        };
        shown.insert(0, ("main", renderer, list));
    }
    if about_something && !subject_seen {
        return None;
    }
    if head.is_none() {
        give_heading(&mut shown, resolved, words);
    }
    (!shown.is_empty() || head.is_some()).then_some(shown)
}

/// Every page has an `<h1>`: where no page header or block draws its own,
/// the first block's title is it, or the page's own name on the first block
/// when none has a title (a list page).
fn give_heading(shown: &mut [Placed<'_>], resolved: &Value, words: &Renderer) {
    let header = &resolved["header"];
    if header["title_visible"] == true || shown.iter().any(|(_, r, _)| OWN_HEADING.contains(r)) {
        return;
    }
    if let Some((_, _, first)) = shown.iter_mut().find(|(_, _, b)| !b.title.is_empty()) {
        first.heading = true;
    } else if let Some((_, _, first)) = shown.first_mut() {
        first.title = words.title(
            resolved["title"].as_str().unwrap_or_default(),
            resolved["title_key"].as_str(),
        );
        first.heading = !first.title.is_empty();
    }
}

/// A block the page resolved, as its template gets it.
fn block_view<'a>(
    words: &Renderer,
    resolved: &'a Value,
    path: &'a str,
    kind: &'a str,
    block: &'a Value,
) -> BlockView<'a> {
    BlockView {
        kind,
        title: words.title(
            block["title"].as_str().unwrap_or_default(),
            block["title_key"].as_str(),
        ),
        data: &block["data"],
        heading: false,
        design: &block["design"],
        target: block["target"].as_str(),
        page: resolved["uri"].as_str().unwrap_or_default(),
        path,
        endpoint: block["endpoint"].as_str(),
        address: &block["address"],
        compact: false,
        hosted: false,
        headed: false,
    }
}

/// The page's `ETag`: of the build and the page's bytes, its head, markup
/// and data, so it changes exactly when the HTML does, whatever changed it
/// (a document, a count, the site's words, the public URL, the path asked
/// for). Signed URLs' signatures are left out, and a page with any changes
/// its tag every [`Pages::signed_step`] seconds instead.
fn page_tag(pages: &Pages, html: &str) -> HeaderValue {
    let (stable, signed) = unsigned(html);
    let mut digest = Sha256::new();
    digest.update(pages.build.tag());
    digest.update([0]);
    digest.update(stable.as_bytes());
    if signed {
        digest.update(
            (chrono::Utc::now().timestamp() / pages.signed_step)
                .to_string()
                .as_bytes(),
        );
    }
    let tag = format!("W/\"p-{}\"", hex(&digest.finalize()[..16]));
    HeaderValue::from_str(&tag).unwrap_or(HeaderValue::from_static("W/\"p\""))
}

/// `text` without the values of signed URLs' `expires` and `signature`
/// (after `&`, or `&amp;` in HTML), and whether it had any.
fn unsigned(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut signed = false;
    while let Some(at) = rest.find("expires=") {
        let before = &rest[..at];
        let start = at + "expires=".len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if !(before.ends_with('&') || before.ends_with("&amp;")) {
            continue;
        }
        signed = true;
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest = &rest[digits..];
        for prefix in ["&signature=", "&amp;signature="] {
            if let Some(tail) = rest.strip_prefix(prefix) {
                out.push_str(prefix);
                let end = tail
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .unwrap_or(tail.len());
                rest = &tail[end..];
                break;
            }
        }
    }
    out.push_str(rest);
    (out, signed)
}

/// `content:<id>` for each item the page shows and `profile:<id>` for each
/// profile, the page's subject first, at most [`MAX_TAGS`], and last
/// `site`, which every page carries ([`crate::cdn::SITE`]). A comment
/// isn't named: what changes one queues its target's tag.
pub(crate) fn cache_tags(resolved: &Value) -> Vec<String> {
    let mut tags = Vec::new();
    let mut add = |tag: String| {
        if tags.len() < MAX_TAGS - 1 && !tags.contains(&tag) {
            tags.push(tag);
        }
    };
    // An added tab's list is what the page shows under its header, in the
    // place of the blocks after it: named before them, so they can't use up
    // the tags its items need.
    let list = Some(&resolved["profile_tabs"]["list"]).filter(|list| !list.is_null());
    let head = subject::block(resolved)
        .filter(|_| list.is_some())
        .map(|(_, block)| block);
    for block in head.into_iter().chain(list).chain(meta::blocks(resolved)) {
        if block["error"].is_null() {
            walk(&block["data"], &mut add);
        }
    }
    tags.push(crate::cdn::SITE.to_owned());
    tags
}

fn walk(value: &Value, add: &mut impl FnMut(String)) {
    match value {
        Value::Object(map) => {
            let id = map.get("id").and_then(Value::as_str);
            if let Some(id) = id {
                if map.contains_key("display_name") {
                    add(format!("profile:{id}"));
                } else if map.contains_key("author") && !map.contains_key("target_id") {
                    // An item, not a comment (which has a `target_id`).
                    add(format!("content:{id}"));
                }
            }
            for value in map.values() {
                walk(value, add);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, add);
            }
        }
        _ => {}
    }
}

/// A GET through the API's routes in this process: as a guest, or with
/// the browser's cookie.
async fn internal(
    api: &ApiRouter,
    uri: &str,
    cookie: Option<&HeaderValue>,
) -> Option<(StatusCode, Value)> {
    let mut request = Request::builder().method(Method::GET).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    let mut request = request.body(Body::empty()).ok()?;
    // For routes that ask the API in this process themselves (resolve).
    request.extensions_mut().insert(api.clone());
    let Ok(response) = api.0.clone().oneshot(request).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), MAX_BODY)
        .await
        .ok()?;
    Some((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

/// A path as a query string value.
fn encode(path: &str) -> String {
    form_urlencoded::byte_serialize(path.as_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_items_way_back_goes_to_its_nearest_place() {
        let words = Renderer::new(
            Arc::new(|key: &str| Some(format!("<{key}>"))),
            render::builtin_types(),
        )
        .unwrap();
        let header = |resolved: serde_json::Value| {
            header_view(&words, &resolved, &Value::Null, "/posts/1")
                .map(|view| words.page_header(&view).unwrap())
        };
        assert_eq!(header(serde_json::json!({ "cells": [] })), None);
        // In the page's header, as the app draws it, with no heading of its own: the item's title is the page's.
        let html = header(serde_json::json!({ "header": null, "up": [
            { "label": "", "label_key": "page.posts", "path": "/posts", "icon": "file-text" },
            { "label": "Guides", "label_key": null, "path": "/posts?category=7" },
        ] }))
        .unwrap();
        assert!(
            html.starts_with(r#"<header class="page-head" data-ui="page-header"><div class="page-head-row"><nav class="up-bar""#),
            "{html}"
        );
        assert!(!html.contains("<h1"), "{html}");
        assert!(
            html.contains(r#"class="button ghost small icon up-back" href="/posts?category=7""#),
            "{html}"
        );
        assert!(
            html.contains(r#"<li class="page-head-crumb"><a href="/posts"><svg class="icon" "#)
                && html.contains("</svg><span>&lt;page.posts&gt;</span></a>"),
            "{html}"
        );
        assert!(
            html.contains(
                r#"<li class="page-head-crumb"><a href="/posts?category=7"><span>Guides</span></a></li>"#
            ),
            "{html}"
        );
        // A place without a path is the site's home, as the app has it.
        let html =
            header(serde_json::json!({ "up": [{ "label": "Club", "path": null }] })).unwrap();
        assert!(
            html.contains(r#"<li class="page-head-crumb"><a href="/"><span>Club</span></a></li>"#),
            "{html}"
        );
    }

    /// An event's day and hour are the ones where it is, summer time and all,
    /// and in UTC, which they say, for a zone that isn't one.
    #[test]
    fn an_event_is_written_in_its_own_zone() {
        for (at, zone, moment, day) in [
            (
                "2026-07-15T18:00:00Z",
                "Europe/Berlin",
                "2026-07-15 20:00 Europe/Berlin",
                "2026-07-15",
            ),
            (
                "2026-12-15T18:00:00Z",
                "Europe/Berlin",
                "2026-12-15 19:00 Europe/Berlin",
                "2026-12-15",
            ),
            (
                "2027-01-09T13:00:00Z",
                "Australia/Sydney",
                "2027-01-10 00:00 Australia/Sydney",
                "2027-01-10",
            ),
            (
                "2027-01-20T02:30:00.5Z",
                "America/New_York",
                "2027-01-19 21:30 America/New_York",
                "2027-01-19",
            ),
            (
                "2026-12-15T18:00:00Z",
                "UTC",
                "2026-12-15 18:00 UTC",
                "2026-12-15",
            ),
            (
                "2026-12-15T18:00:00Z",
                "Nowhere/At_all",
                "2026-12-15 18:00 UTC",
                "2026-12-15",
            ),
            (
                "2026-12-15T18:00:00Z",
                "",
                "2026-12-15 18:00 UTC",
                "2026-12-15",
            ),
        ] {
            assert_eq!(render::moment(at, zone), moment);
            assert_eq!(render::day_in(at, zone), day);
        }
    }

    /// Who replied in a discussion is nobody until someone does: its page
    /// has no side column then, and isn't laid out as if it had one.
    #[test]
    fn a_side_column_with_nothing_in_it_is_not_laid_out() {
        let resolved = json!({ "layout": "sidebar_right", "design": {} });
        let layout = |people: Value| {
            let block = |kind, data| BlockView {
                kind,
                title: String::new(),
                data,
                heading: false,
                design: &Value::Null,
                target: None,
                page: "",
                path: "",
                endpoint: None,
                address: &Value::Null,
                compact: false,
                hosted: false,
                headed: false,
            };
            let item = json!({ "id": "1" });
            let shown = [
                ("main", "discussion", block("discussions.view", &item)),
                ("side", "people", block("discussions.participants", &people)),
            ];
            let frame = frame_layout(&resolved, &shown, ["vertical", "", ""], false);
            (frame.layout, frame.width)
        };
        assert_eq!(layout(json!([])), ("single", "narrow"));
        assert_eq!(layout(json!([{ "replies": 1 }])), ("sidebar_right", "wide"));
    }

    /// A tab or an action is worded by its key in the page's language, as in the app; one an admin named, by its name.
    #[test]
    fn header_links_are_worded_as_the_app_words_them() {
        let words = Renderer::new(
            Arc::new(|key: &str| (key == "menu.popular").then(|| "Популярные".to_owned())),
            render::builtin_types(),
        )
        .unwrap();
        let link = |label: &str, key: Value| json!({ "label": label, "label_key": key, "target": { "type": "route", "path": "/x" } });
        let header = json!({
            "tabs": [link("Popular", json!("menu.popular")), link("Hot", Value::Null), link("Old", json!("menu.gone"))],
            "actions": [link("Popular", json!("menu.popular"))],
        });
        let (tabs, actions) = header_tabs_and_actions(&words, &header, "/x");
        let said: Vec<_> = tabs.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(said, ["Популярные", "Hot", "Old"]);
        assert_eq!(actions[0].label, "Популярные");
    }

    /// The header for guests is the app's: an icon on a tab and a button that have one, in the app's drawing; the tab
    /// the page is, not one that filters it; the buttons the app keeps out of its More menu; a page of a section named
    /// under it.
    #[test]
    fn the_header_is_about_the_list_it_searches_else_the_first_with_views() {
        let people = json!({ "kind": "identity.people", "searchable": true, "address": ["q"] });
        let posts = json!({ "kind": "posts.list", "searchable": true, "address": ["sort"] });
        let page = |scope: Option<&str>| {
            json!({ "header": { "search_scope": scope },
                "cells": [{ "name": "main", "blocks": [people, { "kind": "layout.text" }, posts] }] })
        };
        for (scope, kind) in [
            (Some("people"), "identity.people"),
            (Some("posts"), "posts.list"),
            (Some("events"), "posts.list"),
            (None, "posts.list"),
        ] {
            assert_eq!(
                hosted_list(&page(scope)).unwrap()["kind"],
                kind,
                "{scope:?}"
            );
        }
    }

    #[test]
    fn a_header_for_guests_is_drawn_as_the_app_draws_it() {
        let words = Renderer::new(
            Arc::new(|key: &str| Some(key.to_owned())),
            render::builtin_types(),
        )
        .unwrap();
        let link = |label: &str, path: &str, icon: Option<&str>, emphasis: Option<&str>| json!({ "label": label, "icon": icon, "emphasis": emphasis, "target": { "type": "route", "path": path } });
        let resolved = json!({ "cells": [], "header": {
            "title": "Groups", "title_visible": true, "icon": "users", "search_scope": "groups",
            "tabs": [
                link("All", "/groups", None, None), link("Yours", "/groups?show=mine", None, None),
                link("Hot", "/groups/hot", Some("flame"), None),
            ],
            "actions": [
                link("More", "/a", None, Some("overflow")), link("New", "/groups/new", Some("users-round"), Some("primary")),
                link("Rules", "/rules", Some("shield"), Some("icon")), link("Map", "/map", None, None), link("Spare", "/b", None, None),
            ],
        } });
        let view = header_view(&words, &resolved, &Value::Null, "/groups").unwrap();
        let shown: Vec<_> = view.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(shown, ["Rules", "Map", "New"]);
        let current: Vec<_> = view
            .tabs
            .iter()
            .filter(|t| t.current)
            .map(|t| t.label.as_str())
            .collect();
        assert_eq!(current, ["All"]);
        let html = words.page_header(&view).unwrap();
        let drawn = |icon: &str| {
            let icons: Value = serde_json::from_str(include_str!("icons.json")).unwrap();
            format!("{}</svg>", icons["icons"][icon].as_str().unwrap())
        };
        assert!(
            html.contains(&format!("{}<span>Hot</span>", drawn("flame"))),
            "{html}"
        );
        assert!(
            html.contains(&format!(
                r#"{}<span class="page-head-label">New</span>"#,
                drawn("users-round")
            )),
            "{html}"
        );
        assert!(
            html.contains(r#"class="button small icon" aria-label="Rules""#),
            "{html}"
        );
        assert!(
            html.contains(&format!(r#"{}</a>"#, drawn("shield"))),
            "{html}"
        );

        let resolved = json!({ "cells": [], "header": { "title": "Featured", "title_visible": true, "breadcrumbs": [
            { "label": "Groups", "path": "/groups" }, { "label": "Featured", "path": null },
        ] } });
        let html = header_view(&words, &resolved, &Value::Null, "/groups/featured")
            .map(|view| words.page_header(&view).unwrap())
            .unwrap();
        assert!(
            html.contains(r#"<li class="page-head-crumb"><a href="/groups"><span>Groups</span></a></li><li class="page-head-crumb"><h1 class="page-head-title">Featured</h1></li>"#),
            "{html}"
        );
    }

    /// The band over the header is drawn with a picture in it or not at
    /// all; a section's own is drawn without one too.
    #[test]
    fn a_subjects_cover_is_drawn_once_it_has_a_picture() {
        let words = Renderer::new(
            Arc::new(|key: &str| Some(key.to_owned())),
            render::builtin_types(),
        )
        .unwrap();
        let header = |kind: &str, cover: Value| {
            let resolved = json!({
                "params": { "id": "9" }, "header": { "cover_visible": true },
                "cells": [{ "name": "main", "blocks": [{ "kind": kind, "error": null, "data": {
                    "id": "9", "title": "Fair", "display_name": "Ana", "starts_at": "2032-05-04T18:00:00Z", "cover": cover,
                } }] }],
            });
            let view = header_view(&words, &resolved, &Value::Null, "/x/9").unwrap();
            words.page_header(&view).unwrap()
        };
        let still = json!({ "poster": { "url": "/poster" } });
        for (kind, cover, src) in [
            (
                "events.view",
                json!({ "kind": "video", "url": "/v", "variants": {} }),
                None,
            ),
            (
                "events.view",
                json!({ "kind": "video", "url": "/v", "variants": still }),
                Some("/poster"),
            ),
            (
                "events.view",
                json!({ "kind": "image", "url": "/i", "variants": {} }),
                Some("/i"),
            ),
            ("events.view", Value::Null, None),
            (
                "identity.profile",
                json!("/api/v1/images/3"),
                Some("/api/v1/images/3?size=large"),
            ),
            ("identity.profile", Value::Null, None),
        ] {
            let html = header(kind, cover);
            match src {
                Some(src) => assert!(
                    html.contains(&format!(r#"aria-hidden="true"><img src="{src}" alt="">"#)),
                    "{html}"
                ),
                None => assert!(!html.contains("page-cover"), "{html}"),
            }
        }
        let section = json!({ "cells": [], "header": { "title": "Events", "title_visible": true, "cover_visible": true } });
        let view = header_view(&words, &section, &Value::Null, "/events").unwrap();
        let html = words.page_header(&view).unwrap();
        assert!(
            html.contains("page-cover") && !html.contains("<img"),
            "{html}"
        );
    }

    #[test]
    fn signatures_leave_the_tag_alone() {
        let (a, signed) = unsigned(
            r#"{"url":"http://x/api/v1/files/k?type=image%2Fpng&disposition=inline&expires=1700000000&signature=AbC-_9","n":1}"#,
        );
        assert!(signed);
        let (b, _) = unsigned(
            r#"{"url":"http://x/api/v1/files/k?type=image%2Fpng&disposition=inline&expires=1800000000&signature=zzz","n":1}"#,
        );
        assert_eq!(a, b);
        assert!(!a.contains("AbC"), "{a}");
        // In an attribute, as a template writes it.
        let (c, signed) = unsigned(r#"<img src="/f/k?a=1&amp;expires=17&amp;signature=Ab-c">"#);
        assert!(signed);
        assert_eq!(c, r#"<img src="/f/k?a=1&amp;expires=&amp;signature=">"#);
        assert_eq!(unsigned("plain").0, "plain");
        assert!(!unsigned("plain").1);
        // Words that happen to say it aren't a URL's.
        assert_eq!(unsigned("it expires=12 soon").0, "it expires=12 soon");
        assert!(!unsigned("it expires=12 soon").1);
    }

    #[test]
    fn tracking_parameters_are_ignored_and_no_others() {
        assert!(plain_query(None));
        assert!(plain_query(Some("")));
        assert!(plain_query(Some("utm_source=x&fbclid=1")));
        assert!(!plain_query(Some("q=rust")));
        assert!(!plain_query(Some("utm_source=x&category=1")));
    }

    #[test]
    fn a_session_is_named_by_its_cookie() {
        let has = |v: &str| has_session(&HeaderValue::from_str(v).unwrap());
        assert!(has(&format!("a=1; {SESSION_COOKIE}=abc")));
        assert!(!has("una_csrf=1"));
        assert!(!has(&format!("{SESSION_COOKIE}=")));
        assert!(!has(&format!("x{SESSION_COOKIE}=abc")));
    }

    #[test]
    fn tags_name_items_and_profiles_but_not_comments() {
        let page = json!({ "cells": [{ "blocks": [
            { "error": null, "data": { "id": "1", "author": { "id": "2", "display_name": "A" } } },
            { "error": null, "data": { "items": [
                { "id": "3", "target_id": "1", "author": { "id": "4", "display_name": "B" } }
            ] } },
            { "error": { "status": 404 }, "data": null },
        ] }] });
        assert_eq!(
            cache_tags(&page),
            ["content:1", "profile:2", "profile:4", "site"]
        );
    }

    /// A tab's page has room for the tags of what it shows: whose it is and
    /// its list come before the blocks the list takes the place of.
    #[test]
    fn an_added_tabs_list_is_tagged_before_what_it_hides() {
        let items = |ids: std::ops::Range<u32>| -> Vec<Value> {
            ids.map(|id| json!({ "id": id.to_string(), "author": null }))
                .collect()
        };
        let mut page = json!({
            "params": { "id": "1" },
            "cells": [{ "name": "main", "blocks": [
                { "kind": "timeline.feed", "error": null, "data": { "items": items(100..200) } },
                { "kind": "identity.profile", "error": null, "data": { "id": "1", "display_name": "A" } },
            ] }],
            "profile_tabs": {
                "shown": "7", "items": [{ "id": "7" }],
                "list": { "kind": "posts.list", "error": null, "data": { "items": items(300..320) } },
            },
        });
        let expected: Vec<String> = std::iter::once("profile:1".to_owned())
            .chain((300..320).chain(100..).map(|id| format!("content:{id}")))
            .take(MAX_TAGS - 1)
            .chain([crate::cdn::SITE.to_owned()])
            .collect();
        assert_eq!(cache_tags(&page), expected);
        // With no tab shown, the blocks are the page's, in their order.
        page["profile_tabs"]["list"] = Value::Null;
        assert_eq!(cache_tags(&page)[0], "content:100");
    }
}
