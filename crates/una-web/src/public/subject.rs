//! What a page is about, at the head of its header: a person, an
//! organization, a group or an event, with its picture, its name, a line of
//! facts and its parts as the tabs, as the app draws it for a guest
//! (web/src/blocks/subject.tsx; docs/web-controls.md, "A context's header").

use serde::Serialize;
use serde_json::Value;

use super::render::{Renderer, SUBJECTS, day_in, renderer};

/// The blocks that head a page about what they show, and what that is.
const KINDS: &[(&str, &str)] = &[
    ("identity.profile", "profile"),
    ("groups.view", "group"),
    ("events.view", "event"),
];

/// The parts of an event's page that are a tab each, and the block each
/// shows. Its details are the rest.
const EVENT_PARTS: &[(&str, &str)] = &[
    ("attendees", "events.attendees"),
    ("comments", "social.comments"),
];

/// The part an event's page is at its own address: what isn't in
/// [`EVENT_PARTS`].
pub(crate) const DETAILS: &str = "details";

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SubjectView<'a> {
    pub(crate) kind: &'static str,
    /// What the block answered: the profile, the group or the event.
    pub(crate) data: &'a Value,
    /// An event's day where it is, on the tile where the others have a picture.
    month: Option<String>,
    day: Option<u32>,
    /// What names the tabs to a screen reader.
    label: String,
    tabs: Vec<SubjectTab>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SubjectTab {
    id: String,
    href: String,
    label: String,
    icon: Option<&'static str>,
    current: bool,
}

/// Whether a cell is a column beside the main one.
pub(crate) fn beside(cell: &str) -> bool {
    ["side", "left", "right"]
        .iter()
        .any(|side| cell.starts_with(side))
}

/// The main column's blocks.
fn main_blocks(resolved: &Value) -> impl Iterator<Item = &Value> {
    resolved["cells"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|cell| !beside(cell["name"].as_str().unwrap_or("main")))
        .flat_map(|cell| cell["blocks"].as_array().into_iter().flatten())
}

/// Whether the block shows what it asked for.
pub(crate) fn answered(block: &Value) -> bool {
    block["error"].is_null() && !block["data"].is_null()
}

/// The block the page is about: a person's, a group's or an item's own that
/// the address names (`from_path`, `GET /layout/resolve`), so that one an
/// admin put beside it, set to someone else, says nothing about the page.
/// Of several, one that answered: what the address names is there then. A
/// page of one block, of a kind nothing here draws (an agent's chat), is
/// about what that block shows. The app judges by the same rule
/// (`about` in `web/src/blocks/refused.ts`), and both are held to
/// `web/scripts/fixtures/page-subjects.json`.
pub(crate) fn about(resolved: &Value) -> Option<&Value> {
    let drawn = |block: &Value| renderer(block["kind"].as_str().unwrap_or_default());
    let mut all = super::meta::blocks(resolved);
    if let (Some(alone), None) = (all.next(), all.next())
        && drawn(alone).is_none()
    {
        return (alone["from_path"] == true).then_some(alone);
    }
    let named: Vec<&Value> = super::meta::blocks(resolved)
        .filter(|block| block["from_path"] == true)
        .filter(|block| drawn(block).is_some_and(|renderer| SUBJECTS.contains(&renderer)))
        .collect();
    let there = named.iter().find(|block| answered(block));
    there.or(named.first()).copied()
}

/// The block a page about something is headed by: its main column's
/// profile, group or event that the address names.
pub(crate) fn block(resolved: &Value) -> Option<(&'static str, &Value)> {
    let id = resolved["params"]["id"].as_str()?;
    main_blocks(resolved).find_map(|block| {
        let (_, kind) = KINDS
            .iter()
            .find(|(kind, _)| block["kind"].as_str() == Some(kind))?;
        (answered(block) && block["data"]["id"] == id).then_some((*kind, block))
    })
}

/// The tab added to the page that its address names.
pub(crate) fn tab(resolved: &Value) -> Option<&Value> {
    let tabs = &resolved["profile_tabs"];
    let shown = tabs["shown"].as_str()?;
    tabs["items"]
        .as_array()?
        .iter()
        .find(|tab| tab["id"] == shown)
}

/// The part of an event's page `path` names, when the page has it; else its
/// [`DETAILS`].
pub(crate) fn event_part(resolved: &Value, path: &str) -> &'static str {
    let named = path.trim_end_matches('/').rsplit('/').next();
    EVENT_PARTS
        .iter()
        .find(|(part, _)| named == Some(part) && has_part(resolved, part))
        .map_or(DETAILS, |(part, _)| part)
}

fn has_part(resolved: &Value, part: &str) -> bool {
    EVENT_PARTS
        .iter()
        .filter(|(p, _)| *p == part)
        .any(|(_, kind)| main_blocks(resolved).any(|b| b["kind"] == *kind && answered(b)))
}

/// Whether the page at `path` shows its main column's block of `kind`: one
/// of an event's is shown under its own tab.
pub(crate) fn shows(resolved: &Value, path: &str, kind: &str) -> bool {
    if !matches!(block(resolved), Some(("event", _))) {
        return true;
    }
    let of = EVENT_PARTS
        .iter()
        .find(|(_, k)| *k == kind)
        .map_or(DETAILS, |(part, _)| part);
    of == event_part(resolved, path)
}

fn event_tabs(words: &Renderer, resolved: &Value, id: &str, path: &str) -> Vec<SubjectTab> {
    let parts: Vec<&str> = EVENT_PARTS
        .iter()
        .map(|(part, _)| *part)
        .filter(|part| has_part(resolved, part))
        .collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let current = event_part(resolved, path);
    std::iter::once(DETAILS)
        .chain(parts)
        .map(|part| SubjectTab {
            id: part.to_owned(),
            href: match part {
                DETAILS => format!("/events/{id}"),
                _ => format!("/events/{id}/{part}"),
            },
            label: words.t(&format!("web.event.section.{part}")),
            icon: None,
            current: part == current,
        })
        .collect()
}

/// The page itself and the tabs added to it; none while nothing is added,
/// where the page's own would lead nowhere.
fn added_tabs(words: &Renderer, resolved: &Value) -> Vec<SubjectTab> {
    let items = resolved["profile_tabs"]["items"].as_array();
    let Some(items) = items.filter(|items| !items.is_empty()) else {
        return Vec::new();
    };
    let shown = tab(resolved).map(|tab| &tab["id"]);
    let text = |tab: &Value, name: &str| tab[name].as_str().unwrap_or_default().to_owned();
    let page = text(&items[0], "path");
    let page = page.split("/tabs/").next().unwrap_or_default().to_owned();
    std::iter::once(SubjectTab {
        id: "timeline".to_owned(),
        href: page,
        label: words.t("web.profile.section.timeline"),
        icon: None,
        current: shown.is_none(),
    })
    .chain(items.iter().map(|tab| SubjectTab {
        id: text(tab, "id"),
        href: text(tab, "path"),
        label: text(tab, "name"),
        icon: list_icon(&text(tab, "kind")),
        current: shown == Some(&tab["id"]),
    }))
    .collect()
}

/// What each kind of list is marked with, as its section is (`LIST_ICONS`).
fn list_icon(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "posts.list" => "file-text",
        "discussions.list" => "messages-square",
        "photos.list" => "camera",
        "videos.list" => "film",
        "files.list" => "file",
        "albums.list" => "images",
        "events.list" => "calendar",
        _ => return None,
    })
}

/// The page's subject at `path`, as its header shows it.
pub(crate) fn view<'a>(
    words: &Renderer,
    resolved: &'a Value,
    path: &str,
) -> Option<SubjectView<'a>> {
    let (kind, block) = block(resolved)?;
    let data = &block["data"];
    let starts = data["starts_at"].as_str().map(|at| {
        let zone = data["timezone"].as_str().unwrap_or_default();
        day_in(at, zone)
    });
    let part = |range: std::ops::Range<usize>| -> Option<u32> {
        starts.as_deref()?.get(range)?.parse().ok()
    };
    let event = kind == "event";
    Some(SubjectView {
        kind,
        month: part(5..7)
            .filter(|_| event)
            .map(|month| words.t(&format!("web.month.short.{month}"))),
        day: part(8..10).filter(|_| event),
        label: words.t(match kind {
            "event" => "web.event.sections",
            "group" => "web.groups.sections",
            _ => "web.profile.sections",
        }),
        tabs: if event {
            event_tabs(
                words,
                resolved,
                data["id"].as_str().unwrap_or_default(),
                path,
            )
        } else {
            added_tabs(words, resolved)
        },
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        why: String,
        cells: Value,
        /// What the block the page is about was refused with, if it was.
        status: Option<u64>,
    }

    /// The cases the app's own rule is held to (`web/scripts/test-blocks.mjs`).
    #[test]
    fn the_server_and_the_app_agree_what_a_page_is_about() {
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../../web/scripts/fixtures/page-subjects.json"
        ))
        .unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            let page = serde_json::json!({ "cells": case.cells });
            let status = about(&page).and_then(|block| block["error"]["status"].as_u64());
            assert_eq!(status, case.status, "{}", case.why);
        }
    }
}
