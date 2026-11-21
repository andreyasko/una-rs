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
    /// An absolute URL, when the page has a picture.
    pub(crate) image: String,
    pub(crate) theme_color: String,
    pub(crate) icon: String,
}

pub(crate) struct Site<'a> {
    pub(crate) public_url: &'a str,
    pub(crate) locale: &'a str,
    pub(crate) branding: &'a Value,
}

/// The meta of the page `resolved`, answered at `path`.
pub(crate) fn of(resolved: &Value, path: &str, site: &Site<'_>, words: &Renderer) -> Meta {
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
        canonical: format!("{origin}{path}"),
        site_name: site_name.clone(),
        og_type: "website",
        locale: site.locale.replace('-', "_"),
        theme_color: site.branding["theme_color"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        icon: site.branding["images"]["icon"]
            .as_str()
            .map(|icon| absolute(&format!("{icon}?size=thumb")))
            .unwrap_or_default(),
        ..Meta::default()
    };
    if let Some(splash) = resolved.get("splash").filter(|s| s.is_object()) {
        meta.heading = text(&splash["title"]);
        meta.description = text(&splash["slogan"]);
    }
    let subject = blocks(resolved).find_map(|block| {
        let renderer = renderer(block["kind"].as_str()?)?;
        SUBJECTS
            .contains(&renderer)
            .then_some((renderer, &block["data"]))
    });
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
                .and_then(|media| media.first())
                .map(media_image)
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
    if meta.heading.is_empty() {
        meta.heading = words.title(
            resolved["title"].as_str().unwrap_or_default(),
            resolved["title_key"].as_str(),
        );
    }
    if meta.heading.is_empty() {
        meta.heading = site_name.clone();
    }
    meta.title = if meta.heading == site_name {
        site_name
    } else {
        format!("{} · {site_name}", meta.heading)
    };
    meta.description = clip(&meta.description, DESCRIPTION);
    if !meta.image.is_empty() {
        meta.image = absolute(&meta.image);
    } else if let Some(cover) = site.branding["images"]["cover"].as_str() {
        meta.image = absolute(&format!("{cover}?size=large"));
    }
    meta
}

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

/// A media row's large copy, else its original when it is an image.
fn media_image(m: &Value) -> String {
    for size in ["large", "medium", "poster", "thumb"] {
        if let Some(url) = m["variants"][size]["url"].as_str() {
            return url.to_owned();
        }
    }
    match m["kind"].as_str() {
        Some("image") => text(&m["url"]),
        _ => String::new(),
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
    fn long_text_is_cut_at_a_word() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("one two three four", 10), "one two…");
        assert_eq!(clip("ааааааааааааа", 5), "аааа…");
    }
}
