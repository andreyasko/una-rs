//! `una make migration`, `make job` and `make event`: one file in a module
//! that exists, named and shaped as una-rs requires, and what to add by
//! hand to have it used.
//!
//! Run from a site's workspace they write into `modules/<module>`, and from
//! una-rs's own into its crates and its one `migrations/`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use chrono::{NaiveDateTime, TimeDelta, Timelike as _, Utc};
use clap::Args;

use crate::scaffold::{to_pascal_case, validate_module_name, write_file};

/// Postgres cuts a longer name.
const MAX_IDENTIFIER: usize = 63;

#[derive(Args)]
pub(crate) struct Migration {
    /// The module whose tables it changes.
    module: String,
    /// What it does, in lowercase snake_case (e.g. `items_archived`).
    what: String,
    /// Build an index on a table that already holds rows, without locking
    /// it: the table and its columns, e.g. `"notes_items (title, id)"`.
    #[arg(long, value_name = "TABLE (COLUMNS)")]
    index: Option<String>,
    /// Parent directory of a site's modules.
    #[arg(long, default_value = "modules")]
    dir: PathBuf,
}

/// A job or an event of a module.
#[derive(Args)]
pub(crate) struct Part {
    /// The module that owns it.
    module: String,
    /// Its name in lowercase snake_case (e.g. `send_reminder`, `item_shared`).
    name: String,
    /// Parent directory of a site's modules.
    #[arg(long, default_value = "modules")]
    dir: PathBuf,
}

/// The workspace a command runs in.
#[derive(Clone, Copy)]
struct Workspace<'a> {
    root: &'a Path,
    /// Where a site's modules are, from the root.
    modules: &'a Path,
}

impl Workspace<'_> {
    /// una-rs's own, where every module shares one `migrations/`.
    fn is_platform(self) -> bool {
        self.root.join("crates/una-kernel/Cargo.toml").is_file()
    }

    /// The crate of `module`.
    fn module(self, module: &str) -> anyhow::Result<PathBuf> {
        validate_module_name(module)?;
        let mut places = vec![self.root.join(self.modules).join(module)];
        if self.is_platform() {
            let platform = format!("crates/una-{}", module.replace('_', "-"));
            places.push(self.root.join(platform));
        }
        let found = places
            .iter()
            .find(|place| place.join("Cargo.toml").is_file());
        found.cloned().with_context(|| {
            format!(
                "no module `{module}` in {} (run this from the workspace's root)",
                self.modules.display()
            )
        })
    }
}

fn here<'a>(modules: &'a Path) -> Workspace<'a> {
    Workspace {
        root: Path::new(""),
        modules,
    }
}

pub(crate) fn migration(args: &Migration) -> anyhow::Result<()> {
    let workspace = here(&args.dir);
    let path = make_migration(
        workspace,
        &args.module,
        &args.what,
        args.index.as_deref(),
        Utc::now().naive_utc(),
    )?;
    println!("Created {}", path.display());
    println!("\nNext steps:");
    if args.index.is_none() {
        println!("  1. Write the change in it. Until then it refuses to run, and `una dev`");
        println!("     has no server while it waits.");
    } else {
        println!("  1. Check the index's name and columns.");
    }
    println!("  2. `scripts/sqlx-prepare.sh`, and commit .sqlx/ with it");
    println!("Once it has been applied anywhere, never edit it: make another.");
    Ok(())
}

pub(crate) fn job(args: &Part) -> anyhow::Result<()> {
    let path = make_part(here(&args.dir), &args.module, &args.name, job_rs)?;
    let (name, pascal) = (&args.name, to_pascal_case(&args.name));
    println!("Created {}", path.display());
    println!("\nNext steps:");
    println!("  1. Write its work. Until then every run fails.");
    println!("  2. Add `mod {name};` to the module's src/lib.rs");
    println!("  3. Add `r.job::<{name}::{pascal}>();` to its `register`");
    println!("  4. Queue it in the transaction whose change it follows:");
    println!("     `Enqueue::new(&{pascal} {{ .. }})?.send(&mut tx, state.ids()).await?`");
    println!("  5. In a test, `app.kernel.run_pending()` runs it, twice");
    Ok(())
}

pub(crate) fn event(args: &Part) -> anyhow::Result<()> {
    let path = make_part(here(&args.dir), &args.module, &args.name, event_rs)?;
    let (name, pascal) = (&args.name, to_pascal_case(&args.name));
    println!("Created {}", path.display());
    println!("\nNext steps:");
    println!("  1. Add `mod {name};` and `pub use {name}::{pascal};` to the module's src/lib.rs");
    println!("  2. Publish it in the transaction of the change it tells of:");
    println!("     `una_kernel::publish(&mut tx, state.ids(), &{pascal} {{ .. }}).await?`");
    println!("  3. React to it, in any module's `register`:");
    println!(
        "     `r.on(\"<what this does>\", |state, e: Envelope<{pascal}>| async move {{ .. }})`"
    );
    Ok(())
}

fn make_migration(
    workspace: Workspace<'_>,
    module: &str,
    what: &str,
    index: Option<&str>,
    now: NaiveDateTime,
) -> anyhow::Result<PathBuf> {
    validate_name(what)?;
    let (dir, version) = if workspace.is_platform() {
        // Its files are named for the area they change, which may be no crate.
        validate_module_name(module)?;
        let dir = workspace.root.join("migrations");
        let version = platform_version(&versions(&dir)?, now);
        (dir, version)
    } else {
        let dir = workspace.module(module)?.join("migrations");
        (
            dir,
            site_version(
                &site_versions(&workspace.root.join(workspace.modules))?,
                now,
            ),
        )
    };
    let text = match index {
        Some(on) => index_sql(&format!("{module}_{what}_idx"), on)?,
        None => MIGRATION.to_owned(),
    };
    let named = format!("_{module}_{what}.sql");
    if names(&dir)?.iter().any(|name| name.ends_with(&named)) {
        bail!(
            "{} has a `{module}_{what}`: name what this one does",
            dir.display()
        );
    }
    let path = dir.join(format!("{version}{named}"));
    write_file(&path, &text)?;
    Ok(path)
}

/// Fails rather than being recorded as applied while it's empty: a server
/// that `una dev` restarts applies a new file at once.
const MIGRATION: &str = "\
-- One transaction, giving up on a lock it has to wait long for: keep what it
-- locks small, and build an index on a table with rows in a file of its own
-- (`una make migration <module> <what> --index \"<table> (<columns>)\"`).
DO $$ BEGIN RAISE EXCEPTION 'this migration is not written yet'; END $$;
";

fn index_sql(name: &str, on: &str) -> anyhow::Result<String> {
    if name.len() > MAX_IDENTIFIER {
        bail!("the index would be `{name}`, longer than Postgres's {MAX_IDENTIFIER} characters");
    }
    let table = on.split('(').next().unwrap_or_default().trim();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    // Two statements in such a file would run as one transaction, in which
    // the build refuses.
    let count = |c: char| on.matches(c).count();
    let columns = count('(') > 0 && count('(') == count(')');
    if table.is_empty() || !table.chars().all(plain) || !columns || on.contains(';') {
        bail!("`--index` is a table and its columns, for example \"notes_items (title, id)\"");
    }
    Ok(format!(
        "-- no-transaction\nCREATE INDEX CONCURRENTLY IF NOT EXISTS {name} ON {};\n",
        on.trim()
    ))
}

/// The day, `00`, and the next running number, after every file there is.
fn platform_version(taken: &BTreeSet<u64>, now: NaiveDateTime) -> u64 {
    let last = taken.last().copied().unwrap_or_default();
    let today = number(&now.format("%Y%m%d").to_string());
    let day = today.max(last / 1_000_000);
    day * 1_000_000 + last % 10_000 + 1
}

/// The time, outside the platform's hour `00` and after every file there is:
/// one made in that hour is dated ahead of it.
fn site_version(taken: &BTreeSet<u64>, now: NaiveDateTime) -> u64 {
    let last = taken.last().map(u64::to_string).unwrap_or_default();
    let last = NaiveDateTime::parse_from_str(&last, "%Y%m%d%H%M%S");
    let mut at = last.map_or(now, |last| now.max(last + TimeDelta::seconds(1)));
    loop {
        if at.hour() == 0 {
            at += TimeDelta::hours(1);
        }
        let version = number(&at.format("%Y%m%d%H%M%S").to_string());
        if !taken.contains(&version) {
            return version;
        }
        at += TimeDelta::seconds(1);
    }
}

/// A date's or a time's digits as the number they make.
fn number(digits: &str) -> u64 {
    digits.parse().unwrap_or_default()
}

/// The versions of the files in `dir`.
fn versions(dir: &Path) -> anyhow::Result<BTreeSet<u64>> {
    let names = names(dir)?;
    let versions = names.iter().filter_map(|name| name.split_once('_'));
    Ok(versions
        .filter_map(|(version, _)| version.parse().ok())
        .collect())
}

/// The names of the files in `dir`; none when there's no such directory.
pub(crate) fn names(dir: &Path) -> anyhow::Result<Vec<String>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// The version of the next migration of a site with its modules in `modules`.
pub(crate) fn next_version(modules: &Path) -> anyhow::Result<u64> {
    Ok(site_version(
        &site_versions(modules)?,
        Utc::now().naive_utc(),
    ))
}

/// The versions of every module of a site, which may have none yet.
fn site_versions(modules: &Path) -> anyhow::Result<BTreeSet<u64>> {
    let mut taken = BTreeSet::new();
    if !modules.exists() {
        return Ok(taken);
    }
    for entry in fs::read_dir(modules).with_context(|| format!("reading {}", modules.display()))? {
        taken.extend(versions(&entry?.path().join("migrations"))?);
    }
    Ok(taken)
}

/// What the templates bring into scope.
const IMPORTED: &[&str] = &[
    "AppState",
    "Deserialize",
    "DomainEvent",
    "Id",
    "Job",
    "Serialize",
];
/// The crates the templates use.
const USED: &[&str] = &["anyhow", "serde", "una-core", "una-kernel"];

/// The key a line of a manifest sets: `serde` in `serde.workspace = true`.
fn key_of(line: &str) -> Option<&str> {
    line.split([' ', '.', '=']).next()
}

/// Says which crates the module made of `src` still has to depend on.
fn print_missing_crates(src: &Path) -> anyhow::Result<()> {
    let manifest = src.join("../Cargo.toml");
    let text =
        fs::read_to_string(&manifest).with_context(|| format!("reading {}", manifest.display()))?;
    let has = |name: &&&str| text.lines().any(|line| key_of(line) == Some(**name));
    let missing: Vec<_> = USED.iter().filter(|name| !has(name)).copied().collect();
    if !missing.is_empty() {
        println!(
            "The module's Cargo.toml doesn't have {} yet.",
            missing.join(", ")
        );
    }
    Ok(())
}

/// Writes `src/<name>.rs` in the module, never over a file.
fn make_part(
    workspace: Workspace<'_>,
    module: &str,
    name: &str,
    text: fn(&str, &str) -> String,
) -> anyhow::Result<PathBuf> {
    validate_name(name)?;
    if IMPORTED.contains(&to_pascal_case(name).as_str()) {
        bail!("`{name}` would have the name of a type it uses: call it what it's about");
    }
    let src = workspace.module(module)?.join("src");
    let path = src.join(format!("{name}.rs"));
    if path.exists() || src.join(name).exists() {
        bail!("{} exists", path.display());
    }
    write_file(&path, &text(module, name))?;
    print_missing_crates(&src)?;
    Ok(path)
}

/// A file's, and with it a Rust module's, name.
fn validate_name(name: &str) -> anyhow::Result<()> {
    validate_module_name(name).map_err(|_| {
        anyhow::anyhow!(
            "invalid name `{name}`: use 2 to 32 lowercase ASCII letters, digits and single underscores starting with a letter, and no Rust keyword"
        )
    })
}

fn job_rs(module: &str, name: &str) -> String {
    include_str!("templates/job.rs.tmpl")
        .replace("__MODULE__", module)
        .replace("__NAME__", name)
        .replace("__PASCAL__", &to_pascal_case(name))
}

fn event_rs(module: &str, name: &str) -> String {
    include_str!("templates/event.rs.tmpl")
        .replace("__MODULE__", module)
        .replace("__NAME__", name)
        .replace("__PASCAL__", &to_pascal_case(name))
}

#[cfg(test)]
#[path = "generate_tests.rs"]
mod tests;
