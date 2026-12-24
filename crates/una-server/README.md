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
- `dev [--web-dir DIR] [--web-port 5173] [--no-web] [--no-migrate]` — Local developer supervisor (migrations + API + worker + optional Vite dev server; refuses non-local DB URLs unless `--allow-remote-db` is passed).
- `new site <dir> [--una-path PATH | --una-git URL --una-tag TAG] [--with-module NAME]` — Scaffold a standalone site workspace with guardrails, `scripts/sqlx-prepare.sh`, and the agent skills and `AGENTS.md` rules of this version.
- `make module <name> [--dir modules]` — Scaffold a guardrail-clean custom module crate with non-hour-00 UTC migration, checked SQL routes, config, permission, and integration test.
- `skills sync [--dir DIR]` — Refresh `.agents/skills/` and the marked part of `AGENTS.md` in a site to this version, leaving the site's own skills and text alone. Run it after moving the una-rs tag.
- `docs [TOPIC]` — List this version's guides, or print one offline (`code-style`, `access-model`, `sync-design`, `upgrade`, `api-changelog`).
- `admin ...` / `jobs ...` — Operator account recovery and dead-letter queue management.
