#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

struct Dir(PathBuf);

impl Dir {
    /// A workspace with `files` in it, each empty.
    fn with(name: &str, files: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("una_generate_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for file in files {
            write_file(&dir.join(file), "").unwrap();
        }
        Self(dir)
    }

    fn workspace(&self) -> Workspace<'_> {
        Workspace {
            root: &self.0,
            modules: Path::new("modules"),
        }
    }

    fn make(
        &self,
        (module, what): (&str, &str),
        index: Option<&str>,
        at: &str,
    ) -> anyhow::Result<String> {
        let path = make_migration(self.workspace(), module, what, index, time(at))?;
        let path = path.strip_prefix(&self.0).unwrap();
        Ok(path.to_str().unwrap().to_owned())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn time(at: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M:%S").unwrap()
}

#[test]
fn a_sites_migration_has_a_version_of_its_own_outside_hour_00() {
    let site = Dir::with(
        "site",
        &[
            "modules/notes/Cargo.toml",
            "modules/jobs_board/migrations/20270102101500_jobs_board_items.sql",
        ],
    );
    let make = |module, what, at| site.make((module, what), None, at);
    // Another module has the second.
    assert_eq!(
        make("notes", "titles", "2027-01-02 10:15:00").unwrap(),
        "modules/notes/migrations/20270102101501_notes_titles.sql"
    );
    assert_eq!(
        make("notes", "flags", "2027-01-03 00:20:30").unwrap(),
        "modules/notes/migrations/20270103012030_notes_flags.sql"
    );
    // Later, but by less than that one is dated ahead.
    assert_eq!(
        make("notes", "colors", "2027-01-03 01:05:00").unwrap(),
        "modules/notes/migrations/20270103012031_notes_colors.sql"
    );
    assert!(make("missing", "titles", "2027-01-04 10:15:00").is_err());
    // An index of the same name would be skipped.
    assert!(make("notes", "titles", "2027-01-04 10:15:00").is_err());
}

#[test]
fn una_rs_migrations_are_numbered_after_the_last() {
    let una = Dir::with(
        "platform",
        &[
            "crates/una-kernel/Cargo.toml",
            "migrations/20261226000149_kernel_one.sql",
            "migrations/20261228000150_kernel_two.sql",
        ],
    );
    // One is dated ahead of the clock: what follows is after it.
    assert_eq!(
        una.make(("mail", "titles"), None, "2026-12-27 10:15:00")
            .unwrap(),
        "migrations/20261228000151_mail_titles.sql"
    );
    assert_eq!(
        una.make(("mail", "flags"), None, "2027-01-02 10:15:00")
            .unwrap(),
        "migrations/20270102000152_mail_flags.sql"
    );
}

#[test]
fn an_index_is_built_alone_and_without_a_transaction() {
    let site = Dir::with("index", &["modules/notes/Cargo.toml"]);
    let make = |what, on| site.make(("notes", what), Some(on), "2027-01-02 10:15:00");
    let made = make("titles", "notes_items (title, id)").unwrap();
    assert_eq!(
        fs::read_to_string(site.0.join(made)).unwrap(),
        "-- no-transaction\nCREATE INDEX CONCURRENTLY IF NOT EXISTS notes_titles_idx ON notes_items (title, id);\n"
    );
    for wrong in [
        "notes_items",
        "(title)",
        "notes_items (title",
        "notes_items (title); DROP TABLE x",
    ] {
        assert!(make("wrong", wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_part_is_written_once_into_a_module_that_exists() {
    let una = Dir::with(
        "parts",
        &["crates/una-kernel/Cargo.toml", "crates/una-mail/Cargo.toml"],
    );
    let make = |module, name| make_part(una.workspace(), module, name, job_rs);
    let path = make("mail", "send_digest").unwrap();
    assert_eq!(path, una.0.join("crates/una-mail/src/send_digest.rs"));
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains("pub struct SendDigest"));
    assert!(text.contains("\"mail.send_digest\""));
    assert!(make("mail", "send_digest").is_err(), "it exists");
    assert!(make("nothing", "send_digest").is_err());
    assert!(make("mail", "../escape").is_err());
    for taken in ["match", "dyn", "try", "job", "id"] {
        assert!(make("mail", taken).is_err(), "{taken}");
    }
}
