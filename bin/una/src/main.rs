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
        /// files and albums.
        #[arg(long, env = "UNA_IMPORT_FILES")]
        files: Option<std::path::PathBuf>,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
        /// Leave fan-out into home feeds to a running `una worker`.
        #[arg(long)]
        no_drain: bool,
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
            } => {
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

    /// Every `$ref` in the API document points at a schema it defines;
    /// client generators refuse documents that don't.
    #[test]
    fn openapi_references_resolve() {
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = serde_json::to_value(una_api::openapi(registry)).unwrap();
        let defined: std::collections::HashSet<String> = doc["components"]["schemas"]
            .as_object()
            .map(|s| s.keys().cloned().collect())
            .unwrap_or_default();
        let text = doc.to_string();
        let missing: Vec<&str> = text
            .split("\"#/components/schemas/")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .filter(|name| !defined.contains(*name))
            .collect();
        assert!(missing.is_empty(), "undefined schemas: {missing:?}");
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
            for file in rust_files(&root.join(dir)) {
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
        let registry = una_kernel::Registry::build(&super::modules::all()).unwrap();
        let doc = una_api::openapi(registry);
        let documented: std::collections::BTreeSet<&str> =
            doc["components"]["schemas"]["ProblemCode"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(serde_json::Value::as_str)
                .collect();
        assert!(documented.len() >= una_api::PROBLEM_CODES.len());
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut missing = std::collections::BTreeSet::new();
        for dir in ["crates", "modules", "bin"] {
            for file in rust_files(&root.join(dir)) {
                let text = std::fs::read_to_string(&file).unwrap();
                for code in problem_codes(&text) {
                    if !documented.contains(code.as_str()) {
                        missing.insert(code);
                    }
                }
            }
        }
        assert!(missing.is_empty(), "add to PROBLEM_CODES: {missing:?}");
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
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut skipped = Vec::new();
        for dir in ["crates", "modules", "bin"] {
            for file in rust_files(&root.join(dir)) {
                let text = std::fs::read_to_string(&file).unwrap();
                let lines: Vec<&str> = text.lines().collect();
                for (at, line) in lines.iter().enumerate() {
                    if !line.contains("skip_serializing_if") {
                        continue;
                    }
                    let field = lines[at + 1..]
                        .iter()
                        .find(|l| !l.trim_start().starts_with("#["))
                        .unwrap_or(&"");
                    let derive = lines[..at]
                        .iter()
                        .rev()
                        .find(|l| l.contains("#[derive("))
                        .unwrap_or(&"");
                    if field.contains(": Option<") && derive.contains("ToSchema") {
                        skipped.push(format!("{}:{}", file.display(), at + 1));
                    }
                }
            }
        }
        assert!(
            skipped.is_empty(),
            "an `Option` field of a documented type skips serializing; send `null` instead: {skipped:#?}"
        );
    }

    /// The literal codes in `text`: the reasons given to `forbidden`,
    /// `conflict`, `unauthenticated_because` and `taken`, and the codes of
    /// `ApiError::new(StatusCode::…, "…")`.
    fn problem_codes(text: &str) -> Vec<String> {
        let mut codes = Vec::new();
        let literal = |rest: &str| -> Option<String> {
            let rest = rest.trim_start().strip_prefix('"')?;
            let code = rest.split('"').next()?;
            code.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                .then(|| code.to_owned())
        };
        for call in [
            "forbidden(",
            "conflict(",
            "unauthenticated_because(",
            "reason: ",
        ] {
            for (at, _) in text.match_indices(call) {
                codes.extend(literal(&text[at + call.len()..]));
            }
        }
        for (at, _) in text.match_indices("taken(") {
            let rest = &text[at + "taken(".len()..];
            if let Some((_, after)) = rest.split_once(',') {
                codes.extend(literal(after));
            }
        }
        for (at, _) in text.match_indices("StatusCode::") {
            let rest = &text[at + "StatusCode::".len()..];
            let name_len = rest
                .find(|c: char| !c.is_ascii_uppercase() && c != '_')
                .unwrap_or(0);
            if let Some(after) = rest[name_len..].trim_start().strip_prefix(',') {
                codes.extend(literal(after));
            }
        }
        codes
    }

    fn rust_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path
                    .file_name()
                    .is_some_and(|n| n != "target" && n != "tests")
                {
                    out.extend(rust_files(&path));
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
        out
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
