# UNA server rewrite in Rust (`una-rs`)

## Context

UNA's PHP server (`/Users/yasko/Projects/UNA`) works, but its architecture limits scale and safety:

- **Request model.** Every request loads all of `sys_options` and the whole alerts table, and it dispatches services by reflection from strings stored in DB rows. State lives in globals.
- **Database.** MyISAM, `sql_mode=''`, no transactions or foreign keys. Counters and quotas are updated by read-modify-write.
- **Privacy.** Visibility is packed into one varchar (`allow_view_to`: group id, `mlN` level or a negative context id). Most feeds filter privacy in PHP after the query, so pages come back short and N+1 queries pile up.
- **Timeline SQL.** Feeds are UNIONs of up to 9 parts with offset pagination. The slice table and the hot table are rebuilt by TRUNCATE.
- **Security.**
  - Passwords are hashed with `sha1(md5(pw).salt)`.
  - `mt_rand` generates session ids and tokens, and sessions are not rotated at login.
  - 2FA can be bypassed through the API.
  - CSRF checks are off in API mode, and many mutations are GETs.
  - Several "safe" services leak raw rows (`GetInfo`).
- **API contract.** RPC over `api.php?r=module/method` with untyped positional params, HTML inside JSON, no pagination standard, no versioning, and public unauthenticated socket channels.

**Goal:** a new Rust backend, `una-rs`, that matches UNA features for the **core** plus **Timeline, Posts, Groups and Discussions** (`bx_forum`), built for high concurrency and horizontal scale, and fixing these problems rather than porting them.

**Decisions:**

| Topic | Decision |
|---|---|
| Database | New PostgreSQL schema, plus a re-runnable incremental importer from UNA MariaDB |
| API | Versioned REST `/api/v1` with OpenAPI 3.1, and a generated TypeScript client for NEO |
| Migration | Per-site cutover. PHP is used only for dev-time parity comparison, never as a live fallback |
| Pages | Keep server-driven pages, blocks and menus, rebuilt as typed descriptors that NEO renders generically |
| Location | Separate sibling repo `/Users/yasko/Projects/una-rs`; the UNA repo stays a read-only reference |

## Tech stack

- **Runtime and HTTP:** Rust stable (edition 2024), tokio, axum 0.8, tower and tower-http (trace, request-id, CORS, compression, timeouts, body limits, concurrency limits).
- **Database:** Postgres 17+ through `sqlx` (compile-time checked queries, offline mode in CI, migrations in `migrations/`). No ORM. Separate primary and read-replica pools; PgBouncer-compatible.
- **Cache, pub/sub and rate limits:** Redis/Valkey through `fred` (realtime between servers uses it since slice 5 of the sync design; caches and rate limits still don't).
- **API contract:** `utoipa` and `utoipa-axum` generate OpenAPI 3.1, served with a Scalar UI in dev. Validation with `garde`. Errors are RFC 9457 `application/problem+json`.
- **Security libraries:**
  - `argon2` (argon2id) for passwords and `rand`/`getrandom` for every token.
  - `totp-rs` for 2FA.
  - `ammonia` for HTML sanitizing.
  - An SSRF-guarded `reqwest` for link previews and OAuth provider calls.
- **Jobs:** Postgres-backed queue (`FOR UPDATE SKIP LOCKED`) plus a transactional outbox. The cron leader is chosen with `pg_try_advisory_lock`.
- **Media:**
  - `object_store` for S3, GCS, Azure or local disk.
  - `image` + `fast_image_resize` produce WebP/AVIF variants and strip EXIF.
  - ffmpeg runs as a subprocess in the worker.
- **Email and push:** `lettre` (async SMTP) with `minijinja` templates. Push goes through a `PushProvider` trait (FCM v1, APNs, OneSignal adapter).
- **Observability:** `tracing` (JSON logs), OpenTelemetry OTLP traces, Prometheus metrics, `/healthz` and `/readyz`.
- **Tests and tooling:** `sqlx::test` (a database per test), `insta` snapshots, `proptest`, `goose` or k6 load tests, `cargo-deny` and `cargo-audit`.

## Architecture: modular monolith, compile-time modules

There is no dynamic class loading from DB rows. Modules are Rust crates, registered at compile time and enabled per site at runtime through the `modules` table.

```
una-rs/
  Cargo.toml                 # workspace; one binary `una` with subcommands
  bin/una/                   # serve | worker | migrate | import | seed | openapi
  crates/
    una-core/      # ids (time-ordered i64), Viewer/Actor, errors, cursor pagination, clock, Audience
    una-db/        # pools (rw/ro), tx helpers, migration runner, test fixtures
    una-kernel/    # Module trait + registry, outbox/event bus, job queue, cron, settings registry, i18n
    una-auth/      # accounts, sessions, passwords, 2FA, email verify, password reset, rate limits, CSRF
    una-profiles/  # profiles (person/org/group-as-context), active profile, follows/friends/blocks/mutes
    una-acl/       # roles, permissions, quotas, Policy engine (authorize(actor, action, resource))
    una-privacy/   # visibility policy: can_view() + equivalent SQL predicate builder
    una-social/    # comments, reactions, votes, favorites, reports, views, featured, tags, mentions, labels, categories, polls, link previews
    una-media/     # upload sessions, storage, image variants, video transcode jobs, signed URLs
    una-notify/    # in-app notifications, email queue, push
    una-realtime/  # WebSocket gateway with authorized channels, Redis fan-out across nodes
    una-layout/    # pages, blocks, menus (typed server-driven UI), page resolution
    una-search/    # Postgres FTS + pg_trgm behind a SearchIndex trait
    una-api/       # axum app: routers from modules, extractors (Viewer, Idempotency-Key), middleware, OpenAPI assembly
    una-importer/  # MariaDB → Postgres (sqlx mysql), PHP unserialize, id maps, checksums
    modules/
      posts/  groups/  discussions/  timeline/
  migrations/  openapi.json (committed, CI-diffed)  docker-compose.yml (postgres, redis, minio, mailpit)
  parity/      # scenario harness comparing PHP api.php vs una-rs results
  neo/         # the clients (yarn workspace, copied from UNA's neo/ with its history)
    apps/next  apps/expo   # NEO web and native
    apps/studio            # Studio, the admin app (M10)
    packages/app           # NEO's shared code
    packages/una-rs-client # API types generated from openapi.json
```

Each module crate implements `trait Module`, which declares:
- its manifest: name, version, dependencies;
- its routes, migrations and settings struct (typed, with defaults and validation);
- its permissions and their default role grants;
- its event subscribers, jobs and cron entries;
- its block types for the layout system;
- a `ContentType` implementation for each content kind it owns, which tells the generic layer how to hydrate a card, its policy hooks, and its search document.

**Replacements for UNA patterns:**

| UNA pattern | `una-rs` replacement |
|---|---|
| `sys_alerts` with synchronous handlers and by-reference overrides | Typed domain events written to `outbox` in the same transaction, dispatched by the worker to idempotent subscribers (at least once). Policy hooks become explicit traits such as `ContentType` and `PolicyExtension`, not mutable event payloads. |
| `BxDolService::call` with string dispatch and memoized mutations | Plain Rust function calls between crates through service structs; HTTP only at the edge. |
| `sys_options` loaded on every request | Typed settings per module, stored as `settings(module, key, jsonb)`, held in an in-memory `ArcSwap` snapshot and invalidated through `LISTEN/NOTIFY`. |
| `sys_objects_*` registries holding raw SQL and class paths | Code-defined registries. The DB holds only admin-editable data: pages, menus, roles, categories, labels. |
| Forms that generate INSERT/UPDATE statements from UI definitions | Typed request DTOs per endpoint. `GET /forms/{name}` serves a form schema generated from the DTO plus UI hints, for NEO's generic form renderer. |
| A separate table set per module for votes, comments and the rest (about 30 tables per module) | One polymorphic `content` supertable that other tables reference through real foreign keys. |
| Request identity read from globals | An explicit `Viewer` extractor (account, active profile, roles, request id) passed down. |
| `mt_rand` everywhere | CSPRNG for every token, id seed and code. |

## Data model (PostgreSQL)

- **IDs and timestamps.**
  - IDs are time-ordered 63-bit integers in Snowflake layout (ms timestamp, node, sequence). The importer keeps old→new id maps so legacy URLs can redirect.
  - IDs appear in JSON as strings.
  - Timestamps are `timestamptz`, and strings are UTF-8 `text`/`citext` throughout.

**Identity and access**
- `accounts`: email (citext, unique), verified timestamp, phone, `password_hash`, `password_algo`.
  - `password_algo` is `argon2id` or `una_legacy`. A legacy hash is verified once and immediately rehashed with argon2id.
  - `status` enum and locale.
- `sessions`: `token_hash` (SHA-256 of a 256-bit token), `account_id`, **`active_profile_id`**, kind (web cookie or native bearer), IP, user agent, `last_seen`, `expires_at`, `revoked_at`.
  - The active profile moves from the account to the session, so devices no longer share it.
  - The token is rotated at login and on privilege change.
- `auth_tokens`: purpose enum, hash, expiry, `used_at`. Each token is single-use and checked against its scope. This replaces the scope-blind `sys_keys`.
- `totp_credentials` and `recovery_codes`. Login attempts are rate-limited in Redis by IP and by account, with no permanent lockout flag.
- `profiles`: kind (person, organization or group), handle, display name, avatar and cover media, status, created by.
  - Per-kind tables `persons`, `organizations` and `groups` share its id.
  - Groups stay context profiles, as in UNA's sound core idea, but with typed membership.
- `roles` (no 31-level bitmask cap), `role_permissions` (permission, quota, quota period), `profile_roles` (starts, expires, source).
- `permission_usage`, decremented atomically: `UPDATE … WHERE used < quota RETURNING`.
- Graph tables:
  - `follows(follower, followee)` PK plus a reverse index;
  - `friend_requests`;
  - `friendships(a < b)`;
  - `blocks`;
  - `mutes(scope)`.

**Content (shared)**
- `content`:
  - Identity: `id`, `kind` (post, discussion, feed_post, comment), `author_id`, `show_as_anonymous`, `context_id` (FK to a group profile).
  - Visibility: `audience` (public, members, followers, friends, context, list, private), `audience_list_id`, and **`effective_audience`** (denormalized, used in SQL filters).
  - **Separate state enums:**
    - `state`: draft, scheduled, processing, published, hidden, deleted;
    - `moderation`: approved, pending, rejected.
    - This fixes UNA's overloaded `awaiting` status.
  - Dates and flags: `publish_at`, `published_at`, `featured_at`, `comments_enabled`.
  - Search: a `tsv` generated column.
  - Indexes are partial and composite on (author, published_at), (context, id) and (kind, id) where the item is published.
- `content_stats`: comments, reactions, reposts, views, favorites, reports, score up and score down. It is a separate row so hot counter updates don't churn `content`. Counters are atomic increments inside the same transaction as the track row.
- `content_reaction_counts(content_id, kind)` and `content_revisions`. Revisions are an edit history, which UNA does not have.
- `comments`: id FK to `content`, so comments get reactions and reports uniformly. Also `target_id`, `parent_id`, `root_id`, `depth`, `body_html`, `pinned_at`.
- `reactions(target, profile)` PK, so each profile has one reaction per target and likes are just a reaction kind. Also `votes(target, profile, ±1)`.
- `favorites` and `favorite_lists`; `reports` (unique per reporter and target, with a moderation status); `tags`/`content_tags`; `mentions`; `content_locations`; `labels` (a tree) and `content_labels`; module `categories`; `polls`, `poll_options` and `poll_votes` (unique per voter); `link_previews`/`content_links`.
- Views are deduplicated per viewer per day in Redis, with counts flushed periodically. There is no per-view row write.
- `media`: owner, kind, MIME (sniffed), size, dimensions or duration, storage key, state, variants (jsonb), `attached_to`, and `expires_at` for unattached uploads. This replaces ghosts.
- `content_media` links media to content with a role (cover, attachment, inline) and an order.

**Modules**
- **Posts.** `posts(id → content)`: title, summary, `body_html` (sanitized), `body_text`, cover, category, `reading_time_s` (new).
- **Groups.**
  - `groups(id → profiles)`: about text, `join_policy` (open, approval, invite), `visibility` (public, closed, secret), `post_policy`, category, member count.
  - `group_members(group, profile)`: `role` (owner, admin, moderator, member), `status` (pending, invited, active, banned), `joined_at`, `expires_at`.
  - `group_role_permissions`: overrides, replacing the serialized PHP in `sys_form_pre_values`.
  - `group_invitations`: hashed token, expiry, indexed.
- **Discussions.**
  - `discussions(id → content)`: title, body, category, `locked`, `pinned_at`, `resolvable`, `resolved_at`, `last_reply_{at,by,id}`, `reply_count`.
  - `discussion_categories` (a tree with role visibility).
  - `discussion_subscriptions`, which now actually deliver notifications.
  - `discussion_reads`, for unread tracking (new).
  - `text_comments` is dropped (it was O(n²)); comments are indexed for search separately.
- **Timeline.**
  - `activities`: actor, verb (posted, reposted…), `object_id → content`, `owner_id` (the timeline it belongs to), `context_id`, `effective_audience`, `pinned_at`, `sticky_at`, `promoted_at`, state.
  - Indexes on (owner, id desc), (actor, id desc) and (context, id desc), plus a partial public index.
  - `feed_inbox(profile_id, activity_id, actor_id, reason)`, hash-partitioned on `profile_id`.
  - `hot_scores(activity_id, score)`.
  - A repost is an activity with unique (actor, object).
- **Notifications (core).** `notifications(recipient, kind, actor, object, context, payload, read_at)`.
  - Fan-out on write with coalescing ("A and 5 others"); UNA fans out on read.
  - Also `notification_prefs` and `push_devices`.
- **Layout.**
  - `pages(uri, module, layout, access roles, meta)` and `page_blocks(page, cell, position, block jsonb, roles, platforms, enabled)`.
  - The `block` column is a serde-tagged enum validated in Rust.
  - `menus` and `menu_items`. Each item has a `target` jsonb: a route, a URL or an API action.

## Visibility and authorization

**Visibility**
- One policy, `una-privacy::can_view(&ViewerCtx, &ContentMeta) -> bool`, has an equivalent `visibility_predicate(&ViewerCtx)` that emits a SQL fragment with bind params:
  - always: author is the viewer, or the item is published and approved (moderators bypass);
  - `public`;
  - `members` for any member;
  - `followers` or `friends` through `EXISTS` on the graph;
  - `context` when `context_id` is one of the viewer's active memberships (`EXISTS` on `group_members`);
  - `list` through `EXISTS` on the list members;
  - always: exclude authors in a block relation in either direction.
- A proptest generates random social graphs and content and asserts that the SQL predicate and `can_view` agree.
- Feeds and browse lists filter in SQL. As a safety net, if a page comes back short after the final check, the query refills it. Pages are never short.
- **Group content.**
  - `effective_audience` is derived from the group's visibility when content is written: public group → public; closed or secret → context members.
  - A job recomputes it when a group changes visibility.
  - This replaces UNA's per-item recursive `check_space_privacy_for_profile` service calls.

**Authorization**
- `una-acl::authorize(actor, Action, Resource) -> Result<(), Denied { reason_code }>` combines, in this order:
  1. site role permissions and quotas;
  2. group role permissions;
  3. ownership;
  4. moderator status.
- `Action` is a typed enum, and every write handler calls it.
- This replaces UNA's "0 or a localized error string" convention and its three copies of the context-admin logic.
- **Posting into a context** is re-checked on submit (`can_post_in(context)`). This closes the PHP gap where a crafted `allow_view_to=-gid` could post into a closed group.

## Feed architecture (Timeline at scale)

- **Home / following feed, hybrid fan-out:**
  1. An `ActivityCreated` event triggers a fan-out job. It batches `INSERT … SELECT` of `feed_inbox` rows for followers, plus members of the context when the post is in a group.
  2. Fan-out skips authors and groups above a threshold (about 10k followers; configurable) and accounts inactive for more than 30 days.
  3. On read, the inbox is merged with "pull" queries over the activities of the large accounts the viewer follows.
  4. Inactive users get their inbox rebuilt lazily on return.
  - Pagination is a keyset on `activity_id`. Inbox rows are trimmed to the last 1000 or 30 days.
  - Unfollow, block and leave-group trigger cleanup jobs.
- **Other feeds:** each is a single indexed keyset query; no UNION-of-9 and no offsets.
  - Profile timeline: `(owner_id, id)`.
  - Group feed: `(context_id, id)`.
  - Public: the partial public index.
- **Hot:** a score built from reactions, comments and reposts, decayed by age. It is recomputed incrementally by a debounced job on engagement events and pruned periodically. There is no TRUNCATE gap.
- **For You** (`feed_and_hot`): a `FeedRanker` trait interleaves inbox, hot and recommended items. The v1 ranker is deterministic interleaving; the trait is the extension point for ML or Jev-style ranking.
- **Pinned, sticky, promoted:** small separate queries on the first page only. Mutes are applied as `NOT EXISTS` on `mutes`.
- **Hydration:**
  - Content, profiles, stats, the viewer's reactions and media are batch-loaded per page, one query per kind (DataLoader style), so there is no N+1.
  - Hydrated cards are cached per item in Redis without viewer data, and viewer-specific overlays (my reaction, can-edit) are added on top. This lets the cache work in API mode, unlike UNA's item cache.
- **Realtime:** new activities are pushed through the WebSocket gateway to the owner, context and public channels the viewer is authorized for.

## API surface (`/api/v1`, OpenAPI-generated)

**Conventions**
- Lists are cursor-paginated, returning `{items, next_cursor}`, with a maximum `limit`.
- Clients get only DTO-whitelisted filters, so there is no client-controlled `moderator` or `status`.
- `ETag`/`If-None-Match` on GETs and `Idempotency-Key` on POST creates.
- Mutations use only POST, PATCH, PUT or DELETE.
- Rich text appears only in explicitly named `*_html` fields (sanitized). There is no other HTML in JSON.
- Anonymous posts never expose the real author.

**Auth**
- Web: HttpOnly, Secure, SameSite=Lax cookie, with CSRF protection by a double-submit header and an Origin check on unsafe methods.
- Native: `Authorization: Bearer` with an opaque session token.
- OAuth 2.1 (auth code + PKCE) for third parties comes later.
- Social login verifies provider tokens on the server. The PHP Google connector does not.

**Endpoints**

| Area | Endpoints |
|---|---|
| Auth | `POST /auth/{register,login,logout,2fa/verify,password/forgot,password/reset,email/verify}`, `GET/DELETE /auth/sessions`, `GET /me`, `PUT /me/active-profile` |
| Profiles and graph | `GET/PATCH /profiles/{id}`, `/profiles/{id}/{followers,following,friends}`, `POST/DELETE /profiles/{id}/{follow,friend-request,block,mute}` |
| Social | `/content/{id}/{comments,reactions,votes,favorite,report,view}`, `/comments/{id}`, `/polls/{id}/vote`, `/tags/{tag}` |
| Media | `POST /uploads` (presigned URL or direct), `POST /uploads/{id}/complete`, `GET /media/{id}` (signed variant URLs via HMAC with expiry, no DB write) |
| Posts | `GET/POST /posts`, `GET/PATCH/DELETE /posts/{id}`, with filters `author`, `context`, `category`, `sort=recent\|popular\|top\|updated\|featured` |
| Groups | CRUD `/groups`, `/groups/{id}/members` (join, leave, approve, role, ban), `/groups/{id}/invitations`, `/groups/{id}/feed` |
| Discussions | CRUD `/discussions`, `POST /discussions/{id}/{lock,pin,resolve}` (and their reverses), `/discussions/{id}/subscription`, `/discussions/categories`, unread counts |
| Timeline | `GET /feeds/{home,public,hot,for-you}`, `/profiles/{id}/timeline`, `POST /feed-posts`, `POST /activities/{id}/{repost,pin,stick,promote}` |
| Notifications | `GET /notifications`, `/notifications/unread-count`, `POST /notifications/read` |
| Layout | `GET /layout/resolve?path=…` (page, cells, typed blocks, each with its `data` endpoint and **inline first page**, so there's no second round trip; per-block errors don't break the page), `GET /layout/menus/{name}`, `GET /forms/{name}` |
| Realtime | `GET /realtime` (WebSocket; subscribe messages are authorized per channel; SSE fallback) |
| Admin | settings, modules, roles and permissions, moderation queue, pages and menus editing |
| i18n | `GET /i18n/{locale}/{namespace}` bundles. Strings are named-argument messages: defaults ship as per-module JSON, overrides live in the DB, and imported UNA `{0}` placeholders become `{arg0}`. |

## Importer and cutover (`una import`)

- Reads UNA MariaDB through `sqlx` (mysql) and parses PHP-serialized columns with a small dedicated parser. The affected columns are the timeline `content`, `labels`, `location`, role data and session data.
- Order:
  1. languages and settings for the ported modules
  2. accounts (legacy hash kept as `una_legacy`)
  3. profiles
  4. roles and memberships
  5. follows, friends and blocks
  6. media (storage keys reused, so files aren't copied when the bucket is shared)
  7. groups, members, roles and invites
  8. posts
  9. discussions and categories
  10. comments
  11. reactions, votes and counters
  12. timeline events → activities. Events from unported modules are skipped and reported.
  13. recent notifications
  14. pages, blocks and menus with `active_api=1` for core and the four modules, mapped through a `service-call → BlockType` table. Unknown blocks are logged.
- **Incremental:** each entity keeps a high-water mark on id or `changed`, and writes are idempotent upserts. It can run repeatedly until the cutover window closes.
- Prints per-entity counts, checksums and orphan reports.
- Sessions are not migrated. An optional bridge accepts a legacy `memberSession` once and exchanges it for a new session; otherwise users sign in again.
- **Cutover runbook:**
  1. freeze writes on PHP;
  2. final delta import;
  3. verification report;
  4. point the site at the una-rs deployment (API, NEO web, Studio);
  5. keep the PHP database read-only for rollback.

## Milestones

Each milestone ends with green CI (fmt, `clippy -D warnings`, tests, sqlx offline check, `openapi.json` diff, cargo-deny).

| Milestone | Scope |
|---|---|
| **M0 Foundation** | Workspace, `una` binary, config (env + figment), telemetry, health, error model, id generator, cursor type, rw/ro pools, migrations runner, outbox + job queue + cron, settings registry, i18n, OpenAPI pipeline, docker-compose, CI |
| **M1 Identity** | Accounts, sessions (cookie and bearer), argon2id with legacy rehash, register, login, logout, email verification, password reset, TOTP 2FA, rate limits, CSRF, email queue (lettre), profiles (person, org), active profile, roles, permissions, quotas, Policy engine |
| **M2 Social core** | Follows, friends, blocks, mutes; visibility policy, SQL predicate and proptests; comments, reactions, votes, favorites, reports, views, featured, tags, mentions, labels, categories, polls, link previews (SSRF-guarded); uploads, image variants and video jobs; notifications; realtime gateway; FTS search |
| **M3 Posts** | Full CRUD, scheduling, drafts, anonymous posting, covers and attachments, categories, browse sorts, revisions, reading time |
| **M4 Groups** | Group profiles, join policies, membership lifecycle, roles and overrides, invitations, bans, posting in context, effective-audience recompute |
| **M5 Discussions** | Categories, lock, pin, resolve, last reply, subscriptions with delivery, unread tracking |
| **M6 Timeline** | Activities from events of the other modules, feed posts, reposts, fan-out, all feed types, hot, For You, pin/stick/promote, mutes, live push |
| **M7 Layout and admin** | Pages, blocks, menus, typed block registry, `/layout/resolve`, form schemas, admin APIs |
| **M8 Migration and scale** | Importer, parity harness, `una seed` (synthetic data at 1M users and 50M activities), goose/k6 load tests, tuning |
| **M9 NEO pilot** | Done: generated client package (openapi-typescript + openapi-fetch) and an adapter that renders una-rs pages and lists through NEO's existing elements, behind `NEO_BACKEND=una-rs`. Proved the API carries NEO; superseded by M11. |
| **M10 Studio** | Done: a separate Next.js app in the una-rs monorepo (`neo/apps/studio`), on its own origin with a strict CSP, using the generated client. Covers settings (forms from each group's JSON Schema), modules, role permissions and quotas, the page and menu builders, moderation (reports and approvals) and the audit log. Admin changes need 2FA and a fresh confirmation of the password (and code) within ten minutes, and are audit-logged. |
| **M11 NEO on una-rs** | NEO reshaped to use una-rs natively (see Clients), in four slices: **1** read path, typed block data, avatars (done); **2** one viewer shape, actions (done); **3** forms from `/forms/{name}`, sign-up and two-factor sign-in, bearer sessions on native (done); **4** realtime, uploads, translation bundles (done), then a versioned client package and the rest of the M9 translation deleted. |
| **M12 Core gaps** | Done: polls on posts, feed posts and discussions; link previews; video transcoding; invitations and invite-only sign-up; a spam check on new content and sign-ups. Then M13 to M17, in [After M11](#after-m11-which-una-modules-next). |
| **M13 Media** | Done: photos, videos and files (three modules over one table, one item per upload) and albums of photos and videos, with the importer bringing their files, and NEO's lists, pages and upload forms. |
| **Deploy** | Before the first site moves: one-command deployment of una-rs, NEO web and Studio (images, compose, health checks, migrations as a release step), and a staging run on Linux with the M8 load tests. |
| **Later: NEO on PHP UNA** | Only if sites need one NEO for both backends during a long transition: an adapter that maps `api.php` onto NEO's una-rs data layer, the reverse of the M9 pilot. |

**Performance targets** (single Postgres primary plus a replica, at M8 data scale):
- feed page p99 < 50 ms;
- entity reads p99 < 15 ms;
- at least 10k rps per API node for cached reads.

## UNA files to port behavior from (reference only)

- **Permission chain:** `modules/base/general/classes/BxBaseModGeneralModule.php` (around lines 3509, 3585-3715, 3799).
- **Privacy:** `inc/classes/BxDolPrivacy.php` (`_check` around line 974) and `modules/base/groups/classes/BxBaseModGroupsPrivacy*.php`.
- **Timeline:** `modules/boonex/timeline/classes/BxTimelineDb.php` (feed types around lines 1017-1529, ordering around 930), `BxTimelineResponse.php`, `BxTimelineCronHot.php`, and `BxTimelineModule.php` (repost, pin, stick, promote around 5895-5995).
- **Groups:** `modules/base/groups/classes/BxBaseModGroupsModule.php` (membership around 591-722, roles around 2006-2168).
- **Discussions:** `modules/boonex/forum/classes/BxForumModule.php`, `BxForumCmts.php` and `BxForumAlertsResponse.php`.
- **Posts and text base:** `modules/base/text/classes/BxBaseModTextModule.php` and `BxBaseModGeneralFormEntry.php`.
- **Comments, votes, connections:** `inc/classes/BxDolCmts.php`, `BxDolVote*.php` and `BxDolConnection.php`.
- **Auth:** `inc/profiles.inc.php`, `template/scripts/BxBaseServiceLogin.php` and `BxBaseServiceAccount.php`.
- **Page API shape** (for the NEO adapter): `template/scripts/BxBasePage.php` (`getPageAPI` around line 528) and `neo/packages/app/components/elements/_map.js`.
- **Schemas:** `install/sql/system.sql` and `modules/boonex/{timeline,posts,groups,forum}/install/sql/{install,enable,enable-app}.sql`.
- **Behavior fixtures:** `tests/integration/{login,account,privacy,vote,cmts,page}/` and `tests/integration/modules/boonex/{timeline,forum}/`.

## Verification

- **Unit and integration tests:** per crate with `sqlx::test`, plus API tests that drive the axum `Router` in-process (`tower::ServiceExt::oneshot`) through full flows such as "register → verify → post into a closed group as a non-member → expect 403".
- **Property tests:** the visibility SQL and `can_view` must agree, and feed pagination must never repeat or skip an item under concurrent inserts.
- **Contract:** `openapi.json` snapshot diff in CI, and the generated TypeScript client must compile.
- **Parity harness** (`parity/`):
  - Seed identical scenarios into the UNA docker stack (`docker compose up` in `/Users/yasko/Projects/UNA`) and import them into `una-rs`.
  - Compare what each viewer sees (feeds, group visibility, discussion state) between `api.php` and `/api/v1`.
  - A list of intentional differences (the security fixes) is kept in `parity/EXPECTED_DIFFS.md`.
- **Load:** `una seed` dataset plus goose scenarios (feed scroll, posting, reacting, commenting), checked against the targets above, with `EXPLAIN ANALYZE` checks for the main queries.
- **End to end:** `docker compose up` (Postgres, Redis, MinIO, Mailpit), `una migrate`, `una serve`, `una worker`; exercise the flows through Scalar UI, then through NEO pointed at `una-rs` in M9.

## Clients

NEO is the client for una-rs, but reshaped for its API rather than translated into UNA's (the M9 pilot proved the API carries NEO; translating forever would hold una-rs to UNA's weakest contracts).

- **Where:** a copy of UNA's `neo/` lives in this repo under `neo/`, imported with its history, so una-rs and its clients ship and deploy together without touching the public UNA repository. Fixes from upstream NEO can still be pulled with `git subtree pull` until the two diverge too far to be worth it.
- **What stays:** NEO's shared web and native setup, design system, navigation, element and unit components, i18n, analytics, sounds, image pipeline, and the customization layer forks use. Server-driven pages stay too; una-rs keeps typed page and block descriptors for exactly this.
- **What changes (M11):** the data layer. Today about 98 of NEO's 852 code files call `api.php` directly and about 91 read UNA-shaped data. They move to a typed data layer over the generated client (pages, cursor lists, items, actions, forms, session, realtime, uploads), one component at a time, highest traffic first. Block kinds map to components directly; forms render from `/forms/{name}`; the client shows only modules the backend has enabled.
- **M11 in slices**, each shippable behind `NEO_BACKEND=una-rs` and replacing the M9 translation as it goes:
  1. *Read path:* the typed data layer (client for web and native, viewer, pages, cursor lists, items), una-rs pages rendered natively (layout cells and a block-kind registry instead of UNA page JSON), and typed cards for posts, discussions, activities, comments, profiles and groups. On una-rs: block kinds in the API document so block data is typed, and avatars and covers on profiles.
  2. *Actions:* one `viewer` shape on every item (what the viewer did and may do), then reacting, commenting and replying, reposting, posting (feed posts first), following, joining groups, subscribing to discussions.
  3. *Forms and accounts:* forms rendered from `/forms/{name}` (sign-up, sign-in with two-factor, profile editing, post and discussion editors), bearer sessions on native.
  4. *Live and media:* realtime over `/realtime`, uploads, translation bundles from `/i18n`, a versioned client package; the M9 translation (`lib/una-rs/page.ts`, `units.ts`) is deleted.
 If a long transition needs one NEO for both backends, an adapter maps `api.php` onto the una-rs data layer, so it can be deleted once sites move.
- **Studio:** its own app in the same workspace (`neo/apps/studio`), web only, on its own origin.

## After M11: which UNA modules next

Surveyed November 2026 from UNA's `modules/`: about 120 modules, of which una-rs has the core (identity for persons and organizations, roles, media, notifications, search, mail, realtime) and Timeline, Posts, Groups and Discussions. Most of the rest are thin variants of a few UNA base classes, so the order below follows what each one reuses and what it unlocks, not module size.

| Milestone | Modules | Why now | Builds on |
|---|---|---|---|
| **M12 Core gaps** (done) | polls (as an attachment any item can carry, plus `bx_polls` items), link previews, video transcoding, invites, a spam check on new content | Small, and every later module expects them: UNA's text modules all attach polls and link previews, and invites gate closed sites | `una-social`, `una-media`, the outbox |
| **M13 Media** (done) | photos, videos, files, albums | The file-family modules are one pattern over media una-rs already stores; albums are a text-family list of them. High use on community sites | Posts' content pattern, `una-media` variants |
| **M14 Events and spaces** | events, spaces, channels | All three are UNA group types (base/groups): membership, roles and privacy carry over from Groups. Events add time zones, RSVPs and reminders (cron plus `una-notify`); spaces nest groups; channels are groups bound to a hashtag (`una-social` tags) | Groups, Timeline fan-out |
| **M15 Messaging** | convos, then a new messenger | Private messages are the most asked-for feature missing from NEO on una-rs. Convos is small; UNA's messenger is 14k lines of PHP and 21k of JS with Jitsi calls, so it is redesigned on `una-realtime` (conversations, messages, read state, typing) and calls come later | `una-realtime`, notifications |
| **M16 Payments** | payment (carts, providers, subscriptions), stripe_connect, credits | Seven modules depend on payments, and so do paid membership levels and paid group joins. One provider (Stripe) first | `una-acl` quotas and roles |
| **M17 Paid content** | acl paid levels, donations, ads, market, jobs, courses and classes | Each is a text or group type plus prices, once payments exist | M16, Posts, Groups |

Also worth doing between milestones, each small: SSO sign-in as one OpenID Connect module rather than UNA's fifteen connect modules (Google, Facebook, Okta, Azure and others are configurations of it); reputation (points and levels from existing events); and the editorial content types that are a text-module copy each (glossary, reviews, resources, stories).

Not planned: themes and language packs (the client and the importer cover them), developer tools, the Dolphin and SocialEngine importers, and third-party integrations such as Xero, Mailchimp or Intercom until a site needs one.

## Out of scope for this phase

- The Studio UI until M10. Admin endpoints are added with each milestone.
- Every module beyond the four, including messenger, payments, events, AI agents and OAuth provider apps.
- Admin-defined custom profile fields. A jsonb plus schema design is planned for a later phase.
- Paid group roles: the schema keeps `expires_at`, but there is no payment flow.

## Execution setup (after approval)

1. Create `/Users/yasko/Projects/una-rs` and run `git init`.
2. Move this session there, keeping `/Users/yasko/Projects/UNA` as a read-only reference directory.
3. Start with M0. Milestones run in order (M3-M5 can overlap once M2 is done), each landing as its own commits.

## Decisions made during implementation

- **M0:** ids use a 2000-01-01 epoch (42-bit time, 9-bit node, 12-bit sequence) so imported content keeps its original order. All modules share one `migrations/` directory; disabling a module hides its routes but keeps its tables.
- **M1:** roles are assigned per account (`account_roles`), not per profile, so switching profiles never changes what a person may do. Rate limits for sign-in and similar low-volume actions use an unlogged Postgres table; Redis comes in when a hot path needs it. Unsafe requests from a foreign `Origin` are refused globally, which covers login CSRF. Group profiles are not served by the identity endpoints; the groups module will apply group privacy.
- **M2:** realtime messages travel through Postgres `NOTIFY` (8 KB payload cap, so messages are hints and clients fetch details); Redis pub/sub can replace it later behind the same `publish` call. Search uses Postgres full-text (`simple` configuration) and trigram profile lookup. Views are deduplicated in an unlogged table rather than Redis. Video is stored and served as uploaded; transcoding is still to do. Comment bodies are plain text.
- **Studio (decided after M2):** `una-rs` serves no HTML besides `/docs`; the PHP member UI is not rebuilt, so NEO web and native are the only member-facing apps. Studio is its own Next.js app in the NEO monorepo, on a separate origin with a strict CSP, rather than a section of NEO web. Each module exposes admin endpoints that return its settings' JSON Schema and values, so Studio renders forms without module-specific code. The `una admin` CLI stays the fallback for bootstrap and recovery.
- **M3:** feature modules live in `modules/` (core crates in `crates/`). The admin API (`una-admin`) shipped early: settings groups carry their JSON Schema, admin endpoints require 2FA by default, and every change lands in an audit log. Post bodies are sanitized with ammonia against a small allowlist; images go in attachments, not inline. Posting into groups is refused until M4.
- **M4:** group roles are a fixed ladder (owner > admin > moderator > member) instead of per-group permission overrides; nobody acts on a role equal to or above their own. Content in a public group may be public or site-members-only; in closed and secret groups it's members-only. Closing a group narrows existing content; opening it never widens it. Group moderators delete posts in their group; editing stays with authors and staff. Comments on group content follow the content's visibility; a members-only rule for commenting can come later.
- **M5:** replies are ordinary comments, so reactions, reports, mentions and search work on them unchanged; modules hook into comments through `CommentHooks` (refuse new ones, update their own rows in the comment's transaction). Content can be limited to roles (`content.allowed_roles`, part of the shared visibility rule): a discussion takes its category's limit, narrowed by every parent's, which also covers UNA's membership-level privacy. A limited category can't be deleted while it has discussions unless they're moved, so deleting never opens them up. Reading a discussion doesn't mark it read; clients call `PUT /discussions/{id}/read`. Locked discussions refuse replies from everyone, moderators included, until unlocked. Not yet ported: drafts, moderation of new discussions, and anonymous discussions.
- **M6:** activities copy no audience: feeds join each activity's item and apply the shared visibility rule, so edits, group changes and category limits take effect at once (the plan's denormalized `effective_audience` was dropped). Activities recorded from other modules' events take the event's id, so feeds keep publishing order however late the job runs. Home feeds are followers plus groups: friends who don't follow each other aren't included (UNA subscribes friends to each other). Fan-out skips followers for anonymous, private and members-only items; accounts or groups over `fan_out_limit` are marked and read on demand instead. Home feeds reach back `inbox_days` (30); older items are on profile timelines. Realtime hints carry no activity, since an inbox row doesn't mean the recipient may see it, and one `NOTIFY` addresses up to 250 profiles. Hot scores are recomputed every five minutes over a 48-hour window; scores moving between page loads can repeat or skip an item. Feed posts go on the author's own timeline or into a group; posting on another person's timeline, link previews and the hydrated-card cache (needs Redis) are still to do.
- **M7:** block types and forms are declared by modules on the `Registrar`, like settings; a block type is a GET endpoint plus a typed parameter struct, and a page row stores only the type name and parameters, checked against the struct on save (parameters named like the page's `{name}` segments come from the path). `/layout/resolve` fills blocks by calling those endpoints through the API router in-process with the already resolved viewer, at most 8 at a time, so a block shows exactly what its endpoint returns and a failing block carries its own error. The in-process router reaches handlers through a request extension, not `AppState`, because storing it in the state made a reference cycle that kept every state and its database pool alive. Form schemas are generated from the endpoint's own request type with utoipa, references moved to `$defs`. The plan's `GET /layout/menus/{name}` and `/forms/{name}` are as written; pages are edited by replacing a whole page or menu in one audited transaction. Pages and blocks are read from the database on each resolve; an in-memory cache with `LISTEN/NOTIFY` invalidation is still to do. The moderation queue lists pending items of every kind; decisions stay with each module's own endpoint so its events still fire.
- **M8:** the importer derives each imported row's id from its legacy id and creation time, with node ids 480 and up reserved for imports (servers refuse `node_id >= 480`), so re-runs produce the same ids and every write is an upsert; `import_ids` maps legacy ids for references, redirects and full-run deletions. Incremental runs read rows changed since the last run (`changed`, or the highest id where a table has no `changed`); `--full` also removes what the source no longer has. Imported content announces nothing (mentions are indexed without events, no notifications or emails), and activities within the home-feed window are queued for fan-out. Privacy una-rs can't express (selected friends, relations, custom) imports as private and is counted in the report; posts on another person's timeline move to the author's. The source side uses runtime queries since UNA's schema can't be checked at compile time. Not imported yet: media files, notifications, pages and menus, votes, favorites. `una seed` generates skewed synthetic data with set-based SQL (50k people and 2M follows in about five minutes on an M1 Max, most of it writing inboxes). On macOS, Docker Desktop's port forwarding to Postgres limits throughput to a few thousand queries a second, so load numbers are taken with the server inside the compose network; see `load/results.md`. Hydration lookups now run concurrently and the home feed's three sources are one query.
- **M9:** the NEO adapter translates rather than rewrites: una-rs pages and list pages become the UNA page JSON and units NEO's existing elements render, so NEO's layouts, list styles and caching work unchanged. It hooks in at three places (the page shell, `fetcher` and `proxy.js`), all switched off unless `NEO_BACKEND=una-rs`. Lists page by una-rs's cursor, which NEO's list helper now uses when a backend sends one. Sign-in goes through NEO's usual login form, answered by the adapter and submitted to `/api/v1/auth/login` with a cookie session; `proxy.js` forwards `/api/v1/*` on NEO's origin, so una-rs's session and CSRF cookies are first-party. una-rs must list NEO's origin as `http.app_url` (or in `cors_origins`) for its Origin check. Generating the TypeScript client exposed dangling `$ref`s in the OpenAPI document (fixed, with a test). Still on UNA in this mode: forms beyond sign-in, reactions, commenting and posting, messaging, uploads, and the native app; units for comments and notifications reuse the content card and want their own.
- **After M9, the client plan:** NEO moves into this repo (`neo/`) and is reshaped for una-rs natively (M11) instead of being translated into UNA's API shapes; a PHP UNA adapter is optional later work. Studio (M10) comes first, in the same workspace. Nothing about una-rs goes into the public UNA repository.
- **M10:** Studio is client-only: every page is a client component over the typed client, and the server half is the CSP proxy and the `/api/v1` rewrite to una-rs, so una-rs's session and CSRF cookies are first-party on Studio's origin (which una-rs must list in `cors_origins` or as `app_url`). Admin writes now call `require_admin_change`: on top of the admin permission and 2FA, the session must have confirmed its password (and code, with 2FA on) through `POST /me/confirm` within ten minutes, else `403 confirmation_required`; Studio asks and retries the change once. Moderation actions don't need the confirmation and aren't in the admin audit log. Forms render from JSON Schema with a JSON editor for shapes they don't know, so a module adding settings or block parameters needs no Studio change. Building it found six pairs of `ToSchema` types sharing a schema name (utoipa keeps one silently, so the other's routes were documented with the wrong shape); they now have module-prefixed names, and a test fails on any new clash. The client generator types bare `{"type": "object"}` as an unknown record instead of an empty one. After review, Studio took UNA Studio's shape: a launcher of apps instead of a sidebar, with every optional module as its own app (settings, permissions, block types and module-specific sections such as categories). To build those from data, settings groups and permissions now say which module declares them, and a permission key must start with its module's name or the server refuses to start. Not yet: a preview of reported items, approving pending discussions (only posts have a moderation endpoint), per-account role assignment (still the `una admin` CLI), and UNA's launcher edit mode (reordering and bookmarking apps per admin, which needs storage on the server).
- **M11, slice 1 (read path):** NEO keeps its chrome (header, tab bar, layout cells, the site menus, which now come from una-rs's `main` and `account` menus) and its design components, but no longer translates una-rs data into UNA's shapes. Each block of a resolved page is one `una_rs_block` element; a registry by block kind draws it with a typed component (`neo/packages/app/components/una-rs`), and lists page with React Query over the block's endpoint and cursor, through NEO's virtualized `UniList`. The API document lists every block kind with its endpoint (`x-una-blocks`), and the client generator turns that into `BlockData` / `TypedBlock`, so a block's data is the response type of the route it read; a test checks every listed endpoint is a documented GET. The layout module's own text and menu blocks are typed by hand in the client. Profiles have an avatar and a cover: an upload the account owns, claimed by `PUT /profiles/{id}/avatar` (or `cover`) in the media module, which stops it expiring and lets a replaced picture expire; profiles carry stable paths `/api/v1/images/{id}`, served publicly for active profiles with a day's cache, because signed URLs would change on every response and the identity crate can't sign them. Group avatars, feed post pages, category pages (`/layout/resolve` takes only the path, so it can't filter) and the native app wait for later slices. For You and Hot are empty for a member who follows nobody on data older than the hot window; the guest view falls back to public items, the member view doesn't yet.
- **M11, slice 2 (actions):** every item carries the same `viewer` (`una_social::ItemViewer`: the viewer's reaction, whether they saved it, and whether they may react, comment, edit and delete), absent for guests; posts lose their top-level `can_edit`, discussions keep their reading state next to it, comments get one, and feed items carry it on `object` while the activity keeps `reposted` and gains `can_repost`. `ViewerMarks` loads a page's reactions and favorites in two queries; each module decides edit and delete by its own rules, and comment pages ask the item's comment hook once, so a locked discussion closes replies. It is a hint for showing actions: in feeds, group moderators don't get a delete button yet, and the server still checks every change. NEO reacts, saves, reposts, comments and replies, deletes its own comments and feed posts, posts to its timeline, follows, joins and leaves groups and subscribes to discussions; toggles change at once and roll back when una-rs refuses, and the cached lists are patched so a card scrolled back shows the change. NEO's HTML atom decodes entities before rendering, which turned escaped text back into tags, so una-rs rich text skips that step (the client still sanitizes). Not yet: editing, the full reaction picker, quoting, media in posts, counts that follow a change made on another card, and the member count after joining.
- **M11, slice 3 (forms and accounts):** forms reach pages as a `layout.form` block, a regular block type of the layout module whose endpoint is `/forms/{name}`, so an edit page such as `/posts/{id}/edit` passes its `id` like any block parameter. Asked for with `id`, an edit form comes with the action filled in and the item's current `values`, read in-process as the viewer from the form's `source` route (by field name; `x_id` also reads `x.id`, `x_ids` the ids in `x`, and a hint can name another key, as posts' `status` reads `state`); `allowed` then also follows the item's `viewer.can_edit`, and an item the viewer can't read is a 404. Profiles have no viewer state, so their form reads `/profiles/{id}/editable`, which answers only the owner or staff. Request types put their serde defaults in the schema (`#[schema(default)]`) so forms show them, and the client generator keeps such fields optional. The starting site gains pages for signing in and up, the links una-rs emails (`/verify-email`, `/reset-password`), asking for a reset link, writing posts, discussions and groups, and editing posts, discussions and profiles, plus account menu entries; a site's own page at one of these paths is left alone. NEO draws every form with one renderer (`components/una-rs/form.tsx`) over its own form fields and react-hook-form, and sends only what changed on an edit and what was set on a new item, so una-rs's defaults apply; problems' field errors land on their fields, and codes are turned into text on the client. Sign-in continues to the two-factor form when una-rs asks for a code. On web una-rs's cookies are the session and a sign-in reloads the app; on native the bearer token from `client: native` is kept in the device's secure storage (`expo-secure-store`, so the app needs a native rebuild) and sent on every request. A member whose email isn't confirmed (on sites that require it) sees one screen that resends the link and, when the link is opened on that device, confirms it. Not yet: uploads in forms (cover, attachments), choosing a group to post in, group editing, and checking the native app on a device.
- **M11, slice 4 (live and media):** NEO uploads to `/uploads` (the picker on web and native, one request per file) and forms take media fields: a post's cover and attachments show from the device until una-rs has resized them, and a profile's edit page sets and clears its avatar and cover with their own requests. Image variants changed: the first size an image fits in is now the image itself, re-encoded without its metadata, so a small upload has a clean full-size copy, and a size that wasn't made is served as the largest one that was (the original only while processing). Next 16's image optimizer refuses local URLs with a query unless a pattern allows them, so NEO allows exactly the size queries on `/api/v1/images/*` and any query on the signed `/api/v1/files/**`. One WebSocket per app carries una-rs's hints (the bearer token as a header on native): the header's notification count follows `notification` and `notifications_read`, home feeds refetch on `feed.new`, the bell opens the notifications page, and seeing it marks them read. una-rs's catalog now has the layout module's titles and labels, and NEO uses it for page and block titles, menu labels and problem codes (`problem.<code>`); field error codes still show their English message. The sign-in dialog uses the una-rs form, so the M9 login translation is gone; the page envelope and menu mapping (`page.ts`) remain until NEO's layouts read una-rs pages directly. Not yet: a versioned client package, uploads in the feed composer, video and file attachments in forms, and posting into a group from its page.
- **M11, interface pass (NEO and Studio):** a review against accessibility, colour, typography and polish rules, with contrast measured from the tokens on the surfaces they sit on. In NEO, text colours got text roles: `text-primary` was a fill colour at 2.9:1 on a dark card, so text uses `text-accent-foreground`, and errors use a new `--destructive-text` (red text was 3.2:1 on a dark card); dark mode draws white on red fills. The focus ring is opaque, and lighter in dark (`accent-400`, 5.9:1 on a card). The switch's off track uses `control-border`. Headings, including the page header's title, announce as headings on native, selected buttons report `selected` there, icon-only native buttons are named like the JS ones rather than by their icon, and an icon button's count is part of its name. The web modal's content and backdrop are no longer unnamed buttons (they swallowed Enter on the links inside), sign-up's Terms and Privacy are real links, tooltips open on keyboard focus, the snackbar is announced, and the tab slide and switch honour Reduce Motion (`lib/hooks/use-reduced-motion.ts`). In Studio, component classes moved into Tailwind's components layer, so focus outlines show on buttons; dialogs are native `<dialog>`s that trap and restore focus (`lib/modal.ts`); fields label their control and link hints and errors; link, error and success colours reach 4.5:1; the theme is set before the first paint; there is a skip link and one `h1` per page. Checked in the browser on both, and on the iOS simulator signed out. Open items and what wasn't checked are in [interface-review.md](interface-review.md).
- **M12 (core gaps):** a poll is an attachment of any item (one per item, created with it or added by its author, deleted with it), as UNA's text modules attach them; standalone `bx_polls` items are a feed post with a poll and no text, and importing them waits for the importer's next pass. Votes are final, as in UNA; with hidden results the counts reach only people who voted, the author and staff, and who voted for what is never sent. Link previews come from the text every module already indexes: indexing records an item's links in its transaction and a job fetches each new URL once, shared by every item linking it. The fetcher allows only http(s) on ports 80 and 443, refuses any host that resolves to a private, loopback, link-local or otherwise non-public address, connects to the address it checked, checks each redirect again, and caps time and size; the page's image is stored as a resized copy and served from una-rs, so viewers never load third-party images. Comments get no previews. Videos are transcoded by ffmpeg in the worker into a 720p H.264/AAC MP4 with a poster; ffmpeg gets the demuxer of the sniffed type and only the `file` protocol, so an upload can't make it open other files or URLs. Without ffmpeg (or with `transcode_videos` off) videos are served as uploaded. Invitations are a module: single-use codes stored hashed and consumed in the sign-up transaction through a new identity hook (`SignupCheck`), not tied to the invited address; invite-only sites take requests, which staff approve (emailing an invitation) or reject in Studio; the inviter is notified and, as UNA's `automatically befriend` option did, becomes friends with the new member. The spam check is local and runs before an item is written: many links from a new account, the same text again within a day, or a blocked word either hold the item for moderators (`pending`) or refuse it (`403 spam`), by setting; staff are never checked, an edit can send an item back to review, held items announce nothing, and every decision is logged. Sign-ups from throwaway email domains (a built-in list plus the site's own) are refused, and sites can ask StopForumSpam, which sends the address and IP there. Held items of every kind are approved in one queue (`POST /moderation/content/{id}`), and modules that announce on approval (posts) do it through a moderation hook. Checks that ask other services never hold a request or a transaction: sign-ups ask DNS block lists about their IP (Spamhaus SBL by default, as in UNA), and a job right after an item is posted asks link block lists (SURBL by default) and Akismet when the configuration has a key, sending the item to review on a positive answer; the throwaway-domain list is refreshed weekly from the public list UNA uses. The importer brings polls (the first per item; counts recomputed from one vote per voter), link previews (UNA's title and text, no picture until media files are imported, nothing fetched) and invitations (codes stored hashed so links already sent still work; UNA's reusable links become single-use) with requests. Feed posts have their own page, and NEO's feed composer takes a poll and shows a preview of the first link, which the author can close. Not yet: Perspective and a profanity filter, and IPv6 block-list lookups.
- **M13 (media):** photos, videos and files are three modules in one crate (`modules/files`) over one table, `file_items`, so a site enables each on its own and they share every query; as in UNA, uploading five photos or files makes five items, each with its own comments, reactions and views, and a video is one item. A video item waits in `processing`, seen only by its author, until una-media has transcoded it: the transcode job now announces `media.video_processed` in the transaction that marks the upload ready, and modules lock an upload's row while attaching it, so the announcement always finds the item (UNA's `awaiting` status did the same job but was shared with scheduling). A video can instead be a link to another site, shown through the link preview its URL gets; no third-party player is embedded. Albums (`modules/albums`) hold photo and video items of those modules rather than media of their own, as the plan expected, so an album's media keep their own pages, comments, reactions and views as UNA's `files2albums` rows did; they're listed in their album only, have no activity of their own (the album is posted once), share the album's author, audience and moderation (changing the album's audience changes theirs, editing theirs is refused), and go when the album is deleted. Only the album's author adds to it, so a feed card can lend the album's first photos (`Card::media_of`) to whoever may see the album. Items of every new kind reach the timeline through one generic `content.item_published` event instead of the timeline depending on each module. The cover is the first item, as UNA never let anyone pick one. Downloads are now sent under the uploaded file's name (signed into the URL). Left out: categories (and video multi-categories), star ratings, keyword and location clouds, EXIF (copies are re-encoded without metadata, so no GPS position leaks), file folders, bookmarks, text extraction from documents, zip downloads, moving media between albums and reordering them, and the "added media" timeline entries for later additions. The importer reads UNA's storage directory (`una import --files <storage>`) and stores each file like an upload, sniffed again and processed in the worker; an imported upload takes its item's id (media and content are separate tables), which keeps the importer within its 32 node ids; one is left, so later milestones need another scheme for new entities (for example a node per module with the entity in the sequence bits). Items whose file is missing or not a type uploads accept are skipped and counted, folders are skipped, files in them come unfiled, and comment tables of modules a site doesn't have are passed over. NEO draws photos and videos as tiles, files as rows with a download, and albums with their first picture; its media field takes the form hint's new `accept` (`image`, `video`, `image,video`, `any`), using the document picker for files. Not yet: choosing a group in these forms (as for posts), photo and video blocks on profile pages, and checking the native app on a device.
- **Polish pass (after M13):** gaps the milestones left, closed before messaging. Forms' group fields (`context` widget) name `/me/groups` as their options, and each group there says whether the viewer may post in it and edit it (`viewer.can_post`, `viewer.can_edit`, the server's own rules), so NEO lists only the groups a post can go to and `?context_id=` preselects one; a group's timeline has the post box for members allowed to post, and groups have an edit page (`groups.edit`) for their admins. Block parameters can take values from the page's path: a parameter written as `"{id}"` takes that segment, and a segment only reaches blocks that declare a parameter of its name, so blocks that refuse unknown parameters (the media lists) can sit on pages with path values; Studio keeps the placeholder as written. The starting profile page lists the profile's photos and videos that way, and NEO hides such one-author lists when they're empty. Reactions offer the site's kinds (`GET /reactions`, the first is what a tap gives) in NEO's existing reactions bar, on hover, long press or the arrow keys; NEO keeps the latest reaction and save of an item in its shared object state, so every copy of it on screen and the item's page agree, even while the page shell's cache still has the older page. The feed composer attaches photos and videos. Group moderators get the delete action on their group's items in feeds and lists: content modules ask the context provider once per page which of the page's groups the viewer moderates (`Contexts::moderated`), and posts now say which group they're in. Studio's Accounts app finds an account by email or handle, or the holders of a role, and gives or takes roles (with an optional end), as `una admin grant-role` did: roles that follow from an account's state (guest, member, unconfirmed, pending, suspended) can't be given, admins can't take their own admin role, and every change needs the recent confirmation and is in the audit log. Still not done: per-kind reaction counts on cards, quoting, the native app on a device, and testing signed-in flows on Railway.
- **Parity: permissions.** Roles became UNA's membership levels: a title, description, icon, order, whether they can be given now (an inactive role keeps its holders), and storage limits, created (optionally starting from another role's grants, defaults and overrides alike), edited and deleted (not built-in roles, not while anyone holds them) through `/admin/roles`, every change confirmed and audited. Storage limits are per account across its roles, the most generous of each kind (total bytes, files, largest file) winning, with admins unlimited; totals are kept in `account_storage` by a trigger on `media`, so every upload, deletion and expiry path counts, and an upload is refused before a byte is read when the account is full, capped at what's left while streaming, and checked again in its transaction, so concurrent uploads can't overshoot. A quota with a period of 0 is a lifetime cap (`quota_used_up`; a recurring quota from another role beats it), `GET /me/permissions/{key}` says how many uses are left and when they reset, and old usage windows are pruned daily. Holders are emailed when given a role and once before it ends (`roles.expiry_notice_days`, 3 by default; a new end date is a new term), as UNA's membership emails did. `admin.assign_roles` lets a site have others (moderators, say) give roles other than moderator and admin, with two-factor and the confirmation; it reads the role list but not the rest of the admin API. Admins' grants can't be overridden (they hold every permission), so Studio's grid has no admin column and builds its columns from the site's roles. Left for payments (M16): paid and trial levels, queued terms. Not done: availability windows per grant and role audiences for authors.
- **Parity: Studio shell.** Studio took UNA Studio's layout. A floating, translucent top bar holds the launcher button, then the search (on the launcher) or the current app's tile and title; a dock of featured apps (the site's, pinned by admins), the viewer's bookmarks and the last five apps opened (kept in the browser); and the account menu with the site link, arranging apps, security, signing out and the theme (Auto, Light, Dark, kept in the browser). The launcher is one flat grid in the site's order (stored in `studio_apps`, bookmarks in `studio_bookmarks`); search matches the start of a title, highlights the first match and opens it on Enter. Arranging (a long press, or the account menu) makes the tiles wobble, lets admins drag them or move them with arrow buttons and feature them, lets everyone bookmark them, and ends with Done or Escape. Badges come from `/admin/studio/notices`, each count capped at 100 so a long queue costs nothing: moderation, invitation requests and failed jobs. Apps with sections draw UNA's side menu (a translucent column of sections with their glyphs, an icon strip below 1024px or when collapsed, tabs on phones): Settings, Permissions (Roles and Permissions), Moderation and every module app. A Dashboard app shows people (accounts, new this week, online now, active today), queues, content by kind, storage and the server; it reads table estimates above 100,000 accounts and counts recent rows by time-ordered id ranges and an index on session activity, so it stays cheap on large sites. Left for later: UNA's per-app context menu, group filters on the launcher, the tour, language and sounds in the account menu, and the dashboard's charts and host tools.
- **Parity: agents.** UNA's current agents (one agent concept with a trigger, on NeuronAI) became the `agents` module: model providers (Claude through Anthropic's Messages API, `claude-opus-5-5` by default, with the default server-side fallback for models that have safety classifiers; or any server that speaks OpenAI's chat completions, which covers OpenAI, Ollama, Mistral and the like), and agents with instructions, tools and one trigger: chat (people with chosen roles talk to it on its page or in an `agents.chat` block), an event (any outbox event type, through the kernel's new `on_any` subscribers, which queue work only for the types active agents listen to), a schedule (six-field cron) or a webhook (a bearer key stored hashed and compared in constant time). What UNA's design got wrong isn't copied. An agent is its own profile under a service account that can't sign in (sign-up refuses `.invalid` addresses, and an account with a password at the service address is never used), and every tool is a request to the site's own API made in-process with that profile's session, so an agent can do exactly what its profile may, its quotas apply, its posts are its own, and nothing reaches the database: there are no SQL tools, no email tool, no generated code and no way to act as another profile. Tool inputs are validated before they run (ids must be digits, text is escaped into paragraphs, results are capped), a turn cut off by `max_tokens` or refused never runs its tools, and a run stops after the agent's step limit. Provider keys are sealed with the server secret and never sent back. Turns are stored in the provider's own shape and replayed unchanged, so Claude's thinking blocks go back as they came; instructions are the cached prefix. Chats stream as AG-UI events over server-sent events, cost one `agents.chat` use each (60 an hour by default), and keep a thread per person up to the agent's turn limit; event and webhook runs are capped per agent per hour (`agents.runs_per_hour`), and an agent never reacts to an event it caused. Every run is logged with its input, output, tool calls and tokens, and admin changes are confirmed and audited. Studio has an Agents app (agents, AI providers, trying an agent out, its activity and webhook key), and NEO a chat block that streams the answer on web and native and renders it as Markdown. The internal API router is now part of the app state, built in workers too, so jobs can call the API. Not yet: vector stores and retrieval, images in chats, message and form-input triggers (with the messenger), chat buttons, and guests chatting.
- **Parity: performance.** Pages and their blocks are kept in memory on every node and reloaded when they change; a statement trigger on `pages`, `page_blocks`, `menus` and `menu_items` sends the `layout` change notification, so every path that edits them (Studio, migrations, a script) reaches every node, and Studio's saves also reload their own node at once. Guests all see the same page, so `/layout/resolve` answers them from memory for `layout.guest_cache_seconds` (5 by default, 0 off; members always get the page as it is). On the same request against the same content on one Mac, UNA PHP answers 108 guest home pages a second (p99 710 ms) and una-rs 18,790 (p99 5 ms), or 211 a second without the guest cache with every query crossing Docker Desktop's port forwarding (`load/results.md`). Building the in-process API router into the app state made a reference cycle between the two, so the kernel now clears the router when it's dropped; without that, every test kernel kept its database pool open. Not yet: a session cache, a cache of hydrated cards, and a Linux run with the database on the same network.
- **Parity: session cache.** A signed-in request no longer spends a query learning who is asking: each server keeps sessions it has looked up in memory, keyed by the token's hash, for 30 seconds by default (at most 300, 0 off), and never past the session's end or the end of one of its roles. Statement triggers on `sessions`, `accounts`, `account_roles` and `profiles` send `ext:identity.sessions:<account>` when something that changes what a session may do changes (a sign-out or revoked session, a switched profile, a shortened expiry, an account's status, email confirmation or locale, a role given, changed or taken, a profile's status), so every path reaches every server; sliding a session's expiry forward announces nothing, and a statement touching more than 200 accounts tells servers to forget everyone. Change hooks can now take such a detail (`Registrar::on_change_detail`, `una_kernel::notify_detail`); a hook gets `None` when a server reconnects to the database, and the session cache then forgets everything. A lookup that raced a change isn't kept (a generation counter bumped by every forget), and the server that signs a session out, switches its profile or changes a password forgets that account itself right after the commit, without waiting for the notification. Its lifetime is `[cache] sessions_seconds`. Tests run with the cache off, since they don't run the listener; one test runs it and checks that an unannounced change isn't seen, an announced one is, and grants, removals, suspensions and sign-outs take effect. On the 50k-person dataset, a signed-in permission check went from 3,900 to 5,200 to 8,300 to 9,100 requests a second (p99 6 to 10 ms down to 4 ms) and `/me` from 2,500 to 3,500 to 4,600 to 4,800 (p99 10 to 16 ms down to 7 ms); feed pages didn't change, since their own queries dominate (`load/results.md`). Not yet: the hydrated-card cache.
- **Parity: item cache.** What every viewer sees the same way is kept in memory on every server for `[cache] items_seconds` (60 by default, at most an hour, 0 off): feed cards of every kind whose card comes from its own row (posts, discussions, feed posts, photos, videos and files; an album's card shows other items, so its source says `cacheable() == false`), items' media (the stored rows, with URLs signed as they're sent, so a kept entry never carries an old signature), items' ready link previews, and profiles (`load_profiles_by_ids` now takes the state and serves every list from memory). Absence is kept too: an item with no media or links isn't asked about again. Each is an `una_kernel::IdCache`, invalidated like sessions: one shared trigger function (`una_rows_changed(topic, column)`, reading the statement's transition tables) sends `ext:content.cards:<id>`, `media.content`, `social.links` or `identity.profiles` for the changed rows, including attachments, a preview being fetched (every item linking to it) and deletions. Entries are filled from the primary, since a replica could still hold the row a notification just announced as changed. Tests run with the caches off; one test runs the listener and checks that an unannounced change isn't seen and an edit, a rename and a new attachment are. On the 50k-person dataset feed pages make 12 queries instead of 16, and home, public and hot went from 520 to 640 requests a second to 770 to 910 (p99 from 45 to 214 ms down to 33 to 40 ms), For You from 290 to 340 to about 500 (`load/results.md`). The session setting moved to the same section (`[cache] sessions_seconds`).
- **Feeds: prebuilt item documents** (slice 1 of `docs/sync-design.md`). What every viewer sees the same way about an item (its card, media rows, link previews and poll definition) is built once into `content_docs` and kept there and in memory. Triggers give an item a new version from one sequence in the same transaction as any change to those rows (cards' own rows, media, content links, previews being fetched, polls and their options, but not votes), and a feed's page query reads each item's current version; a document is used only when it was built at that version, so kept copies need no notifications. Documents are built from the primary, bypassing the in-memory caches, which may not have heard of a change yet, and stored only if the item is still at the version they were built for. A job builds each new activity's document ahead of its first reader. Albums, whose cards show other items, are built per page as before. Counts, the item's own row and the viewer's state stay live: the viewer's reactions, favorites, reposts and poll votes and the polls' counts come from one `UNION ALL` query, and guests skip it unless the page has a poll. The viewer's context (their account's profiles, their groups and which they moderate) is kept in memory by acting profile for `[cache] sessions_seconds`, dropped by triggers on `group_members` and `profiles`, so "may they delete this group post" costs no query in any module. Sticky, pinned and promoted activities come in the same query as the page. On the 50k-person dataset feed pages make 2 to 4 queries instead of 9 to 17 and serve 1.7 to 2.6 times as many requests a second (home 1,870 to 1,960 from about 720, For You about 1,050 from 470), p99 under 50 ms, with responses identical to the previous build (`load/results.md`).
- **The change stream** (slice 2 of `docs/sync-design.md`). `POST /sync` answers what changed for the acting profile: the activities a client holds whose `version` differs (a digest of the activity as that viewer sees it, now in every feed answer) and tombstones for ones it may no longer see, notifications since a cursor that is a database snapshot (`xact` on each row, `pg_visible_in_snapshot`), new entries above the newest one the client shows in home, and the unread count. Modules answer through `una_realtime::SyncSource`. The WebSocket takes `hello` with the same cursor and holds, answers with a `sync` frame and pushes more as things change: hints start a round over the connection's lists, and triggers on items, their documents, counts, reactions, polls and activities send item ids on `una_items`, so each node re-renders only what its connections hold. Sockets close when their session ends. Every signed-in write honours `Idempotency-Key`: the first answer is kept by session for a day and replayed to retries. Checking held activities costs the same queries for one or two thousand. Not yet: profiles and memberships as entities, comment threads, group feeds, Studio's topics, the Valkey transport, and the clients (slices 3 and 4).
- **Live NEO and Studio** (slice 3 of `docs/sync-design.md`). NEO's socket says `hello` with every activity in its cached lists and the newest home entry, sends `hold` (with heads) and `release` as lists load and go, and applies `sync` frames to React Query's caches: a changed activity replaces each cached copy, a tombstone drops it, new home entries go on top (a `gap` reloads home), notifications are replaced or added and the badge sets the header's count; returning to the app or the tab asks for a round. Topics carry what isn't one profile's: `subscribe` is checked against a check each module installs (`una_realtime::Topics`) and again every half minute. Studio's dashboard follows `admin.dashboard`, which each node reads every ten seconds only while someone watches; reports, items waiting for approval, invitation requests and agent runs send `queue.*` hints from triggers on their tables, so Studio refetches whatever wrote them. Studio's Refresh buttons are gone. Not yet: For You and group and profile feeds as lists, the native app checked on a device, and the local store (slice 4).
- **The device's store** (slice 4 of `docs/sync-design.md`). NEO keeps what the viewer has seen on the device: SQLite (`expo-sqlite`, so the app needs a native rebuild) on native, IndexedDB on web, with lists (their first three pages, activities stored once), pages as una-rs resolved them, the stream's cursor (written after the lists it goes with, so `hello` after a restart catches up from it), the viewer, menus and catalogs. When una-rs can't be reached, a page opens as it was last seen with its lists as the stream left them, and native shows a notice instead of its "No internet connection" screen; the web renders pages on the server, so only what's on screen stays. Reactions, saves, reposts, comments and posts go through a pending queue (`lib/una-rs/pending.ts`): applied on screen first, kept on the device before the first try, sent one at a time with an `Idempotency-Key`, retried when una-rs asks to wait, held while offline and sent in order when the connection is back; writes to one item's reaction replace each other while waiting, a refusal rolls back and marks the activity stale so the stream resends it, and waiting posts and comments show under their box. The store belongs to one profile: another opening it, signing out, a guest page or a 401 on a queued write wipes it. No server change was needed. Not yet: a service worker for pages on the web, editing, follows and votes offline, and queued posts drawn in the feed.
- **Scale for the stream** (slice 5 of `docs/sync-design.md`). With `[realtime] valkey_url`, servers exchange realtime messages over Valkey (`fred`) instead of Postgres `NOTIFY`, whose cluster-wide lock at commit every reaction took: their connections start with `una.realtime = 'outbox'`, so `una_realtime_send` (behind `publish`, topics and the item triggers) writes to an unlogged `realtime_outbox`, which every server drains in batches with `SKIP LOCKED`, merging item ids, publishing on channels named after the database and deleting only once Valkey took the batch. Servers still listen on Postgres, so psql, scripts and PgBouncer in transaction mode (which can't carry the setting) are still heard. Item changes now gather in a set per socket until its next round, so a socket whose rounds fall behind can't miss one, and a server runs at most half its pool's worth of rounds at once, so writes don't wait on them; sockets read 8 KiB at a time instead of keeping 128 KiB buffers. `load/fanout` measures it (`load/results.md`): on Linux beside the database, 10,000 sockets over two servers all end with every final count, at 52,000 item changes a second and p99 3.6 s; 1,000 sockets see p99 383 ms; reactions run 41% faster over Valkey (about 2,200 a second against 1,600). Railway runs it over its Redis service (`UNA_REALTIME__VALKEY_URL`). Since then, item rounds are batched: each server answers the sockets a change concerns 64 at a time in three queries (visibility for every viewer in one statement over a row per viewer, with the predicate written once for bound or column values, `push_visible_as`; the rows once; every viewer's marks in one query), and feeds render through the same code, a page being a batch of one. On Linux, 5,000 sockets now see p99 546 ms (1.8 s before) and 10,000 get every change (1.9 million at 87,000 a second, p99 2.4 s).
- **NEO in step with UNA's, and blocks' design per screen.** NEO took UNA's 25 changes to `neo/` since the import (applied as patches limited to `neo/`, one already ported): the header with labelled menu items, form fields, menus, modals, animated icons, the guest splash per platform and the block wrapper's parts per screen. In the Pages builder a block now has a design, as UNA's has: the parts of its frame (title, background, padding: UNA's design boxes) and the screens it and each part are hidden on (phone, tablet, desktop, the mobile app), kept in `page_blocks.design` and sent with resolved pages (`BlockDesign`); NEO maps them onto the same wrapper UNA's pages use. The guest splash draws the sign-in form in a titled block with the links under it, as UNA's does, and pages that are only a form title their block rather than the page. Native dev builds no longer fail on React Native 0.88's `AssetRegistry` (uniwind's stand-in lacks it). Not yet: UNA's code splash (`splash.code`), a page's own design defaults, and a guest splash cache on native.
- **Guardrails for performance.** The rules that keep una-rs fast are tested, so new modules can't quietly undo them (AGENTS.md, "Performance rules"). `bin/una/tests/guardrails.rs` builds the OpenAPI document, fails for any paginated route without a query budget, seeds a world where every list has at least 3 items, and checks with the caches on and off that a page of 3 makes no more queries than a page of 1 and stays within its budget, listing the statements when it doesn't; a planted per-item query fails five feeds. It also checks that every kept card source's table has its cache and document-version triggers (`CardSource::table`). `TestApp` now runs as servers do: production cache lifetimes, the change listener always on, and every request waiting until the listener has applied all committed changes (`TestApp::sync`), so a stale cache fails its module's own tests; `run_pending` delivers every job twice (`KernelOptions::redeliver`). That found emails sent twice on redelivery: deliveries are now keyed and recorded (`mail_deliveries`, pruned after a week). Job kinds and cron entries must start with their module's name. Listeners hold a connection of their own (`Db::listener_pool`), so they no longer take one from the request pool.
- **Feeds: album documents kept.** Album cards (title, excerpt and first published photos and videos sharing the album's author, audience and group) are kept in memory and in `content_docs` like other kinds. Triggers watch everything they show: the album's row, items joining, leaving or moving (`file_items`), changes to an item's or the album's shared row that the preview checks (state, moderation, audience, group, author, roles), and the items' media; each forgets the card and bumps the document's version (`albums_changed`). A test changes each of those and checks the feed at once, and fails with a trigger disabled. In the guardrail world, where feeds mix albums with other kinds, a page with the caches on now makes 1 query on the public feed and profile timelines (from 7), 3 on home (from 9) and 4 on For You (from 10).
- **Search, the profile switcher and the API agreed with UNA's v2.** `/layout/resolve` takes a path with a query string and gives its values to the blocks that declare them (eight at most, plain names, 200 characters; one that doesn't fit a block is left out of that block), so the starting site's `/search?q=` page runs `search.content` and `search.profiles`; guests' pages with a query aren't kept in memory. Search hits now carry the item's card and author (anonymous authors hidden), from the kept cards and profiles: 1 query a page warm, 3 cold. NEO's header box suggests people and content from una-rs and opens the page, which also answers UNA's `/search-keyword?keyword=`. The account menu's profile switcher and "See all profiles" read the account's profiles from `/me` and switch with `PUT /me/active-profile`; "New profile" opens `/profiles/new`, a form page for the existing `POST /profiles`. Two NEO bugs stood in the way: on una-rs NEO's account menu (`sys_account_notifications`) wasn't mapped, so the avatar menu didn't show on desktop, and NEO's dropdown never said it opened (its open state started `undefined`, which made the popup keep its own), so nothing listening for that, the switcher's list included, ever ran; UNA's NEO has the second one too. The API commitments in `docs/api-shared.md` are done: `next_cursor` always present, weak `ETag`s and `304` on JSON GETs, `GET /sync` as a poll, and OAuth 2 with PKCE for public clients listed in the `oauth` settings, with an Allow / Deny page in NEO and sign-in returning there through `?next=`.
