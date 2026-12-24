//! Modules are wired when a server starts, not on the first request: every
//! set of modules a site may choose boots, and every module declares the
//! extensions it reads (`Registrar::requires`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sqlx::PgPool;
use una_kernel::Manifest;
use una_server::ModuleSet;
use una_testkit::TestApp;

/// `wanted` and every module it depends on, directly or through others.
fn closure<'a>(manifests: &'a [Manifest], wanted: &'a str) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut next = vec![wanted];
    while let Some(name) = next.pop() {
        if found.insert(name)
            && let Some(manifest) = manifests.iter().find(|m| m.name == name)
        {
            next.extend(manifest.depends_on);
        }
    }
    found
}

/// Each optional module with only what it depends on beside the core
/// modules. What a module needs of others only becomes available as modules
/// are added, so a module that starts in its smallest set starts in every
/// set that has it, and the full set (every other test's) shows that no
/// two of them clash.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_optional_module_boots_with_only_its_dependencies(pool: PgPool) {
    let manifests: Vec<Manifest> = modules::all().iter().map(|m| m.manifest()).collect();
    let optional: Vec<&str> = manifests
        .iter()
        .filter(|m| !m.core)
        .map(|m| m.name)
        .collect();
    assert!(optional.contains(&"posts"), "{optional:?}");

    let core_only = BTreeSet::new();
    let sets = std::iter::once(core_only).chain(optional.iter().map(|m| closure(&manifests, m)));
    for kept in sets {
        let set = optional
            .iter()
            .filter(|name| !kept.contains(*name))
            .fold(ModuleSet::standard(), |set, name| set.without(*name));
        let modules = set.build().unwrap();
        // Panics when the registry or the kernel refuses the set, and
        // builds the router the routes are merged into.
        TestApp::with_modules(&pool, modules, |_| {}).await;
    }
}

/// The types in `text` between each `before` and its `>`, as written there:
/// `una_acl::Acl` for `.ext::<una_acl::Acl>()`.
fn types_after<'a>(text: &'a str, before: &str) -> BTreeSet<&'a str> {
    text.split(before)
        .skip(1)
        .filter_map(|rest| rest.split('>').next())
        .map(str::trim)
        .collect()
}

/// A type's name without its path.
fn name_of(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// Whether `code`, all of one crate's, defines the type it writes as
/// `path`.
fn defines(code: &str, path: &str) -> bool {
    !path.starts_with("una_")
        && ["struct", "enum", "type"].iter().any(|item| {
            let definition = format!("{item} {}", name_of(path));
            code.match_indices(&definition).any(|(at, found)| {
                !code[at + found.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
            })
        })
}

/// The code of every source file under `dir`, without its comments.
fn code_in(dir: &Path) -> String {
    let mut code = String::new();
    let mut next = vec![dir.to_path_buf()];
    while let Some(dir) = next.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                next.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(path).unwrap();
                for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                    code.push_str(line);
                    code.push('\n');
                }
            }
        }
    }
    code
}

/// The crates of this repository that hold modules, by name.
fn module_crates() -> BTreeMap<String, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    ["crates", "modules"]
        .iter()
        .flat_map(|dir| std::fs::read_dir(root.join(dir)).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("src").is_dir())
        .map(|path: PathBuf| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, code_in(&path.join("src")))
        })
        // The test kit's module is no site's; its helpers read what the
        // modules under test register.
        .filter(|(name, code)| code.contains("impl Module for ") && name != "una-testkit")
        .collect()
}

/// A read that isn't declared is found only by the request that makes it.
#[test]
fn modules_declare_the_extensions_they_read() {
    let crates = module_crates();
    assert!(crates.contains_key("una-social") && crates.contains_key("posts"));
    let mut faults = Vec::new();
    for (name, code) in &crates {
        let mut read = types_after(code, ".ext::<");
        read.extend(types_after(code, ": Ext<"));
        // A type of the crate's own is registered beside what reads it.
        read.retain(|path| !defines(code, path));
        let read: BTreeSet<&str> = read.into_iter().map(name_of).collect();
        let declared: BTreeSet<&str> = types_after(code, ".requires::<")
            .into_iter()
            .map(name_of)
            .collect();
        for ty in read.difference(&declared) {
            faults.push(format!("{name} reads `{ty}` and doesn't declare it"));
        }
        for ty in declared.difference(&read) {
            faults.push(format!("{name} declares `{ty}` and doesn't read it"));
        }
    }
    assert!(
        faults.is_empty(),
        "declare what a module reads with `r.requires::<T>()`, or read what it can do \
         without with `try_ext`:\n{}",
        faults.join("\n")
    );
}
