//! Read-only preflight check tests (`una import --check`). Run against the
//! MariaDB fixture when `UNA_IMPORT_SOURCE` is set (no PostgreSQL needed).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use una_importer::{CheckOptions, ModuleStatus};

fn source() -> Option<String> {
    std::env::var("UNA_IMPORT_SOURCE")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
async fn check_reports_fixture_modules_counts_and_manual_steps() {
    let Some(source) = source() else {
        eprintln!("UNA_IMPORT_SOURCE not set; skipping");
        return;
    };
    let report = una_importer::check(&CheckOptions {
        source,
        files: std::env::var_os("UNA_IMPORT_FILES").map(Into::into),
    })
    .await
    .unwrap();
    let rendered = report.to_string();
    assert!(rendered.contains("UNA migration preflight"), "{rendered}");
    assert!(report.counts.get("accounts").copied().unwrap_or(0) > 0);
    assert!(report.counts.get("posts").copied().unwrap_or(0) > 0);
    assert!(report.counts.get("discussions").copied().unwrap_or(0) > 0);
    assert!(report.counts.get("groups").copied().unwrap_or(0) > 0);
    assert!(report.counts.get("comments").copied().unwrap_or(0) > 0);
    assert!(
        report
            .modules
            .iter()
            .any(|m| m.name == "bx_posts" && m.status == ModuleStatus::Supported),
        "{:?}",
        report.modules
    );
    if std::env::var("UNA_IMPORT_FIXTURE").as_deref() == Ok("1") {
        assert_eq!(report.site.default_language.as_deref(), Some("ru"));
        assert!(
            report
                .manual_steps
                .iter()
                .any(|s| s.contains("default language") && s.contains("ru")),
            "{:?}",
            report.manual_steps
        );
    }
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["counts"]["accounts"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn check_detects_unported_modules_and_remote_storage() {
    let Some(source) = source() else {
        eprintln!("UNA_IMPORT_SOURCE not set; skipping");
        return;
    };
    let (_, rest) = source
        .strip_prefix("mysql://")
        .and_then(|s| s.split_once('@'))
        .expect("mysql://user:password@host/database");
    let (host, _) = rest.split_once('/').expect("a database in the source");
    let root = format!("mysql://root:root@{host}");
    let admin = sqlx::MySqlPool::connect(&root)
        .await
        .expect("the fixture's MariaDB as root");
    let db_name = format!("una_check_test_{}", std::process::id());
    let exec = |sql: String| {
        let admin = &admin;
        async move {
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(admin)
                .await
                .unwrap();
        }
    };
    exec(format!("CREATE DATABASE `{db_name}`")).await;
    let setup = [
        format!(
            "CREATE TABLE `{db_name}`.sys_modules (
                name varchar(32) NOT NULL,
                title varchar(255) NOT NULL,
                type varchar(16) NOT NULL,
                version varchar(32) NOT NULL,
                enabled tinyint(1) NOT NULL,
                db_prefix varchar(32) NOT NULL
            )"
        ),
        format!(
            "INSERT INTO `{db_name}`.sys_modules VALUES
             ('system', 'System', 'module', '14.0.0', 1, 'sys_'),
             ('bx_posts', 'Posts', 'module', '14.0.0', 1, 'bx_posts_'),
             ('bx_courses', 'Courses', 'module', '14.0.0', 1, 'bx_courses_'),
             ('bx_market', 'Market', 'module', '14.0.0', 0, 'bx_market_'),
             ('bx_protean', 'Protean', 'template', '14.0.0', 1, 'bx_protean_')"
        ),
        format!("CREATE TABLE `{db_name}`.bx_courses_entries (id int PRIMARY KEY) ENGINE=MyISAM"),
        format!("INSERT INTO `{db_name}`.bx_courses_entries VALUES (1), (2), (3)"),
        format!(
            "CREATE TABLE `{db_name}`.sys_objects_storage (
                object varchar(64) NOT NULL,
                engine varchar(32) NOT NULL
            )"
        ),
        format!(
            "INSERT INTO `{db_name}`.sys_objects_storage VALUES
             ('bx_posts_covers', 'S3'),
             ('bx_persons_pictures', 'Local')"
        ),
        format!(
            "CREATE TABLE `{db_name}`.sys_options (name varchar(64) NOT NULL, value text NOT NULL)"
        ),
        format!(
            "INSERT INTO `{db_name}`.sys_options VALUES
             ('lang_default', 'en'),
             ('sys_account_confirmation_type', 'phone')"
        ),
    ];
    for sql in setup {
        exec(sql).await;
    }

    let missing_dir = std::env::temp_dir().join(format!("una-missing-storage-{db_name}"));
    let report = una_importer::check(&CheckOptions {
        source: format!("{root}/{db_name}"),
        files: Some(missing_dir),
    })
    .await
    .unwrap();
    exec(format!("DROP DATABASE IF EXISTS `{db_name}`")).await;
    admin.close().await;

    assert_eq!(report.site.una_version.as_deref(), Some("14.0.0"));
    assert_eq!(
        report
            .site
            .remote_storages
            .get("bx_posts_covers")
            .map(String::as_str),
        Some("S3")
    );
    assert!(!report.site.missing_storage_dirs.is_empty());

    let courses = report
        .modules
        .iter()
        .find(|m| m.name == "bx_courses")
        .unwrap();
    assert_eq!(courses.status, ModuleStatus::NotPorted);
    assert_eq!(courses.tables, 1);
    assert!(courses.estimated_rows >= 3, "{courses:?}");

    let protean = report
        .modules
        .iter()
        .find(|m| m.name == "bx_protean")
        .unwrap();
    assert_eq!(protean.status, ModuleStatus::BuiltIn);

    assert!(
        report.manual_steps.iter().any(|s| s.contains("bx_courses")),
        "{:?}",
        report.manual_steps
    );
    assert!(
        !report.manual_steps.iter().any(|s| s.contains("bx_market")),
        "disabled unported modules should not be listed as active blockers: {:?}",
        report.manual_steps
    );
    assert!(
        report
            .manual_steps
            .iter()
            .any(|s| s.contains("Remote storage")),
        "{:?}",
        report.manual_steps
    );
    assert!(
        report
            .manual_steps
            .iter()
            .any(|s| s.contains("phone confirmation")),
        "{:?}",
        report.manual_steps
    );
}
