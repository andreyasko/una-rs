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
use std::process::Stdio;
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
/// How long a server may take to stop before it is killed: longer than it
/// gives its own requests and jobs.
const STOP_WITHIN: Duration = crate::SHUTDOWN_GRACE.saturating_add(Duration::from_secs(5));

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

impl Build {
    /// How `exe` was built. Fails for a binary cargo didn't build from the
    /// workspace in `dir`, such as an installed one.
    pub async fn of(exe: &Path, dir: PathBuf, features: Option<String>) -> anyhow::Result<Self> {
        let Ok(sources) = Sources::of(exe) else {
            bail!("{} wasn't built here by cargo", exe.display());
        };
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
        let package = package_of(&metadata, &bin, &sources)
            .with_context(|| format!("no package in {} has a binary `{bin}`", dir.display()))?;
        Ok(Self {
            dir,
            package,
            bin,
            profile: profile_of(exe),
            features,
        })
    }

    /// Builds, printing cargo's own progress and errors, and answers the
    /// binary; none when it doesn't build. Dropping it stops the build.
    async fn run(&self) -> anyhow::Result<Option<PathBuf>> {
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
            return Ok(None);
        }
        let exe = built(&output.stdout, &self.bin).context("cargo built no binary")?;
        Ok(Some(exe))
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

/// The id of the package in `cargo metadata` that has the binary `bin` made
/// from `sources`: two packages may each have one of that name.
fn package_of(metadata: &Value, bin: &str, sources: &Sources) -> Option<String> {
    let made_here = |target: &Value| {
        let main = target["src_path"].as_str();
        is_bin(target, bin) && main.is_some_and(|main| sources.files.contains(Path::new(main)))
    };
    metadata["packages"].as_array()?.iter().find_map(|package| {
        let targets = package["targets"].as_array()?;
        targets
            .iter()
            .any(made_here)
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

/// Where cargo's messages say the binary `bin` is. That it was `fresh` says
/// nothing of the server that runs: someone else may have built it.
fn built(messages: &[u8], bin: &str) -> Option<PathBuf> {
    messages
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && is_bin(&m["target"], bin))
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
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
#[derive(Clone, Default)]
struct Sources {
    files: BTreeSet<PathBuf>,
    /// Where a file that isn't compiled yet may appear, or be broken: a build
    /// that fails lists nothing new.
    beside: BTreeSet<PathBuf>,
    /// What a build script asked to be run again for, all of it.
    trees: BTreeSet<PathBuf>,
}

impl Sources {
    fn of(exe: &Path) -> anyhow::Result<Self> {
        let list = dep_info(exe);
        let text =
            fs::read_to_string(&list).with_context(|| format!("reading {}", list.display()))?;
        // What a build writes itself would be a change after every build.
        let written = exe.parent().context("the binary is in no directory")?;
        let mut sources = Self::default();
        for path in parse_dep_info(&text) {
            if path.starts_with(written) {
                continue;
            }
            if path.is_dir() {
                sources.trees.insert(path);
                continue;
            }
            if path.extension().is_some_and(|e| e == "rs")
                && let Some(dir) = path.parent()
            {
                sources.beside.insert(dir.to_path_buf());
            }
            sources.files.insert(path);
        }
        if !sources.files.iter().any(|path| path.is_file()) {
            bail!("{} names no file that is here", list.display());
        }
        // Cargo reads these itself and doesn't list them.
        let manifests: BTreeSet<_> = sources
            .beside
            .iter()
            .flat_map(|dir| dir.ancestors())
            .flat_map(|dir| [dir.join("Cargo.toml"), dir.join("Cargo.lock")])
            .filter(|path| path.is_file())
            .collect();
        sources.files.extend(manifests);
        Ok(sources)
    }

    fn look(&self) -> Seen {
        let mut seen: Seen = self
            .files
            .iter()
            .map(|path| stamped(path.clone()))
            .collect();
        for dir in &self.beside {
            let (dirs, files) = list(dir);
            seen.extend(files.into_iter().map(stamped));
            // For a `new/mod.rs`.
            let inside = dirs.iter().flat_map(|dir| list(dir).1);
            seen.extend(inside.map(stamped));
        }
        let mut trees: Vec<_> = self.trees.iter().cloned().collect();
        while let Some(dir) = trees.pop() {
            let (dirs, files) = list(&dir);
            seen.extend(files.into_iter().map(stamped));
            trees.extend(dirs);
        }
        seen
    }
}

/// Every file looked at, with when it last changed and how long it is; none
/// when it's gone.
type Seen = BTreeMap<PathBuf, Stamp>;
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let file = fs::metadata(path).ok()?;
    Some((file.modified().ok()?, file.len()))
}

fn stamped(path: PathBuf) -> (PathBuf, Stamp) {
    let stamp = stamp(&path);
    (path, stamp)
}

/// The directories and the files in `dir`, but for hidden ones: editors keep
/// theirs beside what they edit.
fn list(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        // A link counts as a file: followed, it might lead back here.
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let place = if is_dir { &mut dirs } else { &mut files };
        place.push(entry.path());
    }
    (dirs, files)
}

/// How what `sources` names looked when a build began at `began`, which had
/// looked at `then`. A file it didn't know of that is newer than the build
/// may have been read before it changed, and counts as changed.
fn as_built(sources: &Sources, mut then: Seen, began: SystemTime) -> Seen {
    let mut seen = sources.look();
    for (path, stamp) in &mut seen {
        if let Some(before) = then.remove(path) {
            *stamp = before;
        } else if stamp.is_some_and(|(changed, _)| changed >= began) {
            *stamp = None;
        }
    }
    seen
}

/// A process that stops when its input ends, so also when `una dev` itself is
/// killed.
pub(crate) struct Held {
    child: Child,
    input: Option<ChildStdin>,
}

impl Held {
    pub fn start(command: &mut Command) -> std::io::Result<Self> {
        let mut child = command.stdin(Stdio::piped()).spawn()?;
        let input = child.stdin.take();
        Ok(Self { child, input })
    }

    /// Lets it finish what it is doing, and waits until it's gone: the next
    /// server binds the same address.
    pub async fn stop(mut self) {
        drop(self.input.take());
        if tokio::time::timeout(STOP_WITHIN, self.child.wait())
            .await
            .is_err()
        {
            say("a process didn't stop; killing it");
            let _ = self.child.kill().await;
        }
    }
}

/// How the server ended, once it does.
async fn ended(running: &mut Option<Running>) -> String {
    let Some(running) = running else {
        return std::future::pending().await;
    };
    match running.server.child.wait().await {
        Ok(status) => status.to_string(),
        Err(e) => e.to_string(),
    }
}

pub(crate) struct Watch {
    pub build: Build,
    /// The binary `una dev` was started from.
    pub exe: PathBuf,
    /// What the server is started with.
    pub args: Vec<OsString>,
    /// Read when the server starts, so a change restarts it.
    pub config: PathBuf,
}

/// The server, and the binary and configuration it was started with.
struct Running {
    server: Held,
    from: (PathBuf, Stamp),
    config: Stamp,
}

impl Watch {
    /// Builds and runs the server until `stop`. One that ends by itself (a
    /// migration that fails, a configuration that can't be read) is started
    /// again after the next change.
    pub async fn run(self, stop: CancellationToken) -> anyhow::Result<()> {
        let mut sources = Sources::of(&self.exe)?;
        let mut running: Option<Running> = None;
        // Built before it first runs too: a file may have been saved while
        // `cargo run` was still building.
        let mut looked = self.look(&sources);
        loop {
            let began = SystemTime::now();
            let built = tokio::select! {
                () = stop.cancelled() => break,
                built = self.build.run() => built?,
            };
            if let Some(exe) = built {
                sources = Sources::of(&exe)?;
                looked.0 = as_built(&sources, looked.0, began);
                self.replace(&mut running, exe, looked.1, &stop).await;
            } else {
                say("the build failed; waiting for a change");
            }
            let Some(changed) = self
                .next_change(&mut running, &sources, &looked, &stop)
                .await
            else {
                break;
            };
            looked = changed;
            say("something changed; building");
        }
        if let Some(running) = running {
            running.server.stop().await;
        }
        Ok(())
    }

    fn look(&self, sources: &Sources) -> (Seen, Stamp) {
        (sources.look(), stamp(&self.config))
    }

    /// Starts the server from `exe`, unless one started from it and from the
    /// same configuration runs.
    async fn replace(
        &self,
        running: &mut Option<Running>,
        exe: PathBuf,
        config: Stamp,
        stop: &CancellationToken,
    ) {
        let from = stamped(exe);
        // It may have ended while the build ran.
        let current = |r: &mut Running| {
            r.from == from && r.config == config && matches!(r.server.child.try_wait(), Ok(None))
        };
        if running.as_mut().is_some_and(current) {
            return;
        }
        if let Some(old) = running.take() {
            old.server.stop().await;
        }
        // It would migrate the database before it noticed.
        if stop.is_cancelled() {
            return;
        }
        say("starting the server");
        let mut command = Command::new(&from.0);
        command.args(&self.args).current_dir(&self.build.dir);
        match Held::start(&mut command) {
            Ok(server) => {
                *running = Some(Running {
                    server,
                    from,
                    config,
                });
            }
            Err(e) => say(&format!("couldn't start {}: {e}", from.0.display())),
        }
    }

    /// How everything looks once something changed; none when stopped first.
    async fn next_change(
        &self,
        running: &mut Option<Running>,
        sources: &Sources,
        looked: &(Seen, Stamp),
        stop: &CancellationToken,
    ) -> Option<(Seen, Stamp)> {
        loop {
            tokio::select! {
                () = stop.cancelled() => return None,
                changed = self.changed(sources, looked) => return Some(changed),
                status = ended(running) => {
                    *running = None;
                    // Ctrl-C reaches the server too, maybe first.
                    if tokio::time::timeout(LOOK_EVERY, stop.cancelled()).await.is_err() {
                        say(&format!("the server ended ({status}); waiting for a change"));
                    }
                }
            }
        }
    }

    /// Waits until something changed and then stayed as it is for a moment.
    async fn changed(&self, sources: &Sources, looked: &(Seen, Stamp)) -> (Seen, Stamp) {
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let mut now = self.look(sources);
            if now == *looked {
                continue;
            }
            loop {
                tokio::time::sleep(SETTLED).await;
                let next = self.look(sources);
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
