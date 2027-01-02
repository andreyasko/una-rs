# Notes for coding agents

una-rs is a Rust rewrite of the UNA PHP server. The PHP code lives in a separate checkout (`../UNA`) and is a reference for behavior only: port what it does, not how it does it.

Read [docs/architecture.md](docs/architecture.md) first. [docs/README.md](docs/README.md) lists every document by who it is for, [docs/rewrite-plan.md](docs/rewrite-plan.md) says what is built and what is left, and [docs/decisions.md](docs/decisions.md) why things are as they are.

The repository is public. The maintainers' notes are in `docs/private/`, a gitignored link that `scripts/link-private-docs.sh` makes, in a worktree too: read and update them there (`docs/private/review.md` before planning a milestone, `docs/private/architecture-plan-v2.md` before a change to architecture, modules, agents, clients or CI), and never copy from them into tracked files, commits, pull requests or issues.

## Skills

This file has the rules. How to follow them is in the skills under `.agents/skills/<name>/SKILL.md`; read the one that fits before starting.

| Skill | Read it before |
|---|---|
| `una-module` | adding a module, a route, a request body or a deprecation |
| `una-migrations-and-sql` | writing a migration, an index or a query |
| `una-permissions` | deciding who may do or see something, or adding an admin change |
| `una-configuration` | adding a configuration key, a setting, a form's words or an outbound call |
| `una-jobs-and-workflows` | adding a job, a cron entry or a workflow |
| `una-sync-and-events` | publishing an event, notifying, or changing what clients keep |
| `una-content-kind` | adding a kind of content or changing a feed card |
| `una-testing` | writing tests, or when a guardrail fails |
| `una-web-controls` | changing a screen in `web/` |
| `upgrading-una-rs` | moving a site to a newer una-rs |

The skills and five guides (`crates/una-server/src/docs_cmd.rs`) are compiled into the binary, and `una new site`, `una skills sync` and `una docs` give them to sites. Write them for a reader in a site as well as here, change one with the behavior it describes, and list a new skill in `crates/una-server/src/skills_cmd.rs` and in the table above. The rules sites get are `crates/una-server/src/templates/site_agents.md.tmpl`: a rule changed here that holds for a site's modules changes there too.

## Architecture rules

- **Modules are crates.** A module implements `una_kernel::Module` and is listed in `una_server::standard_modules` (`crates/una-server/src/modules.rs`). `bin/una` runs that list plus `seed` and `import` through `una_server::main`; a site's binary passes its own list and commands the same way. Everything a module has is declared in `Module::register`, and nothing is loaded by name at runtime. (`una-module`)
- **Wiring is checked at startup.** A module that reads another module's extension declares it with `Registrar::requires::<T>()`, and `Registry::build` refuses a set of modules where nothing registers `T`, where `T` comes from an optional module `depends_on` doesn't lead to, or where its provider is listed later. Handlers take extensions as `Ext<T>` (`una_kernel::http`); services and jobs, which have the state, use `state.ext::<T>()`. What a module can do without is read with `try_ext` and not declared. `bin/una/tests/wiring.rs` fails for a read that isn't declared, and boots each optional module with only its dependencies. Two modules can't have the same method and path, nor name one path's parameters differently.
- **Identity is explicit.** Handlers and services take the viewer and state as arguments. Don't add globals or thread-locals.
- **Workspaces are apart.** A profile and what it writes are in one workspace for good, and nobody, staff included, reaches what is in another: it answers as what doesn't exist. Items read through `una_content` are checked there; any other query that finds rows by something else than the viewer's own id asks for `viewer.workspace_id`, and one that names or lists people or groups for `viewer.place()`, which also keeps a workspace's guest to who they share a group or conversation with. A new table says which workspace its rows are in (`PLATFORM_WORKSPACES`), and `workspaces_are_apart_*` in the guardrails ask every route for what is in another ([docs/workspaces.md](docs/workspaces.md)).
- **SQL is static and checked.** Use `sqlx::query!` / `query_as!` / `query_scalar!`. Build SQL from strings only in the visibility predicate builder, and bind every value there too. Two exceptions, static strings with bound values: the importer's queries against UNA's MariaDB and `una seed`'s statements. A new crate with checked queries needs a `sqlx.toml` naming `SQLX_PLATFORM_DATABASE_URL`. After changing a checked query, run `scripts/sqlx-prepare.sh` and commit `.sqlx/`. (`una-migrations-and-sql`)
- **Migrations are files.** Add them to `migrations/` as `YYYYMMDD00NNNN_<module>_<what>.sql` (the day, `00`, the next running number) and never edit one that has been applied anywhere. Nothing creates or alters tables at runtime. An index on a table that already holds rows in production is a `-- no-transaction` file whose only statement is `CREATE INDEX CONCURRENTLY IF NOT EXISTS ...`; keep what any other file locks small. A module outside this repository keeps its own `migrations/`, never in hour `00`, and alters only its own tables. (`una-migrations-and-sql`)
- **Side effects go through the outbox.** A change that other modules react to calls `una_kernel::publish` inside its own transaction. Subscribers are retried jobs: idempotent, deduplicated with `Envelope::id`, and they never veto or rewrite the change. (`una-sync-and-events`)
- **Clients learn of changes from the stream.** Something clients keep has a `version` in every answer that carries it, a `SyncSource` (tombstones included) and its type declared with `Registrar::sync_type`. Realtime messages go through `una_realtime::publish` or `publish_topic`, and SQL through `una_realtime_send` or `una_notify_items`, never `pg_notify` on the realtime channels. (`una-sync-and-events`)
- **Notifications are declared.** A kind a module sends is declared with `Registrar::notification` and the type of its `data` (`NoData` when it has none); `una_notify` refuses anything else.
- **Jobs are idempotent.** Delivery is at least once. (`una-jobs-and-workflows`)
- **Configuration is declared and documented.** A section of `una.toml` is a typed struct declared with `Registrar::config::<T>("name")` and read with `Config::section` under that literal name; don't `skip_serializing_if` a field of one. Every key goes in `una.example.toml` with its default and a line saying what it does, commented out when unset by default (`bin/una/tests/example_config.rs`). (`una-configuration`)
- **Settings are typed.** Implement `SettingsGroup` with defaults and `validate`. Read with `state.settings().get::<T>()`, which never touches the database.
- **Errors.** Services return `una_core::Result` and handlers `ApiResult<T>`; errors render as RFC 9457 problem documents with a stable `code`. Internal details are logged, never sent. The server never sends translated prose: clients localize from `code`.
- **HTTP.** (`una-module`, section 3)
  - Use the `Json`, `Query` and `Path` extractors from `una_kernel::http`, and take a body whose rules need only the body as `Valid<T>` (`una_core::Validate`). Rules that need the database, settings, the clock or the viewer stay in the handler or its service.
  - Every route needs `#[utoipa::path]`, an `operation_id` and a tag. A route guests may call says so with `security((), ("session" = []), ("bearer" = []))`; every other route requires a session. `documented_security_matches_what_routes_require` in the guardrails checks both.
  - Don't repeat in annotations what `una_api::spec` adds to every route: security, problem responses, `Idempotency-Key`, `If-None-Match`/`ETag` and `Retry-After`.
  - An `Option` field of a documented type is always sent, as `null` when empty (`documented_options_are_always_sent`). Leave out only empty lists and defaults.
  - A new problem `code` goes in `una_api::PROBLEM_CODES` (`problem_codes_are_listed`); a module outside this repository declares its own with `Registrar::problem_code`.
  - A change that breaks a client of the last tagged release needs a `- **Breaking` bullet in `docs/api-changelog.md` naming it in backticks after `Allows:`, or `node api/breaking.mjs` fails; it prints the bullet to add.
  - Mutations use POST, PUT, PATCH or DELETE, never GET.
  - A route is deprecated with the `x-una-deprecation` extension, never with Rust's `#[deprecated]`, at least six months before its sunset (`deprecated_operations_have_dates_and_six_months_notice`), and answers `una_kernel::http::gone` for a release after it (`docs/api-versioning.md`).
  - Lists take `PageRequest` and return `Page<T>`: a keyset cursor, never an offset.
- **Who's asking.** Take `una_identity::Viewer` (signed in) or `MaybeViewer` (guests too) as a handler argument. Declare permissions with `Registrar::permission`; check them with `acl.check(&viewer.roles, PERMISSION)`, taking `Ext(acl): Ext<una_acl::Acl>` as an argument, or `consume` when there is a quota. Writes and jobs already read from the primary, so don't call `reading_primary` in a handler. (`una-permissions`)
- **Forms are worded in the catalog.** Labels, help lines and choices are catalog entries (`form.<module>.<field>`, `.help`, `.<value>`), not prose in the API. Use UNA's words for the same field. (`una-configuration`, "Words")
- **Every built-in key is worded in Russian too.** A key added to a built-in `en.json` needs its Russian in the `ru.json` beside it (`bin/una/tests/russian.rs`), with all four plural forms (`one`, `few`, `many`, `other`) wherever the English has a plural. Follow [docs/i18n-russian.md](docs/i18n-russian.md).
- **IDs** are `una_core::Id`: time-ordered, sent as JSON strings, generated with `state.new_id()?`. That, `Enqueue::send` and `publish` can fail with `ids_unavailable` (503), so carry it out with `?`. Don't `unwrap` an id outside tests, and don't hold one node id in two places: tests get `IdSource::Fixed` from `TestApp`.
- **No HTML in JSON** except sanitized rich text in fields named `*_html`.

## How code reads

Handlers are short lists of steps, inputs check themselves, `?` converts errors (no `.map_err(Error::from)?`), more than seven arguments become a struct, comments say why and never narrate. The rules, with what the code does today, are in [docs/code-style.md](docs/code-style.md). `code_shape_holds` in the guardrails refuses `.map_err(Error::from)?` and fails for a new function over 100 lines or a new `too_many_arguments`; when you shorten one, lower its file's count.

## One way to do each thing

Before writing a helper, look for the one that exists. These are the shared pieces a new module uses rather than copies:

- **Content kinds.** A module describes its kind once as a `una_social::kind::KindSpec` and calls `una_social::kind` for audience, visibility, edit and delete rights, moderation, spam, listings, loading a page and the dashboard tile; `una_media` for covers and attachments; `una_content::announce` for a new item. An edit's transaction starts by holding the item's shared row (`una_content::hold`, a `404` once it is deleted) and writes the state, audience and comments it asks for with `kind::save_state` and `kind::save_shared`, so a delete or a hide made since the edit read the item stands. (`una-content-kind`)
- **Items read by a place's rule.** Where a place (a channel) says who reads all that is in it, its items go behind a `una_content::Gate`, inserted with `insert_gated`, rather than getting an audience each. Reads by id ask `push_visible_by_id`, never `push_visible`, which is for lists and leaves such items out; the module lists its own. `no_list_shows_an_item_behind_a_gate` in the guardrails holds every list to it.
- **Publishing.** Every kind announces an item with `una_content::ItemPublished` (it carries the kind); there are no per-module "published" events. A kind whose held items should be announced when a moderator approves them registers `una_social::Announced`, or its own `ModerationHooks` when it has more to do.
- **Installing into registries.** Cards, moderation hooks, sync sources, dashboard tiles and the like are installed in `Registrar::install`, not in an extension that returns a marker type.
- **Admin changes.** Admins' changes call `una_admin::require_admin_change`; one a site may hand to another role calls `una_admin::require_admin_change_any` with `una_admin::permissions::CONTENT` and that permission, so Studio's content staff may make it too. Each is audited inside its own transaction: with `una_admin::audit_in` or `audit_about_in`, `una_social::kind::audit_staff_change_in` for a moderator's change to someone else's item, or `una_acl::Record::write_in` for anything else. The log is append-only. (`una-permissions`)
- **Digests and URLs.** A JSON value with its keys sorted, and hex, come from `una_kernel::digest`. A digest the database keeps can't change, so a test pins its hex. `una_kernel::http::percent_encode` escapes everything but RFC 3986's unreserved characters.
- **Requests.** A field of a `PATCH` body that can be cleared uses `#[serde(default, deserialize_with = "una_core::nullable")]`. A unique violation becomes a conflict with `Error::taken(e, "slug_taken")`. Email addresses are checked with `una_identity::validate_email`.
- **Jobs.** A job that deletes or rewrites old rows does it with `una_kernel::jobs::in_batches`. A job that holds a lot of memory or CPU sets `Job::HEAVY`.
- **Metrics.** Every metric is listed in `una_kernel::telemetry::METRICS` and has the same row in `docs/operations.md` (`bin/una/tests/metrics.rs`); a module outside this repository declares its own with `Registrar::metric`. Gauges read on an interval are set in `Registrar::gauges`. A cache is an `IdCache` with a name, or counts with `una_kernel::cache::CacheMetrics`, and is named in the same document. No label carries an id or a raw path.
- **Traces.** Spans are made in `una_kernel::trace` only, and carry names from the code, counts and statuses: never an id, a path, a host, a value or an error's text (`docs/operations.md`, "Traces"). `bin/una/tests/traces.rs` lists the attributes there are and fails for another. A new module needs nothing: its requests, jobs, steps and statements have spans already.
- **Calling out.** A URL someone else supplied is called through `una_kernel::outbound` (`pinned`, `pinned_builder`, `get_json`, `post_form`); a caller that connects without reqwest ties its connection to what `outbound::addrs` returned. Every HTTP request to another server, a fixed service's too, is sent with `outbound::send`, not the request's own `send`, so it has its span (`calls_out_have_spans` in the guardrails). (`una-configuration`, "Calling Out")

## Performance rules, and the tests that hold them

una-rs is meant to stay fast as modules are added. These rules are enforced by tests and by checks at startup, so a new feature that breaks one fails CI rather than slowing production. Don't weaken a guardrail to make a feature pass; change the feature. (`una-testing`)

- **Lists cost a fixed number of queries.** A page of 3 items makes exactly as many queries as a page of 1, and no more than its budget, with the caches on and off. A new list route needs a budget entry and seeded data in `bin/una/tests/guardrails.rs`. Load related rows with one query per kind (`= ANY($1)`), never one per item. If you make a list cheaper, lower its budget.
- **Feeds read prebuilt documents.** What every viewer sees the same way about an item lives in `content_docs`. A new content kind implements `CardSource` and adds its two triggers, after UPDATE and after DELETE each; every other row a card or document reads needs triggers too. Only a kind that can't tell when its card changes says `cacheable() == false`. (`una-content-kind`, section 3)
- **Caches are invalidated by the database, never by hand**, through triggers that `pg_notify` or versions read in the same query, so SQL run outside the API is covered too. Fill caches from the primary. (`una-sync-and-events`)
- **Tests run like servers.** `TestApp` has the caches on and the change listener running, so a write that leaves a cache stale fails its module's read-after-write tests. After changing the database with SQL in a test, call `app.sync()`.
- **A request holds one connection at a time.** While a transaction or an acquired connection is open, everything runs on it: a helper called there takes the connection (or `impl PgExecutor`), never `state.db()`. What needs its own connection (another module's checks, a describer) is asked before the transaction begins, and what it was decided on is compared again inside. Requests that each hold one connection and wait for a second stop a busy server until they time out. `TestApp` therefore has one connection, and a request that takes two answers `503 overloaded` in its test; only a test of requests that run at once passes `&racing(&pool)`.
- **Every job and event handler is idempotent.** `run_pending` in tests delivers every job twice. Deduplicate with `Envelope::id`, a unique key or a recorded delivery (see `mail_deliveries`).
- **Names are namespaced.** Job kinds, cron entries and permissions start with `<module>.`, for example `posts.publish_scheduled`; registration fails otherwise. Name event types the same way.
- **Foreign keys are indexed.** A key to a row that can be deleted needs an index leading on its column, full or `WHERE <column> IS NOT NULL` (`foreign_keys_to_deleted_rows_are_indexed`).
- **A cursor is always a bound.** Write `id < COALESCE($2::bigint, 9223372036854775807)` or `(created_at, id) < (COALESCE($2::timestamptz, 'infinity'), $3)`, never `$2 IS NULL OR ...`: a prepared statement may settle on a generic plan, where the second form is no index condition and a deep page reads every row before it. `cursors_stay_index_conditions` in the guardrails refuses it.
- **Arrays are for short, fixed sets.** A GET route that answers a bare array must be listed in `SHORT_LISTS` in the guardrails with what bounds it; a list that grows with people or content is a `Page<T>`.
- **Listeners have their own connection.** `LISTEN` uses `Db::listener_pool()`, never the shared pools. Anything else that holds a session, such as a session advisory lock, uses `Db::direct()`.
- **Measure what you change.** Performance work records before-and-after numbers in `load/results.md` (method in `load/README.md`).

## Clients

The web app (`web/`) draws every button, icon button, field and chip with the classes in `web/src/ui/controls.css` (`button` with `primary`, `ghost`, `danger` or `link`, `mini`, `small`, `large` or `xlarge`, `icon`; `chip`; `ui-input`), never with styles of its own: `npm run check-build` fails a raw `<button>` or `<input>` and a stylesheet that sets a control's border, corners, padding, height or type size ([docs/web-controls.md](docs/web-controls.md)).

- **Sizes come from tokens, never from numbers where they're used.** An icon is `Icon` (`web/src/frame/icon.tsx`), sized by the slot or button that holds it, never by a `size` or `width` of its own; an avatar takes `--avatar-*`; a row, a popup's width and a tab's icon take their tokens. `npm run check-build` refuses an `svg`, `.icon` or avatar sized in pixels and a second icon renderer (`docs/web-controls.md`, "Sizes come from tokens"). A shared component (a menu, a popover, a row) is shown in `/ui` as the app's own code, standard and compact side by side, measured against its tokens, and driven over WebMCP, with an e2e check that the measurements hold, as the account menu is in `/ui/overlays`. Don't restyle it for the showcase or copy it there.
- **Unified sizing grid (across `web/`, `neo/` and UNA PHP).** Follow the token scale in `web/src/styles/tokens.css` and [docs/web-controls.md](docs/web-controls.md) (previewed at non-production `/ui/sizing`). Standard is the default and touch-safe: controls on a `+8 px` ladder anchored at 44 px, icons never under 16 px, 16 px body and input text. Compact (`data-density="compact"`) is strictly under `@media (pointer: fine)` with a 12 px readable floor, and comes from height, padding and corners, never smaller icons. Never hardcode avatar pixel sizes in feature stylesheets, and never drop touch devices below 44 px tap targets. The steps are in `una-web-controls`.
- **UI SDK (`@ui-sdk/solid`) & WebMCP three-tier boundary ([docs/web-ui-sdk.md](docs/web-ui-sdk.md)).** Only `web/src/ui/` imports `@ui-sdk/*` (`npm run check-build` enforces it), and none of it enters the first load or the takeover of a page the server rendered. Their budgets are in `web/scripts/budget.mjs` (50 KB and 100 KB compressed) and `npm run budget` holds them. Guest SSR and read-only feeds stay plain semantic HTML; interactive lazy routes mount the wrappers directly; frame and feed popups load on intent. (`una-web-controls`, section 2)
- **View transitions.** Navigations and in-page swaps go through `web/src/app/transition.ts` (`swap`, `arrive`, `tag`), which runs them as view transitions where they may and names parts only while one runs ([docs/web-transitions.md](docs/web-transitions.md)). View transitions are how the app keeps its flow, and we keep them: a new screen, navigation or in-page change the viewer causes uses one where it reads well (a card or row into what it opens, sections by tab order, a picture into its viewer), and its browser check in `scripts/e2e-transitions.mjs` (`E2E_ONLY=transitions`) proves it runs once, with unique names, never across the network, and not under reduced motion. Leaving one out is a decision written in that document, not a default.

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

The web app, from `web/`:

```bash
npm run typecheck && npm run build && npm run check-build && npm test && npm run budget
```

`npm run e2e` drives the built app in a browser, on a server and database of its own. `E2E_ONLY=<group>[,<group>]` runs the scenarios you are working on and `E2E_ONLY=smoke` a short set; `E2E_SHARD=<shard>` runs one of the shards CI's `web-e2e (<shard>)` jobs run before a merge (set one of the two, not both). A new scenario needs its group and a shard in `web/scripts/e2e-shards.mjs`, whose `--check` says what is missing. The offline store is built after the app, by `scripts/build-sync-core.sh`.

The other clients:

- Desktop: `cargo test --manifest-path desktop/src-tauri/Cargo.toml --locked` ([docs/desktop.md](docs/desktop.md))
- iOS: `node ios/scripts/lint.mjs`, then `cd ios && swift test` ([ios/README.md](ios/README.md))
- Android: `node android/scripts/lint.mjs`, then `cd android && ./gradlew :una-core:test :app:assembleDebug` ([android/README.md](android/README.md))

A cold build of the workspace's tests takes about three minutes and the suite under two. If builds or test runs slow down by an order of magnitude, look at the size of `target/debug/deps` first: with over a million files in it, a run that compiled for an hour took eight. `cargo clean` fixes it. The dev profile has no debug info for this reason: on macOS debug info keeps every object file of every rebuild there.

Tests use `#[sqlx::test(migrator = "una_db::MIGRATOR")]` against the compose Postgres on port 55432. `DATABASE_URL` comes from `.env`, which is a copy of `.env.example`. Prefer `Kernel::run_pending()` over sleeping when a test needs background jobs to finish.

## Before committing

- `scripts/verify.sh` passes. It runs the scripts' own tests, the links in the docs and what else the change needs (formatting and clippy, `.sqlx/`, the Rust tests, `openapi.json`, the upgrade from the last release, the web app, the browser's smoke set) and writes `test-results/verify.json`; `--all` runs every one and `--dry-run` says which it would run. It has none for `neo/`, `api/`, `desktop/`, `ios/` and `android/`, whose own commands you run yourself, nor for `examples/site`, `cargo deny` and the image, which CI checks.
- `cargo fmt --all`, clippy with `-D warnings`, and `cargo test --workspace` all pass.
- `.sqlx/` and `openapi.json` are regenerated if queries or routes changed, and so is the client (`yarn workspace una-rs-client generate` from `neo/`), whose `check-generated` fails otherwise.
- A change under `neo/` passes, from `neo/`: `node scripts/test.js`, `yarn workspace una-rs-client check-generated`, `typecheck` and `pack-check`, `yarn workspace studio typecheck`, and `yarn typecheck` and `yarn lint` with no new errors (`neo/AGENTS.md`, "Before you push"; CI doesn't run these two yet). The `NEO` workflow (`.github/workflows/neo.yml`) fails on the tests and the client checks; its web and Studio `build`, its `translations` job (keys `ru.json` lacks) and, on main, its `image` job (`neo/deploy/railway.Dockerfile` for web and Studio, not pushed) are advisory. After a change to how `neo/` reaches outside itself (relative paths, Dockerfiles, install scripts, the client's document), run `node scripts/check-standalone.mjs` too: it proves `neo/` still works as a repository root (`neo/README.md`, "Forks of una-rs NEO").
- New behavior has tests, including the denied paths (guest, non-member, wrong owner).
- Review the change for security issues (authorization on every write, no data in logs, input bounds) and for performance problems (no queries in loops, every list bounded and indexed).
