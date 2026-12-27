# `una-server`

The UNA community platform server as a reusable library: CLI commands, graceful shutdown, migration runner, OpenAPI generator, route inspector, developer supervisor, and site/module scaffolders over whatever list of `una_kernel::Module`s a binary supplies.

The features, `ModuleSet` and the commands `upgrade`, `routes`, `dev`, `new`, `make`, `skills`, `docs` and `jobs` need the release after 0.6: `v0.6.0` has `serve`, `worker`, `migrate`, `openapi` and `admin`, over every standard module.

## Composing Modules

By default `una-server` enables the `full` feature (all built-in feature modules). Custom site binaries can either:

- **Compile out unused feature modules** via Cargo features:
  ```toml
  # the tag of the release after 0.6, which has these features
  una-server = { git = "https://github.com/andreyasko/una-rs.git", tag = "v<version>", default-features = false, features = ["posts", "timeline"] }
  ```
- **Compose dynamically with `ModuleSet`** (validates that core modules are kept and all `depends_on` edges are satisfied):
  ```rust
  let modules = una_server::ModuleSet::standard()
      .without("events")
      .without("albums")
      .with(std::sync::Arc::new(my_module::MyModule))
      .build()?;
  una_server::main(una_server::Site::new(modules)).await
  ```

## Built-In Commands

- `serve [--with-worker] [--migrate]` — HTTP API server (optionally with in-process worker and dev migration).
- `worker` — Dedicated background job, outbox, and cron worker.
- `migrate [--status | --dry-run]` — Apply or inspect composed platform + site migrations.
- `upgrade --check [--json]` — Pre-flight migration lock analysis, upgrade notes, and config drift check.
- `openapi [--out openapi.json]` — Write the compiled OpenAPI document.
- `routes [--tag T] [--method M] [--path P] [--guest-only | --admin-only] [--json]` — Inspect all registered HTTP routes with zero database required.
- `dev [--web-dir DIR] [--web-port 5173] [--no-web] [--no-migrate] [--no-watch] [--features F]` — Local developer supervisor (migrations + API + worker + optional Vite dev server; refuses non-local DB URLs unless `--allow-remote-db` is passed).
  It builds the server again when a file it is made from changes (cargo's own list: sources, catalogs, templates, migrations and manifests, of a local una-rs checkout too) and restarts it, running new migrations, when that made another binary. A build that fails leaves the running server alone, and a change to `una.toml` restarts it too, once what's there builds. It builds as `cargo run` did, except that `cargo run --features F` needs the same `--features F` after `dev`. `--target` and `--target-dir` aren't carried over: set `CARGO_BUILD_TARGET` or `CARGO_TARGET_DIR` instead. The web dev server isn't restarted, so a change to `http.bind` needs `una dev` started again. A binary cargo didn't build in the current directory's workspace runs without watching.
- `new site <dir> [--una-path PATH | --una-git URL --una-tag TAG] [--with-module NAME]` — Scaffold a standalone site workspace with guardrails, `scripts/sqlx-prepare.sh`, and the agent skills and `AGENTS.md` rules of this version.
- `make module <name> [--dir modules]` — Scaffold a guardrail-clean custom module crate with non-hour-00 UTC migration, checked SQL routes, config, permission, a part of a member's export, and integration test.
- `make migration <module> <what> [--index "TABLE (COLUMNS)"]` — Add a migration with the version it must have: the UTC time outside hour `00` in a site's module, the next running number in una-rs's own `migrations/`. It refuses to run until it is written; with `--index` it is complete, building the index concurrently in a file of its own.
- `make job <module> <name>` / `make event <module> <name>` — Add a background job or a domain event to a module, and print how to register, queue or publish it.
- `make kind <module> <kind>` — Scaffold a site's module with a content kind (`make kind recipes recipe`): list, read, write, edit and delete routes by the rules every kind shares, its table and card triggers, a moderation setting, its part of a member's export, catalogs and tests. It refuses names that clash with what the site has, and prints the lines that add it, its guardrail budget and seed included.
- `skills sync [--dir DIR]` — Refresh `.agents/skills/` and the marked part of `AGENTS.md` in a site to this version, leaving the site's own skills and text alone. Run it after moving the una-rs tag.
- `docs [TOPIC]` — List this version's guides, or print one offline (`code-style`, `access-model`, `sync-design`, `upgrade`, `api-changelog`).
- `admin ...` / `jobs ...` — Operator account recovery and dead-letter queue management.
