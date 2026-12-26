#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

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
fn names_the_api_has_are_refused() {
    let document = json!({
        "paths": { "/posts": {}, "/posts/{id}": {}, "/me/recipes": {} },
        "components": { "schemas": { "Post": {}, "NewAlbum": {} } },
    });
    let free = |module, kind| check_free(&document, module, kind);
    free("recipes", "recipe").unwrap();
    free("post", "article").unwrap();
    for (module, kind) in [
        ("posts", "article"),
        ("articles", "post"),
        ("records", "album"),
        ("records", "page"),
        ("recipes", "recipes"),
        ("recipes", "match"),
    ] {
        assert!(free(module, kind).is_err(), "{module} {kind}");
    }
}

#[test]
fn only_the_crates_a_site_lacks_are_named() {
    let site = "una-kernel = { path = \"/una/crates/una-kernel\" }\nuna-acl.workspace = true\n\
                una-core = \"1\"\nuna-identity = \"1\"\nuna-server = \"1\"\nuna-testkit = \"1\"\nfutures = \"0.3\"\n";
    assert_eq!(
        missing_dependencies(site),
        [
            "una-content = { path = \"/una/crates/una-content\" }",
            "una-social = { path = \"/una/crates/una-social\" }",
        ]
    );
}
