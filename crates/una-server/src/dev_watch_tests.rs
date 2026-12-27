#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

/// Long enough that only a hang takes it: cargo builds a file of a few lines.
const PATIENCE: Duration = Duration::from_secs(90);

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("una dev watch {}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("src")).unwrap();
        // As cargo names it: the system's own directory may be a link.
        Self(dir.canonicalize().unwrap())
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.0.join(path), text).unwrap();
    }

    fn log(&self) -> Vec<String> {
        let log = fs::read_to_string(self.0.join("log")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    /// Waits for the server to have logged `lines` after what it had.
    async fn logs(&self, had: &mut usize, lines: &[&str]) {
        let all = *had + lines.len();
        let logged = async {
            while self.log().len() < all {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let logged = tokio::time::timeout(PATIENCE, logged).await;
        assert!(logged.is_ok(), "waiting for {lines:?}: {:?}", self.log());
        assert_eq!(self.log()[*had..], *lines);
        *had = all;
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A server that logs its version and its setting, and stops as una's does.
const MAIN: &str = r#"
mod version;
fn log(what: &str) {
    use std::io::Write;
    let mut log = std::fs::File::options().create(true).append(true).open("log").unwrap();
    log.write_all(format!("{what} {}\n", version::VERSION).as_bytes()).unwrap();
}
fn main() {
    let config = std::fs::read_to_string("una.toml").unwrap();
    if config == "broken" {
        log("refused");
        std::process::exit(1);
    }
    log(&config);
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
    log("stopped");
}
"#;

fn version(n: u32) -> String {
    format!("pub const VERSION: u32 = {n};\n")
}

async fn watch(dir: &Dir) -> Watch {
    let built = cargo(&dir.0).arg("build").status().await.unwrap();
    assert!(built.success());
    let target = dir.0.join("target/debug");
    let exe = target.join(format!("tiny{}", std::env::consts::EXE_SUFFIX));
    Watch {
        build: Build::of(&exe, dir.0.clone(), None).await.unwrap(),
        exe,
        args: Vec::new(),
        config: dir.0.join("una.toml"),
    }
}

/// Longer than a look, a settled moment and a build that finds nothing to do.
const NOTHING_HAPPENS: Duration = Duration::from_secs(3);

/// A new version replaces the one that runs, and one that doesn't build
/// leaves it alone.
#[tokio::test]
async fn a_change_is_built_and_run() {
    let dir = Dir::new();
    let manifest = "[package]\nname = \"tiny\"\nedition = \"2024\"\n[workspace]\n";
    dir.write("Cargo.toml", manifest);
    // Whatever the developer's own configuration says.
    fs::create_dir(dir.0.join(".cargo")).unwrap();
    dir.write(".cargo/config.toml", "[build]\ntarget-dir = \"target\"\n");
    dir.write("src/main.rs", MAIN);
    dir.write("src/version.rs", &version(0));
    dir.write("una.toml", "one");
    let watch = watch(&dir).await;
    // Saved while `cargo run` was still building.
    dir.write("src/version.rs", &version(1));
    let stop = CancellationToken::new();
    let steps = async {
        let had = &mut 0;
        dir.logs(had, &["one 1"]).await;

        dir.write("src/version.rs", &version(2));
        dir.logs(had, &["stopped 1", "one 2"]).await;

        // Nothing names it, so the binary is the same.
        dir.write("src/unused.rs", "not Rust");
        tokio::time::sleep(NOTHING_HAPPENS).await;
        dir.logs(had, &[]).await;

        // Names a file that isn't there yet, then gets it.
        dir.write("src/version.rs", "mod number;\npub use number::VERSION;\n");
        tokio::time::sleep(NOTHING_HAPPENS).await;
        dir.logs(had, &[]).await;
        fs::create_dir(dir.0.join("src/version")).unwrap();
        dir.write("src/version/number.rs", "not Rust");
        tokio::time::sleep(NOTHING_HAPPENS).await;
        dir.logs(had, &[]).await;
        // No build has listed this file yet.
        dir.write("src/version/number.rs", &version(3));
        dir.logs(had, &["stopped 2", "one 3"]).await;

        // A server that ends by itself is started again on the next change.
        dir.write("una.toml", "broken");
        dir.logs(had, &["stopped 3", "refused 3"]).await;
        dir.write("una.toml", "two");
        dir.logs(had, &["two 3"]).await;

        // Someone else builds the change first.
        dir.write("src/version/number.rs", &version(4));
        let built = cargo(&dir.0).arg("build").status().await.unwrap();
        assert!(built.success());
        dir.logs(had, &["stopped 3", "two 4"]).await;

        // `cargo clean`, and then an edit that doesn't build.
        fs::remove_dir_all(dir.0.join("target")).unwrap();
        dir.write("src/version/number.rs", "not Rust");
        tokio::time::sleep(NOTHING_HAPPENS).await;
        dir.logs(had, &[]).await;
        dir.write("src/version/number.rs", &version(5));
        dir.logs(had, &["stopped 4", "two 5"]).await;
        stop.cancel();
    };
    let (ran, ()) = tokio::join!(watch.run(stop.clone()), steps);
    ran.unwrap();
    assert_eq!(dir.log().last().unwrap(), "stopped 5");
}

/// Nothing is recorded as built that changed while it was: the build may have
/// read it before.
#[test]
fn a_change_during_a_build_is_built_after_it() {
    let dir = Dir::new();
    for file in ["main.rs", "known.rs", "new.rs", "older.rs"] {
        dir.write(&format!("src/{file}"), "before");
    }
    let path = |file: &str| dir.0.join("src").join(file);
    let knew = Sources {
        files: ["main.rs", "known.rs"].map(path).into(),
        ..Sources::default()
    };
    let then = knew.look();
    let began = SystemTime::now() + Duration::from_millis(1);
    std::thread::sleep(Duration::from_millis(20));
    dir.write("src/known.rs", "changed");
    dir.write("src/new.rs", "changed");
    let lists = Sources {
        files: ["main.rs", "known.rs", "new.rs", "older.rs"]
            .map(path)
            .into(),
        ..Sources::default()
    };
    let (built, now) = (as_built(&lists, then, began), lists.look());
    let differs = |file: &str| built[&path(file)] != now[&path(file)];
    assert!(differs("known.rs") && differs("new.rs"));
    assert!(!differs("main.rs") && !differs("older.rs"));
}

/// Two packages may each have a binary of one name.
#[test]
fn the_package_is_the_one_the_binary_is_made_from() {
    let package = |name: &str| {
        let target = serde_json::json!({
            "name": "server", "kind": ["bin"], "src_path": format!("/w/{name}/src/main.rs"),
        });
        serde_json::json!({ "id": name, "targets": [target] })
    };
    let metadata = serde_json::json!({ "packages": [package("a"), package("b")] });
    let from = |main: &str| Sources {
        files: [PathBuf::from(main)].into(),
        ..Sources::default()
    };
    let of = |main| package_of(&metadata, "server", &from(main));
    assert_eq!(of("/w/b/src/main.rs").as_deref(), Some("b"));
    assert_eq!(of("/elsewhere/main.rs"), None);
}

#[tokio::test]
async fn a_binary_cargo_did_not_build_here_is_not_watched() {
    let dir = Dir::new();
    dir.write("una", "");
    let refused = Build::of(&dir.0.join("una"), dir.0.clone(), None).await;
    assert!(refused.is_err());
}

#[test]
fn escaped_spaces_stay_in_a_path() {
    let sources = parse_dep_info("/a\\ b/una: /a\\ b/src/main.rs /c/lib.rs\n");
    assert_eq!(
        sources,
        ["/a b/src/main.rs", "/c/lib.rs"].map(PathBuf::from)
    );
}

#[test]
fn a_profile_is_read_from_where_the_binary_is() {
    assert_eq!(profile_of(Path::new("/x/target/debug/una")), None);
    let release = profile_of(Path::new("/x/target/release/una"));
    assert_eq!(release.as_deref(), Some("release"));
}
