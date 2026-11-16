# Notes for coding agents

una-rs is a Rust rewrite of the UNA PHP server. The PHP code lives in a separate checkout (`../UNA`) and is a reference for behavior only: port what it does, not how it does it. Read [docs/rewrite-plan.md](docs/rewrite-plan.md) before starting a milestone.

## Architecture rules

- **Modules are crates.** A module implements `una_kernel::Module` and is listed in `una_server::standard_modules` (`crates/una-server/src/modules.rs`), which `bin/una` runs. The commands and run loop are `una_server::main`; `bin/una` is that list plus `seed` and `import`, and a site's binary outside this repository passes its own list (and commands) the same way. Routes, jobs, event subscribers, cron entries, settings and translations are all declared in `Module::register`. Nothing is loaded by name at runtime.
- **Identity is explicit.** Handlers and services take the viewer and state as arguments. Don't add globals or thread-locals.
- **SQL is static and checked.** Use `sqlx::query!` / `query_as!` / `query_scalar!`. Build SQL from strings only for the visibility predicate builder, and bind every value there too. The two exceptions are the importer's queries against UNA's MariaDB, whose schema isn't available to check against, and `una seed`'s statements, which use a session-local helper function; both use static strings with bound values. Every crate with checked queries has a `sqlx.toml` naming `SQLX_PLATFORM_DATABASE_URL` as its database variable, so a site built outside this repository compiles them from `.sqlx/` whatever its own `DATABASE_URL` says (a new such crate needs one; `checked_queries_ignore_a_sites_database_url` fails otherwise), and builds here use `.sqlx/` too unless that variable is set. After changing a checked query, run `scripts/sqlx-prepare.sh` and commit `.sqlx/`; it prepares against an empty database, which is what CI checks against (a database with rows can plan a query differently and give other nullability).
- **Migrations are files.** Add them to `migrations/` as `YYYYMMDDHHMMSS_<module>_<what>.sql` and never edit one that has been applied anywhere. Nothing creates or alters tables at runtime. Servers refuse to start with pending migrations. An index on a table that already holds rows in production is built in a file of its own whose first line is `-- no-transaction` and whose only statement is `CREATE INDEX CONCURRENTLY IF NOT EXISTS ...` (two statements in such a file run as one transaction, and the build refuses). Every other migration runs in a transaction and gives up on a lock it has waited `database.migrate_lock_timeout_ms` for, so keep what one file locks small (`docs/upgrade.md`). Files in `migrations/` are versioned with the day and then `00` and the next running number (`20261115000226`); they stay one set, since many of them change other modules' tables. A module outside this repository keeps its own directory, embeds it with `sqlx::migrate!`, has a `build.rs` printing `cargo:rerun-if-changed=migrations` (on stable Rust the macro watches only files that already exist, so a new one would be left out of the binary), and returns it from `Module::migrations`; the binary composes the two into one migrator, which `una migrate`, `--status`, `--dry-run` and the pending check at startup read, recorded in the one `_sqlx_migrations` table. Its files are versioned with the UTC time they were written (`date -u +%Y%m%d%H%M%S`), never in hour `00`, which is the platform's, and create and alter only that module's tables. A version two sources share, or a module's in hour `00`, stops every command at startup, naming the module. Its tests use `una_testkit::migrator` in a `LazyLock` static as `#[sqlx::test(migrator = "...")]`.
- **Side effects go through the outbox.** A change that other modules react to calls `una_kernel::publish` inside its own transaction. Subscribers run as retried jobs and must be idempotent; deduplicate with `Envelope::id`. Subscribers react to events; they don't veto or rewrite the change.
- **Clients learn of changes from the stream.** `POST /sync` and the WebSocket's `hello` (`docs/sync-design.md`, section 2) answer what changed for a viewer. Something clients keep (an entity or a list) gets a `version` in every answer that carries it and a `SyncSource` that answers for it, including tombstones when the viewer loses access; register it in `Module::register` as timeline and notify do, and declare its type and the type of its `data` with `Registrar::sync_type`, so the document's `Change` has a member for it. A trigger that sends the ids on `una_items` (`una_items_changed`) gets held copies pushed. Realtime messages go through `una_realtime::publish` (or `publish_topic`), and SQL through `una_realtime_send` or `una_notify_items`, never `pg_notify` on the realtime channels, so they travel over Valkey where it's configured. Writes need nothing: every signed-in write already honours `Idempotency-Key`.
- **Notifications are declared.** A kind a module sends is declared with `Registrar::notification` and the type of its `data` (`NoData` when it has none); `una_notify` refuses a kind that isn't declared or data that doesn't fit, and the document's `Notification` is the union of them, tagged by `kind`.
- **Jobs are idempotent.** Delivery is at least once. Prefix job kinds and event types with the module name, for example `posts.publish_scheduled`.
- **Configuration is declared and documented.** A module's section of `una.toml` is a struct with `Serialize`, `Deserialize` and `Default`, declared with `Registrar::config::<T>("name")` and read with `Config::section` under that literal name. Every key, a core one or a module's, goes in `una.example.toml` with its default and a line saying what it does (commented out when unset by default); `bin/una/tests/example_config.rs` fails otherwise. Don't `skip_serializing_if` a field of one.
- **Settings are typed.** Implement `SettingsGroup` with defaults and `validate`. Read with `state.settings().get::<T>()`, which never touches the database.
- **Errors.** Services return `una_core::Result`. Handlers return `ApiResult<T>`, and errors render as RFC 9457 problem documents with a stable `code`. Internal error details are logged, never sent to clients. The server never sends translated prose: clients localize from `code`.
- **HTTP.**
  - Use the `Json`, `Query` and `Path` extractors from `una_kernel::http` so their rejections render as problems too.
  - Every route needs `#[utoipa::path]`, an `operation_id` and a tag. A route guests may call says so with `security((), ("session" = []), ("bearer" = []))`; every other route requires a session, and `documented_security_matches_what_routes_require` in the guardrails checks both.
  - Paths in the document are relative to its `servers` (`/api/v1`), and `una_api::spec` adds what every route shares: security, problem responses, `Idempotency-Key`, `If-None-Match`/`ETag` and `Retry-After`. Don't repeat them in annotations.
  - An `Option` field of a documented type is always sent, as `null` when empty; the document marks it required in answers. Don't `skip_serializing_if` it (`documented_options_are_always_sent` fails); leave out only empty lists and defaults.
  - A new problem `code` goes in `una_api::PROBLEM_CODES`, which the document publishes as `ProblemCode`; `problem_codes_are_listed` fails for one that's missing. A module outside this repository, which can't edit that list, declares its codes with `Registrar::problem_code`, and the document lists them after the platform's.
  - A change that breaks a client of the last tagged release (a removed route, field, enum value or union member, a retyped field, a new required request field) needs a `- **Breaking` bullet in `docs/api-changelog.md` naming it in backticks after `Allows:`, or `node api/breaking.mjs` fails; it prints the bullet to add.
  - Mutations use POST, PUT, PATCH or DELETE, never GET.
  - A route is deprecated in its `#[utoipa::path]` with `extensions(("x-una-deprecation" = json!({ "deprecated": "<date>", "sunset": "<date>", "link": "<changelog entry>" })))`, never with Rust's `#[deprecated]`: the document's `deprecated: true` and the `Deprecation`, `Sunset` and `Link` headers are both made from it. `deprecated_operations_have_dates_and_six_months_notice` in the guardrails wants six months between the dates. After the sunset, take the handler out of `routes!` and mount `una_kernel::http::gone` at its path for a release (`docs/api-versioning.md`).
  - Lists take `PageRequest` and return `Page<T>`: a keyset cursor, never an offset.
- **Who's asking.** Take `una_identity::Viewer` (signed in) or `MaybeViewer` (guests too) as a handler argument. Check permissions with `state.ext::<una_acl::Acl>().check(&viewer.roles, PERMISSION)`, or `consume` when the permission has a quota. Declare permissions with `Registrar::permission`. Writes read from the primary: the HTTP layer hands every POST, PUT, PATCH and DELETE (and the worker every job) `AppState::reading_primary`, so `Db::ro` in a write's checks and answer is the primary, and only GETs read the replica; don't call `reading_primary` in a handler.
- **Forms are worded in the catalog.** A form's labels, help lines and choices are catalog entries, not prose in the API: `form.<module>.<field>` (or `form.<form>.<field>` for one form), `form.<module>.<field>.help`, `form.<module>.<field>.<value>`. Words every form shares are `form.<field>` in the layout module's catalog. Use UNA's words for the same field.
- **IDs** are `una_core::Id`: time-ordered, sent as JSON strings, generated with `state.new_id()?`. It returns `una_core::Result`: a process stamps ids only inside the milliseconds it has reserved for its node id (`una_kernel::node`), and in the rare moment it has none left the one call fails with `ids_unavailable` (503), which `?` carries out of a service or a handler, also through a helper that returns `anyhow::Result`. `Enqueue::send` returns `una_core::Result` for the same reason; it and `publish` wait a moment for an id before failing. Don't `unwrap` an id outside tests, and don't hold one node id in two places: tests get `IdSource::Fixed` from `TestApp`.
- **No HTML in JSON** except sanitized rich text in fields named `*_html`.

## One way to do each thing

Before writing a helper, look for the one that exists. These are the shared pieces a new module uses rather than copies:

- **Content kinds.** A module describes its kind once as a `una_social::kind::KindSpec` and calls `una_social::kind` for the audience an item may have (`resolve_audience`), whether the viewer may see, edit or delete it (`visible`, `require_edit`, `require_delete`), the moderation a new item starts with (`check_new`), the spam check on an edit (`check_edit`), its sorted listings (`list_ids`) and its dashboard tile (`install_authored_tile`). A page of items is filled in with `kind::load`, which reads authors, attachments, polls, link previews and the viewer's marks once for the page and answers `can_edit` and `can_delete` by the same rules the writes check. A cover and attachments go through `una_media::with_cover`, `check_count`, `change_attachments` and `split_cover`. A new item is announced with `una_content::announce`, and an edit to its audience or comments is saved with `una_content::set_shared`.
- **Publishing.** Every kind announces an item with `una_content::ItemPublished` (it carries the kind); there are no per-module "published" events. A kind whose held items should be announced when a moderator approves them registers `una_social::Announced`, or its own `ModerationHooks` when it has more to do.
- **Installing into registries.** Cards, moderation hooks, sync sources, dashboard tiles and the like are installed in `Registrar::install`, not in an extension that returns a marker type.
- **Admin changes.** Admins' changes call `una_admin::require_admin_change`; a change a site may hand to another role (a module's categories) calls `una_admin::require_change` with its permission. Both are audited with `una_admin::audit`.
- **Requests.** A field of a `PATCH` body that can be cleared uses `#[serde(default, deserialize_with = "una_core::nullable")]`. A unique violation becomes a conflict with `Error::taken(e, "slug_taken")`. Email addresses are checked with `una_identity::validate_email`.
- **Jobs.** A job that deletes or rewrites old rows does it with `una_kernel::jobs::in_batches`. A job that holds a lot of memory or CPU sets `Job::HEAVY`.
- **Metrics.** Every metric is listed in `una_kernel::telemetry::METRICS` with its labels and description, and has the same row in `docs/operations.md` (a module outside this repository declares its own, named `<module>_…`, with `Registrar::metric`); `bin/una/tests/metrics.rs` fails for one that's exported and not listed, or listed and not exported. Gauges a module reads on an interval are set in `Registrar::gauges`. A cache is an `IdCache` with a name, or counts with `una_kernel::cache::CacheMetrics`, and is named in the same document. No label carries an id or a raw path.
- **Calling out.** An address someone else supplied (a link, an endpoint an admin typed) is resolved with `una_kernel::outbound::addrs` and the connection is tied to what it returned.

## Performance rules, and the tests that hold them

una-rs is meant to stay fast as modules are added. These rules are enforced by tests and by checks at startup, so a new feature that breaks one fails CI rather than slowing production. Don't weaken a guardrail to make a feature pass; change the feature.

- **Lists cost a fixed number of queries.** A page of 3 items makes exactly as many queries as a page of 1, and no more than its budget. `bin/una/tests/guardrails.rs` calls every paginated route in the OpenAPI document, with the caches on and off, and fails for a new list route until it has a budget entry and seeded data. Load a page's related rows with one query per kind (`= ANY($1)`), never one per item. If you make a list cheaper, lower its budget.
- **Feeds read prebuilt documents.** What every viewer sees the same way about an item lives in `content_docs`, built from the kind's `CardSource` and versioned by triggers (`docs/sync-design.md`, slice 1). A new content kind implements `CardSource`, names its table in `table()`, and adds two triggers on that table, after UPDATE and after DELETE each: `una_rows_changed('content.cards', 'id')` and `content_docs_rows_changed('id')`. The guardrail test checks both for every cacheable source. Every other row a card or document reads needs triggers too, as polls, media and albums' items have (`migrations/*_albums_card_changes.sql` shows a card that shows other items). Only a kind that can't tell when its card changes says `cacheable() == false`, and every feed page then builds it; budgets show what that costs.
- **Caches are invalidated by the database, never by hand.** In-memory caches (`una_kernel::IdCache`, the session cache, documents) learn of changes from triggers that `pg_notify`, or from versions read in the same query, so every write path is covered, including SQL run outside the API. Fill caches from the primary.
- **Tests run like servers.** `TestApp` turns the caches on with production lifetimes and runs the change listener; each request first waits until the listener has applied every committed change (`TestApp::sync`). A write that leaves a cache stale therefore fails its own module's read-after-write tests. After changing the database with SQL in a test, call `app.sync()`.
- **Every job and event handler is idempotent.** `run_pending` in tests delivers every job twice, and fails if the second run fails. A duplicate side effect, such as a second email or notification, fails the test that counts it. Deduplicate with `Envelope::id`, a unique key or a recorded delivery (see `mail_deliveries`).
- **Names are namespaced.** Job kinds, cron entries and permissions start with `<module>.`; registration fails otherwise.
- **Foreign keys are indexed.** A key to a row that can be deleted needs an index leading on its column (full, or `WHERE <column> IS NOT NULL`), or deleting the row reads the whole referencing table. `foreign_keys_to_deleted_rows_are_indexed` in the guardrails fails for a new table until it has one or an entry saying why not.
- **Arrays are for short, fixed sets.** A GET route that answers a bare array must be listed in `SHORT_LISTS` in the guardrails with what bounds it; a list that grows with people or content is a `Page<T>`.
- **Listeners have their own connection.** `LISTEN` uses `Db::listener_pool()`, never the shared pools. Anything else that holds a session (a session advisory lock, as the cron leader and migrations do) takes its connection from `Db::direct()`: the shared pools may go through a pooler in transaction mode, and both of these connect to `database.direct_url` when it is set.
- **Measure what you change.** Performance work records before-and-after numbers in `load/results.md` (method in `load/README.md`).

## Clients

`neo/` is a yarn workspace with NEO (web and native) and Studio (`neo/apps/studio`). It has its own notes in `neo/AGENTS.md`. After changing routes or schemas, regenerate `openapi.json` and then the client types with `yarn workspace una-rs-client generate` from `neo/`. Admin writes call `una_admin::require_admin_change`, which needs a recent `POST /me/confirm`; tests confirm with `TestApp::confirm`.

## Commands

The toolchain is installed via Homebrew's keg-only rustup. Put it on `PATH` first:

```bash
export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH
```

```bash
docker compose up -d --wait
```

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo run -p una -- openapi
```

A cold build of the workspace's tests takes about three minutes and the suite under two. If builds or test runs slow down by an order of magnitude, look at the size of `target/debug/deps` first: with over a million files in it, a run that compiled for an hour took eight. `cargo clean` fixes it.

Tests use `#[sqlx::test(migrator = "una_db::MIGRATOR")]` against the compose Postgres on port 55432. `DATABASE_URL` comes from `.env`, which is a copy of `.env.example`. Prefer `Kernel::run_pending()` over sleeping when a test needs background jobs to finish.

## Before committing

- `cargo fmt --all`, clippy with `-D warnings`, and `cargo test --workspace` all pass.
- `.sqlx/` and `openapi.json` are regenerated if queries or routes changed, and so is the client (`yarn workspace una-rs-client generate` from `neo/`), whose `check-generated` fails otherwise.
- A change under `neo/` passes, from `neo/`: `node scripts/test.js`, `yarn workspace una-rs-client check-generated`, `typecheck` and `pack-check`, `yarn workspace studio typecheck`, and `yarn typecheck` and `yarn lint` with no new errors (`neo/AGENTS.md`, "Before you push"; CI doesn't run these two yet). The `NEO` workflow (`.github/workflows/neo.yml`) fails on the tests and the client checks; its web and Studio `build`, its `translations` job (keys `ru.json` lacks) and, on main, its `image` job (`neo/deploy/railway.Dockerfile` for web and Studio, not pushed) are advisory. After a change to how `neo/` reaches outside itself (relative paths, Dockerfiles, install scripts, the client's document), run `node scripts/check-standalone.mjs` too: it proves `neo/` still works as a repository root (`neo/README.md`, "Forks of una-rs NEO").
- New behavior has tests, including the denied paths (guest, non-member, wrong owner).
- Review the change for security issues (authorization on every write, no data in logs, input bounds) and for performance problems (no queries in loops, every list bounded and indexed).
