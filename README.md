# una-rs

A Rust rewrite of the [UNA](https://github.com/unacms/UNA) community platform server, with its web, native and desktop clients. It aims to match UNA's behavior for the core and the modules sites run, and to scale horizontally. It is a new generation of UNA, not a drop-in replacement: a site moves to it with the importer, and UNA's PHP modules and templates don't run on it.

- **Stack:** tokio, axum, PostgreSQL through sqlx, OpenAPI 3.1 through utoipa.
- **Shape:** a modular monolith. Modules are compiled in and enabled per site at runtime ([docs/architecture.md](docs/architecture.md)).
- **API:** a versioned REST API at `/api/v1`, with cursor pagination and RFC 9457 problem documents for errors.
- **Documentation:** [docs/README.md](docs/README.md) lists it by reader.
- **What is left:** [docs/rewrite-plan.md](docs/rewrite-plan.md) has the milestones and their state.
- **A site of your own:** [docs/modules-outside-the-tree.md](docs/modules-outside-the-tree.md) says how a client project adds its modules without forking; [examples/site](examples/site) is one, built in CI.
- **Releases:** `0.n` versions are previews; the API changes between them as [docs/api-changelog.md](docs/api-changelog.md) records.

## What's in it

- **People:** accounts, two-factor, sign-in providers, person and organization profiles with a site's own fields, roles, permissions and quotas
- **Relations:** follows, friends, blocks, mutes
- **Content:** posts, discussions, events, photos, videos, files, albums, and content types a site defines as data; drafts, scheduling, moderation, and one rule for who sees what
- **Around content:** comments, reactions, votes, favorites, polls, link previews, tags, mentions, reports, search
- **Groups:** public, closed and secret, with roles, invitations and bans
- **Timeline:** home, public, hot, For You, profile and group feeds, reposts, pinned and promoted items
- **Messages:** private and group conversations
- **Threads:** channels in a group, where every reply can be answered in turn and every edit is kept
- **Notifications:** in the app, by email and by push
- **AI agents** that act through the API as profiles of their own
- **Payments:** paid roles, one-off and by subscription, built against a fake of Stripe's API and not yet run in Stripe's test mode ([docs/payments.md](docs/payments.md))
- **Pages, menus and forms** an operator arranges in Studio, with settings, roles, moderation, languages and the audit log
- **Moving in:** an importer from a UNA database that can be run again ([what differs and what isn't imported](parity/EXPECTED_DIFFS.md))

The list compiled into `una` is `crates/una-server/src/modules.rs`.

## Clients

- `web/`: the web app, with Studio in it, which una-rs serves itself
- `neo/`: NEO for the web (Next.js) and native (Expo), and a Studio of its own ([neo/README.md](neo/README.md))
- `desktop/`: the web app as a Tauri app, early ([docs/desktop.md](docs/desktop.md))
- `ios/` and `android/`: native apps, early ([ios/README.md](ios/README.md), [android/README.md](android/README.md))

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

- `http://localhost:8080/docs` for the interactive API reference (outside production only); its viewer, one pinned release of [Scalar](https://github.com/scalar/scalar), comes from jsDelivr, so the page needs the internet
- `http://localhost:8080/api/v1/openapi.json` for the OpenAPI document
- `http://localhost:8080/healthz` and `http://localhost:8080/readyz` for the health probes
- `http://127.0.0.1:9464/metrics` for Prometheus metrics (on the admin listener only); [docs/operations.md](docs/operations.md) lists them

These commands run the API alone. To see the web app too, build it once and name the build when you serve; it is then at `http://localhost:8080`:

```bash
(cd web && npm ci && npm run build)
```

```bash
UNA_WEB__DIR=web/dist cargo run -p una -- serve --with-worker
```

[docs/operations.md](docs/operations.md#the-web-app) says how a release carries it.

## The image

```bash
docker build --build-arg UNA_BUILD_COMMIT=$(git rev-parse HEAD) -t una .
```

One image runs `serve`, `worker` and `migrate`, with ffmpeg for video and a user that isn't root. [docs/operations.md](docs/operations.md#the-image) says how to configure it and where it keeps files. It isn't published anywhere yet: the next release's tag is the first that will ([api-versioning.md](docs/api-versioning.md#making-a-release)).

## Commands

| Command | What it does |
|---|---|
| `una serve [--with-worker] [--migrate]` | The HTTP API, optionally with background work in the same process |
| `una worker` | Jobs, events and the cron schedule |
| `una migrate [--status \| --dry-run]` | Applies pending migrations, or says what is applied or would be. Servers refuse to start while any are pending. |
| `una upgrade --check` | Checks a database and configuration before moving to this version ([docs/upgrade.md](docs/upgrade.md)) |
| `una openapi [--out openapi.json]` | Writes the OpenAPI document. No database needed. |
| `una new site <dir>` | Starts a site of your own on una-rs |

`una --help` lists the rest, and [crates/una-server/README.md](crates/una-server/README.md) describes them. The first owner of a site is made with `una admin grant-studio-role <email> owner --verify-email`, and a UNA site is brought over with `una import` ([parity/README.md](parity/README.md)).

Configuration is layered: compiled defaults, then `una.toml` (or the file named by `--config` or `UNA_CONFIG`), then environment variables such as `UNA_DATABASE__URL` or `UNA_HTTP__BIND`. [una.example.toml](una.example.toml) lists every key with its default and what it does, and [una.production.example.toml](una.production.example.toml) is a production site's file. A test (`bin/una/tests/example_config.rs`) fails when a key is in the code and not in the example, or the reverse.

## Layout

```
bin/una/      the binary: the standard modules, with seed and import
crates/       the platform: kernel, identity, content, social, media, realtime, layout, the API, the
              commands, the importer, the test app, and the clients' offline store (una-sync-*)
modules/      feature modules: posts, groups, discussions, timeline, events, files (photos, videos, files),
              albums, invites, contact, messages, threads, agents, payments
migrations/   one ordered directory of SQL migrations for every module in this repository
.sqlx/        offline query data for compile-time checked SQL
openapi.json  the API's document, generated from the code
web/          the web app, with Studio
neo/          NEO for the web and native, its Studio, the generated TypeScript client
desktop/      the desktop app
ios/ android/ the native apps
api/          checks of openapi.json, and the Swift and Kotlin clients made from it
docs/         the documentation, listed in docs/README.md
examples/     a site built on una-rs
parity/       comparing with UNA, and what differs
load/         load tests and what they measured
fixtures/     databases of earlier releases, for the upgrade check
deploy/       Railway's image
scripts/      checks CI runs, and their local gate (verify.sh)
```

[docs/architecture.md](docs/architecture.md#crates-from-the-bottom-up) says what each crate holds.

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
