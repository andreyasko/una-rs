//! `una dev`'s watch: builds the server again when what it is made from
//! changes, and restarts it when that made another binary.
//!
//! What it is made from is what cargo says: the list it writes beside the
//! binary (`target/debug/una.d`) names every source, catalog, template and
//! migration of every crate that isn't from a registry, a local una-rs
//! checkout's included. They are looked at a few times a second rather than
//! subscribed to: a few hundred files take a millisecond or two, on every
//! system and for every editor's way of saving.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, bail};
use serde_json::Value;
use tokio::process::{Child, ChildStdin, Command};
use tokio_util::sync::CancellationToken;

/// Between two looks at the files.
const LOOK_EVERY: Duration = Duration::from_millis(400);
/// How long the files must stay as they are before a build: a checkout or a
/// formatter changes many, one after another.
const SETTLED: Duration = Duration::from_millis(150);
/// How long a server may take to stop before it is killed.
const STOP_WITHIN: Duration = Duration::from_secs(15);

/// How cargo builds this binary.
#[derive(Clone)]
pub(crate) struct Build {
    /// Where cargo runs: `una dev`'s own directory.
    pub dir: PathBuf,
    pub package: String,
    pub bin: String,
    pub profile: Option<String>,
    pub features: Option<String>,
}

enum Built {
    /// The binary is the one that runs.
    Same,
    Anew(PathBuf),
    Failed,
}

impl Build {
    /// How `exe` was built. Fails for a binary cargo didn't build from the
    /// workspace in `dir`, such as an installed one.
    pub async fn of(exe: &Path, dir: PathBuf, features: Option<String>) -> anyhow::Result<Self> {
        if !dep_info(exe).is_file() {
            bail!("{} wasn't built here by cargo", exe.display());
        }
        let bin = exe
            .file_stem()
            .and_then(|name| name.to_str())
            .context("the binary has no name")?
            .to_owned();
        let output = cargo(&dir)
            .args(["metadata", "--no-deps", "--format-version", "1"])
            .stderr(Stdio::null())
            .output()
            .await
            .context("running cargo")?;
        let metadata: Value = serde_json::from_slice(&output.stdout)
            .with_context(|| format!("{} is in no cargo workspace", dir.display()))?;
        let package = package_of(&metadata, &bin)
            .with_context(|| format!("no package in {} has a binary `{bin}`", dir.display()))?;
        Ok(Self {
            dir,
            package,
            bin,
            profile: profile_of(exe),
            features,
        })
    }

    /// Builds, printing cargo's own progress and errors. Dropping it stops
    /// the build.
    async fn run(&self) -> anyhow::Result<Built> {
        let mut command = cargo(&self.dir);
        command.args(["build", "--message-format=json-render-diagnostics"]);
        command.args(["--package", &self.package, "--bin", &self.bin]);
        if let Some(profile) = &self.profile {
            command.args(["--profile", profile]);
        }
        if let Some(features) = &self.features {
            command.args(["--features", features]);
        }
        let output = command
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("running cargo build")?
            .wait_with_output()
            .await?;
        if !output.status.success() {
            return Ok(Built::Failed);
        }
        built(&output.stdout, &self.bin).context("cargo built no binary")
    }
}

fn cargo(dir: &Path) -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(dir)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    // `cargo run` sets these for what it runs. Build scripts that watch them
    // (ring's does) would run again, and with them everything above, at the
    // first build here and once more at the next `cargo run`.
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(set_by_cargo_run) {
            command.env_remove(name);
        }
    }
    command
}

fn set_by_cargo_run(name: &str) -> bool {
    name.starts_with("CARGO_PKG_") || name.starts_with("CARGO_MANIFEST_")
}

/// The id of the package in `cargo metadata` that has the binary `bin`.
fn package_of(metadata: &Value, bin: &str) -> Option<String> {
    metadata["packages"].as_array()?.iter().find_map(|package| {
        let targets = package["targets"].as_array()?;
        targets
            .iter()
            .any(|target| is_bin(target, bin))
            .then(|| package["id"].as_str().map(str::to_owned))?
    })
}

fn is_bin(target: &Value, name: &str) -> bool {
    let kinds = target["kind"].as_array();
    target["name"] == name && kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
}

/// The profile whose directory `exe` is in; none for cargo's own default.
fn profile_of(exe: &Path) -> Option<String> {
    let profile = exe.parent()?.file_name()?.to_str()?;
    (profile != "debug").then(|| profile.to_owned())
}

/// What cargo's messages say of the binary `bin`.
fn built(messages: &[u8], bin: &str) -> Option<Built> {
    messages
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && is_bin(&m["target"], bin))
        .find_map(|message| {
            let exe = message["executable"].as_str()?;
            Some(if message["fresh"] == true {
                Built::Same
            } else {
                Built::Anew(exe.into())
            })
        })
}

/// The file in which cargo lists what `exe` was built from.
fn dep_info(exe: &Path) -> PathBuf {
    exe.with_extension("d")
}

/// The paths in cargo's `target: source source ...`, where a space inside a
/// path is escaped.
fn parse_dep_info(text: &str) -> Vec<PathBuf> {
    let Some((_, sources)) = text.split_once(": ") else {
        return Vec::new();
    };
    let sources = sources.trim().replace("\\ ", "\0");
    sources
        .split(' ')
        .filter(|source| !source.is_empty())
        .map(|source| PathBuf::from(source.replace('\0', " ")))
        .collect()
}

/// What to look at for one binary.
#[derive(Default)]
struct Sources {
    files: BTreeSet<PathBuf>,
    /// Where a file that isn't compiled yet may appear.
    dirs: BTreeSet<PathBuf>,
}

impl Sources {
    fn of(exe: &Path) -> anyhow::Result<Self> {
        let list = dep_info(exe);
        let text =
            fs::read_to_string(&list).with_context(|| format!("reading {}", list.display()))?;
        let mut sources = Self::default();
        for path in parse_dep_info(&text) {
            if path.is_dir() {
                sources.dirs.insert(path);
                continue;
            }
            if grows(&path)
                && let Some(dir) = path.parent()
            {
                sources.dirs.insert(dir.to_path_buf());
            }
            sources.files.insert(path);
        }
        // Cargo reads these itself and doesn't list them.
        let manifests: Vec<_> = sources
            .dirs
            .iter()
            .flat_map(|dir| dir.ancestors())
            .flat_map(|dir| [dir.join("Cargo.toml"), dir.join("Cargo.lock")])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|path| path.is_file())
            .collect();
        sources.files.extend(manifests);
        Ok(sources)
    }

    fn look(&self) -> Seen {
        let files = self
            .files
            .iter()
            .map(|path| (path.clone(), Stamp::File(stamp(path))));
        let dirs = self
            .dirs
            .iter()
            .map(|path| (path.clone(), Stamp::Dir(names(path))));
        files.chain(dirs).collect()
    }

    fn has(&self, path: &Path) -> bool {
        self.files.contains(path) || self.dirs.contains(path)
    }
}

/// Whether another file of its kind beside `path` would be compiled too,
/// once something names it (a `mod`) or by itself (a migration).
fn grows(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "rs" || e == "sql")
}

type Seen = BTreeMap<PathBuf, Stamp>;

#[derive(Clone, PartialEq, Eq)]
enum Stamp {
    /// When it last changed and how long it is; none when it's gone.
    File(Option<(SystemTime, u64)>),
    /// The names of what may be compiled in it.
    Dir(BTreeSet<PathBuf>),
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let file = fs::metadata(path).ok()?;
    Some((file.modified().ok()?, file.len()))
}

/// The sources in `dir` and in the directories in it, for a `new/mod.rs`.
fn names(dir: &Path) -> BTreeSet<PathBuf> {
    let list = |dir: &Path| {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect::<Vec<_>>()
    };
    let mut names = BTreeSet::new();
    for path in list(dir) {
        if grows(&path) {
            names.insert(path);
        } else if path.extension().is_none() && path.is_dir() {
            names.extend(list(&path).into_iter().filter(|path| grows(path)));
        }
    }
    names
}

/// The server `una dev` runs. It stops when its input ends, so also when
/// `una dev` itself is killed.
struct Server {
    child: Child,
    input: Option<ChildStdin>,
}

impl Server {
    fn start(exe: &Path, watch: &Watch) -> anyhow::Result<Self> {
        let mut child = Command::new(exe)
            .args(&watch.args)
            .current_dir(&watch.build.dir)
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {}", exe.display()))?;
        let input = child.stdin.take();
        Ok(Self { child, input })
    }

    /// Lets it finish what it is answering, and waits until it's gone: the
    /// next one binds the same address.
    async fn stop(mut self) {
        drop(self.input.take());
        if tokio::time::timeout(STOP_WITHIN, self.child.wait())
            .await
            .is_err()
        {
            say("the server didn't stop; killing it");
            let _ = self.child.kill().await;
        }
    }
}

/// How `server` ended, once it does.
async fn ended(server: &mut Option<Server>) -> std::io::Result<ExitStatus> {
    match server {
        Some(server) => server.child.wait().await,
        None => std::future::pending().await,
    }
}

pub(crate) struct Watch {
    pub build: Build,
    /// The binary to start with.
    pub exe: PathBuf,
    /// What the server is started with.
    pub args: Vec<OsString>,
    /// Read when the server starts, so a change restarts it.
    pub config: PathBuf,
}

impl Watch {
    /// Runs the server until `stop`. One that ends by itself (a migration
    /// that fails, a configuration that can't be read) is started again
    /// after the next change.
    pub async fn run(self, stop: CancellationToken) -> anyhow::Result<()> {
        let mut exe = self.exe.clone();
        let mut sources = Sources::of(&exe)?;
        let (mut seen, mut config) = (sources.look(), stamp(&self.config));
        let mut server = Some(Server::start(&exe, &self)?);
        // A restart a failed build put off.
        let mut due = false;
        loop {
            let (now, set) = tokio::select! {
                () = stop.cancelled() => break,
                status = ended(&mut server) => {
                    server = None;
                    // Ctrl-C reaches the server too, maybe first.
                    if tokio::time::timeout(LOOK_EVERY, stop.cancelled()).await.is_err() {
                        say(&format!("the server ended ({}); waiting for a change", status?));
                    }
                    continue;
                }
                changed = self.changed(&sources, &seen, config) => changed,
            };
            due |= set != config || server.is_none();
            config = set;
            let mut runs = true;
            if now != seen {
                say("building");
                let built = tokio::select! {
                    () = stop.cancelled() => break,
                    built = self.build.run() => built?,
                };
                match built {
                    // What was there before the build counts, so a file
                    // saved during it is built next.
                    Built::Failed => {
                        say("the build failed; waiting for a change");
                        runs = false;
                    }
                    Built::Same => {}
                    Built::Anew(new) => {
                        exe = new;
                        due = true;
                    }
                }
                sources = Sources::of(&exe)?;
                seen = sources.look();
                seen.extend(now.into_iter().filter(|(path, _)| sources.has(path)));
            }
            if due && runs {
                due = false;
                if let Some(old) = server.take() {
                    old.stop().await;
                }
                say("starting the server");
                server = Some(Server::start(&exe, &self)?);
            }
        }
        if let Some(server) = server {
            server.stop().await;
        }
        Ok(())
    }

    /// Waits until something changed and then stayed as it is for a moment;
    /// answers how everything looks then.
    async fn changed(
        &self,
        sources: &Sources,
        seen: &Seen,
        config: Option<(SystemTime, u64)>,
    ) -> (Seen, Option<(SystemTime, u64)>) {
        let look = || (sources.look(), stamp(&self.config));
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let mut now = look();
            if now.0 == *seen && now.1 == config {
                continue;
            }
            loop {
                tokio::time::sleep(SETTLED).await;
                let next = look();
                if next == now {
                    return now;
                }
                now = next;
            }
        }
    }
}

fn say(what: &str) {
    println!("una dev: {what}");
}

#[cfg(test)]
#[path = "dev_watch_tests.rs"]
mod tests;
