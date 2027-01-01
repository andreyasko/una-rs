//! Blocks as HTML: one minijinja template per renderer
//! (`templates/blocks/<renderer>.html`), which several block kinds may
//! share, and the page's head.
//!
//! Templates are plain: what the block's data says, escaped, with links
//! between pages and no menus, buttons or live state (counts, the viewer's
//! marks). The only markup a template passes through unescaped is a field
//! named `*_html`, which una-rs sanitized when it was saved; a test reads
//! every template for `|safe` on anything else. Each renderer has a Solid
//! component in `web/src/blocks/` that renders the same tree from the same
//! data, which is what the app shows once it takes the page over; the
//! snapshot guardrail holds the two to each other (docs/web-public.md).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use minijinja::Environment;
use minijinja::value::Value as JValue;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde_json::Value;
use una_kernel::ProfileTypes;

use super::subject::SubjectView;

/// Block kinds the server renders for guests, and the renderer of each.
/// The app's registry (`web/src/blocks/registry.ts`) names the same.
pub(crate) const RENDERERS: &[(&str, &str)] = &[
    ("layout.text", "text"),
    ("layout.intro", "intro"),
    ("layout.form", "form"),
    (SPLASH, "splash"),
    ("posts.view", "post"),
    ("posts.list", "post_list"),
    ("discussions.view", "discussion"),
    ("discussions.list", "discussion_list"),
    ("discussions.categories", "categories"),
    ("discussions.participants", "people"),
    ("posts.categories", "categories"),
    ("identity.profile", "profile"),
    ("identity.people", "profiles"),
    ("groups.view", "group"),
    ("groups.list", "profiles"),
    ("albums.view", "album"),
    ("albums.list", "album_list"),
    ("events.view", "event"),
    ("events.list", "event_list"),
    ("events.attendees", "attendees"),
    ("timeline.public", "feed"),
    ("timeline.hot", "feed"),
    ("timeline.for_you", "feed"),
    ("timeline.profile", "feed"),
    ("timeline.feed_post", "activity"),
    ("photos.view", "media"),
    ("videos.view", "media"),
    ("files.view", "media"),
    ("photos.list", "media_list"),
    ("videos.list", "media_list"),
    ("files.list", "media_list"),
    ("albums.items", "media_list"),
    ("social.comments", "comments"),
    ("fields.profile_info", "profile_info"),
];

/// The guest splash, which `GET /layout/resolve` sends beside the page
/// rather than as a block: rendered as one of this kind.
pub(crate) const SPLASH: &str = "layout.splash";

/// Renderers whose block is what a page with a `{segment}` is about: if
/// it doesn't answer a guest, neither does the page.
pub(crate) const SUBJECTS: &[&str] = &[
    "post",
    "discussion",
    "profile",
    "group",
    "activity",
    "media",
    "album",
    "event",
];

/// Renderers that draw the page's own `<h1>` (the thing it is about, or the
/// splash or a landing's intro). A page with none of them has its first
/// block title as the `<h1>`.
pub(crate) const OWN_HEADING: &[&str] = &[
    "splash",
    "intro",
    "post",
    "discussion",
    "profile",
    "group",
    "media",
    "album",
    "event",
];

/// Every template, by name: the blocks' and what they share.
pub(crate) const TEMPLATES: &[(&str, &str)] = &[
    ("macros.html", include_str!("../../templates/macros.html")),
    ("head.html", include_str!("../../templates/head.html")),
    ("frame.html", include_str!("../../templates/frame.html")),
    (
        "page_header.html",
        include_str!("../../templates/page_header.html"),
    ),
    ("up_bar.html", include_str!("../../templates/up_bar.html")),
    ("subject.html", include_str!("../../templates/subject.html")),
    ("crumbs.html", include_str!("../../templates/crumbs.html")),
    (
        "activity",
        include_str!("../../templates/blocks/activity.html"),
    ),
    ("album", include_str!("../../templates/blocks/album.html")),
    (
        "album_list",
        include_str!("../../templates/blocks/album_list.html"),
    ),
    (
        "categories",
        include_str!("../../templates/blocks/categories.html"),
    ),
    (
        "comments",
        include_str!("../../templates/blocks/comments.html"),
    ),
    (
        "discussion",
        include_str!("../../templates/blocks/discussion.html"),
    ),
    (
        "discussion_list",
        include_str!("../../templates/blocks/discussion_list.html"),
    ),
    ("event", include_str!("../../templates/blocks/event.html")),
    (
        "event_list",
        include_str!("../../templates/blocks/event_list.html"),
    ),
    ("feed", include_str!("../../templates/blocks/feed.html")),
    ("group", include_str!("../../templates/blocks/group.html")),
    ("media", include_str!("../../templates/blocks/media.html")),
    ("form", include_str!("../../templates/blocks/form.html")),
    ("intro", include_str!("../../templates/blocks/intro.html")),
    (
        "media_list",
        include_str!("../../templates/blocks/media_list.html"),
    ),
    ("post", include_str!("../../templates/blocks/post.html")),
    (
        "post_list",
        include_str!("../../templates/blocks/post_list.html"),
    ),
    (
        "profile",
        include_str!("../../templates/blocks/profile.html"),
    ),
    (
        "profile_info",
        include_str!("../../templates/blocks/profile_info.html"),
    ),
    ("people", include_str!("../../templates/blocks/people.html")),
    (
        "attendees",
        include_str!("../../templates/blocks/attendees.html"),
    ),
    (
        "profiles",
        include_str!("../../templates/blocks/profiles.html"),
    ),
    ("splash", include_str!("../../templates/blocks/splash.html")),
    ("text", include_str!("../../templates/blocks/text.html")),
];

/// The renderer of a block kind, if guests get its HTML.
pub(crate) fn renderer(kind: &str) -> Option<&'static str> {
    RENDERERS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, renderer)| *renderer)
}

/// The words of a catalog key in the language pages are rendered in.
pub(crate) type Translate = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FrameLayout {
    pub(crate) nav_layout: &'static str,
    /// How guests' navigation runs on desktops, tablets and phones
    /// (`vertical` or `horizontal`), and whether phones have the bar at the
    /// bottom: the first frame lays itself out as the app will.
    pub(crate) nav: [&'static str; 3],
    pub(crate) phone_bar: bool,
    /// How far the top bar's content spreads for guests (`full`, or
    /// `contained` in a 1280 px column), as the app's bar draws it.
    pub(crate) header_width: &'static str,
    pub(crate) layout: &'static str,
    pub(crate) width: &'static str,
    pub(crate) sticky: &'static str,
    pub(crate) pad_hidden: String,
    pub(crate) gap_hidden: String,
}

/// The site's footer under a guest's page (UNA's `sys_footer`), as the
/// app's frame draws it (`web/src/frame/footer.tsx`): `None` when guests
/// see none.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct FooterView {
    /// `full` or `compact`.
    pub(crate) style: &'static str,
    pub(crate) label: String,
    pub(crate) links: Vec<FooterLinkView>,
    pub(crate) copyright: Option<String>,
    /// The names of the theme and accessibility tools, drawn as the app
    /// draws them (`web/src/frame/footer.tsx`); their menus need the app.
    pub(crate) theme: String,
    pub(crate) accessibility: String,
    pub(crate) powered_by: Option<String>,
}

/// A footer item: a link, or words when `href` is `None`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct FooterLinkView {
    pub(crate) label: String,
    pub(crate) href: Option<String>,
    pub(crate) external: bool,
    /// The screens it is hidden on, space-separated (`data-hidden-on`).
    pub(crate) hidden_on: String,
}

/// The icons a menu item, a page or a category carries by name, as the app
/// draws them (web/src/frame/icon.tsx): its files and this are written by
/// `web/scripts/icons.mjs`.
#[derive(Default, serde::Deserialize)]
struct Icons {
    icons: HashMap<String, String>,
    aliases: HashMap<String, String>,
}

static ICONS: LazyLock<Icons> =
    LazyLock::new(|| serde_json::from_str(include_str!("icons.json")).unwrap_or_default());

/// The icon `name`, else `or`'s, else a dot.
fn icon(name: &str, or: Option<&str>) -> String {
    let named = |name: &str| {
        let name = ICONS.aliases.get(name).map_or(name, String::as_str);
        ICONS.icons.get(name).map(String::as_str)
    };
    let inner = named(name)
        .or_else(|| named(or?))
        .unwrap_or(r#"<circle cx="12" cy="12" r="3"/>"#);
    format!(
        r#"<svg class="icon" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{inner}</svg>"#
    )
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct HeaderCrumbView {
    pub(crate) label: String,
    pub(crate) path: Option<String>,
    pub(crate) icon: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct HeaderTabView {
    pub(crate) label: String,
    pub(crate) icon: Option<String>,
    pub(crate) href: String,
    pub(crate) current: bool,
    pub(crate) external: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct HeaderActionView {
    pub(crate) label: String,
    pub(crate) icon: Option<String>,
    pub(crate) href: String,
    pub(crate) class: &'static str,
    /// `primary`, `icon` or `default`, as Studio set it.
    pub(crate) emphasis: String,
    pub(crate) external: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct PageHeaderView<'a> {
    /// What the page is about, where another has its title.
    pub(crate) subject: Option<SubjectView<'a>>,
    /// An item's way back, in the title's place: the places it is in,
    /// nearest last.
    pub(crate) up: Vec<HeaderCrumbView>,
    pub(crate) section: Option<String>,
    pub(crate) title: String,
    pub(crate) title_visible: bool,
    pub(crate) title_hidden: String,
    pub(crate) icon: Option<String>,
    pub(crate) cover_visible: bool,
    pub(crate) cover_image: Option<String>,
    pub(crate) cover_hidden: String,
    pub(crate) breadcrumbs: Vec<HeaderCrumbView>,
    pub(crate) tabs: Vec<HeaderTabView>,
    pub(crate) tabs_variant: String,
    pub(crate) tabs_size: String,
    pub(crate) actions: Vec<HeaderActionView>,
    pub(crate) search_scope: Option<String>,
    /// The page's list shows as views: Display starts the tabs' row
    /// (`hosted_list`, as web/src/lists/views.tsx).
    pub(crate) views: bool,
}

/// A block as its template gets it: the kind, the title in words (the
/// block's own, else its `title_key`'s) and the endpoint's answer;
/// `heading` when its title is the page's `<h1>`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct BlockView<'a> {
    pub(crate) kind: &'a str,
    pub(crate) title: String,
    pub(crate) data: &'a Value,
    pub(crate) heading: bool,
    pub(crate) design: &'a Value,
    /// Where a facet's links go (the resolved block's `target`).
    pub(crate) target: Option<&'a str>,
    /// The page's own path (`/discussions`): a facet whose links go there marks "All" as chosen, as the app does.
    pub(crate) page: &'a str,
    /// Where the page is: what a link to sign in comes back to.
    pub(crate) path: &'a str,
    /// The path its data came from, with the query that chose it.
    pub(crate) endpoint: Option<&'a str>,
    /// The params the page's address sets on it (the resolved block's
    /// `address`): what the list's Display menu offers.
    pub(crate) address: &'a Value,
    /// In a side column, where a list draws its narrow rows (as the app's
    /// `compact`, web/src/pages/resolved.tsx).
    pub(crate) compact: bool,
    /// The page's header shows this list's views, so it draws no bar of its own.
    pub(crate) hosted: bool,
    /// The page's header has its name and cover (an event's page).
    pub(crate) headed: bool,
}

/// The templates, ready to render. Made once per process.
pub(crate) struct Renderer {
    env: Environment<'static>,
    translate: Translate,
}

impl Renderer {
    pub(crate) fn new(translate: Translate, profiles: ProfileTypes) -> anyhow::Result<Self> {
        let mut env = Environment::new();
        // Every template escapes for HTML, whatever its name: `& < > " '`,
        // and not `/`, which minijinja's own escaping writes `&#x2f;` and
        // makes every URL in a page three times as long.
        env.set_auto_escape_callback(|_| minijinja::AutoEscape::Html);
        env.set_formatter(|out, state, value| {
            if value.is_safe() || *state.auto_escape() != minijinja::AutoEscape::Html {
                return minijinja::escape_formatter(out, state, value);
            }
            if value.is_none() || value.is_undefined() {
                return Ok(());
            }
            let text = value.to_string();
            let mut escaped = String::with_capacity(text.len());
            for c in text.chars() {
                match c {
                    '&' => escaped.push_str("&amp;"),
                    '<' => escaped.push_str("&lt;"),
                    '>' => escaped.push_str("&gt;"),
                    '"' => escaped.push_str("&quot;"),
                    '\'' => escaped.push_str("&#39;"),
                    c => escaped.push(c),
                }
            }
            out.write_str(&escaped).map_err(minijinja::Error::from)
        });
        env.set_undefined_behavior(minijinja::UndefinedBehavior::Chainable);
        for (name, source) in TEMPLATES {
            env.add_template(name, source)?;
        }
        let words = translate.clone();
        env.add_function("t", move |key: &str| -> String {
            words(key).unwrap_or_else(|| key.to_owned())
        });
        env.add_function("profile_href", move |p: JValue| profile_href(&profiles, &p));
        env.add_function("item_href", |kind: JValue, id: JValue| {
            item_href(&text(&kind), &text(&id))
        });
        let words = translate.clone();
        env.add_function("notice", move |n: JValue| {
            minijinja::Value::from_safe_string(notice(&n, &*words))
        });
        env.add_function("icon", |name: JValue, or: Option<String>| {
            minijinja::Value::from_safe_string(icon(&text(&name), or.as_deref()))
        });
        env.add_function("media_src", |m: JValue, size: &str| media_src(&m, size));
        let words = translate.clone();
        env.add_function("field_value", move |f: JValue| field_value(&f, &*words));
        env.add_filter("day", |at: JValue| day(&text(&at)));
        env.add_filter("day_in", |at: JValue, zone: JValue| {
            day_in(&text(&at), &text(&zone))
        });
        env.add_filter("moment", |at: JValue, zone: JValue| {
            moment(&text(&at), &text(&zone))
        });
        env.add_function("sign_in_path", |next: &str| sign_in_path(next));
        env.add_filter("duration", |ms: JValue| duration(&ms));
        env.add_filter("initial", |name: JValue| initial(&text(&name)));
        Ok(Self { env, translate })
    }

    /// The words of `key`, or the key itself, as the app shows a missing one.
    pub(crate) fn t(&self, key: &str) -> String {
        (self.translate)(key).unwrap_or_else(|| key.to_owned())
    }

    /// A block's title in words: its own, else its key's.
    pub(crate) fn title(&self, title: &str, key: Option<&str>) -> String {
        if !title.is_empty() {
            return title.to_owned();
        }
        key.map(|key| self.t(key)).unwrap_or_default()
    }

    /// A menu item's words, as the app says them: its key's, else its label.
    pub(crate) fn menu_label(&self, item: &Value) -> String {
        item["label_key"]
            .as_str()
            .and_then(|key| (self.translate)(key))
            .unwrap_or_else(|| item["label"].as_str().unwrap_or_default().to_owned())
    }

    /// One block's HTML.
    pub(crate) fn block(&self, renderer: &str, block: &BlockView<'_>) -> anyhow::Result<String> {
        let template = self.env.get_template(renderer)?;
        Ok(template.render(
            minijinja::context! { block => JValue::from(minijinja::value::Serde(block)) },
        )?)
    }

    /// Page header HTML above a guest page's blocks.
    pub(crate) fn page_header(&self, header: &PageHeaderView<'_>) -> anyhow::Result<String> {
        let template = self.env.get_template("page_header.html")?;
        Ok(template.render(
            minijinja::context! { header => JValue::from(minijinja::value::Serde(header)) },
        )?)
    }

    /// The page's markup: the frame's place around the blocks' HTML, and
    /// the footer under it.
    pub(crate) fn frame(
        &self,
        site_name: &str,
        frame: &FrameLayout,
        footer: Option<&FooterView>,
        blocks_html: &str,
    ) -> anyhow::Result<String> {
        let template = self.env.get_template("frame.html")?;
        Ok(template.render(minijinja::context! {
            site_name => site_name,
            frame => JValue::from(minijinja::value::Serde(frame)),
            footer => footer.map(|f| JValue::from(minijinja::value::Serde(f))),
            blocks_html => JValue::from_safe_string(blocks_html.to_owned()),
        })?)
    }

    /// The page's `<title>` and meta elements.
    pub(crate) fn head(&self, meta: &super::meta::Meta) -> anyhow::Result<String> {
        let template = self.env.get_template("head.html")?;
        Ok(template
            .render(minijinja::context! { meta => JValue::from(minijinja::value::Serde(meta)) })?)
    }
}

/// Where the web app has a page another client names otherwise: NEO's
/// `/register` and `/login` are its `/sign-up` and `/sign-in`, which the
/// server also sends a browser on from. The twin of `webPath` in
/// web/src/blocks/form.tsx.
pub(crate) fn web_path(path: &str) -> &str {
    match path {
        "/register" => "/sign-up",
        "/login" => "/sign-in",
        other => other,
    }
}

/// A form's notice (`FormNotice`) as HTML: its words with each `{name}`
/// a link to the page it names, every part escaped.
fn notice(n: &JValue, words: &(dyn Fn(&str) -> Option<String> + Send + Sync)) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let attr = |v: &JValue, name: &str| text(&v.get_attr(name).unwrap_or_default());
    let key = attr(n, "key");
    let mut html = escape(&words(&key).unwrap_or(key));
    let links = n.get_attr("links").unwrap_or_default();
    for link in links.try_iter().into_iter().flatten() {
        let label = attr(&link, "label_key");
        let anchor = format!(
            "<a href=\"{}\">{}</a>",
            escape(web_path(&attr(&link, "path"))),
            escape(&words(&label).unwrap_or(label)),
        );
        html = html.replace(&format!("{{{}}}", escape(&attr(&link, "name"))), &anchor);
    }
    html
}

fn text(value: &JValue) -> String {
    match value.as_str() {
        Some(s) => s.to_owned(),
        None if value.is_none() || value.is_undefined() => String::new(),
        None => value.to_string(),
    }
}

fn attr(value: &JValue, name: &str) -> JValue {
    value.get_attr(name).unwrap_or(JValue::UNDEFINED)
}

/// Where a profile's page is, by its type: `/people/12`, `/groups/3`.
pub(crate) fn profile_href(types: &ProfileTypes, p: &JValue) -> String {
    types.path(&text(&attr(p, "kind")), text(&attr(p, "id")))
}

/// The types of profile the platform's modules declare, as the server
/// built with them has them: for tests that render without a server.
#[cfg(test)]
pub(crate) fn builtin_types() -> ProfileTypes {
    use una_kernel::ProfileType;
    ProfileTypes::new(vec![
        ProfileType::new("person", "people").with_sections(una_identity::PROFILE_SECTIONS),
        ProfileType::new("organization", "organizations")
            .with_sections(una_identity::PROFILE_SECTIONS),
        ProfileType::new("group", "groups").with_sections(&["about", "members", "content"]),
    ])
}

/// Where an item's page is, by its kind; `None` for a kind a site adds, which
/// has no page here.
pub(crate) fn item_href(kind: &str, id: &str) -> Option<String> {
    let base = match kind {
        "post" => "posts",
        "discussion" => "discussions",
        "feed_post" => "feed-posts",
        "photo" => "photos",
        "video" => "videos",
        "file" => "files",
        "album" => "albums",
        "event" => "events",
        _ => return None,
    };
    Some(format!("/{base}/{id}"))
}

/// A media row's URL at `size`, a variant's name. A picture (`thumb`,
/// `medium`, `large`) falls back to another size, a video's still and an
/// image's original; a video (`mp4`) to its original; a still (`poster`)
/// to nothing.
pub(crate) fn media_src(m: &JValue, size: &str) -> String {
    let variants = attr(m, "variants");
    let variant = |name: &str| text(&attr(&attr(&variants, name), "url"));
    let kind = text(&attr(m, "kind"));
    let found = match size {
        "large" | "medium" | "thumb" => [size, "large", "medium", "thumb", "poster"]
            .iter()
            .map(|name| variant(name))
            .find(|url| !url.is_empty())
            .or_else(|| (kind == "image").then(|| text(&attr(m, "url")))),
        "mp4" => Some(variant("mp4"))
            .filter(|url| !url.is_empty())
            .or_else(|| (kind == "video").then(|| text(&attr(m, "url")))),
        other => Some(variant(other)),
    };
    found.unwrap_or_default()
}

/// A profile field's value in words, or nothing for one without any; rich
/// text is markup, which the template passes through.
pub(crate) fn field_value(f: &JValue, words: &dyn Fn(&str) -> Option<String>) -> String {
    let value = attr(f, "value");
    match text(&attr(&value, "type")).as_str() {
        "text" | "textarea" | "date" => text(&attr(&value, "value")),
        "datetime" => moment(&text(&attr(&value, "value")), "UTC"),
        "number" => number(&attr(&value, "value")).unwrap_or_default(),
        "boolean" => {
            let key = match attr(&value, "value").is_true() {
                true => "web.profile.info.yes",
                false => "web.profile.info.no",
            };
            words(key).unwrap_or_else(|| key.to_owned())
        }
        "range" => match (number(&attr(&value, "min")), number(&attr(&value, "max"))) {
            (Some(min), Some(max)) => format!("{min} – {max}"),
            _ => String::new(),
        },
        "select" | "radio" | "multi_select" | "checkboxes" => {
            let keys = attr(f, "choice_keys");
            let Ok(keys) = keys.try_iter() else {
                return String::new();
            };
            keys.map(|key| {
                let key = text(&key);
                words(&key).unwrap_or(key)
            })
            .collect::<Vec<_>>()
            .join(", ")
        }
        _ => String::new(),
    }
}

/// A number as JavaScript's `String(n)` writes it: no `.0` on a whole one.
fn number(n: &JValue) -> Option<String> {
    let n = f64::try_from(n.clone()).ok()?;
    Some(if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    })
}

/// The day of a timestamp (`2026-11-21T10:20:30Z` → `2026-11-21`).
pub(crate) fn day(at: &str) -> String {
    at.get(..10).unwrap_or(at).to_owned()
}

/// The day and time of a timestamp in `zone`, and the zone they are in: UTC
/// for one that isn't in the time zone database (the API checks how a name
/// is written, not that there is such a zone), as the twin does with one the
/// browser doesn't know.
fn local<'a>(at: &str, zone: &'a str) -> Option<(String, &'a str)> {
    let at: jiff::Timestamp = at.parse().ok()?;
    let (zone, name) = match jiff::tz::TimeZone::get(zone) {
        Ok(found) => (found, zone),
        Err(_) => (jiff::tz::TimeZone::UTC, "UTC"),
    };
    let written = at.to_zoned(zone).strftime("%Y-%m-%d %H:%M").to_string();
    Some((written, name))
}

/// The day of a timestamp where its event is, so an all-day event is on the
/// day its organizer chose (`2027-01-09T13:00:00Z` in `Australia/Sydney` →
/// `2027-01-10`). The twin of `dayIn` in web/src/blocks/when.ts.
pub(crate) fn day_in(at: &str, zone: &str) -> String {
    local(at, zone).map_or_else(|| day(at), |(written, _)| day(&written))
}

/// The day and time of a timestamp where its event is, naming the zone
/// (`2026-12-15T18:00:00Z` → `2026-12-15 19:00 Europe/Berlin`): the hour
/// alone would read as the reader's own.
pub(crate) fn moment(at: &str, zone: &str) -> String {
    local(at, zone).map_or_else(|| day(at), |(written, zone)| format!("{written} {zone}"))
}

/// The sign-in page's address that comes back to `next`, a path of this
/// site, as web/src/blocks/comments.tsx writes it.
fn sign_in_path(next: &str) -> String {
    /// What JavaScript's `encodeURIComponent` escapes.
    const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')');
    format!("/sign-in?next={}", utf8_percent_encode(next, COMPONENT))
}

/// Formats milliseconds as `m:ss` or `h:mm:ss` for video duration pills.
pub(crate) fn duration(ms: &JValue) -> String {
    let Ok(ms) = i64::try_from(ms.clone()) else {
        return String::new();
    };
    if ms <= 0 {
        return String::new();
    }
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Uppercase initial character for avatar/card monograms.
pub(crate) fn initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_owned())
}
