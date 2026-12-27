//! `una make kind`: a module with a content kind of its own, a table, its
//! card and the triggers that keep it current, handlers by the rules every
//! kind shares, a setting, a part of a member's export, both catalogs and
//! tests, and what to add by hand to have it used.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, bail};
use clap::Args;
use serde_json::Value;
use toml::Table;
use una_kernel::{Module, Registry};

use crate::generate;
use crate::scaffold::{
    MODULE_BUILD_RS, to_pascal_case, validate_crate_name, validate_module_name, write_file,
};

#[derive(Args)]
pub(crate) struct Kind {
    /// The module, named for several of them (e.g. `recipes`).
    module: String,
    /// The kind, named for one (e.g. `recipe`).
    kind: String,
}

/// Where a site keeps its modules, which its scripts and guardrails read.
const MODULES: &str = "modules";

/// A kind's longest name: the guardrails' items are written by a member
/// whose handle, of at most 30 characters, is `ana_` and the kind.
const MAX_KIND: usize = 26;

/// The platform's crates a kind's module uses.
const CRATES: &[&str] = &[
    "una-acl",
    "una-content",
    "una-core",
    "una-identity",
    "una-kernel",
    "una-server",
    "una-social",
    "una-testkit",
];

const API: &str = include_str!("templates/kind_api.rs.tmpl");
const BUDGET: &str = include_str!("templates/kind_budget.rs.tmpl");
const EN: &str = include_str!("templates/kind_en.json.tmpl");
const EXPORT: &str = include_str!("templates/kind_export.rs.tmpl");
const LIB: &str = include_str!("templates/kind_lib.rs.tmpl");
const TEST: &str = include_str!("templates/kind_test.rs.tmpl");
const VIEW: &str = include_str!("templates/kind_view.rs.tmpl");

pub(crate) fn run(modules: &[Arc<dyn Module>], args: &Kind) -> anyhow::Result<()> {
    if Path::new("crates/una-kernel/Cargo.toml").is_file() {
        bail!(
            "a kind of una-rs's own shares its `migrations/` and budgets: start from modules/posts"
        );
    }
    let (module, kind) = (&args.module, &args.kind);
    let workspace = fs::read_to_string("Cargo.toml").unwrap_or_default();
    let missing = missing_dependencies(&workspace)?;
    Taken::by(modules)?.refuse(module, kind)?;
    let root = write(module, kind, Path::new(MODULES))?;
    println!("Created {}", root.display());
    print_steps(module, kind, &missing);
    Ok(())
}

/// The names a site has already, which a new module's would clash with.
pub(crate) struct Taken {
    modules: HashSet<String>,
    /// Of settings groups, which a module with a kind has under its name.
    settings: HashSet<String>,
    /// Of the configuration file, which a plain module has under its name.
    sections: HashSet<String>,
    paths: Vec<String>,
    operations: HashSet<String>,
    schemas: HashSet<String>,
    tables: HashSet<String>,
    messages: HashSet<String>,
}

impl Taken {
    /// Those of a server that runs `modules`.
    pub(crate) fn by(modules: &[Arc<dyn Module>]) -> anyhow::Result<Self> {
        let registry = Registry::build(modules)?;
        let names = registry.manifests().iter().map(|m| m.name.to_owned());
        let settings = registry.settings_keys().map(str::to_owned);
        let sections = registry.config_sections().iter().map(|s| s.name.to_owned());
        let config = serde_json::to_value(una_kernel::Config::default())?;
        let core = config.as_object().into_iter().flatten();
        let core = core.map(|(key, _)| key.clone());
        let sql = registry.migrator().iter().map(|m| m.sql.as_str());
        let mut messages = HashSet::new();
        for (_, json) in registry.catalogs() {
            let catalog: serde_json::Map<String, Value> = serde_json::from_str(json)?;
            messages.extend(catalog.into_iter().map(|(key, _)| key));
        }
        let mut taken = Self {
            modules: names.collect(),
            settings: settings.collect(),
            sections: sections.chain(core).collect(),
            tables: sql.flat_map(created_tables).collect(),
            messages,
            ..Self::in_document(&serde_json::to_value(crate::openapi(modules)?)?)
        };
        taken.modules.insert("kernel".to_owned());
        Ok(taken)
    }

    /// Those of an API document alone.
    fn in_document(document: &Value) -> Self {
        let keys = |object: &Value| -> Vec<String> {
            let object = object.as_object().into_iter().flatten();
            object.map(|(key, _)| key.clone()).collect()
        };
        let items = document["paths"].as_object().into_iter().flatten();
        let operations = items
            .flat_map(|(_, item)| item.as_object().into_iter().flatten())
            .filter_map(|(_, operation)| operation["operationId"].as_str())
            .map(str::to_owned);
        Self {
            modules: HashSet::new(),
            settings: HashSet::new(),
            sections: HashSet::new(),
            paths: keys(&document["paths"]),
            operations: operations.collect(),
            schemas: keys(&document["components"]["schemas"])
                .into_iter()
                .collect(),
            tables: HashSet::new(),
            messages: HashSet::new(),
        }
    }

    /// What any new module's name must not be, with or without a kind.
    fn refuse_module(&self, module: &str) -> anyhow::Result<()> {
        validate_crate_name(module)?;
        let base = format!("/{module}");
        let under = format!("{base}/");
        let routed = |path: &String| *path == base || path.starts_with(&under);
        if self.modules.contains(module) || self.paths.iter().any(routed) {
            bail!("this site has a `{module}` already: choose another name for the module");
        }
        let table = format!("{module}_items");
        if self.tables.contains(&table) {
            bail!("this site has a table `{table}` already: choose another name for the module");
        }
        Ok(())
    }

    fn refuse_operations(&self, api: &str) -> anyhow::Result<()> {
        let ids = operation_ids(api);
        if let Some(id) = ids.iter().find(|id| self.operations.contains(*id)) {
            bail!("this site's API has an operation `{id}` already: choose another name");
        }
        Ok(())
    }

    /// For `una make module`, whose routes are `api`.
    pub(crate) fn refuse_plain(&self, module: &str, api: &str) -> anyhow::Result<()> {
        self.refuse_module(module)?;
        if self.sections.contains(module) {
            bail!("this site's configuration has a [{module}] already: choose another name");
        }
        self.refuse_operations(api)?;
        let item = format!("{}Item", to_pascal_case(module));
        for name in [format!("New{item}"), item] {
            if self.schemas.contains(&name) {
                bail!("there is a type `{name}` already: choose another name for the module");
            }
        }
        Ok(())
    }

    fn refuse(&self, module: &str, kind: &str) -> anyhow::Result<()> {
        self.refuse_module(module)?;
        if self.settings.contains(module) {
            bail!("this site has settings named `{module}` already: choose another name");
        }
        validate_module_name(kind).map_err(|_| {
            anyhow::anyhow!("invalid kind `{kind}`: use lowercase ASCII letters, digits and single underscores, starting with a letter, and no Rust keyword")
        })?;
        if kind.len() > MAX_KIND {
            bail!("`{kind}` is longer than {MAX_KIND} characters");
        }
        if module == kind {
            bail!("name the module for several and the kind for one, for example `recipes recipe`");
        }
        self.refuse_operations(&filled(API, module, kind))?;
        let pascal = to_pascal_case(kind);
        let types = [
            pascal.clone(),
            format!("New{pascal}"),
            format!("{pascal}Changes"),
        ];
        let used = used_names(module);
        if let Some(name) = types
            .iter()
            .find(|name| self.schemas.contains(*name) || used.contains(*name))
        {
            bail!("there is a type `{name}` already: choose another name for the kind");
        }
        // The platform's own kinds are worded in its catalogs, as this one
        // will be: a second kind of the same name would take its place.
        let catalog: serde_json::Map<String, Value> =
            serde_json::from_str(&filled(EN, module, kind))?;
        if let Some(key) = catalog.keys().find(|key| self.messages.contains(*key)) {
            bail!("this site words `{key}` already: choose other names");
        }
        Ok(())
    }
}

/// The tables `sql` creates.
fn created_tables(sql: &str) -> Vec<String> {
    let lower = sql.to_lowercase();
    let mut tables = Vec::new();
    for rest in lower.split("create table").skip(1) {
        let rest = rest.trim_start();
        let rest = rest.strip_prefix("if not exists").unwrap_or(rest);
        let name = rest.trim_start().split(|c: char| !is_word(c)).next();
        tables.extend(name.map(str::to_owned));
    }
    tables
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn operation_ids(source: &str) -> Vec<String> {
    let ids = source.split("operation_id = \"").skip(1);
    ids.filter_map(|rest| Some(rest.split_once('"')?.0.to_owned()))
        .collect()
}

/// Every word of the generated code but the kind's own names: a type of one
/// of these would clash with what a file imports or declares.
fn used_names(module: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    for template in [LIB, API, VIEW, EXPORT, TEST] {
        // Left as it is, a placeholder is part of the word it stands in.
        let code = template
            .replace("__MODULE_PASCAL__", &to_pascal_case(module))
            .replace("__MODULE__", module);
        let lines = code.lines().filter(|l| !l.trim_start().starts_with("//"));
        for line in lines {
            names.extend(line.split(|c| !is_word(c)).map(str::to_owned));
        }
    }
    names
}

fn write(module: &str, kind: &str, modules: &Path) -> anyhow::Result<PathBuf> {
    let root = modules.join(module);
    if root.exists() {
        bail!("{} is there already", root.display());
    }
    let version = generate::next_version(modules)?;
    let migration = format!("migrations/{version}_{module}_items.sql");
    let test = format!("tests/{module}.rs");
    let files: [(&str, &str); 10] = [
        ("Cargo.toml", include_str!("templates/kind_cargo.toml.tmpl")),
        ("build.rs", MODULE_BUILD_RS),
        (&migration, include_str!("templates/kind.sql.tmpl")),
        ("src/lib.rs", LIB),
        ("src/api.rs", API),
        ("src/view.rs", VIEW),
        ("src/export.rs", EXPORT),
        ("i18n/en.json", EN),
        ("i18n/ru.json", include_str!("templates/kind_ru.json.tmpl")),
        (&test, TEST),
    ];
    for (file, template) in files {
        write_file(&root.join(file), &filled(template, module, kind))?;
    }
    Ok(root)
}

fn filled(template: &str, module: &str, kind: &str) -> String {
    template
        .replace("__MODULE_PASCAL__", &to_pascal_case(module))
        .replace("__KIND_PASCAL__", &to_pascal_case(kind))
        .replace("__MODULE_TITLE__", &title(module))
        .replace("__KIND_TITLE__", &title(kind))
        .replace("__MODULE_WORDS__", &module.replace('_', " "))
        .replace("__KIND_WORDS__", &kind.replace('_', " "))
        .replace("__MODULE__", module)
        .replace("__KIND__", kind)
}

/// `job_ads` as `Job ads`.
fn title(name: &str) -> String {
    let words = name.replace('_', " ");
    let (first, rest) = words.split_at(words.len().min(1));
    format!("{}{rest}", first.to_uppercase())
}

/// The lines the site's `workspace` manifest still needs under
/// `[workspace.dependencies]`, each platform crate from where the site takes
/// `una-kernel`.
fn missing_dependencies(workspace: &str) -> anyhow::Result<Vec<String>> {
    let manifest: Table = workspace.parse().context("reading Cargo.toml")?;
    let dependencies = manifest
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table);
    let kernel = dependencies.and_then(|d| Some((d, source_of(d.get("una-kernel")?)?)));
    let Some((dependencies, source)) = kernel else {
        bail!(
            "run this in the site's folder: no Cargo.toml here has `una-kernel` under [workspace.dependencies]"
        );
    };
    let lacks = |name: &str| !dependencies.contains_key(name);
    let platform = CRATES.iter().filter(|name| lacks(name));
    let mut missing: Vec<String> = platform
        .map(|name| format!("{name} = {}", source.of(name)))
        .collect();
    if lacks("futures") {
        missing.push("futures = \"0.3\"".to_owned());
    }
    Ok(missing)
}

/// Where a dependency comes from, without the features one crate has and
/// another may not. A path into una-rs's `crates/` is each crate's own.
fn source_of(dependency: &toml::Value) -> Option<Source> {
    const KEYS: &[&str] = &["path", "git", "tag", "branch", "rev", "version", "registry"];
    if let Some(version) = dependency.as_str() {
        return Some(Source(vec![("version", version.to_owned())]));
    }
    let table = dependency.as_table()?;
    let given = |key: &&'static str| Some((*key, table.get(*key)?.as_str()?.to_owned()));
    let source: Vec<_> = KEYS.iter().filter_map(given).collect();
    (!source.is_empty()).then_some(Source(source))
}

struct Source(Vec<(&'static str, String)>);

impl Source {
    fn of(&self, name: &str) -> String {
        let parts = self.0.iter().map(|(key, value)| {
            let value = match *key {
                "path" => value.replace("una-kernel", name),
                _ => value.clone(),
            };
            format!("{key} = {}", toml::Value::String(value))
        });
        format!("{{ {} }}", parts.collect::<Vec<_>>().join(", "))
    }
}

fn print_steps(module: &str, kind: &str, missing: &[String]) {
    let (pascal, title) = (to_pascal_case(module), title(kind));
    println!("\nNext steps:");
    println!("  1. Under [workspace.dependencies] in Cargo.toml add");
    println!("       {module} = {{ path = \"{MODULES}/{module}\" }}");
    for line in missing {
        println!("       {line}");
    }
    println!(
        "  2. Under [dependencies] in site/Cargo.toml add `{module} = {{ workspace = true }}`"
    );
    println!("  3. Add `Arc::new({module}::{pascal}Module)` in site/src/modules.rs");
    println!(
        "  4. In site/tests/guardrails.rs give its list a budget and three items, and say what exports them:"
    );
    println!("{}", budget(module, kind));
    println!("  5. `scripts/sqlx-prepare.sh`, and commit .sqlx/ with it");
    println!("  6. Word it in i18n/: ru.json has \"{title}\" in English still");
    println!("The web app has no page for it, so nothing links to an item. With one, name it");
    println!("in `path` in src/lib.rs, and notifications and emails link to it.");
}

/// What step 4 adds, in the words of this site's guardrails: one made by an
/// earlier version may have no `exported`.
fn budget(module: &str, kind: &str) -> String {
    let guardrails = fs::read_to_string("site/tests/guardrails.rs").unwrap_or_default();
    let lines = filled(BUDGET, module, kind);
    if guardrails.contains("fn exported()") {
        return lines;
    }
    lines
        .replace(
            "// in exported()",
            "// in what a test gives `guardrails::export_is_declared`, as\n       \
             // docs/modules-outside-the-tree.md has it under \"The guardrails\"",
        )
        .replace("Exported::", "guardrails::Exported::")
}

#[cfg(test)]
#[path = "generate_kind_tests.rs"]
mod tests;
