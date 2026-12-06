//! `una`: the UNA server binary, the standard modules with two commands
//! of its own. Everything else is `una_server`'s.

mod modules;
mod seed;

use clap::Subcommand;
use tracing::info;
use una_kernel::Kernel;
use una_server::{Commands, Context, Site};

/// The commands that need the feature modules' tables or the importer,
/// which a site's binary may leave out.
#[derive(Subcommand)]
enum Tools {
    /// Fill the database with synthetic people, follows, groups and posts,
    /// for load tests. Every password is `password`. A run that stopped
    /// continues where it left off when started again with the same
    /// options.
    Seed {
        #[arg(long, default_value_t = 10_000)]
        people: i64,
        /// Follows per person, skewed towards a few popular profiles.
        #[arg(long, default_value_t = 30)]
        follows: i64,
        /// Feed posts per person.
        #[arg(long, default_value_t = 5)]
        posts: i64,
        #[arg(long, default_value_t = 100)]
        groups: i64,
        /// Days of posts to copy into home feeds' inboxes. Defaults to the
        /// timeline's `inbox_days`; fewer make a smaller, faster seed.
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=365))]
        inbox_days: Option<u32>,
        /// Chunks written at once, each on a database connection of its
        /// own.
        #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=64))]
        jobs: u32,
        /// Stop after writing this many chunks; running again continues.
        #[arg(long)]
        stop_after: Option<usize>,
        /// Print how many rows each table would get, and write nothing.
        #[arg(long)]
        plan: bool,
    },
    /// Import a UNA site's database. Safe to run again: later runs bring
    /// over what was added or changed since.
    Import {
        /// The UNA database, `mysql://user:password@host:port/database`.
        #[arg(long, env = "UNA_IMPORT_SOURCE")]
        source: String,
        /// Read everything, and remove what the source no longer has.
        #[arg(long)]
        full: bool,
        /// UNA's `storage/` directory, for the files of photos, videos,
        /// files and albums, and the pictures, covers and attachments of
        /// profiles, posts, discussions and timeline posts. A run without
        /// it leaves them out; a later run with it brings them. A path
        /// that isn't that directory stops the run.
        #[arg(long, env = "UNA_IMPORT_FILES")]
        files: Option<std::path::PathBuf>,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
        /// Leave fan-out into home feeds to a running `una worker`.
        #[arg(long)]
        no_drain: bool,
        /// Read the UNA database without writing anything: report per-module
        /// coverage, unported installed modules, row counts and manual steps.
        /// Connects only to `--source` (no PostgreSQL database required).
        #[arg(long, conflicts_with_all = ["full", "no_drain"])]
        check: bool,
    },
}

impl Commands for Tools {
    async fn run(self, context: Context) -> anyhow::Result<()> {
        match self {
            Tools::Seed {
                people,
                follows,
                posts,
                groups,
                inbox_days,
                jobs,
                stop_after,
                plan,
            } => {
                let kernel = context.tool_kernel("una-seed").await?;
                let options = seed::SeedOptions {
                    people,
                    follows,
                    posts,
                    groups,
                    inbox_days,
                    jobs,
                    stop_after,
                    chunks: None,
                };
                let seeded = if plan {
                    print_seed_plan(kernel.state(), &options).await
                } else {
                    run_seed(kernel.state(), &options).await
                };
                kernel.release_node().await;
                seeded
            }
            Tools::Import {
                source,
                full,
                files,
                json,
                no_drain,
                check,
            } => {
                if check {
                    let report =
                        una_importer::check(&una_importer::CheckOptions { source, files }).await?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&report)?);
                    } else {
                        println!("{report}");
                    }
                    return Ok(());
                }
                let options = una_importer::Options {
                    source,
                    full,
                    files,
                };
                import(&context, options, json, no_drain).await
            }
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    una_server::main(Site::new(modules::all()).with_commands::<Tools>()).await
}

async fn import(
    context: &Context,
    options: una_importer::Options,
    json: bool,
    no_drain: bool,
) -> anyhow::Result<()> {
    let kernel = context.tool_kernel("una-import").await?;
    let imported = import_with(&kernel, &options, json, no_drain).await;
    kernel.release_node().await;
    imported
}

async fn import_with(
    kernel: &Kernel,
    options: &una_importer::Options,
    json: bool,
    no_drain: bool,
) -> anyhow::Result<()> {
    let report = una_importer::run(kernel.state(), options).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{report}");
    }
    if !no_drain {
        info!("filling home feeds");
        let ran = kernel.run_pending().await?;
        info!(jobs = ran, "home feeds filled");
    }
    Ok(())
}

async fn print_seed_plan(
    state: &una_kernel::AppState,
    options: &seed::SeedOptions,
) -> anyhow::Result<()> {
    let plan = seed::plan(state, options).await?;
    println!("{:<14} {:>14}", "table", "rows");
    for (table, rows) in &plan {
        println!("{table:<14} {rows:>14}");
    }
    println!(
        "{:<14} {:>14}",
        "total",
        plan.iter().map(|(_, rows)| rows).sum::<i64>()
    );
    Ok(())
}

async fn run_seed(state: &una_kernel::AppState, options: &seed::SeedOptions) -> anyhow::Result<()> {
    match seed::seed(state, options).await? {
        seed::Outcome::Stopped => {
            println!(
                "stopped after {} chunks; run the same command again to continue",
                options.stop_after.unwrap_or(0)
            );
        }
        seed::Outcome::Seeded | seed::Outcome::AlreadySeeded => {}
    }
    print!("{}", seed::report(state).await?);
    Ok(())
}

#[cfg(test)]
mod tests {
    /// `una migrate` and every server read one migrator: the platform's
    /// and each listed module's own, none of them sharing a version.
    #[test]
    fn this_binarys_migrations_compose() {
        let migrator = una_kernel::migrator(&super::modules::all()).unwrap();
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let versions =
            |m: &una_db::sqlx::migrate::Migrator| m.iter().map(|m| m.version).collect::<Vec<_>>();
        assert_eq!(versions(&migrator), versions(registry.migrator()));
        assert_eq!(
            versions(&migrator),
            versions(&una_db::MIGRATOR),
            "a module in this repository keeps its migrations in migrations/"
        );
    }

    /// The documents carry the release's version: `openapi.json` is
    /// generated with it, `docs/realtime.asyncapi.yaml` is written by hand.
    #[test]
    fn documents_carry_the_workspace_version() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = una_api::openapi(registry);
        assert_eq!(doc["info"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(doc["info"]["version"], una_api::VERSION);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let asyncapi = std::fs::read_to_string(root.join("docs/realtime.asyncapi.yaml")).unwrap();
        assert!(
            asyncapi.contains(&format!("\n  version: {}\n", env!("CARGO_PKG_VERSION"))),
            "docs/realtime.asyncapi.yaml: info.version is not the workspace version"
        );
    }

    /// The document is the same bytes every time it is made, so CI's check
    /// that `openapi.json` is current doesn't depend on hash map order.
    #[test]
    fn openapi_is_the_same_every_time() {
        let make = || {
            let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
            serde_json::to_string_pretty(&una_api::openapi(registry)).unwrap()
        };
        let first = make();
        for _ in 0..7 {
            assert!(make() == first, "the document came out in another order");
        }
    }

    /// Every `$ref` anywhere in the API document (schemas, parameters,
    /// responses, headers, wherever it appears) points at something the
    /// document defines; client generators refuse documents that don't.
    #[test]
    fn openapi_references_resolve() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = serde_json::to_value(una_api::openapi(registry)).unwrap();
        let mut refs = 0;
        count_refs(&doc, &mut refs);
        assert!(refs > 1000, "the walk found only {refs} references");
        let missing = dangling_refs(&doc);
        assert!(
            missing.is_empty(),
            "references that resolve to nothing: {missing:#?}"
        );
    }

    /// The check above finds a dangling reference wherever it is, as a
    /// parameter's or a response's, not only a schema's.
    #[test]
    fn dangling_references_are_found_anywhere() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = serde_json::to_value(una_api::openapi(registry)).unwrap();
        assert!(dangling_refs(&doc).is_empty());
        for (at, reference) in [
            ("/paths/~1me/get/parameters", "#/components/parameters/Nope"),
            (
                "/paths/~1me/get/responses/418",
                "#/components/responses/Nope",
            ),
            ("/components/headers/Nope", "#/components/schemas/Nope"),
            ("/paths/~1me/get/x-ref", "#/components/schemas"),
            (
                "/paths/~1me/get/x-ref",
                "https://example.com/elsewhere.json",
            ),
        ] {
            let mut broken = doc.clone();
            let reference = serde_json::json!({ "$ref": reference });
            match broken.pointer_mut(at) {
                Some(serde_json::Value::Array(list)) => list.push(reference),
                _ => {
                    let (parent, key) = at.rsplit_once('/').unwrap();
                    broken.pointer_mut(parent).unwrap()[key] = reference;
                }
            }
            assert_eq!(dangling_refs(&broken).len(), 1, "{at}: not found");
        }
    }

    fn count_refs(value: &serde_json::Value, count: &mut usize) {
        match value {
            serde_json::Value::Object(map) => {
                *count += usize::from(map.get("$ref").is_some_and(|r| r.is_string()));
                map.values().for_each(|v| count_refs(v, count));
            }
            serde_json::Value::Array(list) => list.iter().for_each(|v| count_refs(v, count)),
            _ => {}
        }
    }

    /// Each `$ref` that isn't a pointer into the document, or points at
    /// nothing there, with where it is. A reference must name one
    /// definition (`#/components/<kind>/<name>`), not a whole section.
    fn dangling_refs(doc: &serde_json::Value) -> Vec<String> {
        fn walk(
            doc: &serde_json::Value,
            value: &serde_json::Value,
            at: String,
            out: &mut Vec<String>,
        ) {
            match value {
                serde_json::Value::Object(map) => {
                    if let Some(reference) = map.get("$ref") {
                        let resolves = reference
                            .as_str()
                            .and_then(|r| r.strip_prefix('#'))
                            .filter(|pointer| pointer.matches('/').count() >= 3)
                            .is_some_and(|pointer| doc.pointer(pointer).is_some());
                        if !resolves {
                            out.push(format!("{at}: {reference}"));
                        }
                    }
                    for (key, v) in map {
                        let key = key.replace('~', "~0").replace('/', "~1");
                        walk(doc, v, format!("{at}/{key}"), out);
                    }
                }
                serde_json::Value::Array(list) => {
                    for (i, v) in list.iter().enumerate() {
                        walk(doc, v, format!("{at}/{i}"), out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        walk(doc, doc, String::new(), &mut out);
        out
    }

    /// Every block type in `x-una-blocks` names a GET route of the document,
    /// so clients can type block data from it.
    #[test]
    fn block_endpoints_are_documented() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = serde_json::to_value(una_api::openapi(registry)).unwrap();
        let blocks = doc["x-una-blocks"].as_object().unwrap();
        assert!(!blocks.is_empty());
        for (kind, block) in blocks {
            let endpoint = block["endpoint"].as_str().unwrap();
            assert!(
                doc["paths"][endpoint]["get"].is_object(),
                "{kind}: no GET {endpoint}"
            );
        }
    }

    /// No two `ToSchema` types share a schema name. utoipa keeps one of
    /// them silently, so the other's routes are documented with the wrong
    /// shape. Rename one with `#[schema(as = …)]`. `Registry::build`
    /// refuses two modules' routes that do this; within one module's routes
    /// utoipa has already kept one before the registry sees them.
    #[test]
    fn schema_names_are_unique() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut seen: std::collections::HashMap<String, String> = Default::default();
        let mut clashes = Vec::new();
        for dir in ["crates", "modules", "bin"] {
            for file in una_testkit::guardrails::source_files(&root.join(dir)) {
                let text = std::fs::read_to_string(&file).unwrap();
                for name in schema_names(&text) {
                    let at = file.strip_prefix(&root).unwrap().display().to_string();
                    if let Some(first) = seen.insert(name.clone(), at.clone()) {
                        clashes.push(format!("{name}: {first} and {at}"));
                    }
                }
            }
        }
        assert!(clashes.is_empty(), "schema names used twice: {clashes:#?}");
    }

    /// Every problem `code` the source returns is in the document's
    /// `ProblemCode` enum: `una_api::PROBLEM_CODES`, and what modules declare
    /// with `Registrar::problem_code`. Codes passed through a variable
    /// aren't seen; list those by hand.
    #[test]
    fn problem_codes_are_listed() {
        una_testkit::guardrails::Guardrails::new(&super::modules::all())
            .problem_codes_are_listed(&source_dirs());
    }

    /// The socket's own error codes and close codes are published in
    /// `docs/realtime.asyncapi.yaml` exactly as the server has them, so a
    /// client written from the document knows every one.
    #[test]
    fn realtime_codes_are_published() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/realtime.asyncapi.yaml");
        let document = std::fs::read_to_string(path).unwrap();
        // The values of a schema's `enum`, one `- value` line each.
        let listed = |schema: &str| -> std::collections::BTreeSet<String> {
            let (_, after) = document
                .split_once(&format!("\n    {schema}:\n"))
                .unwrap_or_else(|| panic!("{schema} is missing from the AsyncAPI document"));
            let (_, values) = after.split_once("enum:\n").unwrap();
            values
                .lines()
                .map_while(|line| line.trim().strip_prefix("- "))
                .map(|value| value.trim().to_owned())
                .collect()
        };
        let errors: std::collections::BTreeSet<String> = una_realtime::ERROR_CODES
            .iter()
            .map(|code| (*code).to_owned())
            .collect();
        assert_eq!(listed("RealtimeErrorCode"), errors);
        let closes: std::collections::BTreeSet<String> = una_realtime::CLOSE_CODES
            .iter()
            .map(u16::to_string)
            .collect();
        assert_eq!(listed("RealtimeCloseCode"), closes);
        // Each close code is explained where clients read about closing.
        for code in &closes {
            assert!(
                document.contains(&format!("| `{code}` |")),
                "say what close code {code} means under \"Close codes\""
            );
        }
    }

    /// Types in the API document send every `Option` field, as `null` when
    /// there's nothing, so a client can tell "nothing" from "not included"
    /// by the schema alone: the document marks those fields required. Only
    /// empty lists and default designs may be left out.
    #[test]
    fn documented_options_are_always_sent() {
        una_testkit::guardrails::options_are_always_sent(&source_dirs());
    }

    /// A site that builds this repository's crates sets `DATABASE_URL` for
    /// its own queries, against its own database. Every crate here with a
    /// checked query reads another variable instead (its `sqlx.toml`), so it
    /// compiles from `.sqlx/` whatever that database holds.
    #[test]
    fn checked_queries_ignore_a_sites_database_url() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut wrong = Vec::new();
        let mut packages = 0;
        for group in ["bin", "crates", "modules"] {
            for entry in std::fs::read_dir(root.join(group)).unwrap().flatten() {
                let package = entry.path();
                if !package.join("Cargo.toml").exists() {
                    continue;
                }
                let checked = ["src", "tests", "benches"].iter().any(|dir| {
                    all_rust_files(&package.join(dir))
                        .iter()
                        .any(|file| uses_checked_queries(&std::fs::read_to_string(file).unwrap()))
                });
                if !checked {
                    continue;
                }
                packages += 1;
                let config = std::fs::read_to_string(package.join("sqlx.toml")).unwrap_or_default();
                let reads_platform_variable = config.lines().any(|line| {
                    line.split('#').next().unwrap_or("").replace(' ', "")
                        == "database-url-var=\"SQLX_PLATFORM_DATABASE_URL\""
                });
                if !config.contains("[common]") || !reads_platform_variable {
                    wrong.push(package.strip_prefix(&root).unwrap().display().to_string());
                }
            }
        }
        assert!(
            packages > 20,
            "found only {packages} packages with checked queries"
        );
        assert!(
            wrong.is_empty(),
            "these packages have checked queries and no sqlx.toml with \
             `[common] database-url-var = \"SQLX_PLATFORM_DATABASE_URL\"` (copy one from \
             crates/una-db): {wrong:?}"
        );
    }

    #[test]
    fn the_checked_query_scan_sees_each_macro() {
        for text in [
            "sqlx::query!(\"SELECT 1\")",
            "query_as!(Row, \"SELECT 1\")",
            "sqlx::query_scalar!(\"SELECT 1\")",
        ] {
            assert!(uses_checked_queries(text), "{text}");
        }
        assert!(!uses_checked_queries("sqlx::query(\"SELECT 1\")"));
        assert!(!uses_checked_queries(
            "sqlx::query_as::<_, Row>(\"SELECT 1\")"
        ));
    }

    /// Whether `text` uses one of sqlx's checked query macros.
    fn uses_checked_queries(text: &str) -> bool {
        [
            "query!(",
            "query_as!(",
            "query_scalar!(",
            "query_file!(",
            "query_file_as!(",
        ]
        .iter()
        .any(|call| text.contains(call))
    }

    /// Every `.rs` file under `dir`, tests included.
    fn all_rust_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(all_rust_files(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
        out
    }

    /// The directories the server's source lives in.
    fn source_dirs() -> Vec<std::path::PathBuf> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        ["crates", "modules", "bin"]
            .iter()
            .map(|dir| root.join(dir))
            .collect()
    }

    /// The schema name of each type deriving `ToSchema` in `text`: its
    /// `#[schema(as = …)]` name, or the type's own.
    fn schema_names(text: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut pending = false;
        let mut renamed = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with("#[derive(") && line.contains("ToSchema") {
                pending = true;
                renamed = None;
            } else if pending && line.starts_with("#[schema(as = ") {
                renamed = line["#[schema(as = ".len()..]
                    .split(')')
                    .next()
                    .map(str::to_owned);
            } else if pending && !line.starts_with("#[") && !line.starts_with("///") {
                let item = line
                    .trim_start_matches("pub ")
                    .trim_start_matches("pub(crate) ");
                let ident = item
                    .strip_prefix("struct ")
                    .or_else(|| item.strip_prefix("enum "))
                    .and_then(|rest| {
                        rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                    });
                if let Some(ident) = ident {
                    names.push(renamed.take().unwrap_or_else(|| ident.to_owned()));
                }
                pending = false;
            }
        }
        names
    }
}
