# Architecture

How una-rs is built. [AGENTS.md](../AGENTS.md) has the rules a change follows, [decisions.md](decisions.md) why things are as they are, and [rewrite-plan.md](rewrite-plan.md) what is left to build.

una-rs is a modular monolith in Rust: one binary, `una`, over one PostgreSQL database. Modules are crates compiled in and enabled per site at runtime. `una serve` answers HTTP and the WebSocket, `una worker` runs jobs, events and the schedule, and `una serve --with-worker` does both in one process. Several of each can run against the same database; they share nothing in memory and tell each other of changes through Postgres. Postgres is the only service it requires. Valkey is optional, for realtime messages between servers, and uploads are kept on disk or in an S3 bucket.

It is built on axum 0.8 and tokio, sqlx 0.9 without an ORM, utoipa for the OpenAPI document, `object_store` for files, lettre for mail, OpenTelemetry for traces and Prometheus for metrics. CI and the compose file run PostgreSQL 18. Load tests use k6, and cargo-deny checks the dependencies.

## Crates, from the bottom up

A crate uses only crates above it in this table; modules may also use each other.

| Layer | Crate | What it holds |
|---|---|---|
| Base | `una-core` | Ids, cursors, the clock, errors, body validation |
| | `una-db` | The connection pools and the platform's migrations |
| | `una-kernel` | The `Module` trait and its registry, configuration, settings, translations, the outbox, jobs, cron, workflows, caches, HTTP errors and extractors, metrics |
| Who | `una-mail` | Sending email, and its templates |
| | `una-acl` | Roles, permissions, quotas, elevations, the audit log |
| | `una-identity` | Accounts, sign-in, sessions, two-factor, sign-in providers, OAuth clients, profiles, the `Viewer` extractor |
| | `una-realtime` | The WebSocket, topics, the change stream |
| | `una-graph` | Follows, friends, blocks, mutes |
| | `una-admin` | The admin API Studio uses for settings, modules, roles and the audit log, and the checks an admin's change passes |
| Content | `una-content` | The `content` row every item has, audiences, the visibility rule, feed cards |
| | `una-media` | Uploads, storage, image variants, video transcoding, signed URLs |
| | `una-social` | Comments, reactions, votes, favorites, reports, polls, link previews, and what content kinds share (`una_social::kind`) |
| | `una-notify` | Notifications in the app, by email and by push |
| | `una-search` | Full-text search and finding people |
| | `una-fields` | A site's profile fields |
| | `una-types` | Content types defined as data, over one table |
| | `una-layout` | Pages, blocks, menus, forms |
| | `una-export` | Members' data exports |
| | `una-web` | The web app's files, guests' pages as HTML, sitemaps, CDN purges |
| Modules | `modules/*` | Features a site can turn off (below) |
| Assembly | `una-importer` | Reads a UNA site's database, for `una import` |
| | `una-api` | The HTTP application, its middleware, the OpenAPI document |
| | `una-server` | The commands, the run loop, the lists of modules |
| | `bin/una` | The standard modules, with `seed` and `import` |
| Tests | `una-testkit` | `TestApp` and the guardrails; a crate's tests may use it, or a crate below their own |

`una-sync-core`, `una-sync-sqlite`, `una-sync-wasm`, `una-sync-ffi` and `una-sync-host` are the clients' offline store ([web-offline.md](web-offline.md)). The server doesn't use them.

The modules are posts, groups, discussions, timeline, events, albums, invites, contact, messages, threads, agents, payments, workspaces, and files, whose crate has three: photos, videos and files.

## Modules

A module implements `una_kernel::Module`:

- `manifest()`: its name, version, whether it is core, and the modules it depends on;
- `register(&mut Registrar)`: everything it has;
- `migrations()`: its own migrations, for a module outside this repository.

`Registrar` takes routes, jobs, workflows, cron entries, event subscribers, configuration, settings, translations, permissions, notification kinds, block types, forms, sync types, problem codes, metrics and extensions. Nothing is loaded by name at runtime.

`Registry::build` runs at startup and refuses a set of modules that can't work: a missing dependency, a module that reads another's extension nobody provides, two routes with one method and path, a job, cron entry or permission named outside its module.

`una_server::platform_modules()` are the modules every binary has and `standard_modules()` adds the rest, each behind a Cargo feature. `ModuleSet` puts together another list. A core module can't be turned off; the others (those in `modules/`, and search) are turned on and off in Studio, and the choice is in the `modules` table.

A site's own modules live in its own repository, in a binary that passes its own list to `una_server::main` ([modules-outside-the-tree.md](modules-outside-the-tree.md), [examples/site](../examples/site)).

## A request

`una-api` puts every module's routes under `/api/v1` and wraps them in one middleware stack: request ids, traces, limits on body size, time and requests at once, compression, CORS, a check of the origin on writes, and conditional answers (`ETag`).

- Handlers take who is asking as an argument: `Viewer` for a signed-in account, `MaybeViewer` when guests may call. There are no globals.
- A web session is an HttpOnly cookie with a CSRF check on writes; other clients send the session's token as a bearer. Tokens are stored as hashes. The active profile belongs to the session.
- Bodies check themselves (`Valid<T>`) before the handler runs. Errors are RFC 9457 problem documents with a stable `code`; clients word them.
- Lists are `Page<T>` with a keyset cursor, never an offset.
- A signed-in write sent with an `Idempotency-Key` is done once; the answer is kept for a week by default ([operations.md](operations.md#idempotency-keys)).
- Reads may use the replica (`database.read_url`); every write, and every job, reads the primary.

The OpenAPI 3.1 document is generated from the handlers and committed as [openapi.json](../openapi.json). CI fails when it is stale or breaks a client of the last release without saying so ([api-versioning.md](api-versioning.md)).

## Data

**Ids** (`una_core::Id`) are 63-bit integers ordered by time: 42 bits of milliseconds since 2000, 9 of node, 12 of sequence. They are strings in JSON. A process claims its node id in `node_claims` ([operations.md](operations.md#node-ids)).

**People.** An `accounts` row signs in; it has one or more `profiles`, and a request acts as the session's active one. A profile is a person, an organization or a group. Member roles are on profiles (`profile_roles`), or on the account when they hold whichever profile acts (`account_roles`). Studio roles are on accounts (`account_studio_roles`) and are separate: no member role opens Studio ([access-model.md](access-model.md)).

**Relations.** `follows`, `friend_requests`, `friendships`, `blocks` and `mutes`, between profiles.

**Content.** Every item is a row in `content`, whatever its kind: author, context (the group it is in), audience, state, moderation, dates. Its kind's table shares the id: `posts`, `discussions`, `events`, `file_items`, `albums`, `feed_posts`, `comments`, `type_items`, `thread_messages`. So comments, reactions, votes, favorites and tags reference one table with real foreign keys, whatever the kind, and a comment takes reactions like any item. A report names its subject by type and id instead, since people, groups and messages can be reported too.

- `state` (draft, scheduled, processing, published, hidden, deleted) and `moderation` (approved, pending, rejected) are separate.
- Counters are in `content_stats`, so counting doesn't rewrite the item. Search text is in `content_search`.
- `media` holds uploads with their variants. One not attached to anything expires.

**Groups.** A group is a profile with a `groups` row and `group_members` (owner, admin, moderator, member; active, invited, pending, banned).

**Migrations** are SQL files in `migrations/`, applied by `una migrate`. A server refuses to start while any are pending ([upgrade.md](upgrade.md)). Queries are checked against the schema at compile time, from `.sqlx/`.

## Who sees what

One rule decides whether a viewer may see an item. It is written twice in `crates/una-content/src/visibility.rs`: `push_visible` as SQL, for lists (`push_visible_by_id` for an item opened by id), and `can_view` in Rust, for an item already loaded. A test builds random graphs and checks that the two agree on every item for every viewer.

1. A deleted item is seen by nobody.
2. An author sees their own, whichever of their profiles acts.
3. Anyone else sees only published and approved items.
4. A block in either direction hides an author's items, except anonymous ones, which would otherwise tell who wrote them.
5. An item limited to some roles needs one of them.
6. Then the audience: `public`; `members`; `followers` (friends too); `friends`; `context`, the group's members; `private`; or `selected`, the friends and roles the author picked.

An item can be behind a gate instead: `content.gate` names it, and the module that installed the gate (`una_content::Gate`) says who may read, for all the items of one place at once. The gate answers in the audience's place, after rules 1 to 5, wherever an item is asked for by its id (`push_visible_by_id`): opening it, reacting to it, saving or reporting it, being notified of it. It also names the group whose moderators moderate the item. Lists over every kind (feeds, search, tags, favorites) never show one, even to its author; its module lists its own. The database holds such an item to the audience `private`, in no group and without comments, so code that doesn't know of gates shows it to nobody else.

Lists have no exception for staff. Opened by id, `una_content::visible` lets some staff further: holders of `content.view_unpublished` see items that are scheduled, waiting for review or rejected, when their audience includes them; moderators see reported ones; and `content.view_private` opens the rest through an elevation, with a reason and an end. The last two are recorded in the audit log.

Actions are checked by permission, never by a role's name. Modules declare permissions with the roles that hold them by default, and a site changes that per role. A permission may have a quota.

## Feeds

`modules/timeline` keeps an `activities` row for each item posted or reposted.

- **Home** is written ahead. A job copies a new activity into `feed_inbox` for the author's followers and the group's members. An author or group above `fan_out_limit` (10,000) is read on demand and merged in; people away for `dormant_days` (30) are skipped, and their inbox is rebuilt when they return. The inbox goes back `inbox_days` (30).
- **Public, profile and group feeds** are one keyset query each.
- **Hot** is scored every five minutes over the last 48 hours.
- **For You** is what a `FeedRanker` makes of home and hot. The one built in takes two from home, then one from hot.
- Every feed applies the visibility rule when it is read, so a change of audience or a block takes effect at once. The feeds not about one profile or group leave out whom the viewer muted.

What every viewer sees the same way about an item is kept ready in `content_docs`, built from the kind's `CardSource`. Triggers raise the document's version when any row it shows changes, and a feed uses a document only at the current version. What differs per viewer (their reaction, what they may do) is read once for the page.

A page costs a fixed number of queries however long it is. `bin/una/tests/guardrails.rs` holds every list route to a budget.

## What happens after a write

- **Events.** A change others react to calls `una_kernel::publish` in its own transaction, which writes a row to `outbox`. The worker turns it into one job per subscriber. Subscribers react; they can't veto or alter the change. Delivery is at least once, so each is idempotent.
- **Jobs** are rows in `jobs`, taken with `FOR UPDATE SKIP LOCKED` under a lease, retried with backoff and kept as dead after the last attempt. A lease belongs to one run: one that loses it, because another worker has the job or the database can't be reached to renew it, is stopped, and the job runs again. `una jobs` and Studio show and retry them.
- **Cron** runs on one worker, the one holding a Postgres advisory lock, and only adds jobs.
- **Workflows** are jobs of several steps that are recorded as they finish, and can wait for a time, an event or an approval. A workflow whose job dies has failed, and goes on from the step it had come to when that job is retried.
- **Notifications** are written when their event happens and gathered while unread. Each kind goes out on the channels it offers (in the app, email, push), as the site and the recipient chose.

## Caches

Each process keeps sessions, cards, settings, permissions and pages in memory, and hears over `LISTEN/NOTIFY` when they change. For rows such as sessions, items, profiles, permissions and pages, database triggers send that, so any write is covered, SQL run by hand included. Settings and which modules are on are announced by the code that writes them: after changing those with SQL, restart the servers. Caches are filled from the primary. Rate limits and the views already counted are unlogged Postgres tables.

## Realtime and sync

A client asks `POST /sync` with its cursor and the versions it holds, and is told what changed for its viewer, including what it may no longer see. The WebSocket at `/realtime` carries the same answers as they happen, for items a client says it holds. A client may also subscribe to topics, each with its own check of who may, such as Studio's queues. Each kind of thing clients keep has a `SyncSource`. The design is in [sync-design.md](sync-design.md), and the messages in [realtime.asyncapi.yaml](realtime.asyncapi.yaml).

Messages between servers go over Postgres `NOTIFY`, or Valkey when `[realtime] valkey_url` is set.

## Pages

Pages, blocks and menus are data an operator edits in Studio. A page is an address, a layout and blocks in its cells; a block is a type a module registered, with parameters. `GET /layout/resolve` answers a page with each block's first data, read through the API's own routes as the same viewer. `GET /forms/{name}` answers a form's fields, made from the request type of the endpoint it posts to. Words are in catalogs per module and language (`GET /i18n`).

`una-web` serves the web app on the API's origin: its built files, and for guests the public pages as HTML rendered from the same data, with meta tags, a sitemap and cache tags a CDN can be purged by ([web-public.md](web-public.md)).

## Clients

| Folder | What it is |
|---|---|
| `web/` | The web app: Solid 2, built to static files that una-rs serves, with Studio as a section of it. The signed-in app keeps an offline store: the Rust sync core with SQLite, in a worker ([web-offline.md](web-offline.md)). It answers the pages in `[web] member_routes` and can send members to another client for the rest. |
| `neo/` | NEO for the web (Next.js) and native (Expo), a Studio of its own (`apps/studio`), and the generated TypeScript client `una-rs-client` ([neo/README.md](../neo/README.md)) |
| `desktop/` | The web app in a Tauri 2 window, with the sync core native; early ([desktop.md](desktop.md)) |
| `ios/`, `android/` | Native apps in SwiftUI and Compose; early ([ios/README.md](../ios/README.md), [android/README.md](../android/README.md)) |
| `api/` | Tools that check the document and generate clients from it ([api-clients.md](api-clients.md)) |

## Speed

The targets are in [rewrite-plan.md](rewrite-plan.md#performance-targets), what was measured in [load/results.md](../load/results.md), and how to measure in [load/README.md](../load/README.md).
