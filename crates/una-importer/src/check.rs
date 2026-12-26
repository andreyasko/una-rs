//! Read-only preflight check for migrating a UNA PHP site (`una import --check`).
//!
//! Connects only to the UNA MariaDB database (never writes anything, and needs
//! no PostgreSQL database), reporting per-module migration coverage, installed
//! modules that una-rs does not port yet, row counts of what moves, items not
//! imported, and manual steps required for cutover.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::MySqlPool;
use sqlx::mysql::MySqlPoolOptions;

use crate::source;

/// Inputs to [`check`].
#[derive(Debug, Clone)]
pub struct CheckOptions {
    /// `mysql://user:password@host:port/database`
    pub source: String,
    /// Optional UNA `storage/` directory to validate local storage paths.
    pub files: Option<PathBuf>,
}

/// High-level properties of the UNA PHP site.
#[derive(Debug, Default, Serialize)]
pub struct SiteSummary {
    pub una_version: Option<String>,
    pub default_language: Option<String>,
    pub enabled_languages: Vec<String>,
    pub confirmation_type: Option<String>,
    /// Storage objects whose engine is not `Local` (for example `S3`).
    pub remote_storages: BTreeMap<String, String>,
    /// Local storage directories referenced in `sys_objects_storage` that were
    /// missing under `--files`.
    pub missing_storage_dirs: Vec<String>,
}

/// Migration coverage for one installed UNA module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleStatus {
    /// Moves to una-rs with `una import`.
    Supported,
    /// Moves partially; check `summary` and `manual_steps`.
    Partial,
    /// Theme, language pack or system utility replaced by una-rs itself.
    BuiltIn,
    /// Installed on the UNA site, not ported to una-rs yet.
    NotPorted,
}

impl fmt::Display for ModuleStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Supported => "supported",
            Self::Partial => "partial",
            Self::BuiltIn => "built_in",
            Self::NotPorted => "not_ported",
        })
    }
}

/// Assessment of one module detected in the UNA PHP database.
#[derive(Debug, Clone, Serialize)]
pub struct ModuleAssessment {
    pub name: String,
    pub title: String,
    pub kind: String,
    pub enabled: bool,
    pub status: ModuleStatus,
    pub una_rs_module: Option<&'static str>,
    pub tables: u64,
    pub estimated_rows: u64,
    pub summary: String,
}

/// Read-only migration assessment produced by [`check`].
#[derive(Debug, Default, Serialize)]
pub struct CheckReport {
    pub site: SiteSummary,
    pub modules: Vec<ModuleAssessment>,
    /// Exact row counts in the source database for entities `una import` moves.
    pub counts: BTreeMap<&'static str, u64>,
    /// Source rows or customizations that do not move automatically.
    pub not_imported: BTreeMap<String, u64>,
    /// Actionable steps an operator should review before or after cutover.
    pub manual_steps: Vec<String>,
}

impl fmt::Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "UNA migration preflight (read-only)")?;
        writeln!(
            f,
            "  UNA version:       {}",
            self.site.una_version.as_deref().unwrap_or("unknown")
        )?;
        writeln!(
            f,
            "  Default language:  {}",
            self.site.default_language.as_deref().unwrap_or("unknown")
        )?;
        if !self.site.enabled_languages.is_empty() {
            writeln!(
                f,
                "  Enabled languages: {}",
                self.site.enabled_languages.join(", ")
            )?;
        }
        if !self.site.remote_storages.is_empty() {
            let list: Vec<String> = self
                .site
                .remote_storages
                .iter()
                .map(|(k, v)| format!("{k} ({v})"))
                .collect();
            writeln!(f, "  Remote storages:   {}", list.join(", "))?;
        }
        writeln!(f)?;
        write_modules(f, &self.modules)?;
        write_counts(f, &self.counts)?;
        write_not_imported(f, &self.not_imported)?;
        write_manual_steps(f, &self.manual_steps)
    }
}

fn write_modules(f: &mut fmt::Formatter<'_>, modules: &[ModuleAssessment]) -> fmt::Result {
    writeln!(f, "Modules:")?;
    if modules.is_empty() {
        writeln!(f, "  (none detected)")?;
        return Ok(());
    }
    writeln!(
        f,
        "  {:<22} {:<11} {:<8} {:<14} details",
        "module", "status", "state", "una-rs"
    )?;
    for m in modules {
        let state = if m.enabled { "enabled" } else { "disabled" };
        let target = m.una_rs_module.unwrap_or("-");
        if m.status == ModuleStatus::NotPorted && m.tables > 0 {
            writeln!(
                f,
                "  {:<22} {:<11} {:<8} {:<14} {} ({} tables, ~{} rows)",
                m.name,
                m.status.to_string(),
                state,
                target,
                m.summary,
                m.tables,
                m.estimated_rows
            )?;
        } else {
            writeln!(
                f,
                "  {:<22} {:<11} {:<8} {:<14} {}",
                m.name,
                m.status.to_string(),
                state,
                target,
                m.summary
            )?;
        }
    }
    writeln!(f)
}

fn write_counts(f: &mut fmt::Formatter<'_>, counts: &BTreeMap<&'static str, u64>) -> fmt::Result {
    writeln!(f, "Source counts (what moves):")?;
    for (entity, n) in counts {
        writeln!(f, "  {:<24} {:>10}", entity, n)?;
    }
    writeln!(f)
}

fn write_not_imported(f: &mut fmt::Formatter<'_>, items: &BTreeMap<String, u64>) -> fmt::Result {
    if items.is_empty() {
        return Ok(());
    }
    writeln!(f, "Not imported automatically:")?;
    for (what, n) in items {
        writeln!(f, "  {:<36} {:>8}", what, n)?;
    }
    writeln!(f)
}

fn write_manual_steps(f: &mut fmt::Formatter<'_>, steps: &[String]) -> fmt::Result {
    writeln!(f, "Manual steps ({}):", steps.len())?;
    for (i, step) in steps.iter().enumerate() {
        writeln!(f, "  {}. {}", i + 1, step)?;
    }
    Ok(())
}

/// Inspects a UNA PHP MariaDB database without writing anything.
pub async fn check(options: &CheckOptions) -> anyhow::Result<CheckReport> {
    let source = MySqlPoolOptions::new()
        .max_connections(4)
        .connect(&options.source)
        .await?;
    let mut site = read_site(&source).await?;
    if let Some(files) = &options.files {
        site.missing_storage_dirs = check_storage_dirs(&source, files).await?;
    }
    let modules = inspect_modules(&source).await?;
    let counts = count_entities(&source).await?;
    let not_imported = count_not_imported(&source).await?;
    let manual_steps = collect_manual_steps(&site, &modules, &counts, &not_imported, options);
    Ok(CheckReport {
        site,
        modules,
        counts,
        not_imported,
        manual_steps,
    })
}

async fn read_option(source: &MySqlPool, name: &str) -> anyhow::Result<Option<String>> {
    match sqlx::query("SELECT value FROM sys_options WHERE name = ?")
        .bind(name)
        .fetch_optional(source)
        .await
    {
        Ok(Some(row)) => {
            let v = source::text(&row, "value");
            Ok((!v.is_empty()).then_some(v))
        }
        Ok(None) => Ok(None),
        Err(e) if source::missing(&e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

async fn read_site(source: &MySqlPool) -> anyhow::Result<SiteSummary> {
    let mut site = SiteSummary {
        una_version: read_option(source, "sys_version").await?,
        default_language: read_option(source, "lang_default").await?,
        confirmation_type: read_option(source, "sys_account_confirmation_type").await?,
        ..SiteSummary::default()
    };
    if site.una_version.is_none()
        && let Ok(Some(row)) = sqlx::query("SELECT version FROM sys_modules WHERE name = 'system'")
            .fetch_optional(source)
            .await
    {
        let v = source::text(&row, "version");
        if !v.is_empty() {
            site.una_version = Some(v);
        }
    }
    match sqlx::query("SELECT Name FROM sys_localization_languages WHERE Enabled = 1 ORDER BY Name")
        .fetch_all(source)
        .await
    {
        Ok(rows) => {
            site.enabled_languages = rows
                .iter()
                .map(|r| source::text(r, "Name"))
                .filter(|s| !s.is_empty())
                .collect();
        }
        Err(e) if source::missing(&e) => {}
        Err(e) => return Err(e.into()),
    }
    match sqlx::query("SELECT object, engine FROM sys_objects_storage WHERE engine <> 'Local'")
        .fetch_all(source)
        .await
    {
        Ok(rows) => {
            for r in rows {
                site.remote_storages
                    .insert(source::text(&r, "object"), source::text(&r, "engine"));
            }
        }
        Err(e) if source::missing(&e) => {}
        Err(e) => return Err(e.into()),
    }
    Ok(site)
}

async fn check_storage_dirs(source: &MySqlPool, files: &Path) -> anyhow::Result<Vec<String>> {
    if !files.is_dir() {
        return Ok(vec![format!("{} (directory not found)", files.display())]);
    }
    let rows = match sqlx::query("SELECT object FROM sys_objects_storage WHERE engine = 'Local'")
        .fetch_all(source)
        .await
    {
        Ok(rows) => rows,
        Err(e) if source::missing(&e) => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut missing = Vec::new();
    for row in rows {
        let object = source::text(&row, "object");
        if !object.is_empty() && !files.join(&object).is_dir() {
            missing.push(object);
        }
    }
    missing.sort();
    Ok(missing)
}

struct ModuleSpec {
    status: ModuleStatus,
    una_rs: Option<&'static str>,
    summary: &'static str,
}

const KNOWN_MODULES: &[(&str, ModuleStatus, Option<&str>, &str)] = &[
    (
        "system",
        ModuleStatus::Supported,
        Some("kernel/identity"),
        "accounts, roles, privacy, connections, languages, pages and menus",
    ),
    (
        "bx_persons",
        ModuleStatus::Supported,
        Some("identity"),
        "person profiles, avatars, covers and custom fields",
    ),
    (
        "bx_organizations",
        ModuleStatus::Supported,
        Some("identity"),
        "organization profiles, avatars, covers and custom fields",
    ),
    (
        "bx_contact",
        ModuleStatus::Partial,
        Some("contact"),
        "the contact form is una-rs's own; set the address it writes to in Studio, and keep a copy of UNA's past messages, which don't move",
    ),
    (
        "bx_groups",
        ModuleStatus::Supported,
        Some("groups"),
        "groups, members, admins, bans, avatars and covers",
    ),
    (
        "bx_posts",
        ModuleStatus::Supported,
        Some("posts"),
        "posts, categories, covers, attachments, comments, reactions, polls and links",
    ),
    (
        "bx_forum",
        ModuleStatus::Supported,
        Some("discussions"),
        "discussions, categories, attachments, comments, votes, polls and links",
    ),
    (
        "bx_timeline",
        ModuleStatus::Supported,
        Some("timeline"),
        "feed posts, reposts, attachments, comments, reactions, polls and links",
    ),
    (
        "bx_photos",
        ModuleStatus::Supported,
        Some("media"),
        "photos, comments and reactions (needs --files)",
    ),
    (
        "bx_videos",
        ModuleStatus::Supported,
        Some("media"),
        "videos, comments and reactions (needs --files)",
    ),
    (
        "bx_files",
        ModuleStatus::Supported,
        Some("files"),
        "files, comments and reactions (needs --files)",
    ),
    (
        "bx_albums",
        ModuleStatus::Supported,
        Some("albums"),
        "albums, album items, comments and reactions (needs --files)",
    ),
    (
        "bx_messenger",
        ModuleStatus::Supported,
        Some("messages"),
        "talks, messages, read state, files, emoji reactions and saved messages",
    ),
    (
        "bx_convos",
        ModuleStatus::Supported,
        Some("messages"),
        "private conversations, members and files",
    ),
    (
        "bx_invites",
        ModuleStatus::Supported,
        Some("invites"),
        "member invitations",
    ),
    (
        "bx_events",
        ModuleStatus::Partial,
        Some("events"),
        "events, covers, RSVPs, comments and reactions; repeats/sessions/tickets not imported",
    ),
    (
        "bx_notifications",
        ModuleStatus::Partial,
        Some("notify"),
        "notification defaults and member preferences; custom templates are manual",
    ),
    (
        "bx_payment",
        ModuleStatus::Partial,
        Some("payments"),
        "paid roles exist in una-rs; billing history and recurring subscriptions need manual cutover",
    ),
    (
        "bx_stripe_connect",
        ModuleStatus::Partial,
        Some("payments"),
        "paid roles exist in una-rs; billing history and recurring subscriptions need manual cutover",
    ),
    (
        "bx_antispam",
        ModuleStatus::BuiltIn,
        Some("platform"),
        "replaced by built-in una-rs platform capabilities",
    ),
    (
        "bx_oauth2",
        ModuleStatus::BuiltIn,
        Some("platform"),
        "replaced by built-in una-rs platform capabilities",
    ),
    (
        "bx_developer",
        ModuleStatus::BuiltIn,
        Some("platform"),
        "replaced by built-in una-rs platform capabilities",
    ),
    (
        "bx_studio",
        ModuleStatus::BuiltIn,
        Some("platform"),
        "replaced by built-in una-rs platform capabilities",
    ),
    (
        "bx_profiler",
        ModuleStatus::BuiltIn,
        Some("platform"),
        "replaced by built-in una-rs platform capabilities",
    ),
];

fn classify_module(name: &str, kind: &str) -> ModuleSpec {
    if kind == "language" {
        return ModuleSpec {
            status: ModuleStatus::BuiltIn,
            una_rs: Some("i18n"),
            summary: "language pack (enabled languages and custom keys move)",
        };
    }
    if kind == "template" {
        return ModuleSpec {
            status: ModuleStatus::BuiltIn,
            una_rs: Some("web"),
            summary: "template replaced by una-rs web theme and branding",
        };
    }
    if let Some(&(_, status, una_rs, summary)) = KNOWN_MODULES.iter().find(|(n, ..)| *n == name) {
        return ModuleSpec {
            status,
            una_rs,
            summary,
        };
    }
    ModuleSpec {
        status: ModuleStatus::NotPorted,
        una_rs: None,
        summary: "not ported to una-rs yet",
    }
}

async fn inspect_modules(source: &MySqlPool) -> anyhow::Result<Vec<ModuleAssessment>> {
    match sqlx::query(
        "SELECT name, title, type, enabled, db_prefix FROM sys_modules ORDER BY type, name",
    )
    .fetch_all(source)
    .await
    {
        Ok(rows) => {
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let name = source::text(&row, "name");
                let title = source::text(&row, "title");
                let kind = source::text(&row, "type");
                let enabled = source::int(&row, "enabled") != 0;
                let db_prefix = source::text(&row, "db_prefix");
                let spec = classify_module(&name, &kind);
                let (tables, estimated_rows) =
                    if spec.status == ModuleStatus::NotPorted && !db_prefix.is_empty() {
                        prefix_stats(source, &db_prefix).await?
                    } else {
                        (0, 0)
                    };
                out.push(ModuleAssessment {
                    name,
                    title,
                    kind,
                    enabled,
                    status: spec.status,
                    una_rs_module: spec.una_rs,
                    tables,
                    estimated_rows,
                    summary: spec.summary.to_owned(),
                });
            }
            Ok(out)
        }
        Err(e) if source::missing(&e) => infer_modules_from_tables(source).await,
        Err(e) => Err(e.into()),
    }
}

async fn prefix_stats(source: &MySqlPool, prefix: &str) -> anyhow::Result<(u64, u64)> {
    let pattern = format!("{}%", prefix.replace('_', "\\_"));
    let row = sqlx::query(
        "SELECT COUNT(*) AS tables, CAST(COALESCE(SUM(TABLE_ROWS), 0) AS SIGNED) AS est_rows
         FROM information_schema.tables
         WHERE table_schema = DATABASE() AND table_name LIKE ? ESCAPE '\\\\'",
    )
    .bind(pattern)
    .fetch_one(source)
    .await?;
    Ok((
        source::int(&row, "tables").max(0) as u64,
        source::int(&row, "est_rows").max(0) as u64,
    ))
}

async fn infer_modules_from_tables(source: &MySqlPool) -> anyhow::Result<Vec<ModuleAssessment>> {
    let rows = sqlx::query(
        "SELECT CAST(table_name AS CHAR) AS table_name,
                CAST(COALESCE(table_rows, 0) AS SIGNED) AS est_rows
         FROM information_schema.tables
         WHERE table_schema = DATABASE()
         ORDER BY table_name",
    )
    .fetch_all(source)
    .await?;
    let mut by_prefix: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut has_sys = false;
    for row in rows {
        let name = source::text(&row, "table_name");
        let est = source::int(&row, "est_rows").max(0) as u64;
        if name.starts_with("sys_") {
            has_sys = true;
        } else if let Some(rest) = name.strip_prefix("bx_")
            && let Some(module) = rest.split('_').next()
        {
            let entry = by_prefix.entry(format!("bx_{module}")).or_default();
            entry.0 += 1;
            entry.1 += est;
        }
    }
    let mut out = Vec::new();
    if has_sys {
        let spec = classify_module("system", "module");
        out.push(ModuleAssessment {
            name: "system".into(),
            title: "System".into(),
            kind: "module".into(),
            enabled: true,
            status: spec.status,
            una_rs_module: spec.una_rs,
            tables: 0,
            estimated_rows: 0,
            summary: spec.summary.to_owned(),
        });
    }
    for (name, (tables, estimated_rows)) in by_prefix {
        let spec = classify_module(&name, "module");
        out.push(ModuleAssessment {
            title: name.clone(),
            name,
            kind: "module".into(),
            enabled: true,
            status: spec.status,
            una_rs_module: spec.una_rs,
            tables,
            estimated_rows,
            summary: spec.summary.to_owned(),
        });
    }
    Ok(out)
}

async fn count_query(source: &MySqlPool, sql: &'static str) -> anyhow::Result<Option<u64>> {
    match sqlx::query(sql).fetch_one(source).await {
        Ok(row) => Ok(Some(source::int(&row, "n").max(0) as u64)),
        Err(e) if source::missing(&e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

async fn count_entities(source: &MySqlPool) -> anyhow::Result<BTreeMap<&'static str, u64>> {
    const QUERIES: &[(&str, &str)] = &[
        ("accounts", "SELECT COUNT(*) AS n FROM sys_accounts"),
        ("persons", "SELECT COUNT(*) AS n FROM bx_persons_data"),
        (
            "organizations",
            "SELECT COUNT(*) AS n FROM bx_organizations_data",
        ),
        ("groups", "SELECT COUNT(*) AS n FROM bx_groups_data"),
        ("posts", "SELECT COUNT(*) AS n FROM bx_posts_posts"),
        (
            "discussions",
            "SELECT COUNT(*) AS n FROM bx_forum_discussions",
        ),
        (
            "timeline_events",
            "SELECT COUNT(*) AS n FROM bx_timeline_events",
        ),
        ("events", "SELECT COUNT(*) AS n FROM bx_events_data"),
        ("photos", "SELECT COUNT(*) AS n FROM bx_photos_entries"),
        ("videos", "SELECT COUNT(*) AS n FROM bx_videos_entries"),
        ("files", "SELECT COUNT(*) AS n FROM bx_files_main"),
        ("albums", "SELECT COUNT(*) AS n FROM bx_albums_albums"),
        (
            "album_items",
            "SELECT COUNT(*) AS n FROM bx_albums_files2albums",
        ),
        (
            "messenger_talks",
            "SELECT COUNT(*) AS n FROM bx_messenger_lots",
        ),
        (
            "messenger_messages",
            "SELECT COUNT(*) AS n FROM bx_messenger_jots",
        ),
        (
            "convos",
            "SELECT COUNT(*) AS n FROM bx_convos_conversations",
        ),
        ("convo_messages", "SELECT COUNT(*) AS n FROM bx_convos_cmts"),
        (
            "follows",
            "SELECT COUNT(*) AS n FROM sys_profiles_conn_subscriptions",
        ),
        (
            "friendships",
            "SELECT COUNT(*) AS n FROM sys_profiles_conn_friends",
        ),
        (
            "custom_pages",
            "SELECT COUNT(*) AS n FROM sys_objects_page WHERE deletable = 1",
        ),
    ];
    let mut counts = BTreeMap::new();
    for &(name, sql) in QUERIES {
        if let Some(n) = count_query(source, sql).await? {
            counts.insert(name, n);
        }
    }
    const COMMENT_QUERIES: &[&str] = &[
        "SELECT COUNT(*) AS n FROM bx_posts_cmts",
        "SELECT COUNT(*) AS n FROM bx_forum_cmts",
        "SELECT COUNT(*) AS n FROM bx_photos_cmts",
        "SELECT COUNT(*) AS n FROM bx_videos_cmts",
        "SELECT COUNT(*) AS n FROM bx_files_cmts",
        "SELECT COUNT(*) AS n FROM bx_albums_cmts",
        "SELECT COUNT(*) AS n FROM bx_timeline_comments",
        "SELECT COUNT(*) AS n FROM bx_events_cmts",
    ];
    if let Some(n) = sum_queries(source, COMMENT_QUERIES).await? {
        counts.insert("comments", n);
    }
    const REACTION_QUERIES: &[&str] = &[
        "SELECT COUNT(*) AS n FROM bx_posts_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_forum_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_photos_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_videos_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_files_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_albums_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_timeline_reactions_track",
        "SELECT COUNT(*) AS n FROM bx_events_reactions_track",
    ];
    if let Some(n) = sum_queries(source, REACTION_QUERIES).await? {
        counts.insert("reactions", n);
    }
    Ok(counts)
}

async fn sum_queries(source: &MySqlPool, queries: &[&'static str]) -> anyhow::Result<Option<u64>> {
    let mut total = 0u64;
    let mut found = false;
    for &sql in queries {
        if let Some(n) = count_query(source, sql).await? {
            total += n;
            found = true;
        }
    }
    Ok(found.then_some(total))
}

async fn count_not_imported(source: &MySqlPool) -> anyhow::Result<BTreeMap<String, u64>> {
    let mut out = BTreeMap::new();
    let known_modules: BTreeSet<&str> = [
        "system",
        "bx_persons",
        "bx_organizations",
        "bx_groups",
        "bx_posts",
        "bx_forum",
        "bx_timeline",
        "bx_events",
        "bx_photos",
        "bx_videos",
        "bx_files",
        "bx_albums",
        "bx_messenger",
        "bx_convos",
        "bx_notifications",
        "bx_invites",
        "bx_contact",
    ]
    .into_iter()
    .collect();

    if let Ok(rows) =
        sqlx::query("SELECT type, COUNT(*) AS n FROM bx_timeline_events GROUP BY type")
            .fetch_all(source)
            .await
    {
        for row in rows {
            let kind = source::text(&row, "type");
            let n = source::int(&row, "n").max(0) as u64;
            let module = kind.split('_').take(2).collect::<Vec<_>>().join("_");
            if n > 0
                && !kind.is_empty()
                && kind != "timeline_common_post"
                && kind != "timeline_common_repost"
                && !known_modules.contains(kind.as_str())
                && !known_modules.contains(module.as_str())
            {
                out.insert(format!("timeline_events:{kind}"), n);
            }
        }
    }

    if let Ok(rows) = sqlx::query(
        "SELECT module, COUNT(*) AS n FROM sys_objects_page WHERE deletable = 1 GROUP BY module",
    )
    .fetch_all(source)
    .await
    {
        for row in rows {
            let module = source::text(&row, "module");
            let n = source::int(&row, "n").max(0) as u64;
            if n > 0
                && !module.is_empty()
                && module != "custom"
                && !known_modules.contains(module.as_str())
            {
                out.insert(format!("module_pages:{module}"), n);
            }
        }
    }

    if let Some(n) = count_query(
        source,
        "SELECT COUNT(*) AS n FROM sys_privacy_groups_custom",
    )
    .await?
        && n > 0
    {
        out.insert("custom_privacy_groups".into(), n);
    }
    if let Some(n) = count_query(
        source,
        "SELECT COUNT(*) AS n FROM bx_notifications_etemplates",
    )
    .await?
        && n > 0
    {
        out.insert("notification_email_templates".into(), n);
    }
    if let Some(n) = count_query(
        source,
        "SELECT COUNT(*) AS n FROM sys_localization_keys k
         JOIN sys_localization_categories c ON c.ID = k.IDCategory
         WHERE c.Name = 'Custom'",
    )
    .await?
        && n > 0
    {
        out.insert("custom_language_strings".into(), n);
    }
    Ok(out)
}

fn collect_manual_steps(
    site: &SiteSummary,
    modules: &[ModuleAssessment],
    counts: &BTreeMap<&'static str, u64>,
    not_imported: &BTreeMap<String, u64>,
    options: &CheckOptions,
) -> Vec<String> {
    let mut steps = Vec::new();
    for m in modules
        .iter()
        .filter(|m| m.enabled && m.status == ModuleStatus::NotPorted)
    {
        if m.estimated_rows > 0 {
            steps.push(format!(
                "Unported module `{}` ({}) holds ~{} row(s) across {} table(s): plan a replacement or custom module before cutover.",
                m.name, m.title, m.estimated_rows, m.tables
            ));
        } else {
            steps.push(format!(
                "Unported module `{}` ({}) is enabled (no estimated rows detected); verify whether it is still used.",
                m.name, m.title
            ));
        }
    }
    if !site.remote_storages.is_empty() {
        let names: Vec<&str> = site.remote_storages.keys().map(String::as_str).collect();
        steps.push(format!(
            "Remote storage engine(s) in use ({}): `una import --files` reads local UNA storage only; migrate remote buckets separately.",
            names.join(", ")
        ));
    }
    if !site.missing_storage_dirs.is_empty() {
        steps.push(format!(
            "Missing local storage directory/directories under --files: {}.",
            site.missing_storage_dirs.join(", ")
        ));
    }
    let media_rows: u64 = ["photos", "videos", "files", "albums"]
        .iter()
        .filter_map(|k| counts.get(k))
        .sum();
    if options.files.is_none() && media_rows > 0 {
        steps.push(format!(
            "Pass `--files <una/storage>` when running `una import` to bring media files ({media_rows} media item(s) plus avatars/covers/attachments)."
        ));
    }
    if let Some(lang) = &site.default_language
        && lang != "en"
    {
        steps.push(format!(
            "UNA's default language is `{lang}`; after importing, enable it and set `site.default_locale` in Studio."
        ));
    }
    if site.confirmation_type.as_deref() == Some("phone") {
        steps.push(
            "UNA uses phone confirmation (`sys_account_confirmation_type = phone`); configure email verification or an external sign-in provider in una-rs."
                .into(),
        );
    }
    if let Some(&n) = not_imported.get("notification_email_templates") {
        steps.push(format!(
            "Re-apply {n} custom notification email template(s) in una-rs Studio."
        ));
    }
    if let Some(&n) = not_imported.get("custom_language_strings") {
        steps.push(format!(
            "Review {n} custom language key(s) from UNA's Custom category in una-rs Studio -> Languages."
        ));
    }
    steps.push(
        "User sessions are not imported; members will sign in once with their existing UNA passwords."
            .into(),
    );
    steps
}
