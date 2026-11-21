//! Holds `una.example.toml` and `una.production.example.toml` to the code.
//!
//! The example names every key the server reads: the fields of
//! [`Config`] and of every section a module declares with
//! `Registrar::config`. A key added to the code and not to the example
//! fails here, and so does one in either file that the code doesn't read.
//!
//! In the files, a line `# key = value` is a key that is unset by default;
//! the tests read the files both as they are and with those lines
//! uncommented.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use figment::Figment;
use figment::providers::{Format, Toml};
use serde_json::Value;
use una_kernel::{Config, Registry};

const EXAMPLE: &str = "una.example.toml";
const PRODUCTION: &str = "una.production.example.toml";

/// The one key the example leaves commented although it has a default: the
/// default is the built-in development key, which nobody should copy.
const COMMENTED_WITH_DEFAULT: &[&str] = &["secret_key"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The key of a `# key = value` line.
fn commented_key(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('#')?.trim_start();
    let (key, value) = rest.split_once('=')?;
    let key = key.trim_end();
    let is_key = key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    (is_key && !value.trim().is_empty()).then_some(key)
}

/// The header of a `# [section.key.name]` line: a table of a section's
/// entries, commented out with its keys because a site has none by default.
fn commented_header(line: &str) -> Option<&str> {
    let header = line.strip_prefix('#')?.trim();
    let name = header.strip_prefix('[')?.strip_suffix(']')?;
    let is_name = name.contains('.')
        && name.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        });
    is_name.then_some(header)
}

/// The file with every commented key and entry table set.
fn uncommented(text: &str) -> String {
    text.lines()
        .map(|line| match (commented_key(line), commented_header(line)) {
            (Some(_), _) => line.strip_prefix('#').unwrap_or(line).trim_start(),
            (None, Some(header)) => header,
            (None, None) => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A default that leaves the key unset: none, or a table with no entries.
fn unset(default: &Value) -> bool {
    default.is_null() || default.as_object().is_some_and(|table| table.is_empty())
}

fn parse(name: &str, text: &str) -> Value {
    Figment::from(Toml::string(text))
        .extract()
        .unwrap_or_else(|e| panic!("{name} is not valid TOML: {e}"))
}

/// Every key of a configuration as `key` or `section.key`, with its value.
fn keys(config: &Value) -> BTreeMap<String, Value> {
    let mut keys = BTreeMap::new();
    for (name, value) in config.as_object().expect("a table") {
        match value {
            Value::Object(table) => {
                for (key, value) in table {
                    keys.insert(format!("{name}.{key}"), value.clone());
                }
            }
            _ => {
                keys.insert(name.clone(), value.clone());
            }
        }
    }
    keys
}

fn registry() -> Registry {
    Registry::build(&modules::all()).expect("the module registry")
}

/// Every key the code reads, with its default (`null` when unset).
fn defaults(registry: &Registry) -> BTreeMap<String, Value> {
    let mut config = serde_json::to_value(Config::default()).unwrap();
    let table = config.as_object_mut().unwrap();
    for section in registry.config_sections() {
        let taken = table.insert(section.name.to_owned(), section.defaults.clone());
        assert!(
            taken.is_none(),
            "[{}] of module `{}` has the name of a key of the server's own",
            section.name,
            section.module
        );
    }
    keys(&config)
}

/// Reads a file's values the way the server does: the core keys into
/// [`Config`], and each module's table into the type that module declared.
fn fit(name: &str, registry: &Registry, config: &Value) -> Config {
    let loaded: Config = serde_json::from_value(config.clone())
        .unwrap_or_else(|e| panic!("{name} does not fit the configuration: {e}"));
    for section in registry.config_sections() {
        if let Some(table) = config.get(section.name) {
            section
                .check(table)
                .unwrap_or_else(|e| panic!("{name}: {e:#}"));
        }
    }
    loaded
}

#[test]
fn the_example_names_every_key_the_code_reads_and_no_other() {
    let registry = registry();
    let known: BTreeSet<String> = defaults(&registry).into_keys().collect();
    let example: BTreeSet<String> = keys(&parse(EXAMPLE, &uncommented(&read(EXAMPLE))))
        .into_keys()
        .collect();

    let undocumented: Vec<_> = known.difference(&example).collect();
    assert!(
        undocumented.is_empty(),
        "{EXAMPLE} is missing keys the code reads: {undocumented:?}. Add each with its \
         default and a line saying what it does (commented out when it is unset by default)."
    );
    let unknown: Vec<_> = example.difference(&known).collect();
    assert!(
        unknown.is_empty(),
        "{EXAMPLE} has keys the code does not read: {unknown:?}"
    );
}

#[test]
fn the_example_states_the_defaults() {
    let registry = registry();
    let defaults = defaults(&registry);
    let text = read(EXAMPLE);

    for (key, value) in keys(&parse(EXAMPLE, &text)) {
        assert_eq!(
            Some(&value),
            defaults.get(&key),
            "{EXAMPLE} sets {key} to something other than its default"
        );
    }
    // What is left is commented out, and so must be unset by default: a
    // commented line whose value isn't the default would misstate it.
    let set: BTreeSet<String> = keys(&parse(EXAMPLE, &text)).into_keys().collect();
    for (key, default) in &defaults {
        if set.contains(key) || COMMENTED_WITH_DEFAULT.contains(&key.as_str()) {
            continue;
        }
        assert!(
            unset(default),
            "{EXAMPLE} comments out {key}, whose default is {default}: state it uncommented"
        );
    }
    for key in &set {
        assert!(
            !unset(&defaults[key]),
            "{EXAMPLE} sets {key}, which is unset by default: comment the line out"
        );
    }
}

/// A section's tables of named entries (`[sign_in.providers.<id>]`), which
/// have no keys by default: the example's commented entries name, between
/// them, every key an entry has and no other.
#[test]
fn the_example_names_every_key_of_an_entry() {
    let registry = registry();
    let example = parse(EXAMPLE, &uncommented(&read(EXAMPLE)));
    let mut checked = 0;
    for section in registry.config_sections() {
        for entries in &section.entries {
            let name = format!("{}.{}", section.name, entries.key);
            let known: BTreeSet<&str> = entries
                .defaults
                .as_object()
                .unwrap_or_else(|| panic!("an entry of [{name}] is a table"))
                .keys()
                .map(String::as_str)
                .collect();
            let given = example[section.name][entries.key]
                .as_object()
                .unwrap_or_else(|| {
                    panic!("{EXAMPLE} has no commented [{name}.<id>] entry to show its keys")
                });
            let mut named = BTreeSet::new();
            for (id, entry) in given {
                let entry = entry
                    .as_object()
                    .unwrap_or_else(|| panic!("[{name}.{id}] is a table"));
                named.extend(entry.keys().map(String::as_str));
            }
            let missing: Vec<_> = known.difference(&named).collect();
            assert!(
                missing.is_empty(),
                "{EXAMPLE}'s [{name}.<id>] entries leave out {missing:?}: add each to one of them"
            );
            let unknown: Vec<_> = named.difference(&known).collect();
            assert!(
                unknown.is_empty(),
                "{EXAMPLE}'s [{name}.<id>] entries have keys the code does not read: {unknown:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no section declares entries");
}

#[test]
fn both_examples_fit_the_types_the_code_reads() {
    let registry = registry();
    let known = defaults(&registry);
    for name in [EXAMPLE, PRODUCTION] {
        let text = read(name);
        for text in [text.clone(), uncommented(&text)] {
            let config = parse(name, &text);
            let unknown: Vec<_> = keys(&config)
                .into_keys()
                .filter(|key| !known.contains_key(key))
                .collect();
            assert!(
                unknown.is_empty(),
                "{name} has keys the code does not read: {unknown:?}"
            );
            fit(name, &registry, &config);
        }
    }
}

#[test]
fn the_example_starts_a_server_as_it_is() {
    let registry = registry();
    let config = fit(EXAMPLE, &registry, &parse(EXAMPLE, &read(EXAMPLE)));
    config
        .validate()
        .expect("the example is a valid configuration");
}

#[test]
fn the_production_example_is_refused_until_its_key_is_replaced() {
    let registry = registry();
    let mut config = fit(PRODUCTION, &registry, &parse(PRODUCTION, &read(PRODUCTION)));
    let error = config
        .validate()
        .expect_err("the placeholder key must not start a server");
    assert!(error.to_string().contains("secret_key"), "{error}");

    config.secret_key = "0123456789abcdef0123456789abcdef".into();
    config
        .validate()
        .expect("nothing else in the production example is refused");
}

/// The section names in `source` that `Config::section` is called with.
fn sections_read(file: &Path, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find(".section") {
        rest = &rest[at + ".section".len()..];
        let mut call = rest;
        if let Some(generic) = call.strip_prefix("::<") {
            let end = generic.find('>').expect("the end of a type argument");
            call = &generic[end + 1..];
        }
        // `.sections` and the like.
        let Some(arguments) = call.strip_prefix('(') else {
            continue;
        };
        let name = arguments
            .trim_start()
            .strip_prefix('"')
            .and_then(|literal| literal.split_once('"'))
            .map(|(name, _)| name)
            .unwrap_or_else(|| {
                panic!(
                    "{}: Config::section is called with something other than a literal name, \
                     so this test can't tell which section it reads",
                    file.display()
                )
            });
        names.push(name.to_owned());
    }
    names
}

fn rust_sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

/// A section read without being declared would be a set of keys this test
/// never sees, so the example could miss them.
#[test]
fn every_section_the_code_reads_is_declared() {
    let registry = registry();
    let declared: BTreeSet<&str> = registry.config_sections().iter().map(|s| s.name).collect();

    let mut files = Vec::new();
    for group in ["crates", "modules", "bin"] {
        for member in std::fs::read_dir(root().join(group)).unwrap() {
            let src = member.unwrap().path().join("src");
            if src.is_dir() {
                rust_sources(&src, &mut files);
            }
        }
    }
    let mut read = BTreeSet::new();
    for file in &files {
        for name in sections_read(file, &std::fs::read_to_string(file).unwrap()) {
            assert!(
                declared.contains(name.as_str()),
                "{} reads [{name}], which no module declares: call \
                 `r.config::<YourConfig>(\"{name}\")` in `Module::register` and add its keys to {EXAMPLE}",
                file.display()
            );
            read.insert(name);
        }
    }
    let unread: Vec<_> = declared
        .iter()
        .filter(|name| !read.contains(**name))
        .collect();
    assert!(unread.is_empty(), "declared and never read: {unread:?}");
}

#[test]
fn commented_keys_are_told_from_prose() {
    assert_eq!(
        commented_key("# docs = true   # the reference"),
        Some("docs")
    );
    assert_eq!(commented_key("#s3_bucket = \"una\""), Some("s3_bucket"));
    assert_eq!(
        commented_key("# With backend = \"s3\", the credentials"),
        None
    );
    assert_eq!(
        commented_key("# UNA_<SECTION>__<KEY>: UNA_DATABASE__URL"),
        None
    );
    assert_eq!(commented_key("bind = \"127.0.0.1:8080\""), None);
    assert_eq!(
        uncommented("[media]\n# s3_bucket = \"una\"\n# prose"),
        "[media]\ns3_bucket = \"una\"\n# prose"
    );
    // An entry's table is set with its keys; a section's own header, or a
    // bracket in prose, is not.
    assert_eq!(
        uncommented(
            "[sign_in]\n#\n# [sign_in.providers.google]\n# kind = \"google\"\n# [media]\n# [see the docs]"
        ),
        "[sign_in]\n#\n[sign_in.providers.google]\nkind = \"google\"\n# [media]\n# [see the docs]"
    );
    let entries = parse(
        EXAMPLE,
        &uncommented("[sign_in]\n# [sign_in.providers.google]\n# kind = \"google\""),
    );
    assert_eq!(entries["sign_in"]["providers"]["google"]["kind"], "google");
    assert!(unset(&serde_json::json!({})));
    assert!(!unset(&serde_json::json!({ "a": 1 })));
    assert!(!unset(&serde_json::json!([])));
}
