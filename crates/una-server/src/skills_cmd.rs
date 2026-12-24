//! `una skills sync`: the agent skills and `AGENTS.md` rules of this binary's
//! version, written into a site. `una new site` writes them the same way.
//!
//! A site's own binary is built from the una-rs it pins, so running this
//! after moving the tag leaves the guides matching the code. Only what una-rs
//! ships is written: a site's own skills, and what it writes in `AGENTS.md`
//! outside the marked part, are never touched.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use clap::Subcommand;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const SKILLS_DIR: &str = ".agents/skills";
/// Names the skills the last sync wrote, so that one una-rs no longer ships
/// is removed and a site's own is not.
const MANIFEST: &str = ".agents/skills/.una-rs";
const BLOCK_BEGIN: &str = "<!-- una-rs:begin";
const BLOCK_END: &str = "<!-- una-rs:end -->";

pub(crate) struct Skill {
    name: &'static str,
    text: &'static str,
}

macro_rules! skills {
    ($($name:literal),+ $(,)?) => {
        &[$(Skill {
            name: $name,
            text: include_str!(concat!("../../../.agents/skills/", $name, "/SKILL.md")),
        }),+]
    };
}

pub(crate) const SKILLS: &[Skill] = skills![
    "una-module",
    "una-migrations-and-sql",
    "una-permissions",
    "una-configuration",
    "una-jobs-and-workflows",
    "una-sync-and-events",
    "una-content-kind",
    "una-testing",
    "una-web-controls",
    "upgrading-una-rs",
];

impl Skill {
    /// The frontmatter's `description`, which says when to use it.
    fn description(&self) -> &'static str {
        self.text
            .lines()
            .find_map(|l| l.strip_prefix("description: "))
            .unwrap_or_default()
    }
}

#[derive(Subcommand)]
pub(crate) enum SkillsCommand {
    /// Write this version's agent skills and `AGENTS.md` rules into a site.
    /// Leaves the site's own skills, and its text in `AGENTS.md`, alone.
    Sync {
        /// The site's workspace root.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
}

pub(crate) fn run(command: SkillsCommand) -> anyhow::Result<()> {
    match command {
        SkillsCommand::Sync { dir } => {
            require_site_root(&dir)?;
            let changes = sync(&dir)?;
            for path in &changes.written {
                println!("wrote    {path}");
            }
            for path in &changes.removed {
                println!("removed  {path}");
            }
            if changes.is_empty() {
                println!("Skills and AGENTS.md already match una-rs {VERSION}.");
            } else {
                println!("Skills and AGENTS.md now match una-rs {VERSION}.");
            }
            Ok(())
        }
    }
}

/// `cargo run` keeps the shell's directory, and guides written into a crate's
/// directory, or over una-rs's own, would be found by nobody or be wrong.
fn require_site_root(dir: &Path) -> anyhow::Result<()> {
    if dir.join("crates/una-server").is_dir() {
        bail!(
            "{} is una-rs itself, whose skills are the source",
            dir.display()
        );
    }
    let manifest = read_if_exists(&dir.join("Cargo.toml"))?.unwrap_or_default();
    if !manifest.lines().any(|l| l.trim() == "[workspace]") {
        bail!(
            "{} is not a site's workspace root (no Cargo.toml with [workspace]); run it there or pass --dir",
            dir.display()
        );
    }
    Ok(())
}

/// What a sync changed, as paths from the site's root.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    written: Vec<String>,
    removed: Vec<String>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.written.is_empty() && self.removed.is_empty()
    }
}

pub(crate) fn sync(dir: &Path) -> anyhow::Result<Changes> {
    // First, since it is the one step that can refuse.
    let agents = agents_md(read_if_exists(&dir.join("AGENTS.md"))?.as_deref())?;
    let mut changes = Changes::default();
    for name in retired(read_if_exists(&dir.join(MANIFEST))?.as_deref()) {
        remove_skill(dir, &name, &mut changes)?;
    }
    for skill in SKILLS {
        let path = format!("{SKILLS_DIR}/{}/SKILL.md", skill.name);
        write_if_changed(dir, &path, skill.text, &mut changes)?;
    }
    write_if_changed(dir, MANIFEST, &manifest(), &mut changes)?;
    write_if_changed(dir, "AGENTS.md", &agents, &mut changes)?;
    Ok(changes)
}

fn manifest() -> String {
    let mut out = format!("# Written by `skills sync` from una-rs {VERSION}. Don't edit.\n");
    for skill in SKILLS {
        out.push_str(skill.name);
        out.push('\n');
    }
    out
}

/// The skills an earlier sync wrote that una-rs no longer ships. A line that
/// isn't a skill's name is skipped, so an edited file can't name a path.
fn retired(manifest: Option<&str>) -> Vec<String> {
    manifest
        .unwrap_or_default()
        .lines()
        .filter(|l| {
            !l.is_empty()
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        .filter(|l| !SKILLS.iter().any(|s| s.name == *l))
        .map(str::to_owned)
        .collect()
}

/// Removes the file a sync wrote, and its directory unless the site keeps
/// something else there.
fn remove_skill(dir: &Path, name: &str, changes: &mut Changes) -> anyhow::Result<()> {
    let path = format!("{SKILLS_DIR}/{name}/SKILL.md");
    match fs::remove_file(dir.join(&path)) {
        Ok(()) => changes.removed.push(path),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("removing {path}")),
    }
    let parent = dir.join(SKILLS_DIR).join(name);
    match fs::remove_dir(&parent) {
        Err(e) if e.kind() != ErrorKind::DirectoryNotEmpty => {
            Err(e).with_context(|| format!("removing {}", parent.display()))
        }
        _ => Ok(()),
    }
}

/// The site's `AGENTS.md` with una-rs's part brought up to date: replaced
/// between its markers, or added at the end of a file without them.
fn agents_md(current: Option<&str>) -> anyhow::Result<String> {
    let block = agents_block();
    let Some(current) = current else {
        return Ok(format!("{SITE_AGENTS_INTRO}\n{block}\n"));
    };
    let begins: Vec<usize> = marker_lines(current, BLOCK_BEGIN);
    let ends: Vec<usize> = marker_lines(current, BLOCK_END);
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => {
            let own = current.trim_end();
            let gap = if own.is_empty() { "" } else { "\n\n" };
            Ok(format!("{own}{gap}{block}\n"))
        }
        ([begin], [end]) if begin < end => Ok(format!(
            "{}{block}{}",
            &current[..*begin],
            &current[end + BLOCK_END.len()..]
        )),
        _ => bail!(
            "AGENTS.md needs one `{BLOCK_BEGIN} ... -->` line and one `{BLOCK_END}` line after it; restore them, or delete both and what is between them"
        ),
    }
}

/// Where each line starting with `marker` begins.
fn marker_lines(text: &str, marker: &str) -> Vec<usize> {
    text.match_indices(marker)
        .map(|(at, _)| at)
        .filter(|at| *at == 0 || text.as_bytes()[at - 1] == b'\n')
        .collect()
}

const SITE_AGENTS_INTRO: &str = "# Notes for coding agents

This repository is a site built on una-rs: its own modules beside the
platform's, in one server. Write what is particular to this project here,
above the marked part.
";

fn agents_block() -> String {
    let skills: String = SKILLS
        .iter()
        .map(|s| format!("- `{}`: {}\n", s.name, s.description()))
        .collect();
    include_str!("templates/site_agents.md.tmpl")
        .trim_end()
        .replace("__VERSION__", VERSION)
        .replace("__SKILLS__", skills.trim_end())
}

fn read_if_exists(path: &Path) -> anyhow::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn write_if_changed(
    dir: &Path,
    path: &str,
    content: &str,
    changes: &mut Changes,
) -> anyhow::Result<()> {
    let target = dir.join(path);
    if read_if_exists(&target)?.as_deref() == Some(content) {
        return Ok(());
    }
    crate::scaffold::write_file(&target, content)?;
    changes.written.push(path.to_owned());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("una_{name}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.0.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
        }

        fn write(&self, path: &str, text: &str) {
            crate::scaffold::write_file(&self.0.join(path), text).expect("write");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn every_skill_in_the_repository_is_shipped() {
        let on_disk: BTreeSet<String> = fs::read_dir(root().join(SKILLS_DIR))
            .expect("skills")
            .map(|e| e.expect("entry").file_name().into_string().expect("name"))
            .filter(|n| !n.starts_with('.'))
            .collect();
        let shipped: BTreeSet<String> = SKILLS.iter().map(|s| s.name.to_owned()).collect();
        assert_eq!(on_disk, shipped, "list a new skill in SKILLS");
        for skill in SKILLS {
            let head = format!("---\nname: {}\ndescription: ", skill.name);
            assert!(skill.text.starts_with(&head), "{}", skill.name);
            assert!(!skill.description().is_empty(), "{}", skill.name);
        }
    }

    #[test]
    fn the_repositorys_agents_md_points_at_every_skill() {
        let agents = fs::read_to_string(root().join("AGENTS.md")).expect("AGENTS.md");
        for skill in SKILLS {
            assert!(
                agents.contains(&format!("`{}`", skill.name)),
                "{}",
                skill.name
            );
        }
    }

    #[test]
    fn a_sync_writes_every_skill_and_a_second_changes_nothing() {
        let site = TempDir::new("skills_twice");
        let first = sync(&site.0).expect("first");
        // Every skill, the list of them and AGENTS.md.
        assert_eq!(first.written.len(), SKILLS.len() + 2);
        for skill in SKILLS {
            let path = format!("{SKILLS_DIR}/{}/SKILL.md", skill.name);
            assert_eq!(site.read(&path), skill.text);
        }
        let agents = site.read("AGENTS.md");
        assert!(agents.contains(&format!("una-rs rules ({VERSION})")));
        assert!(!agents.contains("__"), "a placeholder is left");

        assert_eq!(sync(&site.0).expect("second"), Changes::default());
        assert_eq!(site.read("AGENTS.md"), agents);
    }

    #[test]
    fn a_sync_updates_its_own_part_and_keeps_the_sites() {
        let site = TempDir::new("skills_own");
        site.write(
            "AGENTS.md",
            "# Ours\n\nBefore.\n\n<!-- una-rs:begin 0.1.0. -->\nOld rules.\n<!-- una-rs:end -->\n\nAfter.\n",
        );
        site.write(".agents/skills/our-deploys/SKILL.md", "ours");
        site.write(".agents/skills/una-module/SKILL.md", "old");
        sync(&site.0).expect("sync");

        let agents = site.read("AGENTS.md");
        assert!(agents.starts_with("# Ours\n\nBefore.\n\n<!-- una-rs:begin"));
        assert!(agents.ends_with("<!-- una-rs:end -->\n\nAfter.\n"));
        assert!(!agents.contains("Old rules."));
        assert_eq!(site.read(".agents/skills/our-deploys/SKILL.md"), "ours");
        assert_ne!(site.read(".agents/skills/una-module/SKILL.md"), "old");
        assert_eq!(sync(&site.0).expect("again"), Changes::default());
    }

    #[test]
    fn a_file_without_the_marked_part_gets_it_at_the_end() {
        let site = TempDir::new("skills_append");
        site.write("AGENTS.md", "# Ours\n");
        sync(&site.0).expect("sync");
        assert!(
            site.read("AGENTS.md")
                .starts_with("# Ours\n\n<!-- una-rs:begin")
        );
        assert_eq!(sync(&site.0).expect("again"), Changes::default());
    }

    #[test]
    fn a_broken_marked_part_is_refused_and_nothing_is_written() {
        let site = TempDir::new("skills_broken");
        let broken = "# Ours\n\n<!-- una-rs:begin 0.1.0. -->\nOld rules.\n";
        site.write("AGENTS.md", broken);
        assert!(sync(&site.0).is_err());
        assert_eq!(site.read("AGENTS.md"), broken);
        assert!(!site.0.join(".agents").exists());
    }

    #[test]
    fn a_skill_una_rs_stopped_shipping_is_removed_and_a_sites_is_not() {
        let site = TempDir::new("skills_retired");
        site.write(MANIFEST, "# Written\nuna-old\nuna-kept\n../../outside\n");
        site.write(".agents/skills/una-old/SKILL.md", "old");
        site.write(".agents/skills/una-kept/SKILL.md", "old");
        site.write(".agents/skills/una-kept/notes.md", "the site's");
        site.write(".agents/skills/una-ours/SKILL.md", "ours");
        site.write("outside/SKILL.md", "outside");
        let changes = sync(&site.0).expect("sync");

        assert_eq!(
            changes.removed,
            [
                ".agents/skills/una-old/SKILL.md",
                ".agents/skills/una-kept/SKILL.md"
            ]
        );
        assert!(!site.0.join(".agents/skills/una-old").exists());
        assert_eq!(site.read(".agents/skills/una-kept/notes.md"), "the site's");
        assert_eq!(site.read(".agents/skills/una-ours/SKILL.md"), "ours");
        assert_eq!(site.read("outside/SKILL.md"), "outside");
    }

    #[test]
    fn only_a_sites_root_is_synced() {
        assert!(require_site_root(&root()).is_err());
        let site = TempDir::new("skills_root");
        assert!(require_site_root(&site.0).is_err());
        site.write("Cargo.toml", "[package]\nname = \"site\"\n");
        assert!(require_site_root(&site.0).is_err());
        site.write("Cargo.toml", "[workspace]\nmembers = [\"site\"]\n");
        assert!(require_site_root(&site.0).is_ok());
    }
}
