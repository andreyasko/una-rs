//! What a page says about itself to search engines and link previews:
//! its title, a description, the canonical address, Open Graph and Twitter
//! cards, from the block the page is about and the site's branding.

use serde::Serialize;
use serde_json::Value;

use super::render::{Renderer, SUBJECTS, renderer};

/// The longest description a page gives, in characters.
const DESCRIPTION: usize = 200;
/// The longest heading made from an item's text when it has no title.
const HEADING: usize = 80;

#[derive(Debug, Default, Serialize)]
pub(crate) struct Meta {
    /// `<title>`: the heading and the site's name.
    pub(crate) title: String,
    /// What the page is about: an item's title, a profile's name, the
    /// page's own title.
    pub(crate) heading: String,
    pub(crate) description: String,
    pub(crate) canonical: String,
    pub(crate) site_name: String,
    /// `article`, `profile` or `website`.
    pub(crate) og_type: &'static str,
    /// `en`, `pt_BR`: the site's default language, as Open Graph writes it.
    pub(crate) locale: String,
    /// An absolute URL: the page's picture, else the site's cover, else
    /// its icon, as UNA's pages fall back to the 512-pixel site icon.
    pub(crate) image: String,
    /// The image is a picture of the page or the site's cover, which link
    /// previews show large; the icon is shown small.
    pub(crate) large_image: bool,
    /// The icon's side in pixels, when it is the build's own.
    pub(crate) image_size: u32,
    /// The site's own icon, when branding has one; the build's favicons
    /// otherwise, which the shell links.
    pub(crate) icon: String,
}

/// The build's own site icon (`web/public/icons/512.png`), for link
/// previews of a page with no picture on a site with no icon of its own.
const BUILD_ICON: &str = "/icons/512.png";

pub(crate) struct Site<'a> {
    pub(crate) public_url: &'a str,
    pub(crate) locale: &'a str,
    pub(crate) branding: &'a Value,
}

/// The meta of the page `resolved`, answered at `path`.
pub(crate) fn of(resolved: &Value, path: &str, site: &Site<'_>, words: &Renderer) -> Meta {
    let subject = subject(resolved);
    let origin = site.public_url.trim_end_matches('/');
    let absolute = |url: &str| {
        if url.starts_with('/') {
            format!("{origin}{url}")
        } else {
            url.to_owned()
        }
    };
    let site_name = site.branding["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let mut meta = Meta {
        canonical: format!("{origin}{}", canonical(resolved, subject, path)),
        site_name: site_name.clone(),
        og_type: "website",
        locale: site.locale.replace('-', "_"),
        icon: site.branding["images"]["icon"]
            .as_str()
            .map(|icon| absolute(&format!("{icon}?size=thumb")))
            .unwrap_or_default(),
        ..Meta::default()
    };
    // The site's home, its splash or its landing's intro: "Welcome to UNA"
    // names the page at `/`, as UNA's home page title does, and the slogan
    // describes the site.
    let intro = resolved["cells"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|c| c["blocks"].as_array().into_iter().flatten())
        .find(|b| b["kind"] == "layout.intro")
        .map(|b| &b["data"]);
    let splash = resolved
        .get("splash")
        .filter(|s| s.is_object())
        .or(intro.filter(|_| path == "/"));
    // Unless the page's title was set for this site: that names it, as any page's.
    let named = resolved["title_key"].is_null()
        && resolved["title"].as_str().is_some_and(|t| !t.is_empty());
    let welcome = splash.is_some() && (resolved["splash"].is_object() || !named);
    if welcome {
        meta.heading = words.t("page.home.welcome").replace("{site}", &site_name);
    }
    if let Some(words) = splash.or(intro) {
        meta.description = text(&words["slogan"]);
    }
    describe_subject(&mut meta, subject);
    if meta.heading.is_empty() {
        meta.heading = words.title(
            resolved["title"].as_str().unwrap_or_default(),
            resolved["title_key"].as_str(),
        );
    }
    if meta.heading.is_empty() {
        meta.heading = site_name.clone();
    }
    // An added tab is its own page to a reader, named with whose it is.
    if let Some(tab) = super::subject::tab(resolved) {
        meta.heading = format!("{} · {}", text(&tab["name"]), meta.heading);
    }
    // A heading that names the site already ("Welcome to UNA") isn't followed by its name again.
    meta.title = if meta.heading == site_name || welcome {
        meta.heading.clone()
    } else {
        format!("{} · {site_name}", meta.heading)
    };
    meta.description = clip(&meta.description, DESCRIPTION);
    if !meta.image.is_empty() {
        meta.image = absolute(&meta.image);
        meta.large_image = true;
    } else if let Some(cover) = site.branding["images"]["cover"].as_str() {
        meta.image = absolute(&format!("{cover}?size=large"));
        meta.large_image = true;
    } else if let Some(icon) = site.branding["images"]["icon"].as_str() {
        meta.image = absolute(icon);
    } else {
        meta.image = absolute(BUILD_ICON);
        meta.image_size = 512;
    }
    meta
}

/// The type, heading, description and picture the page's subject gives.
fn describe_subject(meta: &mut Meta, subject: Option<(&'static str, &Value)>) {
    match subject {
        Some(("post", d)) => {
            meta.og_type = "article";
            meta.heading = text(&d["title"]);
            meta.description = text(&d["summary"]);
            meta.image = media_image(&d["cover"]);
        }
        Some(("discussion", d)) => {
            meta.og_type = "article";
            meta.heading = text(&d["title"]);
            meta.description = text(&d["excerpt"]);
        }
        Some(("media", d)) => {
            meta.og_type = "article";
            meta.heading = text(&d["title"]);
            meta.description = text(&d["excerpt"]);
            meta.image = media_image(&d["media"]);
        }
        Some(("album", d)) => {
            meta.og_type = "article";
            meta.heading = text(&d["title"]);
            meta.description = text(&d["excerpt"]);
            meta.image = media_image(&d["preview"][0]);
        }
        Some(("event", d)) => {
            meta.og_type = "article";
            meta.heading = text(&d["title"]);
            meta.description = text(&d["summary"]);
            meta.image = media_image(&d["cover"]);
        }
        Some(("activity", d)) => {
            meta.og_type = "article";
            let object = &d["object"];
            let text_of = text(&object["card"]["text"]);
            meta.heading = match object["card"]["title"].as_str() {
                Some(title) if !title.is_empty() => title.to_owned(),
                _ => clip(&text_of, HEADING),
            };
            meta.description = text_of;
            meta.image = object["media"]
                .as_array()
                .and_then(|media| media.iter().map(media_image).find(|i| !i.is_empty()))
                .unwrap_or_default();
        }
        Some(("profile", d)) | Some(("group", d)) => {
            meta.og_type = "profile";
            meta.heading = text(&d["display_name"]);
            meta.description = text(&d["about"]);
            if let Some(avatar) = d["avatar"].as_str() {
                meta.image = format!("{avatar}?size=large");
            }
        }
        _ => {}
    }
}

/// The block the page is about, with its renderer: the one its address
/// names ([`super::subject::about`]), or the first of a subject renderer's
/// on a page whose address names nothing.
fn subject(resolved: &Value) -> Option<(&'static str, &Value)> {
    let about = super::subject::about(resolved).into_iter();
    about.chain(blocks(resolved)).find_map(|block| {
        let renderer = renderer(block["kind"].as_str()?)?;
        SUBJECTS
            .contains(&renderer)
            .then_some((renderer, &block["data"]))
    })
}

/// The page's own address: its pattern's ([`pattern_address`]), and under it
/// that of the part `path` names when guests get a page of its own there: a
/// tab added to a profile's, or an event's attendees or comments. A section
/// of a profile's page is the profile's page to a guest, and so has its
/// address, as does a part the page doesn't have. A page that matched no
/// pattern keeps the path it was asked at.
fn canonical(resolved: &Value, subject: Option<(&str, &Value)>, path: &str) -> String {
    // The site's address is its own: the page it shows guests there (the
    // landing at /home) is the site's front page.
    if path == "/" {
        return path.to_owned();
    }
    let Some(mut own) = pattern_address(resolved, subject) else {
        return path.to_owned();
    };
    if let Some(tab) = super::subject::tab(resolved).and_then(|tab| tab["path"].as_str()) {
        return tab.to_owned();
    }
    if matches!(super::subject::block(resolved), Some(("event", _))) {
        let part = super::subject::event_part(resolved, path);
        // A page composed for the part itself has it in its pattern.
        if part != super::subject::DETAILS && own.rsplit('/').next() != Some(part) {
            own.push('/');
            own.push_str(part);
        }
    }
    own
}

/// The page's pattern (`/posts/{id}`) with the subject's id for `{id}` and
/// the other segments as they matched, so `/posts/012`, `/posts/+12` and
/// `/posts/12/` all name `/posts/12`.
fn pattern_address(resolved: &Value, subject: Option<(&str, &Value)>) -> Option<String> {
    let uri = resolved["uri"].as_str().filter(|u| u.starts_with('/'))?;
    let id = subject.and_then(|(renderer, d)| match renderer {
        "activity" => d["object"]["id"].as_str(),
        _ => d["id"].as_str(),
    });
    let mut out = String::new();
    for segment in uri.split('/').skip(1) {
        out.push('/');
        match segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            None => out.push_str(segment),
            Some(name) => {
                let value = if name == "id" { id } else { None }
                    .or_else(|| resolved["params"][name].as_str())?;
                out.extend(percent_encoding::utf8_percent_encode(value, SEGMENT));
            }
        }
    }
    Some(if out.is_empty() { "/".to_owned() } else { out })
}

/// What a path segment can't hold as it is.
const SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// The page's blocks, in reading order.
pub(crate) fn blocks(resolved: &Value) -> impl Iterator<Item = &Value> {
    resolved["cells"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|cell| cell["blocks"].as_array().into_iter().flatten())
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// A media row's picture for link previews, when it has one: `/og/<id>`,
/// which stays put and leads to a freshly signed copy while a guest may
/// see the item (`crate::og`). The signed URLs in the page stop working
/// after `media.url_ttl_secs`, and previews are fetched long after.
fn media_image(m: &Value) -> String {
    let Some(id) = m["id"].as_str() else {
        return String::new();
    };
    let still = ["large", "medium", "poster", "thumb"]
        .iter()
        .any(|size| m["variants"][size].is_object());
    if still || m["kind"] == "image" {
        format!("/og/{id}")
    } else {
        String::new()
    }
}

/// At most `max` characters, cut at a word, with an ellipsis when cut.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max - 1).collect();
    let cut = match cut.rfind(' ') {
        Some(at) if at > max / 2 => cut[..at].to_owned(),
        _ => cut,
    };
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canonical_address_is_the_patterns() {
        let post = serde_json::json!({
            "uri": "/posts/{id}", "params": { "id": "012" },
            "cells": [{ "blocks": [{ "kind": "posts.view", "data": { "id": "12" } }] }],
        });
        for path in ["/posts/012", "/posts/+12", "/posts/12/"] {
            assert_eq!(
                canonical(&post, subject(&post), path),
                "/posts/12",
                "{path}"
            );
        }
        let tag =
            serde_json::json!({ "uri": "/tags/{tag}", "params": { "tag": "a b/c" }, "cells": [] });
        assert_eq!(canonical(&tag, None, "/tags/x"), "/tags/a%20b%2Fc");
        let home = serde_json::json!({ "uri": "/", "params": {}, "cells": [] });
        assert_eq!(canonical(&home, None, "/"), "/");
        assert_eq!(canonical(&serde_json::json!({}), None, "/x"), "/x");
    }

    /// What guests get at an added tab's address, and at an event's
    /// attendees and comments, is a page of its own; a section's, and a part
    /// the page doesn't have, is the page it is under.
    #[test]
    fn a_part_with_a_page_of_its_own_is_canonical() {
        let person = |shown: Value| {
            serde_json::json!({
                "uri": "/people/{id}", "params": { "id": "12" },
                "cells": [{ "name": "main", "blocks": [
                    { "kind": "identity.profile", "error": null, "data": { "id": "12", "display_name": "Ana" } },
                ] }],
                "profile_tabs": { "shown": shown, "items": [{ "id": "7", "path": "/people/12/tabs/7" }] },
            })
        };
        let of = |page: &Value, path: &str| canonical(page, subject(page), path);
        let tab = person(serde_json::json!("7"));
        assert_eq!(of(&tab, "/people/12/tabs/7"), "/people/12/tabs/7");
        assert_eq!(of(&tab, "/people/12/tabs/7/"), "/people/12/tabs/7");
        let gone = person(serde_json::json!("8"));
        assert_eq!(of(&gone, "/people/12/tabs/8"), "/people/12");
        let page = person(Value::Null);
        for path in [
            "/people/12",
            "/people/12/followers",
            "/people/12/attendees",
            "/people/12/tabs/7",
        ] {
            assert_eq!(of(&page, path), "/people/12", "{path}");
        }

        let event = serde_json::json!({
            "uri": "/events/{id}", "params": { "id": "9" },
            "cells": [{ "name": "main", "blocks": [
                { "kind": "events.view", "error": null, "data": { "id": "9", "title": "Fair" } },
                { "kind": "events.attendees", "error": null, "data": { "items": [] } },
                { "kind": "social.comments", "error": { "status": 404 }, "data": null },
            ] }],
        });
        for (path, own) in [
            ("/events/9", "/events/9"),
            ("/events/9/attendees", "/events/9/attendees"),
            ("/events/9/attendees/", "/events/9/attendees"),
            ("/events/9/comments", "/events/9"),
        ] {
            assert_eq!(of(&event, path), own, "{path}");
        }
        let mut composed = event;
        composed["uri"] = "/events/{id}/attendees".into();
        assert_eq!(of(&composed, "/events/9/attendees"), "/events/9/attendees");
    }

    #[test]
    fn previews_get_a_picture_that_stays_put() {
        let photo = serde_json::json!({ "id": "7", "kind": "image", "url": "/api/v1/files/k?expires=1&signature=s" });
        assert_eq!(media_image(&photo), "/og/7");
        let video = serde_json::json!({ "id": "8", "kind": "video", "variants": { "poster": { "url": "x" } } });
        assert_eq!(media_image(&video), "/og/8");
        let file = serde_json::json!({ "id": "9", "kind": "file" });
        assert_eq!(media_image(&file), "");
    }

    #[test]
    fn long_text_is_cut_at_a_word() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("one two three four", 10), "one two…");
        assert_eq!(clip("ааааааааааааа", 5), "аааа…");
    }
}
