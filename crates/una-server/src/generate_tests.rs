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

    fn migration(&self, module: &str, index: Option<&str>, at: &str) -> anyhow::Result<String> {
        let path = make_migration(self.workspace(), module, "titles", index, time(at))?;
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
    // Another module has the second.
    assert_eq!(
        site.migration("notes", None, "2027-01-02 10:15:00")
            .unwrap(),
        "modules/notes/migrations/20270102101501_notes_titles.sql"
    );
    assert_eq!(
        site.migration("notes", None, "2027-01-02 00:20:30")
            .unwrap(),
        "modules/notes/migrations/20270102012030_notes_titles.sql"
    );
    assert!(
        site.migration("missing", None, "2027-01-02 10:15:00")
            .is_err()
    );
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
        una.migration("mail", None, "2026-12-27 10:15:00").unwrap(),
        "migrations/20261228000151_mail_titles.sql"
    );
    assert_eq!(
        una.migration("mail", None, "2027-01-02 10:15:00").unwrap(),
        "migrations/20270102000152_mail_titles.sql"
    );
}

#[test]
fn an_index_is_built_alone_and_without_a_transaction() {
    let site = Dir::with("index", &["modules/notes/Cargo.toml"]);
    let made = site.migration(
        "notes",
        Some("notes_items (title, id)"),
        "2027-01-02 10:15:00",
    );
    assert_eq!(
        fs::read_to_string(site.0.join(made.unwrap())).unwrap(),
        "-- no-transaction\nCREATE INDEX CONCURRENTLY IF NOT EXISTS notes_titles ON notes_items (title, id);\n"
    );
    for wrong in [
        "notes_items",
        "(title)",
        "notes_items (title); DROP TABLE x",
    ] {
        let refused = site.migration("notes", Some(wrong), "2027-01-02 10:15:00");
        assert!(refused.is_err(), "{wrong}");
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
    assert!(make("mail", "match").is_err());
}
