//! `una make kind`: a module with a content kind of its own, a table, its
//! card and the triggers that keep it current, handlers by the rules every
//! kind shares, a setting, a part of a member's export, both catalogs and
//! tests, and what to add by hand to have it used.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, bail};
use clap::Args;
use serde_json::Value;
use una_kernel::Module;

use crate::generate;
use crate::scaffold::{
    MODULE_BUILD_RS, ensure_writable_dir, to_pascal_case, validate_module_name, write_file,
};

#[derive(Args)]
pub(crate) struct Kind {
    /// The module, named for several of them (e.g. `recipes`).
    module: String,
    /// The kind, named for one (e.g. `recipe`).
    kind: String,
    /// Parent directory of the site's modules.
    #[arg(long, default_value = "modules")]
    dir: PathBuf,
}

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

/// What the templates bring into scope or declare: a kind of one of these
/// names wouldn't compile.
const USED: &[&str] = &[
    "Acl",
    "Arc",
    "Audience",
    "Card",
    "Cards",
    "CheckedNew",
    "Error",
    "Ext",
    "Id",
    "Json",
    "Module",
    "Option",
    "Page",
    "Path",
    "Problem",
    "Query",
    "Quota",
    "Registrar",
    "Result",
    "Row",
    "Selected",
    "Some",
    "State",
    "String",
    "Subject",
    "Valid",
    "Validate",
    "Vec",
    "Viewer",
    "Written",
];

pub(crate) fn run(modules: &[Arc<dyn Module>], args: &Kind) -> anyhow::Result<()> {
    if Path::new("crates/una-kernel/Cargo.toml").is_file() {
        bail!(
            "a kind of una-rs's own shares its `migrations/` and budgets: start from modules/posts"
        );
    }
    let document = serde_json::to_value(crate::openapi(modules)?)?;
    check_free(&document, &args.module, &args.kind)?;
    let root = write(&args.module, &args.kind, &args.dir)?;
    println!("Created {}", root.display());
    let workspace = fs::read_to_string("Cargo.toml").context("reading Cargo.toml")?;
    print_steps(&args.module, &args.kind, &args.dir, &workspace);
    Ok(())
}

/// Refuses names that this binary's API has already.
fn check_free(document: &Value, module: &str, kind: &str) -> anyhow::Result<()> {
    validate_module_name(module)?;
    generate::validate_name(kind)?;
    if module == kind {
        bail!("name the module for several and the kind for one, for example `recipes recipe`");
    }
    let pascal = to_pascal_case(kind);
    let base = format!("/{module}");
    let paths = document["paths"].as_object().context("no paths")?;
    let taken = |path: &String| *path == base || path.starts_with(&format!("{base}/"));
    if paths.keys().any(taken) {
        bail!("`{module}` has routes in this site already: choose another name");
    }
    let schemas = &document["components"]["schemas"];
    let types = [
        pascal.clone(),
        format!("New{pascal}"),
        format!("{pascal}Changes"),
    ];
    if USED.contains(&&*pascal) || types.iter().any(|name| schemas.get(name).is_some()) {
        bail!("`{kind}` would have the name of a type there is already: choose another");
    }
    Ok(())
}

fn write(module: &str, kind: &str, modules: &Path) -> anyhow::Result<PathBuf> {
    let root = modules.join(module);
    ensure_writable_dir(&root, false)?;
    let version = generate::next_version(modules)?;
    let migration = format!("migrations/{version}_{module}_items.sql");
    let test = format!("tests/{module}.rs");
    let files: [(&str, &str); 10] = [
        ("Cargo.toml", include_str!("templates/kind_cargo.toml.tmpl")),
        ("build.rs", MODULE_BUILD_RS),
        (&migration, include_str!("templates/kind.sql.tmpl")),
        ("src/lib.rs", include_str!("templates/kind_lib.rs.tmpl")),
        ("src/api.rs", include_str!("templates/kind_api.rs.tmpl")),
        ("src/view.rs", include_str!("templates/kind_view.rs.tmpl")),
        (
            "src/export.rs",
            include_str!("templates/kind_export.rs.tmpl"),
        ),
        ("i18n/en.json", include_str!("templates/kind_en.json.tmpl")),
        ("i18n/ru.json", include_str!("templates/kind_ru.json.tmpl")),
        (&test, include_str!("templates/kind_test.rs.tmpl")),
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

/// The lines `workspace` still needs under `[workspace.dependencies]`, each
/// platform crate from where the site takes `una-kernel`.
fn missing_dependencies(workspace: &str) -> Vec<String> {
    let line_of = |name: &str| {
        let named = |line: &&str| generate::key_of(line) == Some(name);
        workspace.lines().find(named)
    };
    let kernel = line_of("una-kernel").unwrap_or("una-kernel = { version = \"*\" }");
    let mut missing: Vec<String> = CRATES
        .iter()
        .filter(|name| line_of(name).is_none())
        .map(|name| kernel.replace("una-kernel", name))
        .collect();
    if line_of("futures").is_none() {
        missing.push("futures = \"0.3\"".to_owned());
    }
    missing
}

fn print_steps(module: &str, kind: &str, dir: &Path, workspace: &str) {
    let (pascal, title) = (to_pascal_case(module), title(kind));
    println!("\nNext steps:");
    println!("  1. Under [workspace.dependencies] in Cargo.toml add");
    println!("       {module} = {{ path = {:?} }}", dir.join(module));
    for line in missing_dependencies(workspace) {
        println!("       {line}");
    }
    println!(
        "  2. Under [dependencies] in site/Cargo.toml add `{module} = {{ workspace = true }}`"
    );
    println!("  3. Add `Arc::new({module}::{pascal}Module)` in site/src/modules.rs");
    println!("  4. In site/tests/guardrails.rs give its list a budget and three items to list:");
    println!(
        "{}",
        filled(include_str!("templates/kind_budget.rs.tmpl"), module, kind)
    );
    println!("     and, where they are checked, say where the export has its items:");
    println!("       (\"{module}_items.id\", guardrails::Exported::In(\"{module}\"))");
    println!("  5. `scripts/sqlx-prepare.sh`, and commit .sqlx/ with it");
    println!("  6. Word it in i18n/: ru.json has \"{title}\" in English still");
    println!("The web app has no page for it: links to /{module}/<id> need one.");
}

#[cfg(test)]
#[path = "generate_kind_tests.rs"]
mod tests;
