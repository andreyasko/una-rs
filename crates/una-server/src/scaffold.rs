//! Developer scaffolding commands: `una new site <dir>` and `una make module <name>`
//! (what is added to a module that exists is in [`crate::generate`]).
//!
//! Generates standalone site workspaces and external module crates that follow
//! una-rs conventions (Rust 2024, static checked SQL, non-hour-00 UTC
//! migrations, typed config, OpenAPI annotations, and `una_testkit` guardrails).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{Context as _, bail};
use clap::Subcommand;

use una_kernel::Module;

use crate::{PLATFORM_EXPORTS, generate, generate_kind};

const DEFAULT_GIT_URL: &str = "https://github.com/andreyasko/una-rs.git";

#[derive(Subcommand)]
pub(crate) enum NewCommand {
    /// Scaffold a standalone site workspace built on una-rs.
    Site {
        /// Target directory for the new site workspace.
        dir: PathBuf,
        /// Use a local una-rs checkout path instead of a git tag dependency.
        #[arg(long, conflicts_with_all = ["una_git", "una_tag"])]
        una_path: Option<PathBuf>,
        /// Git URL of una-rs (used when `--una-path` is not set).
        #[arg(long, default_value = DEFAULT_GIT_URL)]
        una_git: String,
        /// Git tag of una-rs to pin (defaults to `v<version>`).
        #[arg(long)]
        una_tag: Option<String>,
        /// Also scaffold and wire an initial custom module in `modules/<name>`.
        #[arg(long)]
        with_module: Option<String>,
        /// Overwrite files inside an existing non-empty directory.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum MakeCommand {
    /// Scaffold a custom una-rs module crate under `modules/<name>`.
    Module {
        /// Module name in lowercase snake_case (e.g. `bookmarks`, `job_board`).
        name: String,
        /// Parent directory for modules (defaults to `./modules`).
        #[arg(long, default_value = "modules")]
        dir: PathBuf,
        /// Overwrite an existing module directory.
        #[arg(long)]
        force: bool,
    },
    /// Add a migration to a module, or to una-rs's own, with the version it
    /// must have.
    Migration(generate::Migration),
    /// Add a background job to a module.
    Job(generate::Part),
    /// Add a domain event to a module.
    Event(generate::Part),
    /// Add a module with a content kind: items with an audience, comments,
    /// reactions, moderation and a card in feeds.
    Kind(generate_kind::Kind),
}

pub(crate) fn run_new(cmd: NewCommand) -> anyhow::Result<()> {
    match cmd {
        NewCommand::Site {
            dir,
            una_path,
            una_git,
            una_tag,
            with_module,
            force,
        } => {
            let tag = una_tag.unwrap_or_else(this_tag);
            if let Some(module) = &with_module {
                // Those the new site will run, whatever this one does.
                refuse_taken(&crate::standard_modules(), module)?;
            }
            let dep = match una_path {
                Some(path) => PlatformDep::Path(path),
                None => PlatformDep::Git { url: una_git, tag },
            };
            scaffold_site(&dir, &dep, with_module.as_deref(), force)
        }
    }
}

fn refuse_taken(modules: &[Arc<dyn Module>], name: &str) -> anyhow::Result<()> {
    let api = module_api_rs(name, &to_pascal_case(name));
    generate_kind::Taken::by(modules)?.refuse_plain(name, &api)
}

pub(crate) fn run_make(modules: &[Arc<dyn Module>], cmd: MakeCommand) -> anyhow::Result<()> {
    match cmd {
        MakeCommand::Module { name, dir, force } => {
            // One that is there is written again only where it was asked for.
            if !(force && dir.join(&name).exists()) {
                refuse_taken(modules, &name)?;
            }
            let created = scaffold_module(&name, &dir, force)?;
            let pascal = to_pascal_case(&name);
            println!("Created module `{name}` at {}", created.display());
            println!("\nNext steps:");
            println!(
                "  1. Add `{name} = {{ path = \"modules/{name}\" }}` under [workspace.dependencies] in Cargo.toml, and `futures = \"0.3\"` if it isn't there"
            );
            println!(
                "  2. Add `{name} = {{ workspace = true }}` under [dependencies] in site/Cargo.toml"
            );
            println!("  3. Register `Arc::new({name}::{pascal}Module)` in site/src/modules.rs");
            println!("  4. Run `scripts/sqlx-prepare.sh` to prepare checked SQL queries");
            println!(
                "  5. In site/tests/guardrails.rs give `list{pascal}Items` a budget and items, and tell"
            );
            println!(
                "     `erasure_is_declared` and `export_is_declared` what becomes of `{name}_items.profile_id`"
            );
            Ok(())
        }
        MakeCommand::Migration(args) => generate::migration(&args),
        MakeCommand::Job(args) => generate::job(&args),
        MakeCommand::Event(args) => generate::event(&args),
        MakeCommand::Kind(args) => generate_kind::run(modules, &args),
    }
}

/// The tag this binary's version is released under.
fn this_tag() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

pub(crate) enum PlatformDep {
    Path(PathBuf),
    Git { url: String, tag: String },
}

impl PlatformDep {
    /// Whether the una-rs it names is this binary's version for certain. A
    /// checkout, or a tag picked by hand, may be another.
    fn is_this_version(&self) -> bool {
        matches!(self, Self::Git { tag, .. } if *tag == this_tag())
    }

    fn crate_line(&self, name: &str) -> String {
        match self {
            Self::Path(root) => {
                let p = root.join("crates").join(name);
                format!("{name} = {{ path = {:?} }}", p.to_string_lossy())
            }
            Self::Git { url, tag } => {
                format!("{name} = {{ git = {url:?}, tag = {tag:?} }}")
            }
        }
    }
}

pub(crate) fn validate_module_name(name: &str) -> anyhow::Result<()> {
    // Rust's keywords, those it has only reserved too, and una-rs's own.
    const RESERVED: &[&str] = &[
        "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
        "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
        "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub",
        "ref", "return", "self", "site", "static", "struct", "super", "trait", "true", "try",
        "type", "typeof", "una", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
    ];
    let bytes = name.as_bytes();
    let valid = bytes.len() >= 2
        && bytes.len() <= 32
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
        && !name.contains("__")
        && !name.ends_with('_');
    if !valid || RESERVED.contains(&name) {
        bail!(
            "invalid module name `{name}`: use 2 to 32 lowercase ASCII letters, digits and single underscores starting with a letter"
        );
    }
    Ok(())
}

/// Crates a module's name would hide: Rust's own, and those a generated
/// module depends on.
const CRATES: &[&str] = &[
    "alloc",
    "anyhow",
    "axum",
    "chrono",
    "core",
    "futures",
    "proc_macro",
    "serde",
    "serde_json",
    "sqlx",
    "std",
    "test",
    "tokio",
    "utoipa",
    "utoipa_axum",
];

/// A name a new module's crate can have.
pub(crate) fn validate_crate_name(name: &str) -> anyhow::Result<()> {
    validate_module_name(name)?;
    if PLATFORM_EXPORTS.contains(&name) {
        bail!("`{name}` is a part of the platform's export already: choose another name");
    }
    if name.starts_with("una_") {
        bail!("`{name}`: names that start with `una_` are the platform's");
    }
    if CRATES.contains(&name) {
        bail!("`{name}` is a crate a module uses: choose another name");
    }
    Ok(())
}

pub(crate) fn to_pascal_case(snake: &str) -> String {
    snake
        .split('_')
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect()
}

fn ensure_writable_dir(dir: &Path, force: bool) -> anyhow::Result<()> {
    if dir.exists() {
        let non_empty = fs::read_dir(dir)
            .with_context(|| format!("reading {}", dir.display()))?
            .next()
            .is_some();
        if non_empty && !force {
            bail!(
                "directory {} is not empty (pass --force to overwrite)",
                dir.display()
            );
        }
    }
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))
}

pub(crate) fn write_file(path: &Path, content: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let rust = path.extension().is_some_and(|e| e == "rs");
    let formatted = rust.then(|| rustfmt(content, path.parent()?)).flatten();
    fs::write(path, formatted.as_deref().unwrap_or(content))
        .with_context(|| format!("writing {}", path.display()))
}

/// `source` as `cargo fmt` leaves it: how a template's lines break and sort
/// depends on the names put in it. By the settings that hold in `dir`, not
/// where the command is run. `None` where there is no rustfmt.
fn rustfmt(source: &str, dir: &Path) -> Option<String> {
    let mut child = Command::new("rustfmt")
        .current_dir(dir)
        .args(["--edition", "2024"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let source = source.to_owned();
    // On its own, so that a full pipe on either side holds up neither.
    let writer = std::thread::spawn(move || input.write_all(source.as_bytes()));
    let output = child.wait_with_output().ok()?;
    writer.join().ok()?.ok()?;
    let formatted = String::from_utf8(output.stdout).ok()?;
    (output.status.success() && !formatted.is_empty()).then_some(formatted)
}

#[cfg(unix)]
fn mark_executable(path: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn mark_executable(_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

pub(crate) fn scaffold_site(
    dir: &Path,
    dep: &PlatformDep,
    with_module: Option<&str>,
    force: bool,
) -> anyhow::Result<()> {
    if let Some(m) = with_module {
        validate_crate_name(m)?;
    }
    ensure_writable_dir(dir, force)?;
    write_site_root_files(dir, dep, with_module)?;
    write_site_crate_files(dir, with_module)?;
    write_agent_files(dir)?;
    if let Some(m) = with_module {
        scaffold_module(m, &dir.join("modules"), force)?;
    }
    println!("Created una-rs site workspace at {}", dir.display());
    println!("\nNext steps:");
    println!("  1. cd {}", dir.display());
    println!("  2. cp .env.example .env && cp una.example.toml una.toml");
    if with_module.is_some() {
        println!("  3. ./scripts/sqlx-prepare.sh");
        println!("  4. cargo run -p site -- dev");
    } else {
        println!("  3. cargo run -p site -- dev");
    }
    if !dep.is_this_version() {
        println!(
            "\nThe agent skills written are una-rs {}'s. Run `cargo run -p site -- skills sync` to match the una-rs this site builds on.",
            env!("CARGO_PKG_VERSION")
        );
    }
    Ok(())
}

/// The skills and rules for coding agents. `CLAUDE.md` imports the rules, as
/// una-rs's own does.
fn write_agent_files(dir: &Path) -> anyhow::Result<()> {
    crate::skills_cmd::sync(dir)?;
    let claude = dir.join("CLAUDE.md");
    if !claude.exists() {
        write_file(&claude, "@AGENTS.md\n")?;
    }
    Ok(())
}

fn write_site_root_files(
    dir: &Path,
    dep: &PlatformDep,
    with_module: Option<&str>,
) -> anyhow::Result<()> {
    let mod_dep = with_module
        .map(|m| format!("\n# Site modules.\n{m} = {{ path = \"modules/{m}\" }}\n"))
        .unwrap_or_default();
    let members = if with_module.is_some() {
        r#"["site", "modules/*"]"#
    } else {
        r#"["site"]"#
    };
    let cargo_toml = include_str!("templates/site_workspace.toml.tmpl")
        .replace("__MEMBERS__", members)
        .replace("__ACL__", &dep.crate_line("una-acl"))
        .replace("__CORE__", &dep.crate_line("una-core"))
        .replace("__IDENTITY__", &dep.crate_line("una-identity"))
        .replace("__KERNEL__", &dep.crate_line("una-kernel"))
        .replace("__SERVER__", &dep.crate_line("una-server"))
        .replace("__TESTKIT__", &dep.crate_line("una-testkit"))
        .replace("__MOD_DEP__", &mod_dep);
    write_file(&dir.join("Cargo.toml"), &cargo_toml)?;
    write_file(
        &dir.join(".gitignore"),
        "/target\n/.env\n/una.toml\n/openapi.json\n",
    )?;
    write_file(
        &dir.join(".env.example"),
        "DATABASE_URL=postgres://una:una@localhost:55432/una\nUNA_DATABASE__URL=postgres://una:una@localhost:55432/una\n# Builds check the site's queries against .sqlx/, not a database.\nSQLX_OFFLINE=true\n",
    )?;
    write_file(
        &dir.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.99\"\ncomponents = [\"clippy\", \"rustfmt\"]\n",
    )?;
    write_file(&dir.join("rustfmt.toml"), "edition = \"2024\"\n")?;
    write_file(
        &dir.join("clippy.toml"),
        "too-many-arguments-threshold = 7\n",
    )?;
    write_file(
        &dir.join("una.example.toml"),
        "[http]\nbind = \"127.0.0.1:8090\"\npublic_url = \"http://localhost:8090\"\n\n[database]\nurl = \"postgres://una:una@localhost:55432/una\"\n",
    )?;
    let prepare = dir.join("scripts/sqlx-prepare.sh");
    write_file(&prepare, SQLX_PREPARE_SCRIPT)?;
    mark_executable(&prepare)?;
    write_file(
        &dir.join("README.md"),
        "# UNA Site\n\nGenerated with `una new site`.\n\n- Run locally, built and restarted as you edit: `cargo run -p site -- dev`\n- Inspect routes: `cargo run -p site -- routes`\n- Add a module: `cargo run -p site -- make module <name>`, and to one `make migration`, `make job` or `make event`\n- Add a kind of content: `cargo run -p site -- make kind <module> <kind>`, for example `recipes recipe`\n- Run guardrails: `cargo test -p site --test guardrails`\n- Read una-rs's guides offline: `cargo run -p site -- docs`\n- After moving the una-rs tag, refresh the agent skills and rules: `cargo run -p site -- skills sync`\n",
    )
}

fn write_site_crate_files(dir: &Path, with_module: Option<&str>) -> anyhow::Result<()> {
    let mod_dep = with_module
        .map(|m| format!("{m} = {{ workspace = true }}\n"))
        .unwrap_or_default();
    let site_cargo = format!(
        r#"[package]
name = "site"
description = "Site server built on una-rs"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
{mod_dep}una-kernel = {{ workspace = true }}
una-server = {{ workspace = true }}

anyhow = {{ workspace = true }}
tokio = {{ workspace = true }}

[dev-dependencies]
una-testkit = {{ workspace = true }}
serde_json = {{ workspace = true }}
sqlx = {{ workspace = true }}

[lints]
workspace = true
"#
    );
    write_file(&dir.join("site/Cargo.toml"), &site_cargo)?;
    write_file(
        &dir.join("site/src/main.rs"),
        "#[tokio::main]\nasync fn main() -> anyhow::Result<()> {\n    una_server::main(una_server::Site::new(site::modules())).await\n}\n",
    )?;
    write_file(
        &dir.join("site/src/lib.rs"),
        "mod modules;\n\npub use modules::all as modules;\n",
    )?;
    let push_line = with_module
        .map(|m| {
            let pascal = to_pascal_case(m);
            format!("    modules.push(Arc::new({m}::{pascal}Module));\n")
        })
        .unwrap_or_default();
    let allow = match with_module {
        Some(_) => "",
        None => {
            "#[allow(unused_mut, clippy::let_and_return, reason = \"until a module is pushed\")]\n"
        }
    };
    let modules_rs = format!(
        r#"use std::sync::Arc;

use una_kernel::Module;

{allow}pub fn all() -> Vec<Arc<dyn Module>> {{
    let mut modules = una_server::standard_modules();
{push_line}    modules
}}
"#
    );
    write_file(&dir.join("site/src/modules.rs"), &modules_rs)?;
    write_file(
        &dir.join("site/tests/guardrails.rs"),
        &site_guardrails_rs(with_module),
    )
}

fn site_guardrails_rs(with_module: Option<&str>) -> String {
    let (budget_entries, seed_body) = match with_module {
        Some(m) => {
            let pascal = to_pascal_case(m);
            (
                format!(
                    r#"vec![Budget {{
        operation: "list{pascal}Items",
        path: "/api/v1/{m}/items".into(),
        auth: Auth::None,
        warm: 1,
        cold: 1,
    }}]"#
                ),
                format!(
                    r#"    for name in ["ana", "bob", "cyd"] {{
        let member = app.member(name).await;
        let reply = app
            .post(
                "/api/v1/{m}/items",
                &member.auth,
                json!({{ "title": format!("Item from {{name}}") }}),
            )
            .await;
        assert_eq!(reply.status, 201, "{{}}", reply.body);
    }}"#
                ),
            )
        }
        None => ("vec![]".into(), "    let _ = app;".into()),
    };
    let person = with_module.map(|m| {
        (
            format!(r#"("{m}_items.profile_id", Erasure::Kept("an item stays, as what else they wrote does"))"#),
            format!(r#"("{m}_items.profile_id", Exported::In("{m}"))"#),
        )
    });
    let (erased, exported) = person.unwrap_or_default();
    // Those a list's budget and items need, for the site's first module.
    let allow = match with_module {
        Some(_) => "",
        None => "#![allow(unused_imports, reason = \"until a module has a list\")]\n",
    };
    include_str!("templates/site_guardrails.rs.tmpl")
        .replace("__ALLOW__", allow)
        .replace("__BUDGETS__", &budget_entries)
        .replace("__SEED__", &seed_body)
        .replace("__ERASED__", &erased)
        .replace("__EXPORTED__", &exported)
}

/// Without it, stable Rust leaves a new migration out of the binary.
pub(crate) const MODULE_BUILD_RS: &str =
    "fn main() {\n    println!(\"cargo:rerun-if-changed=migrations\");\n}\n";

pub(crate) fn scaffold_module(
    name: &str,
    modules_dir: &Path,
    force: bool,
) -> anyhow::Result<PathBuf> {
    validate_crate_name(name)?;
    let root = modules_dir.join(name);
    ensure_writable_dir(&root, force)?;
    let pascal = to_pascal_case(name);
    write_file(&root.join("Cargo.toml"), &module_cargo_toml(name))?;
    write_file(&root.join("build.rs"), MODULE_BUILD_RS)?;
    // Written again, a module keeps the migration it has, which may have run.
    let migrations = root.join("migrations");
    let made = format!("_{name}_items.sql");
    if !generate::names(&migrations)?
        .iter()
        .any(|file| file.ends_with(&made))
    {
        let version = generate::next_version(modules_dir)?;
        write_file(
            &migrations.join(format!("{version}{made}")),
            &module_migration_sql(name),
        )?;
    }
    write_file(&root.join("src/lib.rs"), &module_lib_rs(name, &pascal))?;
    write_file(&root.join("src/api.rs"), &module_api_rs(name, &pascal))?;
    write_file(
        &root.join("src/export.rs"),
        &include_str!("templates/module_export.rs.tmpl").replace("__NAME__", name),
    )?;
    write_file(
        &root.join(format!("tests/{name}.rs")),
        &module_test_rs(name, &pascal),
    )?;
    Ok(root)
}

fn module_cargo_toml(name: &str) -> String {
    format!(
        r#"[package]
name = "{name}"
description = "Custom una-rs module: {name}"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
una-acl = {{ workspace = true }}
una-core = {{ workspace = true }}
una-identity = {{ workspace = true }}
una-kernel = {{ workspace = true }}

anyhow = {{ workspace = true }}
axum = {{ workspace = true }}
chrono = {{ workspace = true }}
futures = {{ workspace = true }}
serde = {{ workspace = true }}
serde_json = {{ workspace = true }}
sqlx = {{ workspace = true }}
utoipa = {{ workspace = true }}
utoipa-axum = {{ workspace = true }}

[dev-dependencies]
una-testkit = {{ workspace = true }}
tokio = {{ workspace = true }}

[lints]
workspace = true
"#
    )
}

fn module_migration_sql(name: &str) -> String {
    format!(
        r#"CREATE TABLE {name}_items (
    id BIGINT PRIMARY KEY,
    profile_id BIGINT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_{name}_items_profile ON {name}_items (profile_id);
"#
    )
}

fn module_lib_rs(name: &str, pascal: &str) -> String {
    include_str!("templates/module_lib.rs.tmpl")
        .replace("__NAME__", name)
        .replace("__PASCAL__", pascal)
}

fn module_api_rs(name: &str, pascal: &str) -> String {
    include_str!("templates/module_api.rs.tmpl")
        .replace("__NAME__", name)
        .replace("__PASCAL__", pascal)
}

fn module_test_rs(name: &str, pascal: &str) -> String {
    format!(
        r#"#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{{Arc, LazyLock}};

use {name}::{pascal}Module;
use serde_json::json;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use una_testkit::{{Auth, TestApp}};

static MIGRATOR: LazyLock<Migrator> =
    LazyLock::new(|| una_testkit::migrator(&[Arc::new({pascal}Module)]));

#[sqlx::test(migrator = "MIGRATOR")]
async fn creates_lists_and_deletes_items(pool: PgPool) {{
    let app = TestApp::new(&pool, vec![Arc::new({pascal}Module)]).await;
    let ana = app.member("ana").await;

    let created = app
        .post("/api/v1/{name}/items", &ana.auth, json!({{ "title": "First" }}))
        .await;
    assert_eq!(created.status, 201, "{{}}", created.body);
    let id = created.body["id"].as_str().unwrap();

    let listed = app.get("/api/v1/{name}/items", &Auth::None).await;
    assert_eq!(listed.status, 200);
    assert_eq!(listed.body["items"].as_array().unwrap().len(), 1);

    let deleted = app
        .delete(&format!("/api/v1/{name}/items/{{id}}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, 204);
}}
"#
    )
}

const SQLX_PREPARE_SCRIPT: &str = r#"#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
url=${DATABASE_URL:-$(grep '^DATABASE_URL=' .env | cut -d= -f2-)}
base=${url%/*}
export DATABASE_URL="$base/site_sqlx_prepare_$$" SQLX_OFFLINE=false
unset SQLX_PLATFORM_DATABASE_URL
una_db=$(cargo metadata --format-version 1 \
    | grep -o '"manifest_path":"[^"]*/una-db/Cargo.toml"' | head -n 1 | cut -d'"' -f4)
platform="$(dirname "$una_db")/../../migrations"
trap 'sqlx database drop -y >/dev/null 2>&1 || true' EXIT
sqlx database create
sqlx migrate run --source "$platform" >/dev/null
for dir in modules/*/migrations; do
    [ -d "$dir" ] && sqlx migrate run --source "$dir" --ignore-missing >/dev/null
done
cargo sqlx prepare --workspace "$@" -- --all-targets
"#;

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    #[test]
    fn validates_module_names_and_pascal_case() {
        assert!(validate_module_name("notes").is_ok());
        assert!(validate_module_name("job_board_2").is_ok());
        assert!(validate_module_name("a").is_err());
        assert!(validate_module_name("futures").is_ok(), "a job's name");
        assert!(validate_crate_name("futures").is_err());
        assert!(validate_module_name("BadName").is_err());
        assert!(validate_module_name("bad-name").is_err());
        assert!(validate_module_name("bad__name").is_err());
        assert!(validate_module_name("match").is_err());
        assert!(validate_module_name("site").is_err());
        assert_eq!(to_pascal_case("job_board"), "JobBoard");
    }

    #[test]
    fn new_site_and_make_module_generate_valid_tree() {
        let dir = std::env::temp_dir().join(format!(
            "una_scaffold_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let dep = PlatformDep::Path(PathBuf::from("/opt/una-rs"));
        scaffold_site(&dir, &dep, Some("bookmarks"), false).expect("scaffold site");

        assert!(dir.join("Cargo.toml").is_file());
        assert!(dir.join("site/src/main.rs").is_file());
        assert!(dir.join("site/src/modules.rs").is_file());
        assert!(dir.join("site/tests/guardrails.rs").is_file());
        assert!(dir.join("modules/bookmarks/Cargo.toml").is_file());
        assert!(dir.join("modules/bookmarks/build.rs").is_file());
        assert!(dir.join("modules/bookmarks/src/lib.rs").is_file());
        assert!(dir.join("modules/bookmarks/src/api.rs").is_file());
        assert!(dir.join("modules/bookmarks/tests/bookmarks.rs").is_file());
        assert_eq!(
            fs::read_to_string(dir.join("CLAUDE.md")).expect("CLAUDE.md"),
            "@AGENTS.md\n"
        );
        // Without it a build checks a module's queries against whatever
        // DATABASE_URL names, which doesn't have the module's tables yet.
        let env = fs::read_to_string(dir.join(".env.example")).expect(".env.example");
        assert!(env.lines().any(|line| line == "SQLX_OFFLINE=true"));
        // Carries what `skills sync` writes, so syncing it changes nothing.
        assert!(dir.join(".agents/skills/una-module/SKILL.md").is_file());
        assert!(dir.join("AGENTS.md").is_file());
        assert_eq!(
            crate::skills_cmd::sync(&dir).expect("sync"),
            crate::skills_cmd::Changes::default()
        );

        // Refuses to overwrite non-empty directory without --force.
        assert!(scaffold_site(&dir, &dep, None, false).is_err());

        // Second module via `make module`.
        let second = scaffold_module("polls_extra", &dir.join("modules"), false).expect("make");
        assert!(second.join("src/api.rs").is_file());
        scaffold_module("polls_extra", &dir.join("modules"), true).expect("again");
        let migrations = fs::read_dir(second.join("migrations")).expect("migrations");
        assert_eq!(migrations.count(), 1, "the table is made once");

        let _ = fs::remove_dir_all(&dir);
    }
}
