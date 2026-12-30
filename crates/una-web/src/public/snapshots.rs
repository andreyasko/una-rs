//! The snapshot guardrail, server side (docs/web-public.md).
//!
//! Every block template renders its fixtures (`templates/fixtures/<renderer>.json`
//! and `<renderer>.<case>.json`, one for each branch the template takes: the
//! words it needs and a block) into the trees in
//! `templates/snapshots/<renderer>[.<case>].txt`. `web/scripts/test-blocks.mjs`
//! renders the renderer's Solid component (`web/src/blocks/<renderer>.tsx`)
//! with the same fixtures and holds it to the same files, so a template and
//! its component that drift apart fail one side or the other. A template
//! with no fixture or no component, a renderer with no template, and a kind
//! the app's registry maps elsewhere fail here.
//!
//! After changing a template on purpose, write its snapshot again with
//! `UNA_UPDATE_SNAPSHOTS=1 cargo test -p una-web snapshot`, then change
//! the component until `npm test` in `web/` passes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::render::{BlockView, RENDERERS, Renderer, TEMPLATES};
use super::tree::normalize;

#[derive(Deserialize)]
struct Fixture {
    words: BTreeMap<String, String>,
    block: FixtureBlock,
}

#[derive(Deserialize)]
struct FixtureBlock {
    kind: String,
    title: String,
    data: Value,
    #[serde(default)]
    heading: bool,
    #[serde(default)]
    design: Value,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    path: String,
    #[serde(default)]
    endpoint: Option<String>,
    #[serde(default)]
    address: Value,
    #[serde(default)]
    compact: bool,
    #[serde(default)]
    headed: bool,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("templates")
}

fn web_blocks() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/blocks")
}

/// The block templates' names: every template but what they share.
fn block_templates() -> Vec<&'static str> {
    TEMPLATES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !name.ends_with(".html"))
        .collect()
}

fn render(renderer: &str, fixture: &Fixture) -> String {
    let words = fixture.words.clone();
    let templates = Renderer::new(
        Arc::new(move |key: &str| words.get(key).cloned()),
        super::render::builtin_types(),
    )
    .unwrap();
    let html = templates
        .block(
            renderer,
            &BlockView {
                kind: &fixture.block.kind,
                title: fixture.block.title.clone(),
                data: &fixture.block.data,
                heading: fixture.block.heading,
                design: &fixture.block.design,
                target: fixture.block.target.as_deref(),
                page: "",
                path: &fixture.block.path,
                endpoint: fixture.block.endpoint.as_deref(),
                address: &fixture.block.address,
                compact: fixture.block.compact,
                hosted: false,
                headed: fixture.block.headed,
            },
        )
        .unwrap_or_else(|e| panic!("{renderer}: {e:#}"));
    normalize(&html).unwrap_or_else(|e| panic!("{renderer} isn't markup this reads: {e}\n{html}"))
}

fn fixture(name: &str) -> Fixture {
    let path = root().join("fixtures").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{name} has no fixture ({}): {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every fixture's name (`media`, `media.video`), sorted.
fn fixtures() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root().join("fixtures"))
        .unwrap()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".json").map(str::to_owned)
        })
        .collect();
    names.sort();
    names
}

/// The renderer a fixture is of: its name to the first `.`.
fn renderer_of(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

#[test]
fn every_template_has_a_fixture_and_every_fixture_a_template() {
    let names = fixtures();
    let templates = block_templates();
    for renderer in &templates {
        assert!(
            names.iter().any(|n| renderer_of(n) == *renderer),
            "the template {renderer} has no fixture: templates/fixtures/{renderer}.json"
        );
    }
    for name in &names {
        assert!(
            templates.contains(&renderer_of(name)),
            "the fixture {name} is of no template"
        );
    }
}

#[test]
fn every_template_renders_its_snapshot() {
    let update = std::env::var_os("UNA_UPDATE_SNAPSHOTS").is_some();
    let mut failed = Vec::new();
    for name in fixtures() {
        let renderer = renderer_of(&name);
        let fixture = fixture(&name);
        assert_eq!(
            super::render::renderer(&fixture.block.kind),
            Some(renderer),
            "{name}'s fixture is a block of another renderer's kind"
        );
        let tree = render(renderer, &fixture);
        let path = root().join("snapshots").join(format!("{name}.txt"));
        if update {
            std::fs::write(&path, &tree).unwrap();
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(held) if held == tree => {}
            Ok(held) => failed.push(format!("{name}:\n--- held\n{held}--- now\n{tree}")),
            Err(_) => failed.push(format!("{name} has no snapshot: {}", path.display())),
        }
    }
    assert!(
        failed.is_empty(),
        "templates no longer render their snapshots (UNA_UPDATE_SNAPSHOTS=1 writes them):\n{}",
        failed.join("\n")
    );
}

#[test]
fn every_template_has_a_component_and_every_renderer_a_template() {
    let templates = block_templates();
    for renderer in &templates {
        let component = web_blocks().join(format!("{renderer}.tsx"));
        assert!(
            component.is_file(),
            "the template {renderer} has no Solid component: {}",
            component.display()
        );
        assert!(
            RENDERERS.iter().any(|(_, r)| r == renderer),
            "no block kind is rendered with {renderer}"
        );
    }
    for (kind, renderer) in RENDERERS {
        assert!(
            templates.contains(renderer),
            "{kind} is rendered with {renderer}, which has no template"
        );
    }
}

/// The app's registry maps each kind to the component of the same name.
#[test]
fn the_apps_registry_maps_every_kind_as_the_server_does() {
    let path = web_blocks().join("registry.ts");
    let registry = std::fs::read_to_string(&path).unwrap();
    let mut mapped = BTreeMap::new();
    for line in registry.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix('\'') else {
            continue;
        };
        let Some((kind, rest)) = rest.split_once("': ") else {
            continue;
        };
        let renderer = rest.trim_end_matches(',');
        mapped.insert(kind.to_owned(), renderer.to_owned());
    }
    let server: BTreeMap<String, String> = RENDERERS
        .iter()
        .map(|(kind, renderer)| ((*kind).to_owned(), (*renderer).to_owned()))
        .collect();
    let camel = |name: &str| {
        name.split('_')
            .map(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
                    .unwrap_or_default()
            })
            .collect::<String>()
    };
    let expected: BTreeMap<String, String> = server
        .iter()
        .map(|(kind, renderer)| (kind.clone(), camel(renderer)))
        .collect();
    assert_eq!(mapped, expected, "{}", path.display());
}

/// Only sanitized rich text passes through unescaped.
#[test]
fn templates_pass_nothing_unescaped_but_html_fields() {
    for (name, source) in TEMPLATES {
        let mut rest = *source;
        while let Some(at) = rest.find("|safe") {
            let before = rest[..at].trim_end();
            let expression = before.rsplit(['{', ' ', '(']).next().unwrap_or_default();
            assert!(
                expression.ends_with("_html"),
                "{name} passes {expression:?} through unescaped"
            );
            rest = &rest[at + 5..];
        }
        assert!(!source.contains("autoescape false"), "{name}");
    }
}

/// A template whose output changed fails, which is what the guardrail is.
#[test]
fn a_changed_template_fails_its_snapshot() {
    let fixture = fixture("post");
    let held = render("post", &fixture);
    let mut changed = fixture;
    changed.block.data["title"] = Value::String("Another title".into());
    assert_ne!(render("post", &changed), held);
}
