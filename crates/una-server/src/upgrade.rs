//! `una upgrade --check`: pre-upgrade inspection of pending migrations, locked
//! tables and their live row counts, applicable sections of `docs/upgrade.md`,
//! and removed, renamed or unrecognized configuration keys. Exits non-zero
//! whenever any step requires manual action.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use anyhow::bail;
use serde::Serialize;
use serde_json::Value;
use una_db::sqlx::migrate::Migrator;
use una_db::{Db, MigrationState, MigrationStatus};
use una_kernel::{Config, Registry};

pub(crate) const UPGRADE_DOC: &str = include_str!("../../../docs/upgrade.md");
/// Last migration shipped in `v0.5.0`.
const V0_5_LAST: i64 = 20261115000224;
/// Last migration shipped in `v0.6.0`.
const V0_6_LAST: i64 = 20261115000226;

/// Strongest Postgres lock mode taken on a table across pending migrations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LockMode {
    RowExclusive,
    ShareUpdateExclusive,
    Share,
    ShareRowExclusive,
    AccessExclusive,
}

impl fmt::Display for LockMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::RowExclusive => "ROW EXCLUSIVE",
            Self::ShareUpdateExclusive => "SHARE UPDATE EXCLUSIVE",
            Self::Share => "SHARE",
            Self::ShareRowExclusive => "SHARE ROW EXCLUSIVE",
            Self::AccessExclusive => "ACCESS EXCLUSIVE",
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingMigration {
    pub version: i64,
    pub description: String,
    pub runs_in: &'static str,
    pub tables: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LockedTable {
    pub table: String,
    pub lock: LockMode,
    pub estimated_rows: i64,
    pub total_bytes: i64,
    pub migrations: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpgradeSection {
    pub heading: String,
    pub from_release: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigIssue {
    pub key: String,
    pub kind: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpgradeReport {
    pub current_release: String,
    pub target_version: &'static str,
    pub applied_count: usize,
    pub pending: Vec<PendingMigration>,
    pub locked_tables: Vec<LockedTable>,
    pub upgrade_notes: Vec<UpgradeSection>,
    pub config_issues: Vec<ConfigIssue>,
    pub refusals: Vec<String>,
    pub invalid_indexes: Vec<String>,
    pub manual_steps: Vec<String>,
    pub has_manual_steps: bool,
}

impl fmt::Display for UpgradeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Upgrade check: {} -> {} ({} applied, {} pending)",
            self.current_release,
            self.target_version,
            self.applied_count,
            self.pending.len()
        )?;
        write_list_section(f, "Refusals", &self.refusals)?;
        write_list_section(f, "Invalid indexes", &self.invalid_indexes)?;
        write_pending(f, &self.pending)?;
        write_locked_tables(f, &self.locked_tables)?;
        write_notes(f, &self.upgrade_notes)?;
        write_config_issues(f, &self.config_issues)?;
        write_list_section(f, "Manual steps", &self.manual_steps)?;
        if !self.has_manual_steps {
            writeln!(f, "\nNo manual steps detected.")?;
        }
        Ok(())
    }
}

fn write_list_section(f: &mut fmt::Formatter<'_>, title: &str, items: &[String]) -> fmt::Result {
    if items.is_empty() {
        return Ok(());
    }
    writeln!(f, "\n{title} ({}):", items.len())?;
    for item in items {
        writeln!(f, "  - {item}")?;
    }
    Ok(())
}

fn write_pending(f: &mut fmt::Formatter<'_>, pending: &[PendingMigration]) -> fmt::Result {
    if pending.is_empty() {
        writeln!(f, "\nPending migrations: none")?;
        return Ok(());
    }
    writeln!(f, "\nPending migrations ({}):", pending.len())?;
    for m in pending {
        let tables = if m.tables.is_empty() {
            String::new()
        } else {
            format!("  [{}]", m.tables.join(", "))
        };
        writeln!(
            f,
            "  {:<14}  {:<14}  {}{}",
            m.version, m.runs_in, m.description, tables
        )?;
    }
    Ok(())
}

fn write_locked_tables(f: &mut fmt::Formatter<'_>, tables: &[LockedTable]) -> fmt::Result {
    if tables.is_empty() {
        return Ok(());
    }
    writeln!(f, "\nExisting tables locked ({}):", tables.len())?;
    writeln!(
        f,
        "  {:<28}  {:<22}  {:>10}  {:>9}",
        "table", "strongest lock", "est. rows", "size"
    )?;
    for t in tables {
        writeln!(
            f,
            "  {:<28}  {:<22}  {:>10}  {:>9}",
            t.table,
            t.lock.to_string(),
            t.estimated_rows,
            format_bytes(t.total_bytes)
        )?;
    }
    Ok(())
}

fn write_notes(f: &mut fmt::Formatter<'_>, notes: &[UpgradeSection]) -> fmt::Result {
    if notes.is_empty() {
        return Ok(());
    }
    writeln!(
        f,
        "\nApplicable docs/upgrade.md sections ({}):",
        notes.len()
    )?;
    for n in notes {
        writeln!(f, "  - {}: {}", n.heading, n.summary)?;
    }
    Ok(())
}

fn write_config_issues(f: &mut fmt::Formatter<'_>, issues: &[ConfigIssue]) -> fmt::Result {
    if issues.is_empty() {
        return Ok(());
    }
    writeln!(f, "\nConfiguration issues ({}):", issues.len())?;
    for i in issues {
        writeln!(f, "  - [{}] {}: {}", i.kind, i.key, i.message)?;
    }
    Ok(())
}

fn format_bytes(bytes: i64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes.max(0) as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Runs the pre-upgrade check and prints the report; returns an error (causing
/// a non-zero exit) when manual steps, refusals or config issues are found.
pub(crate) async fn run(
    config_path: Option<&Path>,
    db: &Db,
    migrator: &Migrator,
    registry: &Registry,
    json: bool,
) -> anyhow::Result<()> {
    let report = inspect(config_path, db, migrator, registry).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{report}");
    }
    if report.has_manual_steps {
        bail!("upgrade check found manual step(s) or blocker(s); review the report above");
    }
    Ok(())
}

pub(crate) async fn inspect(
    config_path: Option<&Path>,
    db: &Db,
    migrator: &Migrator,
    registry: &Registry,
) -> anyhow::Result<UpgradeReport> {
    let status = db.migration_status(migrator).await?;
    let refusals = crate::refusals(&status);
    let invalid_indexes: Vec<String> = status
        .invalid_indexes
        .iter()
        .map(|i| format!("{}.{} on {}", i.schema, i.index, i.table))
        .collect();
    let applied_count = status.count(MigrationState::Applied);
    let max_applied = max_applied_platform_version(&status);
    let current_release = classify_release(max_applied, applied_count);

    let (pending, pending_versions, table_locks) = collect_pending_locks(&status, migrator);
    let locked_tables = load_locked_table_stats(db, table_locks).await?;

    let from_05 = applied_count > 0 && max_applied.is_some_and(|v| v <= V0_5_LAST);
    let upgrade_notes =
        applicable_sections(UPGRADE_DOC, max_applied, applied_count, &pending_versions);
    let config_issues = check_config(config_path, registry, from_05, &pending_versions)?;

    let pending_vec: Vec<i64> = pending_versions.iter().copied().collect();
    let mut manual_steps = db.upgrade_preflight_steps(&pending_vec).await?;
    if from_05 {
        manual_steps.push(
            "Upgrading from 0.5 requires coordinated `node_id` rollover and moving local media mounts from `/home/nonroot/data` to `/var/lib/una/data` (docs/upgrade.md, \"From 0.5\")."
                .into(),
        );
    }

    let has_manual_steps = !refusals.is_empty()
        || !invalid_indexes.is_empty()
        || !config_issues.is_empty()
        || !manual_steps.is_empty();

    Ok(UpgradeReport {
        current_release,
        target_version: env!("CARGO_PKG_VERSION"),
        applied_count,
        pending,
        locked_tables,
        upgrade_notes,
        config_issues,
        refusals,
        invalid_indexes,
        manual_steps,
        has_manual_steps,
    })
}

type LockMap = BTreeMap<String, (LockMode, Vec<i64>)>;

fn collect_pending_locks(
    status: &MigrationStatus,
    migrator: &Migrator,
) -> (Vec<PendingMigration>, BTreeSet<i64>, LockMap) {
    let sql_by_version: BTreeMap<i64, (&str, bool)> = migrator
        .iter()
        .map(|m| (m.version, (m.sql.as_ref(), m.no_tx)))
        .collect();
    let mut pending = Vec::new();
    let mut pending_versions = BTreeSet::new();
    let mut table_locks: LockMap = BTreeMap::new();
    let mut created_in_upgrade: BTreeSet<String> = BTreeSet::new();

    for m in status.in_state(MigrationState::Pending) {
        pending_versions.insert(m.version);
        let (sql, no_tx) = sql_by_version
            .get(&m.version)
            .copied()
            .unwrap_or(("", m.no_tx.unwrap_or(false)));
        let analysis = analyze_sql(sql, no_tx);
        let mut locked_here = Vec::new();
        for (table, lock) in analysis.locks {
            if created_in_upgrade.contains(&table) {
                continue;
            }
            locked_here.push(table.clone());
            let entry = table_locks.entry(table).or_insert((lock, Vec::new()));
            if lock > entry.0 {
                entry.0 = lock;
            }
            if !entry.1.contains(&m.version) {
                entry.1.push(m.version);
            }
        }
        created_in_upgrade.extend(analysis.created);
        locked_here.sort();
        locked_here.dedup();
        pending.push(PendingMigration {
            version: m.version,
            description: m.description.clone(),
            runs_in: crate::transaction_mode(m.no_tx),
            tables: locked_here,
        });
    }
    (pending, pending_versions, table_locks)
}

async fn load_locked_table_stats(
    db: &Db,
    table_locks: LockMap,
) -> anyhow::Result<Vec<LockedTable>> {
    let table_names: Vec<String> = table_locks.keys().cloned().collect();
    let stats_by_name: BTreeMap<String, (i64, i64)> = db
        .table_stats(&table_names)
        .await?
        .into_iter()
        .map(|s| (s.table, (s.estimated_rows, s.total_bytes)))
        .collect();
    Ok(table_locks
        .into_iter()
        .filter_map(|(table, (lock, migrations))| {
            let &(estimated_rows, total_bytes) = stats_by_name.get(&table)?;
            Some(LockedTable {
                table,
                lock,
                estimated_rows,
                total_bytes,
                migrations,
            })
        })
        .collect())
}

fn max_applied_platform_version(status: &MigrationStatus) -> Option<i64> {
    status
        .in_state(MigrationState::Applied)
        .map(|m| m.version)
        // Platform migrations live in hour `00` (digits 9..10 == 00).
        .filter(|v| (v / 10_000) % 100 == 0)
        .max()
}

fn classify_release(max_applied: Option<i64>, applied_count: usize) -> String {
    if applied_count == 0 {
        return "fresh".into();
    }
    match max_applied {
        Some(v) if v <= V0_5_LAST => "0.5".into(),
        Some(v) if v <= V0_6_LAST => "0.6".into(),
        Some(v) => format!("0.6+ (migration {v})"),
        None => "unknown".into(),
    }
}

#[derive(Default)]
struct SqlAnalysis {
    created: BTreeSet<String>,
    locks: Vec<(String, LockMode)>,
}

/// Strips SQL comments, single-quoted strings and dollar-quoted function
/// bodies so lock analysis inspects only top-level DDL/DML statements.
fn strip_sql_noise(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'-' && bytes.get(i + 1) == Some(&b'-') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
        } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push(' ');
        } else if bytes[i] == b'\'' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    i += 1;
                    if bytes.get(i) == Some(&b'\'') {
                        i += 1;
                    } else {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else if bytes[i] == b'$'
            && let Some((tag_len, close_end)) = skip_dollar_quote(bytes, i)
        {
            let _ = tag_len;
            i = close_end;
            out.push(' ');
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn skip_dollar_quote(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut j = start + 1;
    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    if bytes.get(j) != Some(&b'$') {
        return None;
    }
    let tag = &bytes[start..=j];
    let mut k = j + 1;
    while k + tag.len() <= bytes.len() {
        if &bytes[k..k + tag.len()] == tag {
            return Some((tag.len(), k + tag.len()));
        }
        k += 1;
    }
    Some((tag.len(), bytes.len()))
}

fn analyze_sql(sql: &str, no_tx: bool) -> SqlAnalysis {
    let clean = strip_sql_noise(sql);
    let mut out = SqlAnalysis::default();
    for stmt in clean.split(';') {
        let tokens: Vec<String> = tokenize(stmt);
        if tokens.is_empty() {
            continue;
        }
        classify_statement(&tokens, no_tx, &mut out);
    }
    out
}

fn tokenize(stmt: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in stmt.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '"' {
            cur.push(ch);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn ident(raw: &str) -> String {
    let part = raw.rsplit('.').next().unwrap_or(raw);
    part.trim_matches('"').to_ascii_lowercase()
}

fn eq(tok: Option<&String>, word: &str) -> bool {
    tok.is_some_and(|t| t.eq_ignore_ascii_case(word))
}

fn skip_if_exists(tokens: &[String], mut idx: usize) -> usize {
    if eq(tokens.get(idx), "IF") && eq(tokens.get(idx + 1), "EXISTS") {
        idx += 2;
    } else if eq(tokens.get(idx), "IF")
        && eq(tokens.get(idx + 1), "NOT")
        && eq(tokens.get(idx + 2), "EXISTS")
    {
        idx += 3;
    }
    if eq(tokens.get(idx), "ONLY") {
        idx += 1;
    }
    idx
}

fn classify_statement(tokens: &[String], no_tx: bool, out: &mut SqlAnalysis) {
    let head = tokens[0].to_ascii_uppercase();
    match head.as_str() {
        "ALTER" if eq(tokens.get(1), "TABLE") => {
            let idx = skip_if_exists(tokens, 2);
            if let Some(raw) = tokens.get(idx) {
                let table = ident(raw);
                let is_validate = tokens
                    .windows(2)
                    .any(|w| eq(Some(&w[0]), "VALIDATE") && eq(Some(&w[1]), "CONSTRAINT"));
                let mode = if is_validate {
                    LockMode::ShareUpdateExclusive
                } else {
                    LockMode::AccessExclusive
                };
                out.locks.push((table, mode));
            }
            record_references(tokens, out);
        }
        "CREATE" => classify_create(tokens, no_tx, out),
        "DROP" => classify_drop(tokens, out),
        "TRUNCATE" => {
            let idx = if eq(tokens.get(1), "TABLE") { 2 } else { 1 };
            let idx = skip_if_exists(tokens, idx);
            if let Some(raw) = tokens.get(idx) {
                out.locks.push((ident(raw), LockMode::AccessExclusive));
            }
        }
        "UPDATE" => {
            let idx = skip_if_exists(tokens, 1);
            if let Some(raw) = tokens.get(idx) {
                out.locks.push((ident(raw), LockMode::RowExclusive));
            }
        }
        "DELETE" if eq(tokens.get(1), "FROM") => {
            let idx = skip_if_exists(tokens, 2);
            if let Some(raw) = tokens.get(idx) {
                out.locks.push((ident(raw), LockMode::RowExclusive));
            }
        }
        "INSERT" if eq(tokens.get(1), "INTO") => {
            if let Some(raw) = tokens.get(2) {
                out.locks.push((ident(raw), LockMode::RowExclusive));
            }
        }
        _ => {}
    }
}

fn classify_create(tokens: &[String], no_tx: bool, out: &mut SqlAnalysis) {
    if eq(tokens.get(1), "TABLE") || (eq(tokens.get(1), "UNLOGGED") && eq(tokens.get(2), "TABLE")) {
        let start = if eq(tokens.get(1), "UNLOGGED") { 3 } else { 2 };
        let idx = skip_if_exists(tokens, start);
        if let Some(raw) = tokens.get(idx) {
            out.created.insert(ident(raw));
        }
        record_references(tokens, out);
        return;
    }
    let is_index =
        eq(tokens.get(1), "INDEX") || (eq(tokens.get(1), "UNIQUE") && eq(tokens.get(2), "INDEX"));
    if is_index {
        let concurrent = no_tx
            || tokens
                .iter()
                .any(|t| t.eq_ignore_ascii_case("CONCURRENTLY"));
        if let Some(on_pos) = tokens.iter().position(|t| t.eq_ignore_ascii_case("ON")) {
            let idx = skip_if_exists(tokens, on_pos + 1);
            if let Some(raw) = tokens.get(idx) {
                let mode = if concurrent {
                    LockMode::ShareUpdateExclusive
                } else {
                    LockMode::Share
                };
                out.locks.push((ident(raw), mode));
            }
        }
        return;
    }
    let is_trigger = tokens
        .iter()
        .take(5)
        .any(|t| t.eq_ignore_ascii_case("TRIGGER"));
    if is_trigger
        && let Some(on_pos) = tokens.iter().position(|t| t.eq_ignore_ascii_case("ON"))
        && let Some(raw) = tokens.get(on_pos + 1)
    {
        out.locks.push((ident(raw), LockMode::ShareRowExclusive));
    }
}

fn classify_drop(tokens: &[String], out: &mut SqlAnalysis) {
    if eq(tokens.get(1), "TABLE") {
        let idx = skip_if_exists(tokens, 2);
        if let Some(raw) = tokens.get(idx) {
            out.locks.push((ident(raw), LockMode::AccessExclusive));
        }
    } else if eq(tokens.get(1), "TRIGGER")
        && let Some(on_pos) = tokens.iter().position(|t| t.eq_ignore_ascii_case("ON"))
        && let Some(raw) = tokens.get(on_pos + 1)
    {
        out.locks.push((ident(raw), LockMode::ShareRowExclusive));
    }
}

fn record_references(tokens: &[String], out: &mut SqlAnalysis) {
    for (i, tok) in tokens.iter().enumerate() {
        if tok.eq_ignore_ascii_case("REFERENCES")
            && let Some(raw) = tokens.get(i + 1)
        {
            let target = ident(raw);
            if !out.created.contains(&target) {
                out.locks.push((target, LockMode::ShareRowExclusive));
            }
        }
    }
}

struct ParsedSection {
    heading: String,
    from_release: String,
    summary: String,
    versions: Vec<i64>,
}

fn parse_upgrade_sections(doc: &str) -> Vec<ParsedSection> {
    let mut sections = Vec::new();
    let mut current: Option<(String, String, Vec<String>)> = None;
    for line in doc.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some((h, rel, body)) = current.take() {
                sections.push(finish_section(h, rel, &body));
            }
            if let Some(rest) = heading.strip_prefix("From ")
                && let Some((rel, _)) = rest.split_once(':')
            {
                current = Some((heading.trim().to_owned(), rel.trim().to_owned(), Vec::new()));
            }
        } else if let Some((_, _, body)) = &mut current {
            body.push(line.to_owned());
        }
    }
    if let Some((h, rel, body)) = current {
        sections.push(finish_section(h, rel, &body));
    }
    sections
}

fn finish_section(heading: String, from_release: String, body: &[String]) -> ParsedSection {
    let mut summary = String::new();
    for line in body {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !summary.is_empty() {
                break;
            }
            continue;
        }
        if !summary.is_empty() {
            summary.push(' ');
        }
        summary.push_str(trimmed);
        if summary.len() >= 180 {
            break;
        }
    }
    if summary.chars().count() > 160 {
        let mut cut: String = summary.chars().take(159).collect();
        cut.push('…');
        summary = cut;
    }
    let versions = extract_migration_versions(&body.join("\n"));
    ParsedSection {
        heading,
        from_release,
        summary,
        versions,
    }
}

fn extract_migration_versions(text: &str) -> Vec<i64> {
    let mut out = Vec::new();
    let tokens: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let parse_ver = |s: &str| -> Option<i64> {
        (s.len() == 14 && s.starts_with("202"))
            .then(|| s.parse::<i64>().ok())
            .flatten()
    };
    let mut i = 0;
    while i < tokens.len() {
        if let Some(v) = parse_ver(tokens[i]) {
            if tokens
                .get(i + 1)
                .is_some_and(|w| w.eq_ignore_ascii_case("to"))
                && let Some(end) = tokens.get(i + 2).and_then(|s| parse_ver(s))
                && end > v
                && end - v <= 30
            {
                for n in v..=end {
                    if !out.contains(&n) {
                        out.push(n);
                    }
                }
                i += 3;
                continue;
            }
            if !out.contains(&v) {
                out.push(v);
            }
        }
        i += 1;
    }
    out
}

fn applicable_sections(
    doc: &str,
    max_applied: Option<i64>,
    applied_count: usize,
    pending: &BTreeSet<i64>,
) -> Vec<UpgradeSection> {
    if applied_count == 0 || pending.is_empty() {
        return Vec::new();
    }
    let from_05 = max_applied.is_some_and(|v| v <= V0_5_LAST);
    let from_06 = max_applied.is_some_and(|v| v <= V0_6_LAST);
    parse_upgrade_sections(doc)
        .into_iter()
        .filter(|s| match s.from_release.as_str() {
            "0.5" => from_05,
            "0.6" => {
                if from_06 {
                    true
                } else {
                    !s.versions.is_empty() && s.versions.iter().any(|v| pending.contains(v))
                }
            }
            _ => s.versions.iter().any(|v| pending.contains(v)),
        })
        .map(|s| UpgradeSection {
            heading: s.heading,
            from_release: s.from_release,
            summary: s.summary,
        })
        .collect()
}

fn check_config(
    config_path: Option<&Path>,
    registry: &Registry,
    from_05: bool,
    pending: &BTreeSet<i64>,
) -> anyhow::Result<Vec<ConfigIssue>> {
    let mut issues = Vec::new();
    if from_05 && std::env::var_os("UNA_NODE_ID").is_some() {
        issues.push(ConfigIssue {
            key: "UNA_NODE_ID".into(),
            kind: "deprecated",
            message: "keep UNA_NODE_ID while 0.5 processes run, then unset it once all nodes are on 0.6+ (docs/upgrade.md)".into(),
        });
    }
    let Some((_, raw)) = Config::load_raw(config_path)? else {
        return Ok(issues);
    };
    let Some(map) = raw.as_object() else {
        return Ok(issues);
    };
    inspect_config_object(map, registry, from_05, pending, &mut issues);
    Ok(issues)
}

fn inspect_config_object(
    map: &serde_json::Map<String, Value>,
    registry: &Registry,
    from_05: bool,
    pending: &BTreeSet<i64>,
    issues: &mut Vec<ConfigIssue>,
) {
    let core_defaults = serde_json::to_value(Config::default()).unwrap_or(Value::Null);
    let core_map = core_defaults.as_object();
    let sections: BTreeMap<&str, &una_kernel::SectionSpec> = registry
        .config_sections()
        .iter()
        .map(|s| (s.name, s))
        .collect();

    if from_05 && map.contains_key("node_id") {
        issues.push(ConfigIssue {
            key: "node_id".into(),
            kind: "deprecated",
            message: "keep per-process `node_id` during the 0.5 -> 0.6 rollout, then delete it so processes claim free node ids automatically".into(),
        });
    }

    for (key, value) in map {
        if key == "admin" {
            issues.push(ConfigIssue {
                key: key.clone(),
                kind: "renamed",
                message: "the `admin` settings group was renamed to `studio` (docs/upgrade.md, \"From 0.6: Studio roles and owners\")".into(),
            });
            continue;
        }
        if let Some(core_val) = core_map.and_then(|c| c.get(key)) {
            check_nested_keys(key, value, core_val, &[], issues);
            continue;
        }
        if let Some(spec) = sections.get(key.as_str()) {
            let entry_keys: Vec<&str> = spec.entries.iter().map(|e| e.key).collect();
            check_nested_keys(key, value, &spec.defaults, &entry_keys, issues);
            if key == "web" {
                check_web_routes(value, pending, issues);
            }
            continue;
        }
        issues.push(ConfigIssue {
            key: key.clone(),
            kind: "removed_or_unknown",
            message: "not recognized by this binary or any registered module".into(),
        });
    }
}

fn check_nested_keys(
    section: &str,
    actual: &Value,
    defaults: &Value,
    entry_keys: &[&str],
    issues: &mut Vec<ConfigIssue>,
) {
    let (Some(actual_obj), Some(def_obj)) = (actual.as_object(), defaults.as_object()) else {
        return;
    };
    if def_obj.is_empty() {
        // Free-form map such as `[database.session]` or `[sign_in.providers]`.
        return;
    }
    for (k, v) in actual_obj {
        if entry_keys.contains(&k.as_str()) {
            continue;
        }
        let Some(def_v) = def_obj.get(k) else {
            issues.push(ConfigIssue {
                key: format!("{section}.{k}"),
                kind: "removed_or_unknown",
                message: format!("unknown or removed key in [{section}]"),
            });
            continue;
        };
        if def_v.is_object() && v.is_object() {
            check_nested_keys(&format!("{section}.{k}"), v, def_v, &[], issues);
        }
    }
}

fn check_web_routes(web: &Value, pending: &BTreeSet<i64>, issues: &mut Vec<ConfigIssue>) {
    let Some(routes) = web.get("member_routes").and_then(Value::as_array) else {
        return;
    };
    let has_old_profile = routes
        .iter()
        .filter_map(Value::as_str)
        .any(|r| r == "/profiles/{id}" || r.starts_with("/profiles/"));
    if has_old_profile && (pending.is_empty() || pending.contains(&20261123000417)) {
        issues.push(ConfigIssue {
            key: "web.member_routes".into(),
            kind: "renamed",
            message: "replace `/profiles/{id}` with `/people/{id}` and `/organizations/{id}` routes (docs/upgrade.md, \"From 0.6: a profile's address names its type\")".into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_lock_analyzer_distinguishes_modes_and_ignores_comments() {
        let sql = r#"
            -- ALTER TABLE fake_comment ADD COLUMN x int;
            /* DROP TABLE also_comment; */
            CREATE TABLE brand_new (
                id bigint PRIMARY KEY,
                account_id bigint NOT NULL REFERENCES accounts(id)
            );
            ALTER TABLE posts ADD COLUMN subtitle text;
            ALTER TABLE comments VALIDATE CONSTRAINT comments_body_check;
            CREATE TRIGGER t AFTER DELETE ON profiles FOR EACH STATEMENT EXECUTE FUNCTION f();
            CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN
                DELETE FROM should_be_ignored;
                RETURN NULL;
            END;
            $$;
        "#;
        let analysis = analyze_sql(sql, false);
        assert!(analysis.created.contains("brand_new"));
        assert!(
            analysis
                .locks
                .contains(&("accounts".into(), LockMode::ShareRowExclusive))
        );
        assert!(
            analysis
                .locks
                .contains(&("posts".into(), LockMode::AccessExclusive))
        );
        assert!(
            analysis
                .locks
                .contains(&("comments".into(), LockMode::ShareUpdateExclusive))
        );
        assert!(
            analysis
                .locks
                .contains(&("profiles".into(), LockMode::ShareRowExclusive))
        );
        assert!(
            !analysis.locks.iter().any(|(t, _)| t == "fake_comment"
                || t == "also_comment"
                || t == "should_be_ignored")
        );
    }

    #[test]
    fn concurrent_index_takes_share_update_exclusive() {
        let sql = "-- no-transaction\nCREATE INDEX CONCURRENTLY IF NOT EXISTS idx ON posts (id);";
        let analysis = analyze_sql(sql, true);
        assert_eq!(
            analysis.locks,
            vec![("posts".into(), LockMode::ShareUpdateExclusive)]
        );
    }

    #[test]
    fn upgrade_doc_sections_filter_by_version() {
        let pending_all: BTreeSet<i64> = [20261115000225, 20261121000271, 20261123000417].into();
        let from_05 = applicable_sections(UPGRADE_DOC, Some(V0_5_LAST), 78, &pending_all);
        assert!(from_05.iter().any(|s| s.from_release == "0.5"));
        assert!(from_05.iter().any(|s| s.from_release == "0.6"));

        let from_06 = applicable_sections(UPGRADE_DOC, Some(V0_6_LAST), 80, &pending_all);
        assert!(!from_06.iter().any(|s| s.from_release == "0.5"));
        assert!(from_06.iter().any(|s| s.heading.contains("Studio roles")));

        let mid_07: BTreeSet<i64> = [20261123000417].into();
        let partial = applicable_sections(UPGRADE_DOC, Some(20261123000416), 150, &mid_07);
        assert_eq!(partial.len(), 1);
        assert!(partial[0].heading.contains("profile's address"));

        let audit_mid: BTreeSet<i64> = [20261121000375].into();
        let audit_notes = applicable_sections(UPGRADE_DOC, Some(20261121000374), 140, &audit_mid);
        assert!(
            audit_notes
                .iter()
                .any(|s| s.heading.contains("append-only audit")),
            "{audit_notes:?}"
        );
    }

    #[test]
    fn config_check_flags_renamed_and_unknown_keys() {
        let registry = Registry::build(&crate::standard_modules()).unwrap();
        let raw = serde_json::json!({
            "node_id": 0,
            "admin": { "require_two_factor": true },
            "bogus_top": 1,
            "http": { "bind": "127.0.0.1:8080", "removed_key": true },
            "web": { "member_routes": ["/profiles/{id}"] }
        });
        let mut issues = Vec::new();
        inspect_config_object(
            raw.as_object().unwrap(),
            &registry,
            true,
            &BTreeSet::from([20261123000417]),
            &mut issues,
        );
        let keys: Vec<&str> = issues.iter().map(|i| i.key.as_str()).collect();
        assert!(keys.contains(&"node_id"), "{issues:?}");
        assert!(keys.contains(&"admin"), "{issues:?}");
        assert!(keys.contains(&"bogus_top"), "{issues:?}");
        assert!(keys.contains(&"http.removed_key"), "{issues:?}");
        assert!(keys.contains(&"web.member_routes"), "{issues:?}");
    }
}
