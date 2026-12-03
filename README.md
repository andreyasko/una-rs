# una-rs

A Rust rewrite of the [UNA](https://github.com/unacms/UNA) community platform server, with its clients in `neo/`. It aims to match UNA's behavior for the core and the modules sites run, and to scale horizontally. It doesn't carry over the PHP code's architecture.

- **Stack:** tokio, axum, PostgreSQL through sqlx, OpenAPI 3.1 through utoipa.
- **Shape:** a modular monolith. Modules are compiled in and enabled per site at runtime.
- **API:** a versioned REST API at `/api/v1`, with cursor pagination and RFC 9457 problem documents for errors.
- **Plan:** [docs/rewrite-plan.md](docs/rewrite-plan.md) has the architecture, data model and milestones.
- **Where it stands:** the maintainers keep the development plan and its scorecard in notes of their own (`docs/private/`, not part of the repository).
- **A site of your own:** [docs/modules-outside-the-tree.md](docs/modules-outside-the-tree.md) says how a client project adds its modules without forking; [examples/site](examples/site) is one, built in CI.
- **Releases:** `0.n` versions are previews; the API changes between them as `docs/api-changelog.md` records.

## Status

| Milestone | State |
|---|---|
| M0 Foundation | Done: workspace, config, telemetry, ids, cursors, database pools, migrations, outbox, job queue, cron, settings, i18n, HTTP stack, OpenAPI, CI |
| M1 Identity | Done: accounts, argon2id passwords with UNA hash upgrade, cookie and bearer sessions, CSRF, email verification, password reset, TOTP two-factor with recovery codes, rate limits, profiles, roles, permissions and quotas |
| M2 Social core | Done: follows, friends, blocks, mutes; one visibility policy as Rust and SQL, checked against each other; comments, reactions, votes, favorites, reports, views, featuring, tags, mentions; uploads with image variants and signed URLs; coalesced notifications; WebSocket push; search |
| M3 Posts | Done: drafts, scheduling, moderation, anonymous posts, sanitized rich text, covers and attachments, categories, revisions, reading time, five browse orders; plus the admin API Studio builds on |
| M4 Groups | Done: public, closed and secret groups; open, approval and invite-only joining; owner, admin, moderator and member roles; bans; invitations and invite links; posting into groups checked on submit; group content filtered by the shared visibility rule |
| M5 Discussions | Done: categories in a tree, each optionally limited to some roles; pinning, locking, resolving with an answer; last reply kept in step with replies; subscriptions that notify; read positions and unread counts; discussions in groups |
| M6 Timeline | Done: activities from posts, discussions and feed posts; reposts; home inboxes written on post, with large accounts and groups read on demand; public, hot, For You and profile or group feeds; pinned, sticky and promoted activities; mutes and blocks applied; live hints over WebSocket |
| M7 Layout and admin | Done: pages, blocks and menus with role and platform filters; block types and forms declared by modules; `/layout/resolve` returns each block's first page of data in one round trip; form schemas from the request types; page and menu editing for Studio, checked and audited; one moderation queue for every kind of content |
| M8 Migration and scale | Done: `una import` brings over a UNA site's languages, accounts (with their passwords), profiles, roles, follows, friends, groups and members, categories, posts, discussions, comments, reactions and timeline activity, the files of profiles, posts, discussions and timeline posts, notification settings (the site's defaults, members' choices and the accounts' email switches), re-runnably and with a report that accounts for every row; `una seed` generates skewed synthetic data; k6 scenarios and an ab check; measurements in `load/results.md` |
| M9 NEO adapter | Done: `neo/` holds NEO web and native with `NEO_BACKEND=una-rs`, and a generated TypeScript client (`neo/packages/una-rs-client`) |
| M10 Studio | First cut: `neo/apps/studio` with dashboard, designer, settings, modules, permissions, pages, menus, moderation, accounts, audit and agents. No forms builder, strings or email templates yet |
| M11 NEO on una-rs | In progress: pages, forms, the account menu, search, messages and offline writes run on una-rs; parts of the page envelope and the messenger are still translated into UNA's shapes |
| More modules | First cuts of photos, videos, files, albums, events, invitations, messages and agents |

## Quick start

You need Docker and Rust. The toolchain version is pinned in `rust-toolchain.toml` and installed automatically by rustup.

```bash
docker compose up -d --wait
```

```bash
cp .env.example .env
```

```bash
cargo run -p una -- migrate
```

```bash
cargo run -p una -- serve --with-worker
```

Then open:

- `http://localhost:8080/docs` for the interactive API reference (outside production only)
- `http://localhost:8080/api/v1/openapi.json` for the OpenAPI document
- `http://localhost:8080/healthz` and `http://localhost:8080/readyz` for the health probes
- `http://127.0.0.1:9464/metrics` for Prometheus metrics (on the admin listener only); [docs/operations.md](docs/operations.md) lists them

## The image

```bash
docker build --build-arg UNA_BUILD_COMMIT=$(git rev-parse HEAD) -t una .
```

One image runs `serve`, `worker` and `migrate`, with ffmpeg for video and a user that isn't root. [docs/operations.md](docs/operations.md#the-image) says how to configure it and where it keeps files. It isn't published anywhere yet.

## Commands

| Command | What it does |
|---|---|
| `una serve [--with-worker] [--migrate]` | HTTP API, optionally with background work in the same process |
| `una worker` | Jobs, event dispatch and the cron scheduler |
| `una migrate` | Applies pending migrations over a connection of its own, without the statement timeout requests have ([docs/upgrade.md](docs/upgrade.md)). Servers refuse to start while any are pending. |
| `una migrate --status` | Lists every migration as applied, pending, failed, changed since it was applied or unknown to this binary, and any invalid index. Changes nothing; exits non-zero unless the database is at this binary's schema. |
| `una migrate --dry-run` | Prints the migrations a run would apply, in order, and whether each runs in a transaction. Changes nothing. |
| `una openapi [--out openapi.json]` | Writes the OpenAPI document. No database needed. |
| `una admin grant-role <email> <role> [--verify-email]` | Gives an account a member role, for example `moderator` |
| `una admin revoke-role <email> <role>` | Takes a role away |
| `una admin grant-studio-role <email> <role> [--verify-email]` | Gives an account a Studio role, for example the first `owner`, or a new one when no owner can be reached |
| `una admin revoke-studio-role <email> <role>` | Takes a Studio role away; the site's last owner keeps theirs |
| `una import --source mysql://… [--files <storage>] [--full] [--json]` | Imports a UNA site's database; safe to run again, and later runs bring over only what changed. `--files` is UNA's `storage/` directory, for the files of photos, videos, files and albums, and the pictures, covers and attachments of profiles, posts, discussions and timeline posts; a run without it leaves those out, and a later run with it brings them. See [parity/](parity/README.md) and [what isn't imported](parity/EXPECTED_DIFFS.md#not-imported). |
| `una seed [--people N --follows N --posts N --groups N]` | Fills an empty database with synthetic data for load tests ([load/](load/README.md)) |

Configuration is layered: compiled defaults, then `una.toml` (or the file named by `--config` or `UNA_CONFIG`), then environment variables such as `UNA_DATABASE__URL` or `UNA_HTTP__BIND`. [una.example.toml](una.example.toml) lists every key with its default and what it does, and [una.production.example.toml](una.production.example.toml) is a production site's file. A test (`bin/una/tests/example_config.rs`) fails when a key is in the code and not in the example, or the reverse.

## Layout

```
bin/una/          the binary and the list of compiled-in modules
crates/una-core/  ids, cursors, clock, domain errors
crates/una-db/    pools and embedded migrations
crates/una-kernel module system, config, outbox, jobs, cron, settings, i18n, HTTP errors
crates/una-api/   app assembly, middleware, OpenAPI document, system module
crates/una-acl/   roles, permission grants, quotas
crates/una-mail/  email transports and the localized send job
crates/una-identity/ accounts, sign-in, sessions, 2FA, profiles, the Viewer extractor
crates/una-{graph,content,social,media,notify,realtime,search,admin}/ the social core and admin API
crates/una-{layout,importer,testkit}/ pages, blocks and menus; the UNA importer; the test app
modules/          feature modules: posts, groups, discussions, timeline, events, files (photos, videos, files),
                  albums, invites, messages, agents
neo/              the clients: NEO web (apps/next) and native (apps/expo), Studio (apps/studio), the generated client
migrations/       one ordered directory of SQL migrations for every module
.sqlx/            offline query data for compile-time checked SQL
```

## Development

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

Tests need the compose Postgres: each `#[sqlx::test]` gets its own throwaway database. After changing SQL in `query!` macros, refresh the offline data:

```bash
scripts/sqlx-prepare.sh
```

After changing routes or schemas, regenerate the OpenAPI document. CI fails when it is stale.

```bash
cargo run -p una -- openapi
```
