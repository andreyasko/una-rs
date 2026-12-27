#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

/// Every file is filled in, and the catalogs have the same keys.
#[test]
fn a_kinds_module_is_written_whole_and_once() {
    let dir = std::env::temp_dir().join(format!("una_make_kind_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let root = write("job_ads", "job_ad", &dir).unwrap();
    let mut catalogs = Vec::new();
    for part in ["", "src", "tests", "migrations", "i18n"] {
        for entry in fs::read_dir(root.join(part)).unwrap() {
            let path = entry.unwrap().path();
            if !path.is_file() {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            // Three underscores: `__MODULE___items`, or a name put in twice.
            assert!(!text.contains("__"), "{}", path.display());
            if part == "i18n" {
                let catalog: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap();
                catalogs.push(catalog.keys().cloned().collect::<Vec<_>>());
            }
        }
    }
    assert_eq!(catalogs[0], catalogs[1]);
    let lib = fs::read_to_string(root.join("src/lib.rs")).unwrap();
    assert!(lib.contains("//! Job ads:") && lib.contains("pub struct JobAdsModule"));
    // A second kind's items are written by a member of its own.
    let seed = filled(include_str!("templates/kind_budget.rs.tmpl"), "a", "b");
    assert!(seed.contains(r#"member("ana_b")"#), "{seed}");
    assert!(write("job_ads", "job_ad", &dir).is_err(), "it exists");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_the_site_has_are_refused() {
    let taken = Taken::by(&crate::standard_modules()).unwrap();
    for (module, kind) in [
        ("recipes", "recipe"),
        ("job_ads", "job_ad"),
        ("post", "article"),
        // The server's configuration has a [cache]: a kind's module has none.
        ("cache", "entry"),
    ] {
        taken.refuse(module, kind).unwrap();
    }
    for (module, kind, why) in [
        ("posts", "article", "`posts` is a part"),
        // A module without routes, and tables of modules that have others.
        ("timeline", "milestone", "`timeline` already"),
        ("kernel", "milestone", "`kernel` already"),
        ("navigation", "signpost", "settings named `navigation`"),
        // Parts of an export that no route or module is named for.
        ("views", "outlook", "`views`"),
        ("account", "ledger", "`account`"),
        ("menu", "dish", "`menu_items`"),
        ("file", "document", "`file_items`"),
        ("articles", "post", "`createPost`"),
        ("records", "album", "`createAlbum`"),
        // Kinds without a type of their name.
        ("snaps", "photo", "`getPhoto`"),
        ("documents", "file", "`getFile`"),
        ("jobs", "job", "`listJobs`"),
        // What the files import or declare.
        ("records", "audience", "`Audience`"),
        ("shipments", "manifest", "`Manifest`"),
        ("course", "course_module", "`CourseModule`"),
        ("course", "course_settings", "`CourseSettings`"),
        ("futures", "future", "`futures`"),
        ("recipes", "recipes", "for several"),
        ("recipes", "match", "keyword"),
        ("notices", "neighbourhood_watch_announcement", "characters"),
    ] {
        let refused = taken.refuse(module, kind);
        let refused = refused.map_or_else(|e| e.to_string(), |()| "nothing".into());
        assert!(refused.contains(why), "{module} {kind}: {refused}");
    }
}

/// `una make module` and `una new site --with-module` too.
#[test]
fn a_plain_modules_name_is_checked_as_well() {
    let taken = Taken::by(&crate::standard_modules()).unwrap();
    let refused = |module: &str| {
        let api = include_str!("templates/module_api.rs.tmpl")
            .replace("__NAME__", module)
            .replace("__PASCAL__", &to_pascal_case(module));
        taken
            .refuse_plain(module, &api)
            .err()
            .map(|e| e.to_string())
    };
    for module in ["bookmarks", "job_board", "offers", "clients"] {
        assert_eq!(refused(module), None);
    }
    for (module, why) in [
        ("timeline", "`timeline` already"),
        ("menu", "`menu_items`"),
        // A configuration section, a module's and the server's.
        ("sign_in", "[sign_in] already"),
        ("database", "[database] already"),
        ("pending", "`PendingItem`"),
        ("una_core", "the platform's"),
    ] {
        let refused = refused(module).unwrap_or_default();
        assert!(refused.contains(why), "{module}: {refused}");
    }
}

/// The platform's kinds and settings that no name in its API tells of.
#[test]
fn names_the_site_words_are_refused() {
    let mut taken = Taken::by(&crate::standard_modules()).unwrap();
    taken.operations.clear();
    let refused = taken.refuse("snaps", "photo").unwrap_err().to_string();
    assert!(refused.contains("`web.kind.photo`"), "{refused}");
}

#[test]
fn only_the_crates_a_site_lacks_are_named() {
    let others = "una-acl.workspace = true\nuna-core = \"1\"\nuna-identity = \"1\"\n\
                  una-server = \"1\"\nuna-testkit = \"1\"\nfutures = \"0.3\"\n";
    for (kernel, content) in [
        (
            "una-kernel = { path = \"/una/crates/una-kernel\", features = [\"otel\"] }",
            "una-content = { path = \"/una/crates/una-content\" }",
        ),
        (
            "una-kernel.git = \"https://example.com/una\"\nuna-kernel.tag = \"v1\"",
            "una-content = { git = \"https://example.com/una\", tag = \"v1\" }",
        ),
        ("una-kernel = \"1\"", "una-content = { version = \"1\" }"),
    ] {
        let site = format!("[workspace.dependencies]\n{kernel}\n{others}");
        let missing = missing_dependencies(&site).unwrap();
        assert_eq!(missing.len(), 2, "{missing:?}");
        assert_eq!(missing[0], content);
    }
    let table = "[workspace.dependencies.una-kernel]\ngit = \"u\"\n";
    assert!(missing_dependencies(table).unwrap()[0].starts_with("una-acl = { git = \"u\" }"));
    for elsewhere in ["", "[dependencies]\nuna-kernel = { workspace = true }\n"] {
        assert!(missing_dependencies(elsewhere).is_err(), "{elsewhere}");
    }
}
