# una-rs review and scorecard

Where una-rs stands as UNA's successor, scored by area, with the plan that
raises each score. This file is kept current: every iteration ends by
updating the scores, the history table and the findings it closed.

- **Baseline:** 10 November 2026, at `b632dab30` (version 0.1). Six read-only
  passes over the code produced the findings; the ones named with a file and
  line were read in the source, and a sample of each pass was re-checked.
- **Scores are judgments**, not measurements, unless a line says what was
  run. A score rises only for work that is merged and tested.
- **Private until done.** The repository and its `0.n` releases stay private.
  When every score is 10/10 the repository is cleaned up and made public.

## Verdict

una-rs is a well-built engine that is not yet a product. The kernel, identity,
visibility, feeds, caching and the guardrail tests are better than most
hand-written servers of this size, and there is very little careless code. What
is missing is everything around the engine: about half of what a real UNA site
uses, a release and extension story for client projects, a contract that other
clients can generate from, and proof of the scale it was designed for.

Two things would make each next month cheaper if done first:

1. **A shared content-kind layer.** Posts, events, albums and discussions are
   copies of each other. Every further module (about fifteen are needed for
   NEO sites) will be another copy unless the layer exists.
2. **One API contract.** Three APIs are live: `api.php`, UNA PHP's new
   `/api/v2` (which the Tauri desktop app uses) and una-rs's `/api/v1`. v2
   follows una-rs by a hand-written agreement (`docs/api-shared.md`) that
   nothing checks. Making the shared spec the source of truth lets every new
   client work against UNA PHP today and una-rs later, which is also the
   cutover path for client projects.

## Scores

Now at **0.6**, tagged `v0.6.0`, with Phase 4 under way; the scores below are interim for 0.7.

| Aspect | Score | One line |
|---|---|---|
| Parity: stock UNA install | 7/10 | The fourteen stock modules are mostly there |
| Parity: what NEO client sites run | 5.5/10 | About 60%: custom profile fields (definitions, values with an audience each, the info block, forms) and notification preferences, emails and push (APNs, FCM, OneSignal, Web Push) are in, and a profile has its own privacy (who sees it, who may contact it); payments are missing |
| Parity: full 95-module catalogue | 2/10 | About 20%; much of the rest is legacy or not planned |
| Structure | 8/10 | Clean crate graph, one kernel, files split by concern, the long handlers over service functions; services not yet shared with jobs |
| No duplicated systems | 8/10 | Kinds share their rules, listing, page loader, attachments, published event and helpers |
| Code hygiene | 7.5/10 | No unwraps, TODOs or narrating comments in production code |
| Tests | 8/10 | Guardrails over the document and every list, callable by a site outside the repository; tests of what a lagging replica does, of id fencing under interleavings and of deadlocks, each checked to fail without its fix; the whole suite runs on Linux in CI; scenario tests still thin in places |
| Security | 9.5/10 | The authorization walk is done and its findings closed; two low items open; no outside review yet |
| Performance: reads | 7.5/10 | Keyset everywhere, fixed query budgets, prebuilt documents |
| Performance: writes and fan-out | 7.5/10 | Batched fan-out that skips accounts away, trims, a lane for heavy jobs, indexed deletes; not yet measured at scale |
| Scale readiness | 5.5/10 | Measured at 1/20 of the target users and 1/250 of the activities |
| Operability | 7/10 | Gauges for pools, queues, outbox lag, sockets and caches; a complete example config held by a test; `una migrate --status` and `--dry-run`, and a migration connection that can build an index concurrently; listeners, the cron leader and migrations on a direct connection, so a pooler can sit in front; node ids claimed automatically; load shedding and socket caps; queue wait and post-to-inbox lag measured; no tracing, no backup or rollback procedure, nothing exercised under load |
| API design | 9/10 | The document states security, headers, error codes, typed unions and deprecations; a linter holds it and a check against the last tag refuses an unannounced breaking change; eleven open values, open enums and operation descriptions are left |
| Multi-client readiness | 6.5/10 | A client reads `/system/discovery` first (versions, modules, realtime limits, the oldest client supported) and the socket closes with codes to act on; Swift and Kotlin are generated and compiled, Swift's unions right, Kotlin's generator unable to express them; push is not complete |
| NEO adapter | 5/10 | Half native, half translating back into UNA PHP shapes |
| Release and versioning | 5.5/10 | One release image with ffmpeg, built in CI; the build's commit in `/system/info` and on the images; tagged since 0.2; a client changelog back to 0.1; a version can't be raised or tagged without its dated changelog section, breaking changes must be named there, and deprecations carry dates and headers with six months' notice; the policy is still a proposal, and nothing is published |
| Client-project extensibility | 6.5/10 | The server is a library a site binary lists its modules into, and a module brings its own migrations, problem codes, metrics and config; an example site outside the workspace is built and tested in CI with the guardrails over its module, and the platform's queries compile whatever database a site names; nothing is published, a site can't drop a standard module, and its clients are generated by hand |
| CI/CD | 8/10 | All three workflows pass in Actions: format, clippy, query data, the whole test suite on Linux with Postgres, Valkey and the importer's fixture, cargo-deny, the release image built and started, an example site built and tested outside the workspace, the document's lint and breaking check, Swift and Kotlin clients, NEO's tests, client freshness, types and pack; NEO web and Studio built, translations checked and their images built on `main`, all advisory. The main one failed on every push until 0.6c, unnoticed; NEO's lint and typecheck aren't gated yet; nothing published |

Overall: about 7.5/10 as a codebase, about 4/10 as a successor that can be
shipped to client projects today: what holds the second number down is
parity and the NEO adapter, which Phase 4 is for.

### History

| Aspect | 0.1 | 0.2 | 0.3 | 0.4 | 0.5 | 0.6 |
|---|---|---|---|---|---|---|
| Parity: stock UNA install | 7 | 7 | 7 | 7 | 7 | 7 |
| Parity: what NEO client sites run | 5 | 5 | 5 | 5 | 5 | 5 |
| Parity: full catalogue | 2 | 2 | 2 | 2 | 2 | 2 |
| Structure | 7 | 7 | 7.5 | 8 | 8 | 8 |
| No duplicated systems | 4.5 | 5 | 7 | 8 | 8 | 8 |
| Code hygiene | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 |
| Tests | 6.5 | 6.5 | 7 | 7.5 | 7.5 | 8 |
| Security | 7.5 | 8.5 | 9 | 9.5 | 9.5 | 9.5 |
| Performance: reads | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 |
| Performance: writes and fan-out | 5.5 | 5.5 | 7 | 7.5 | 7.5 | 7.5 |
| Scale readiness | 4.5 | 4.5 | 5 | 5 | 5 | 5.5 |
| Operability | 5 | 5 | 5 | 5 | 5 | 7 |
| API design | 7 | 7 | 7 | 7 | 9 | 9 |
| Multi-client readiness | 4 | 4 | 4 | 4 | 6.5 | 6.5 |
| NEO adapter | 5 | 5 | 5 | 5 | 5 | 5 |
| Release and versioning | 2 | 2 | 2.5 | 2.5 | 4.5 | 5.5 |
| Client-project extensibility | 3 | 3 | 3 | 3 | 3 | 6.5 |
| CI/CD | 5 | 5 | 5 | 5.5 | 6.5 | 8 |

| Version | Date | What changed |
|---|---|---|
| 0.1 | 10 Nov 2026 | Baseline review |
| 0.2 | 10 Nov 2026 | Phase 0: the guest page cache leak, the development secret on public addresses, anonymous authors behind blocks, limits on password and two-factor guessing, step-up and audit for category changes, the moderation bypass by permission, the agents access check, stale docs |
| 0.3 | 10 Nov 2026 | The low security findings; fan-out and trims in batches, a lane for heavy jobs, video through disk, indexes for every deleted row's foreign keys; one published event with approvals announced by the shared queue; the rules, listing and dashboard tile every content kind shares (`una_social::kind`); an `install` hook in place of marker types; guardrails for foreign-key indexes and bare-array routes; shared helpers in `una-core` |
| 0.4 | 11 Nov 2026 | The second half of the content-kind layer (`kind::load`, shared attachments, `announce`, `set_shared`); files split by concern; service functions under the media, comment, conversation, sign-up and post and event update handlers; a tombstone and batched deletion for groups; the importer tested in CI against a UNA fixture; `yarn.lock` in git; the authorization walk (one high, four medium, five low closed); fan-out skips accounts away for `dormant_days` and rebuilds their home feed when they return |
| 0.5 | 13 Nov 2026 | Phase 2: the document states security, headers, the version prefix and every error code; answers always send their optional fields; `Target`, `LoginResult`, blocks, notifications and sync changes are discriminated unions, with modules declaring each notification kind and sync type; a Spectral lint; Swift and Kotlin clients generated and compiled; a client changelog and a proposed versioning policy; `/auth/...` answers no longer recorded under `Idempotency-Key`. `GET /system/discovery`; deprecation markers with `Deprecation`, `Sunset` and `Link` headers and `410` for removed routes; a realtime protocol version and close codes; `info.version` from the workspace; a breaking-change check against the last tag and a release check |
| 0.6 | 16 Nov 2026 | Phase 3: the build's commit in `/system/info` and on the images; a direct database URL for listeners, the cron leader and migrations; `migrate --status` and `--dry-run` and a migration connection for long index builds; a complete example config held by a test; metrics for pools, queues, outbox lag, sockets, caches, queue wait and post-to-inbox lag; node ids claimed automatically, fenced by reserved id range; load shedding and socket caps; one release image with ffmpeg built in CI; `una-server` as a library with modules that bring their own migrations, problem codes, metrics and config, proven by a site built outside the repository; the guardrails in `una_testkit`; seed in resumable chunks; a local replica, with writes and jobs reading the primary; NEO and Studio built in CI, a check that `neo/` stands alone, `una-rs-client` packable; CI green in Actions for the first time |

### What 10 means

| Aspect | 10/10 when |
|---|---|
| Parity: stock install | Every stock module and core system a fresh UNA has works, or is listed as replaced on purpose |
| Parity: NEO client sites | A real client site cuts over with no feature its members use missing |
| Parity: full catalogue | Every module still in use by a client is ported or has a stated replacement |
| Structure | Services apart from handlers, no file with several concerns, modules depend only on crates |
| No duplicated systems | One shared layer per repeated job; a new content kind is a few hundred lines |
| Code hygiene | Nothing a careful reviewer would send back, enforced by lints where possible |
| Tests | Every module covers its denied paths; importer, realtime and mail tested in CI |
| Security | No open finding; an outside review and the authorization walk are done |
| Performance: reads | Targets met at 1M people and 50M activities, measured on Linux with a replica |
| Performance: writes | Fan-out, trims and media meet their targets at that scale, with lag measured |
| Scale readiness | Several nodes, a pooler and a replica run under load without manual steps |
| Operability | Metrics, tracing, alerts, backups, a runbook and zero-downtime deploys are in place and exercised |
| API design | The spec says everything a client needs; a linter and a changelog guard it |
| Multi-client readiness | TypeScript, Swift and Kotlin clients are generated and compiled in CI; auth, push and discovery are complete |
| NEO adapter | NEO talks to una-rs natively through the generated client, with no translation layer |
| Release and versioning | Tagged releases with a changelog, published images and a compatibility policy |
| Client-project extensibility | A client adds modules, fields, strings and integrations without forking |
| CI/CD | Server and clients are gated, and a release is built and deployed from a tag |

## Parity with UNA

- **Stock install** (persons, organizations, posts, timeline, groups, forum,
  photos, videos, files, albums, invites, notifications, polls): about 70%.
- **Core plus the 35 modules that have a NEO app side:** about 55% by weight,
  about a third by module count.
- **Core systems and Studio:** about 55%.

What blocks a real site from cutting over, in order:

1. **Profile data.** A profile is a name, about text, avatar and cover. There
   are no standard or custom fields and no forms builder, and the importer
   drops all field data and profile pictures.
2. **Notifications outside the app.** Preferences, email and push through
   APNs, FCM, OneSignal and Web Push are in (Phase 4, N1 to N6), and so
   are email and push of new messages (N7) and the import of UNA's
   settings (N8); client registration is not.
3. **Payments and paid levels.** Roles, quotas and expiry exist; purchase does
   not. There is no payment code at all.
4. **Importer holes.** The files of profiles and posts come over (I1).
   So do comments on timeline posts, likes, reactions, votes, favorites,
   bans, mutes and reports (I2), events and private messages (I3), and
   the site's own pages and menu items (I4). What is left out is counted
   in the report: blocks with no kind here, changes to UNA's stock pages
   and menus, edited strings and email templates.
   Custom privacy becomes private.
5. **Privacy.** Seven audiences, and a person's or organization's profile
   has its own (`visible_to`, `contactable_by`; P1). Items may be for
   specific friends and roles (`selected`, UNA's groups 6 and 9; P2). No
   relations, no named reusable lists, no picks for a profile's own
   privacy, and no posting on another person's timeline, so nothing for
   UNA's `allow_post_to` to gate.
6. **Languages.** A site adds and words its own languages (L1): languages
   as rows, every key searchable, overrides, custom keys, export and import
   of a whole language, a member's language on the account, and a
   Languages app in Studio (L2). Messages have plural forms (L4), and
   Russian ships in the binary beside English (L3), offered until a site
   switches it on.
7. **Sign-in.** None of UNA's twelve connect modules, no OIDC.
8. **Messenger.** Email and push of new messages came in N7 and the
   history import in I3; reactions with the site's emoji in MS1; search
   in a conversation, the inbox by title or member name, history opened at
   a message and saved messages in MS2 and MS3; clearing a talk for
   oneself, mentions, and talks of groups and events in MS4, UNA's group
   and event talks imported with them. No calls, talks of pages or talk
   settings.
9. **Events, spaces, channels, organizations with members.** Events are a
   first cut; the others are missing.
10. **Studio.** Forms and fields and languages are in; no email templates, storage
    manager, account suspend or delete; four layouts against twenty-one.
11. **SEO.** No sitemap, RSS, page meta or redirects from UNA's URLs.
12. **The long tail NEO supports:** courses, classes, tasks, jobs, market, ads,
    donations, glossary, wiki, reputation, contact, mass mailer.

## Structure and duplicated systems

**Good.** The crate graph has no cycles. Errors, extractors, settings, change
notifications and listeners all go through the kernel, and I found no bypass.
Dynamic SQL outside the importer always goes through the visibility builder,
and nothing uses offsets. Production code has no `unwrap`, no TODOs, no dead
code and comments that explain why. This is not slop.

**Where a system was rebuilt beside an existing one:**

- **Content kinds (closed in 0.3d and 0.4a).** The audience, visibility, edit,
  delete, new-item moderation and edit-check rules, the keyset listing and
  the dashboard tile live once in `una_social::kind`, which posts, events,
  albums, files, discussions and feed posts call. Since 0.4a a page of items
  is filled in once by `kind::load` (authors, attachments, polls, link
  previews, the viewer's marks, `can_edit` and `can_delete`); covers and
  attachments go through `una_media`; a new item is announced with
  `una_content::announce` and an edit saved with `set_shared`.
- **Helpers copied per module (closed in 0.3).** The nullable `PATCH` field
  helper, the unique-violation mapping, email validation and
  `resolve_audience` each have one copy.
- **Three "published" events (closed in 0.3c).** Every kind now announces
  itself with `una_content::ItemPublished`, which carries the kind; the
  timeline no longer depends on the posts and discussions crates.
- **Two moderation paths for posts (closed in 0.3c).** Posts are decided in
  the shared queue, which announces an approved item itself. Held
  discussions, never announced before, now are.
- **Registration by marker structs (closed in 0.3e).** `Registrar::install`
  runs a module's installs into other modules' registries; the sixteen
  marker types are gone.
- **Lists that dodge the list rule (held in 0.3e).** A guardrail lists every
  route that answers a bare array with what bounds it, so a new one must be
  a page or say why it is short. `listMyGroups` (capped at 500) and
  `listPostRevisions` (capped at 200) are marked to become pages with the
  contract work in Phase 2, since `/me/groups` is a shape shared with UNA's
  API v2.

**Drift in the newer modules, closed in 0.2:**

- Events, albums and files skipped moderation by role name; they now ask
  `una_social::may_moderate`, the shared queue's permission.
- Category changes for posts and discussions now go through
  `una_admin::require_change` (permission, two-factor, recent confirmation)
  and the audit log.
- The agents' single-agent check now requires an active provider, as the
  list does.
- Checked and left: events send `blog-post` to the spam check, which is the
  closest type Akismet has for a titled rich-text item.

**Other structure points:** the long handlers (media uploads, comments,
starting a conversation, sign-up, post and event edits) are flows over small
service functions since 0.4; those functions are crate-private, so jobs and
other modules don't call them yet. `una-content`, the agents API and `una-realtime`,
which each held three or four concerns in one file, are split by concern
(0.4b). There are 478
redundant `.map_err(Error::from)?` calls.

**Tests.** `guardrails.rs` and the test app that runs the real change listener
are the best part of the repo. Against that: posts has 5 tests, agents 2 for
2,700 lines, albums 4, invites 3. Since 0.4 the importer's tests run in CI
against a small synthetic UNA database (`crates/una-importer/tests/fixture`)
that has rows of every kind it imports and some it should skip, files
included, and they check that each kind imported something.

## Security

The server core is deliberate: 256-bit session tokens stored only as hashes,
CSRF tokens bound to the session plus an Origin check, Argon2id with a dummy
hash for unknown emails, sealed TOTP secrets, admin changes behind a recent
re-confirmation, checked SQL, a tight HTML allowlist on every write path, link
previews that pin DNS and refuse private ranges, and media types sniffed from
bytes.

**Closed in 0.2:**

- The guest page cache could keep a signed-in page and serve it to guests when
  a request had the session cookie without `una_csrf`. Either cookie is now a
  session, and the render that fills the cache carries only the language.
  Checked on the deployed site.
- The built-in development secret is refused on any address other than
  loopback, the default address is loopback, and the root Dockerfile keeps
  `/metrics` on loopback.
- Anonymous items stay visible across a block, in the policy, its SQL, feeds
  and reposts, so a block no longer names their author.
- Password re-checks (`/me/password`, `/me/email`, `/me/delete`,
  `/me/confirm`, turning off two-factor) share a limit of ten per account per
  fifteen minutes. Turning off two-factor also needs a code.
- Two-factor codes are counted per account (ten an hour), not only per
  challenge.
- Sign-in attempts are counted per email and address, with a wider count per
  email, so one visitor can't lock an owner out.
- Reset links stop working when the email or password changes.
- A warning is logged when requests carry `X-Forwarded-For` and
  `trusted_proxy_hops` is 0.

**Closed in 0.3a:**

- Recovery codes are 80 bits.
- Idempotency keys are recorded and replayed for live sessions only.
- An agent provider's address is held to the public internet unless the
  site's configuration allows private networks; the address guard is shared
  with link previews (`una_kernel::outbound`).
- A WebSocket reads its viewer again at every ping, so roles taken away stop
  applying, and closes after two failed checks.
- `Strict-Transport-Security` is sent over https, and a wrong guess at an
  imported password takes as long as any other.

**Closed in 0.4c, from the authorization walk** over every write in groups,
files, albums, events and the timeline, and the sync sources:

- **High.** A group's profile carried its creator's account, so deleting
  that account suspended the group even after ownership had passed on, and
  the creator went on "owning" it (pinning on its timeline after a ban).
  Groups are now left out of an account's profiles and of its deletion.
- **Medium.** Someone who left or was banned from a group could still edit,
  publish or add to what they had posted there. Authors' edits to a group's
  items now check that they may still post in it.
- **Medium.** A ban could be undone by a join or approval racing it, and a
  role taken away could still be used by a request already in flight.
  Every membership a write depends on is now locked in that write's
  transaction, and joining never revives a banned row.
- **Medium.** A post written while its group became closed could stay
  public. A trigger now settles the audience under a share lock on the group.
- **Low.** A secret group was confirmed by a bad invite token or a post
  into it; both now answer 404. Members could invite past an approval
  policy; only moderators invite where joining is reviewed. A moderator
  could lift an admin's ban; lifting takes the banner's rank. Album
  additions skipped the photo and video quotas, and a failed upload of
  files still spent them.
- `yarn.lock` is in git and client builds install from it.

**Open:**

1. **Low.** A notification already delivered keeps its object and actor
   ids when the object later becomes hidden or the actor blocks the
   recipient (ids only, never text). The notification stream sends no
   tombstones.
2. **Low.** Invitations into open groups have no quota.
3. **Accepted.** Sign-up answers `email_taken`, which tells whether an email
   has an account; UNA does the same, and hiding it costs honest users more
   than it costs an attacker.
4. **Accepted for now.** Two advisories of 17 November 2026 call `chrono`
   and `humantime` unmaintained (RUSTSEC-2026-0543 and -0542); neither
   reports a vulnerability. `chrono` is the workspace's date type (25
   crates), and sqlx, utoipa, `cron` and `object_store` depend on it;
   `object_store` also needs `humantime`, and no release of it is without
   either. `deny.toml` ignores both with the date and the reason. Removing
   them means moving dates to `time` or `jiff`, replacing `cron`, and
   replacing `object_store` in the media crate; do it when `object_store`
   drops them, or sooner if either advisory becomes a vulnerability.
5. **Low.** A profile that isn't public withholds its cover, but
   `GET /images/{id}` still serves the picture, publicly cacheable, to
   whoever kept its address from before. Gating it means sending the
   session with every image request, which native image views don't do yet.
6. **Low.** Profile privacy hides the profile, not its items: a private
   profile's public posts keep their own audience in feeds, search and
   `?author=` lists, as in UNA, and its name and picture show wherever it
   wrote. `visible_to` itself is on every copy, so anyone can tell a profile
   is closed and to whom.

The timeline and conversation sync sources re-check what a viewer holds on
every round and tombstone the rest. All mutating handlers take a viewer
except the few that are public by design.

## Performance and operations

**Reads are good.** Keyset pages everywhere, lists bounded, related rows
loaded per kind, query counts enforced per route, documents versioned so
caches need no hand invalidation. The measured targets are met.

**But the measurements are small.** Everything in `load/results.md` is from
50k people and 200k activities, on one Mac, one signed-in user, no replica.
The plan's scale is 1M and 50M. The k6 write scenarios have no recorded
results. The 10k requests a second target is met only by the guest page cache.

**Closed in 0.3b:**

- The inbox trim and the notification prunes delete 5,000 rows a statement
  for a bounded time; an index on `read_at` backs the prune.
- Follower and group fan-out write a batch of inbox rows per transaction
  (1,000 by default), and a retry writes only what is missing.
- Heavy jobs (video and image processing) take at most two of a worker's
  sixteen slots; a video goes to disk and back in chunks.
- Every foreign key to a row that can be deleted has an index leading on its
  column, and a guardrail test holds new tables to that.

**What will still break at scale, from the code:**

- Deleting a group still runs in the request; it is index-driven now, but a
  very large group needs a tombstone state and a background job.
- `publish` and job enqueue still call `pg_notify` at every commit, and
  reactions to one item serialize on its counters row.
- "PgBouncer-compatible" doesn't hold: LISTEN and the cron leader's advisory
  lock need a direct connection, and nothing provides one separately.
- `node_id` was set by hand until 0.6; processes now claim one (`docs/operations.md`).
- No migration uses `CONCURRENTLY`, and servers refuse to start on pending
  migrations, so every deploy is migrate-then-roll with no written rule for
  what old binaries must tolerate.
- Media is streamed through API nodes with no Range support.

**Operations:** six metrics in total, no tracing, no concurrency limit, no cap
on WebSocket connections, no backup or restore documentation.

## The API and other clients

**The spec is a good base.** 274 operations, consistent naming, one error
shape, one page shape, ids as strings, 39 enums, no free-form
`additionalProperties`. The generated TypeScript client works.

**What stops it being a platform:**

- **The spec leaves out what clients need most.** No `servers` and no
  header parameters (`Idempotency-Key`, `If-None-Match`, `Retry-After` all
  exist in code). 273 of 274 operations have no description. *Closed in
  0.5a:* every operation has its security (a session cookie with
  `X-CSRF-Token`, or a bearer token; 68 operations are open to guests), a
  `default` problem response and `401` where it needs a session, and
  `Problem.code` is the `ProblemCode` enum of all 85 codes. A guardrail
  calls every operation as a guest and fails when the documented security
  differs from what the route does, and a source scan fails for a code
  missing from the enum.
- *Closed in 0.5b to 0.5d:* headers and `servers` are in the document,
  blocks, notifications and sync changes are typed unions, both nullable
  styles are one rule, and Swift and Kotlin are generated and compiled
  from it. What follows is how it stood at the review.
- **The most-used types are untyped.** `ResolvedBlock.data`,
  `Notification.data`, `Change.data`, `Form.schema`. Blocks are typed only
  through a vendor extension that one NEO script reads. Swift and Kotlin would
  get `JsonElement` for feeds' core types.
- **Unions without discriminators** (`Target`, `LoginResult`), 299 properties
  both optional and nullable, and two nullable styles. Kotlin's generator is
  the likely casualty; this is inferred, since no generator was run.
- **Realtime is prose.** No AsyncAPI or frame schema.
- **Auth for apps is half there.** Bearer sessions and OAuth with PKCE exist.
  Refresh tokens (which the desktop app expects), scopes, personal access
  tokens, OIDC discovery, push-device registration and outbound webhooks do
  not.
- **No versioning.** No tags, changelog, deprecation headers or a discovery
  endpoint that tells a client which modules and sign-in methods a site has.

**The Tauri desktop app** lives in a UNA worktree
(`UNA/.claude/worktrees/desktop-api-v2/neo/apps/desktop`): Tauri 2, React 19,
about 39k lines of TypeScript and 6.3k of Rust, 162 commits in five days. It
talks to UNA PHP's `/api/v2`, signs in with OAuth and PKCE, keeps tokens in
the keychain and polls `/sync`. 95 of v2's operations match una-rs's by path
and 92 by operationId, by agreement only.

**NEO's adapter** is a hybrid. Blocks render from una-rs's typed data, but the
page envelope, menus, viewer and the whole messenger are translated back into
UNA PHP shapes (`page.ts`, 694 lines; `messenger.ts`, 389). Every call passes
through a regex over `api.php` URLs that returns `{}` for anything unmatched,
so unported features fail silently. Only 18 calls use the generated client
against 86 raw path strings. 106 files still reference `api.php`.

**Server-driven pages cost each client** 39 block kinds, 13 form widgets, 3
menu target types with 7 actions and 4 layouts; NEO's renderers are about
4,700 lines. The good news is that every block is also an ordinary GET
endpoint, so a native app can skip `/layout/resolve` and build its own
screens. That path is not documented anywhere.

## Fit with how UNA is delivered

| | UNA PHP | una-rs |
|---|---|---|
| Versions | 96 tags, alpha/beta/RC every month or two, modules versioned on their own | `0.5.0`, tagged since 0.2, a client changelog; nothing published |
| Artefacts | Packaged zip from CI | One server image with ffmpeg, built and started in CI; nothing published |
| Install | Web wizard and CLI | `una migrate` plus a dev compose file |
| Upgrade | Upgrade packs, module updates, channels | Forward-only migrations with `--status`, `--dry-run` and `docs/upgrade.md`; no upgrade tested from earlier releases, channels or support window (U1 to U3) |
| Custom code | `modules/<vendor>/`, alerts, injections, templates | `una-server` is a library a site binary lists its modules into; a module brings its own migrations, problem codes, metrics and config; every crate is unpublished |
| Per-site content | Forms, pages, menus, strings, email templates in Studio | Pages, menus, roles, branding, typed settings; no fields, strings or templates |
| Integrations | Alerts, webhooks, 95 modules | Nothing short of writing a module |
| NEO for clients | Forks of unacms/neo with a customization folder | A private copy; client forks can't use it |

A client project that needs one custom module must fork the whole monorepo
today. That is the single largest gap against UNA's way of working.

The NEO copy is still mergeable with upstream: no files removed, 157 added,
107 changed by about a thousand lines, and the customization folder is
untouched. Studio is a new Next app, not a port.

CI runs format, clippy, migrations, the query check, tests, the OpenAPI diff
and cargo-deny. It runs nothing in `neo/`: no lint, typecheck, tests, builds
or check that the generated client is current. There is no release or deploy
workflow.

## Plan

Ordered so that each phase makes the next cheaper. Sizes assume the current
way of working and are rough. Each phase ends with a `0.n` release and an
update of the scores above.

### Phase 0: close what the review found — done in 0.2

Deployed the guest cache fix; refused the development secret on public
addresses; stopped blocks naming anonymous authors; limited password and
two-factor guessing; put category changes behind confirmation and the audit
log; moved the moderation bypass to a permission; fixed the agents access
check; brought README, `EXPECTED_DIFFS.md` and `una-parity.md` up to date.
The low security findings left open move to Phase 1.

### Phase 1: one way to do each thing — done in 0.3 and 0.4

Done in 0.3:

- **The low security findings.**
- **Write path:** batched trims and fan-out, a lane for heavy jobs, video
  through disk, foreign-key indexes with a guardrail.
- **One published event;** the posts-only moderation route is gone; shared
  helpers moved into `una-core` and identity.
- **Content-kind layer, first half:** `una_social::kind` holds the audience,
  visibility, edit, delete, new-item moderation and edit-check rules, the
  keyset listing and the dashboard tile.
- **An `install` hook on `Registrar`** in place of sixteen marker structs, and
  a guardrail that every bare-array route is a known short list.

0.4, the second half:

- **Content-kind layer, second half (done in 0.4a):** one page loader, one
  attachment and cover rule, one announcement and shared-field save.
- **Split the three large files (done in 0.4b).** Service functions out of
  the long handlers: begun with media, where uploads and imports now share
  one `record` and the upload handler is a flow of small steps; then
  comments, conversations, sign-up and post and event edits.
- **Importer in CI (done):** a synthetic UNA fixture in MariaDB, loaded in
  CI and by the compose file.
- **Left from the write path:** a tombstone state and a job for deleting
  groups (done in 0.4b: a deleted group's content goes in batches, then the
  group); `yarn.lock` in git (done). Skipping inactive accounts (done):
  accounts carry `active_at`, fan-out leaves out those away longer than
  `identity.dormant_days` (30), and `identity.account_returned` refills
  their home feeds from what they missed, up to the inbox horizon.
- **Found on the way (fixed):** the Studio dashboard counted "this week" by
  the wall clock rather than the server's clock, so its test failed once the
  test clock fell more than a week behind.
- **The authorization walk (done in 0.4c):** one high, four medium and
  five low findings closed; see Security.

### Phase 2: the contract is the product (two to three weeks)

Planned as 0.5a to 0.5e. UNA PHP's side of the shared spec waits: the UNA
repository isn't changed from here, so the steps below make una-rs's
document complete and checked, ready for `/api/v2` to be held to it.

- **0.5a (done):** security on every operation, a `default` problem
  response, the `ProblemCode` enum, and the guardrails that hold them.
- **0.5b (done):** headers (`Idempotency-Key`, `If-None-Match`/`ETag`,
  `Idempotent-Replayed`, `Retry-After`) documented as the middleware
  behaves, the version prefix in `servers`, and every `Option` of an answer
  always sent, as `null` when empty, with a source scan that holds it.
- **0.5c (done):** `Target`, `LoginResult`, blocks, notifications and sync changes are
  unions of named members with a discriminator. Modules declare each
  notification kind and sync type with the type of its `data`
  (`Registrar::notification`, `sync_type`); a notification that isn't
  declared, or doesn't fit, is refused; a guardrail fails for a declared
  kind missing from the document or a sync source sending an undeclared
  type. Nullables are type arrays, or `oneOf` with `null` for references.
  Found on the way and fixed: `/auth/...` answers were recorded under
  `Idempotency-Key`. Left: `Form.schema` and ten other open values.
- **0.5d (done):** a Spectral lint over the document, and Kotlin and Swift
  clients generated and compiled (`api/`, `.github/workflows/api.yml`),
  with a ratchet on what each still gets wrong. Swift's unions are right.
  Kotlin's generator can't express any union; that is a decision to make
  (`docs/api-clients.md`), not a document fix. The workflow has not yet run
  in Actions.
- **0.5e (done):** the changelog (`docs/api-changelog.md`), the
  versioning and deprecation policy as proposed (`docs/api-versioning.md`)
  and realtime frames as an AsyncAPI document
  (`docs/realtime.asyncapi.yaml`); `GET /system/discovery`; deprecation
  markers that make the document's `deprecated` and the `Deprecation`,
  `Sunset` and `Link` headers, with `410 gone` for a removed route;
  `info.version` from the workspace; a realtime protocol version and
  close and error codes; `api/breaking.mjs` against the last tag and
  `api/release.mjs` for a version and its changelog section. Left for
  later phases: Kotlin's unions, open enums and unknown union members in
  generated clients, the eleven open values, and a first run of the API
  workflows in Actions.

### Phase 3: shippable to client projects (three to four weeks)

In sub-releases 0.6a to 0.6f, without a tag until the phase is done.

- **0.6a (done):** the build's commit in `/system/info` and as a label on
  both server images; `database.direct_url` for listeners, the cron leader
  and migrations, refused when it is a replica or another database than
  `database.url`, and required with `pgbouncer`; `una migrate --status` and
  `--dry-run`; `.github/workflows/neo.yml` running NEO's tests and checking
  the generated client against `openapi.json`.
- **0.6b (done):** `una.example.toml` names every key with its default and
  `una.production.example.toml` is a production starting point, both held
  by a test that fails when the code and the examples disagree, with
  modules declaring their sections (`Registrar::config`); migrations run on
  a connection without the request timeout and with
  `migrate_lock_timeout_ms`, so an index can be built concurrently
  (`docs/upgrade.md`); gauges for pools, queues, outbox lag, sockets and
  caches, each described, listed in `docs/operations.md` and held by a
  test of the names. Automatic node ids were written, reviewed twice and
  taken out: a lease in real time can't keep two holders apart across a
  failover, clocks that differ or a suspended machine. They come back as
  their own slice, fenced by the range of ids a holder has reserved.
- **0.6c, first slice (done):** node ids claimed automatically, fenced by
  the range of ids a holder has reserved in `node_claims`: a holder never
  stamps a millisecond above what the database acknowledged, and a process
  taking an id never stamps at or below its previous holder's reservation.
  No lease, lock or clock comparison between machines. `new_id()` returns a
  `Result`; out of reservation a request answers `503 ids_unavailable`,
  workers stop claiming and `/readyz` says not ready. `node_id` stays as an
  override. Reviewed for duplicate ids three times after the redesign, with
  none found; what a failover that loses acknowledged writes can still do
  is bounded and in `docs/operations.md`.
- **0.6c, the rest (done):** histograms for job queue wait and
  post-to-inbox lag; load shedding with `http.max_in_flight` and a cap per
  client address, answering `503 overloaded` and `503 timeout` with
  `Retry-After`, health and metrics never shed and `/readyz` on its own
  connection; socket caps per node and per profile (`503` at the handshake,
  close `1013`) and close `1012` on shutdown, the per-profile limit in
  discovery; the root `Dockerfile` as the release image, non-root on
  debian-slim with ffmpeg and the commit as a label, built and started in a
  CI job that pushes nothing.
- **0.6d (done):** the server is a library, `una-server`, and `bin/una`
  is its list of modules; a module brings its own migrations
  (`Module::migrations`), composed with the platform's into one migrator
  that `migrate`, `--status`, `--dry-run` and the startup check read, a
  shared version or a module's file in the platform's hour refused; a
  module declares its own problem codes (`Registrar::problem_code`) and
  metrics, schema names that clash are refused, and config sections are
  checked at startup; `una seed` writes in resumable chunks with `--jobs`,
  `--plan` and `--stop-after`; NEO web and Studio are built in CI, advisory
  for now. The guardrails and the platform's offline query data were not
  yet reachable from a crate outside this repository; 0.6e's first slice
  made them so.
- **0.6e, first slice (done):** `examples/site`, a site laid out as a
  client repository is (its own workspace, lockfile and `.sqlx/`, a binary
  listing the standard modules and a `hello` module with a route of each
  kind, a migration, a config section, a permission and a problem code),
  built, linted, migrated and tested by a CI job of its own;
  `una_testkit::guardrails`, the query budgets, short lists, documented
  security, deprecations, problem codes, always-sent fields, card triggers
  and foreign-key indexes for any list of modules, which
  `bin/una/tests/guardrails.rs` and the site both run, the site over only
  what it adds; every crate with checked queries reads
  `SQLX_PLATFORM_DATABASE_URL` (its `sqlx.toml`), so a site's
  `DATABASE_URL` never reaches them and they compile from `.sqlx/` in a
  path or git checkout, held by a CI step with no database and a test of
  the files; `docs/modules-outside-the-tree.md`. Left: the site's image is
  written and not built in CI, and its client types and breaking check are
  run by hand.
- **0.6e, second slice (done):** `una-rs-client` builds, typechecks and
  packs on its own, its version that of `openapi.json`, while NEO and
  Studio keep using it from the workspace; the `client` job checks the
  generated files, the types and what a pack would hold. Nothing is
  published.
- **0.6e, third slice (done):** a streaming standby beside the compose
  Postgres (`--profile replica`) that the server reads from;
  `una_testkit::Replica`, which holds reads at a snapshot, so tests show
  what a lagging replica does; k6 scenarios against it, first numbers in
  `load/results.md` (20k people, 100k posts, home feed p99 31-50 ms, lag
  under 10 ms). It found that a write's answer was read from the replica (a new
  post answered `404` while it lagged) and that overlapping document builds,
  and two people following each other at once, could deadlock; all fixed,
  each with a test that fails without the fix. Then every write was made to
  read the primary for all its reads, chosen by the request's method before
  routing, and jobs and event subscribers too, so two edits close together
  keep both and a permission just taken away is honoured while the replica
  lags. `POST /sync` reads the primary as well, which the scale run should
  measure.
- **0.6e, the rest:** a replica locally with scenarios against it; the
  client package; the customization seam held by a test.
- **0.6f (done):** `neo/scripts/check-standalone.mjs` splits the
  committed `neo/` into a repository of its own in a temporary folder and
  installs, tests and checks the client there; it found that an install
  rewrote `apps/expo/package.json` and that no `.dockerignore` kept
  `node_modules` and local env files out of the images, both fixed;
  `neo/README.md` describes forks of una-rs NEO, the mirror's address left
  open; CI checks translations and, on `main`, builds the NEO and Studio
  images without pushing them, both advisory; `AGENTS.md` names the neo
  checks to run before committing. `neo/AGENTS.md` still describes NEO in
  UNA: another session has changes to it open.
- **Decided on 16 November:** images, the NEO mirror, the site template
  and the client package are published privately on the repository's own
  account (GHCR and GitHub Packages), moving to an organisation before the
  first client pulls; client projects take the crates as git dependencies
  pinned to a tag; the paid scale run waits until a client needs it; the
  MPL-2.0 exception for the sanitizer's two CSS crates stays.
- **Left of Phase 3:** the publish pipeline and the template repository,
  now unblocked; the customization seams held by a test, once the open NEO
  work lands; the scale run, when a client needs it.

The whole plan:

- **Release pipeline:** tags, changelog, published images for the server (with
  ffmpeg), NEO web and Studio; the build's commit in `/system/info`.
- **Modules outside the tree:** versioned kernel crates from a private
  registry or git, migrations owned by each module, and a template "site
  binary" repository where a client lists its own modules. No forks.
- **Forkable NEO:** mirror `neo/` to its own repository or move the una-rs
  layer upstream, and publish the client package, so customization forks keep
  working.
- **CI for `neo/`:** lint, typecheck, tests, client freshness, builds.
- **Upgrade policy:** `migrate --status` and `--dry-run`, an expand and
  contract rule, concurrent index builds, backup before migrating, a rollback
  procedure.
- **Self-host kit:** production compose or Helm, a complete example config,
  backup and restore, a direct database URL for listeners and cron,
  automatic node ids.
- **Observability:** metrics for pools, queues, outbox lag, sockets and
  caches; tracing; load shedding and a socket cap.
- **Scale proof:** seed 1M people and 50M activities on Linux with a replica,
  run the read and write scenarios, record plans and post-to-inbox lag.

### Phase 4: parity for a first cutover (six to ten weeks)

In blocker order: custom fields with a forms builder and their import; email
and push notifications with preferences; language overrides, Polyglot and
more locales; the importer's holes; privacy lists (UNA's per-item picks of
selected friends, relations and levels; profile privacy itself is P1,
below); social and OIDC sign-in;
messenger completion; the rich editor; sitemap, page meta and redirects from
UNA URLs; payments and paid levels; outbound webhooks. Then a pilot cutover of
one real client site with a full runbook.

In slices (mapped 16 November against UNA and una-rs): message overrides in
the database first (F0), which the next two blockers both need; then custom
fields as data (definitions and lists as rows, typed values one row per
value, an audience per value, `GET /profiles/{id}/info`, forms that gain
fields at runtime, a Studio builder, search by field, import) and
notifications by channel (kinds declare a group and defaults per channel,
preferences per profile, kind and channel, HTML email with one-click
unsubscribe, notification emails held and batched, push devices and an
APNs, FCM and OneSignal provider, import of UNA's settings). Both tracks are
server work that any client uses.

Done so far (16 November): F0 message overrides; F1 to F4 custom profile
fields (definitions, values, `GET /profiles/{id}/info`, forms at runtime and
NEO's widgets); N1 to N3 notification channels, preferences, HTML email
with one-click unsubscribe, and notification emails held and batched. The
splash and sign-in block were brought to UNA's latest design on the way.
N4 to N6 (17 November): push devices registered per session and removed
with it; APNs, FCM, OneSignal and Web Push (VAPID, RFC 8291, endpoints held
to an allowlist and pinned to checked addresses); delivery re-checked at
send time and worded in the device's locale. F5 (17 November): the
field builder, an admin API and a Forms app in Studio for fields, lists,
labels per language, displays, roles and audiences, with deletes purged by
a batched job. F6 (17 November): people and profile search filtered by
field (eq, any, range, age), matching only values a stranger may see by
the field's definition as it is now, in one statement per page with a
bounded scan (short pages carry a cursor). F7 (17 November): the importer
brings UNA's profile fields: standard inputs onto the seeded definitions,
the site's own as custom ones, with pre-lists, displays, level limits,
privacy (bounded by the profile's own), labels and values checked as
profile writes check them; a re-run changes nothing, `--full` removes
values the source lost, and what an admin made, changed or deleted in
una-rs is left alone, tracked by what the importer last wrote. A field
limited to some roles now binds its owner too. N7 (17 November): new
private messages by email and push, a `messages.message` kind never shown
in the app: one standing notification per recipient and conversation
while something in it is unseen, delivered only to members still in it
who haven't muted, hidden or read past it and aren't blocked, and deleted
when the conversation is read, so messages read as they come keep
nothing and queue no job of their own. A describer the messages module
installs words it when it goes out (the newest unseen message as plain
text, an edit as it is now), with a mark so the same message is never
announced twice; pushes wait a short delay from the first message of a
burst (UNA's skip of members in the talk, without presence), and each
channel then keeps quiet for a while unless what it announced was seen.
Notification emails are now worded by the mail job as it sends them, so
no message text waits in the queue. N8 (18 November): the importer
carries UNA's notification settings over. A fixed map takes UNA's handlers
to una-rs kinds (comments, replies, votes and reactions of every ported
module to the three social kinds, follows, friendships, mentions, reposts,
messages, group invitations, join requests and joins); where several
settings land on one kind's channel, email and push are off if any was and
the app only if all were, with the admin's switch and UNA's hidden events
as `allowed`. Site defaults are written where they differ from the kind's;
a member's "off" is always kept, an "on" only over UNA's own "off", so
nobody pinned in UNA is moved by a later default. The account's
`receive_updates` and `receive_news` come as its two email switches. A run
over an unchanged source writes nothing, what an admin or member changed
in una-rs since is left alone (settings and switches both, by what the
importer last wrote), and rows the source lost go on the next run. Unmapped
handlers, reworded email templates and choices of profiles not imported
are counted in the report; a source without the module is skipped. The
notification track is done but for client registration, which waits on the
NEO or native decision. P1 (18 November): profile privacy. A person's or
organization's profile says who may see it and who may start a conversation
with it (public, members, followers, friends or private; UNA's
`allow_view_to` and `allow_contact_to`), set in the profile forms. One
query reads a viewer's ties to a profile (block, friendship, follow) for
field reads, profile reads, the connection lists, the timeline and
conversations; a public profile, a guest, the owner and staff cost none. A
viewer the audience doesn't reach gets the profile as a stub (name, handle
and picture, `restricted`), `profile_restricted` on its information,
timeline and connection lists, zero counts, and a profile page with the
card alone; wherever a profile is embedded, one that isn't public comes
without `about` and cover for everyone, so the shared copy stays the same
for all viewers. Guests are listed and find only public profiles (their
own index), members all but private ones, and a search by field never
matches a profile a stranger of the viewer's kind couldn't open. Starting a
conversation or adding members answers `contact_restricted` unless each
profile's setting admits the viewer; follows and friend requests stay
open, as a friend request is how a friends-only profile is reached. The
importer brings both settings, never wider than UNA: selected friends,
relations, levels and unreadable values become private, a closed
organization friends-only, both counted; a re-run writes nothing and what
changed in una-rs since stays. Not done: NEO's private-profile screen and
Russian wording, a cover image's URL (still served to whoever kept it), and
a members' people list on a site where most profiles are private, which
still walks them. L1 (18 November): languages as data. A language is a row
(its own name, direction, on or off, order); a locale is known when it has
a row or a catalog in the binary and served unless switched off, the one
notion the public list (`GET /i18n`), catalogs (now with `direction`), the
switcher, registration, `PATCH /me` and every write of wording share.
Something is always served and the site's default always is. A member
sets their language on the account; emails, notification emails and
pushes are worded in what a stored tag resolves to (the tag, its language,
else the default), so a language switched off or removed moves its
members to the default. For admins, UNA's Polyglot on the server: every
key listed from memory with search over key and text, by module, and what
a language still lacks; overrides for any known language, so one can be
worded before it is switched on; keys of the site's own under `custom.`;
export of a language or of what it lacks, and import of a whole file,
all or nothing, with every bad entry named. Stored wording whose key a
release dropped is flagged, left out of catalogs and deletable; removing
a language removes its wording, regions included. A catalog in another
language must fit English's keys and arguments or the server won't start.
The importer brings UNA's enabled languages, so members keep their
language and a Russian site its Russian field labels, and leaves alone
what an admin or member changed since. L2 (18 November): Studio's
Languages app. The list shows each language with how much of the site it
words; add (not served until switched on), rename, order in one write
(`PUT /admin/i18n/languages/order`), make default, delete. A language's
keys: search, by module, all, missing, changed or orphaned, a page at a
time; each message edited in place with its arguments checked before it is
sent, text typed but not saved kept through searches and reloads of the
list, export of the language or of what it lacks, and import with every
refused entry named. The server applies a change of wording on the node
that took it, so a read straight after is current; export and import
moved under `/admin/i18n/languages/{locale}/`, and a stored message can be
deleted by key in the query. NEO sends a signed-in member's choice of
language to the account, and reads `{{` as a brace wherever it has the
catalog. Checked by hand in the browser against the local server: add,
word, serve, order, default, delete, with the audit rows. Not done: a
Russian catalog (L3), plural forms (L4); NEO still shows `{{` as written
in page, block and menu titles and words guests' pages in English
whatever they pick (both in a file another change holds); standard field
labels have two writers with different length limits; text blocks and the
splash still match translations by their own, case-sensitive tag; export
and import were not exercised in the browser.

L4 (19 November) gives messages plural forms: `{count, plural, one {#
message} other {# messages}}`, with exact numbers (`=0`), `#` for the
number, and the branch chosen by the CLDR rules of the language the
message is written in, which for a borrowed message is not the language
asked for. One reader in the kernel serves the strict check on write, the
lenient reading of what is stored and the rendering, and one in the
client package serves NEO and Studio; both run the same table of cases
from one file, and a review's 115,000 inputs through both gave the same
output. The server's rules are ICU4X's (compiled in, cached per
language; a script in the tag is dropped and a region kept). The catalog
(`GET /i18n/{locale}`) names the language of each borrowed message that
has a plural. A malformed plural is refused on write and on import with
`invalid_plural`; a built-in catalog that doesn't read strictly, or whose
plural lacks a form its language uses, stops the server at startup. The
seven English messages with a count read right for 1. Studio offers a
plural for the arguments that count, with the forms the server says the
language has, names forms a plural lacks and previews it for sample
numbers. The same change takes `lettre` to 0.11.24 for six advisories of
that week (RUSTSEC-2026-0560 to -0565: forged replies over STARTTLS,
command injection after a bare line break, two panics, a misrouted
quoted address, unbounded reply buffering). Not done: the native app's
runtime (Hermes) has no `Intl.PluralRules`, so it would show the `other`
form for every count; nothing a client words has a plural yet, and it
needs a polyfill before one does. A browser's plural data and the
server's are different CLDR releases and disagree for some seventy minor
languages, so Studio's preview says it is the browser's reading. NEO's
page titles are still filled in without a language (the file another
change holds).

L3 (19 November) ships Russian in the binary: a `ru.json` beside each of
the 21 English catalogs, 730 messages, every key (a test names any that
lacks one, so a later key can't ship without its Russian). 411 are word
for word UNA's Russian pack, 222 are new in its vocabulary, and 97 depart
from it where a native-level edit of every message found it wrong or
poor («Продвинутые» for Featured, «хроника» for the feed, clipped and
inverted country names); `docs/i18n-russian.md` holds the glossary, the
sentence patterns (no verb agrees with a person's gender or number) and
every departure. A built-in language other than English is offered, not
imposed: listed in Studio, served once the site switches it on or makes
it the default (which gives it its row), so an upgrade adds nothing to a
site's switcher; reordering takes no language, a row that says off is
refused as the default, and a settings write without `default_locale`
keeps the stored one. The importer switches on a built-in language UNA
has enabled. The role email no longer builds part of its sentence in
code. Not done: six country names are left as UNA has them for the
owner (Белоруссия, Молдавия, Бирма, Свазиленд, Македония, Чешская
Республика, the last three outdated in English too); role titles in
emails are data and stay in the language they were written in; NEO's own
client strings have their own `ru.json`, not reviewed here; nothing was
measured for clipping in NEO or the native app.

I1 (19 November) is the first of the importer's holes: the files of profiles
and posts. With UNA's `storage/` directory given, `una import` brings
profile pictures and covers (persons, organizations, groups), post
covers and attachments, discussion covers and attachments (a discussion
answers them as `media`, read-only for now), the photos, videos and
files of timeline posts, and the pictures UNA's editor embedded in a
text, which become attachments since una-rs's rich text holds no
images. A file is brought once and recorded with the item or profile it
was brought for, in the transaction that writes it; it follows UNA
until someone changes it in una-rs, and `--full` removes what UNA
dropped. Nothing gets wider: an attachment is seen with its item, a
file is taken only from the item's owner as UNA lists them (a ghost
another member planted on an item isn't), and an editor picture only
for the member who uploaded it, since UNA serves those through signed
links and an id in a text proves nothing. A `--files` that isn't UNA's
storage, or lacks the directory of a local storage that has files, is
refused before anything is read; files in a storage kept elsewhere (S3)
are counted. Files are read and stored outside the database
transaction. An item deleted in una-rs stays deleted on later runs,
which until now a full run undid. Not done: comments' files, link
previews' pictures, S3-backed storages, members attaching to or
removing from a discussion, NEO showing a discussion's files, and a run
against a real UNA site (only the fixture). The 32 node ids imports
have are used up; the next kinds of row share the last one by parts, as
the kinds of file do.

I2 (19 November) brings what members did to content and to each other:
comments on timeline posts (with UNA's moderation), likes, reactions and
scores on items and comments, favorites, follows, friendships and
requests, group bans, timeline mutes, open reports and timeline view
counts. UNA's like becomes the reaction `like` and its score a vote; a
member keeps one reaction per item, the one UNA's button showed, so a
count can be lower than UNA's by those who gave both. UNA has no block
between members: its bans are a group's, and a row a person made, which
UNA never enforced, is counted rather than made a block. Every mark is
remembered with what was written, so it follows UNA while it is still
the importer's, a member's change here holds on every kind of run, and
`--full` takes back what UNA took back; a row UNA reused the id of is
told apart by its member and date. Counters are made equal to the rows
in the transaction that writes each batch, so a run that stops leaves
none wrong, and unchanged rows are no longer rewritten (cards were
re-versioned on every run). Bans and mutes are read whole every run, so
a lifted one goes on the next. Comments a UNA moderator held or hid are
held or hidden here by `--full`, unless a moderator here decided. Fixed
on the way: a full run deleted follows made in una-rs and brought back
friendships ended here, members re-imported as fans were un-banned, and
link previews re-versioned every card that showed them. Import ids now
have lanes, room for 217 more kinds. Not done: star ratings, marks,
comments and reports on profiles, relations, favorite lists and comment
pictures (counted); a UNA approval of a comment held here isn't
followed; nothing measured at scale.

I3 (19 November) brings events and private messages. A UNA event, a
profile there, is an event item here: its dates as the instants UNA
stored, its zone, place, cover and pictures, comments and marks, and its
accepted fans as Going. Closed and secret events, and whatever was
posted in an event's context or on its timeline, are kept to their
authors, una-rs having no audience of an event's answerers; a post on
anyone's timeline is no wider than that profile is. Private talks of the
messenger and the conversations module's conversations become
conversations: members as UNA lists them (read whole every run, so
whoever UNA took out or who deleted it there is out on the next run),
read markers as UNA counted unread, mute and star; talks of pages,
groups and events, drafts (also an edited one, which UNA gives its
recipients rows), calls and moderated comments stay out. A direct
conversation UNA adds someone to becomes a group, so the pair's next
direct message isn't read by a third. Once someone has written in a
conversation here, UNA's changes to its members stop applying, and once
the two lists differ UNA's new messages stay out, so nothing written
here reaches someone new and nothing UNA stopped showing someone
reaches them here. An event edited here still narrows when UNA narrows
it. Nothing is sent: no notification, email, push or outbox row. Ids
UNA hands out again (older MySQL) are new rows. Not done: repeats,
sessions, questionnaires, tickets, check-ins, event roles, message
reactions, saved messages and calls (counted); UNA's edits of older
messages arrive with `--full`; nothing measured at scale.

MS1 (21 November) gives private messages reactions. A member reacts to
a message with one of the site's emoji (`messages.reactions`, 1 to 20, by
default the fifteen UNA's emoji picker shows as frequently used and five
more) and takes it back (`PUT` and `DELETE /messages/{id}/reactions/{emoji}`,
both idempotent, `204`); `GET /messages/reactions` lists the emoji. The
allowlist is a messages setting, not una-social's reaction kinds: UNA's
messenger lets members pick any emoji, and content's reaction kinds are
names with meanings (`like`, `love`) that a site's feed uses. A variation
selector (U+FE0F) doesn't tell two emoji apart, and the site's spelling is
stored; an emoji a site stops offering stays on messages and can be taken
back, not given. Who may react is who may write: a member who left, a
non-member (staff too), a deleted message and, in a group, a message by a
profile the viewer blocks are `404`; a direct conversation across a block
`403 blocked` or `contact_restricted`. Reacting has its own permission,
`messages.react`, 600 an hour, spent only once the checks pass; taking back
isn't counted. `Message.reactions` (emoji, count, mine; the first used
first) is read in the page's own query, so `listMessages` stays at 3 warm
and 5 cold with reactions on every message (the guardrail seeds them); a
group member doesn't count reactions of profiles it blocks, as it doesn't
see their messages. Deleting a message deletes its reactions, in the
handler and in the importer's deletion; a deleted profile or direct
conversation takes them by cascade. `messages.reacted` (ids only) goes to
the members who see the message, less those who block its author or the
reactor. Messages are no sync type, and a conversation's digest doesn't
cover reactions, so nothing in sync changes (`docs/sync-design.md`). The
importer brings `bx_messenger_jot_reactions` onto the allowlist
(`crates/una-importer/src/message_reactions.rs`): `reaction_not_allowed`,
`no_message`, `message_deleted`, `no_profile` and `already_there` are
counted, each brought reaction is remembered with who, which emoji and
when, a full run takes back what UNA took back, and one taken back here
stays taken back; the votes of UNA's reaction object on jots
(`bx_messenger_jots_rvotes_track`), which its messenger doesn't show, stay
counted (`message_reaction_votes`). NEO's `messenger.ts` maps reactions
onto the reactions molecule and answers its vote and UNA's `jot_reaction`
(`react_jot`), counting the change itself since the routes answer `204`;
routing the molecule's `system/do` call to it needs a line in
`lib/una-rs/index.ts`, left to the coordinator. Open: whether a reaction
notifies the message's author in the app (UNA alerts `reaction_add`,
`onReactJot`); none does in this slice. Not done: a route answering one
message, so a client can refresh an older message's reactions after a
hint (NEO refreshes those on the first page only).
After review: taking a reaction back asks only for current membership
and a message not deleted, so a member who blocks someone may still take
back what they gave them before (a direct conversation answered `403`, a
group `404`, and the other side kept counting it). Spellings that differ
only by U+FE0F are one emoji everywhere: a `PUT` doesn't add a second
spelling beside the member's first, a `DELETE` of either spelling takes
it back, the page groups by the bare form and shows the site's current
spelling, and the setting refuses two entries alike but for it, and an
entry of characters that show nothing (variation selectors, joiners,
combining marks, tags). A `PUT` of a reaction the member already has
answers `204` before the quota, so retries spend nothing. Every write that
finds a message (`find`: edit, delete, react, unreact) reads it again under
the conversation's lock, so a delete that committed while it waited is
seen; an edit could write text back into a tombstone before. The importer
hands a reaction over when UNA gives the same one a new id (taken off and
put back, or written again): the reaction written for the old id, still
as written, becomes the new row's with its date, and the old id is
forgotten, so a full run no longer takes it back; a remembered reaction on
a message deleted since is counted `message_deleted` and forgotten, not
`changed_in_una_rs`. NEO's `messengerVote` toggles only on `system/do`,
answers `get_performed_by` with nobody, and offers each of the site's
emoji to one member (`per_user` is the list's length).

MS2 and MS3 (21 November) give the messenger search, history opened at a
message and saved messages. `searchMessages` finds a conversation's
messages with every word of `q` (2 to 100 characters, no control
characters), each word's ending open (`meet` finds `meeting`) but for a
word of one character, which finds only itself, and of more than ten
words the ten longest: the words are split and normalised by Postgres
(`to_tsvector('simple', q)`) and quoted as tsquery reads a word, so
nothing typed is an operator. That is closer to UNA's `LIKE` in
`findInHistory` than `websearch_to_tsquery`, which needs whole words, and
suits a search typed as one goes. Words live in a new table,
`message_search` (GIN on the document, btree on conversation and id), as
`content_search` does for content, each word as its conversation's
(`<conversation id>:<word>`), so the GIN index keeps a conversation's
entries apart and a search, for a word's beginning too, reads only its own
conversation's, whatever the site holds; a document has the words of a
message's first 100,000 characters, at most 4,000 of up to 200 bytes,
within the megabyte a tsvector holds (imported messages aren't held to
`max_length`). The statement reads the hits through the GIN index and
orders them when there are up to 2,000, and otherwise walks the
conversation newest first, which soon fills a page with a common word;
the walk names its conversation as a range of one value from a subquery
and orders by it, since as an equality a custom plan for a large
conversation walked the whole table's primary key, and as an equality to
a subquery (what the second review proposed) one guessed the conversation
an average one and read all of it to sort; `load/results.md` (21
November) has the plans and figures, before and after both reviews. They are written by a trigger on
`messages`, not by the handlers as the plan said: a trigger covers the
importer's messages and edits, SQL, and old servers during a rolling
upgrade too, as AGENTS asks of caches. Messages from before the migration
are indexed by `messages.index_search`, oldest first, up to the newest
message there was when it ran (`message_search_backfill`, one row, gone
when done): batches of 1,000 under `una_kernel::jobs::in_batches`, 10,000
or 20 seconds a run, each run queuing the next on one of two unique keys in
turn, so there is one chain however the cron (hourly, to start it and
restart it) and double deliveries queue (a chain's run that finds the next
key still held by the run before it, done and not yet off the queue, fails
and is retried rather than leaving the chain to the cron); a batch locks
its messages (`FOR SHARE`), so a message deleted while the batch reads it
can't be written back with its words after its trigger removed them;
what the trigger wrote is left as
it is. Only current members search: staff with `messages.moderate`, who may
still read a conversation's history, get `404` (the access model keeps
search under the viewer's own audience). A group member doesn't find what
profiles it blocks wrote; a direct conversation is searched across a block,
as it is read. `listConversations` takes `q` (1 to 100 characters, a
title or another current member's name or handle, `ILIKE` with the
wildcards escaped) over the viewer's own inbox, so hidden and left
conversations stay out; one character is allowed there, since it filters
one's own list. `listMessages` takes `from` and `order` (`older`, with
`from`, newest first; `newer`, after it, oldest first), one page query with
two branches of which Postgres runs the one asked for, so it stays at 3
warm and 5 cold either way; its cursor remembers its way. `getMessage`
answers one message for a current member who sees it, with the reactions'
`404`s (staff too: reading by id under a sensitive permission waits for
A5), which answers MS1's open question: NEO refreshes a message after
`messages.updated` and `messages.reacted` with it. Saved messages are
`message_saves` (member, message, its conversation, when), `PUT` and
`DELETE /messages/{id}/save`, idempotent, `204`, and `listSavedMessages`
the latest saved first (or one conversation's): only from conversations the
viewer is still in, so a group they left shows none until they're back,
and a hidden conversation's still show, there and under `filter=saved`
(after review: the filter left hidden ones out, so NEO's Saved section,
which lists talks and then each one's saves, couldn't reach them; UNA's
`getSavedLotIds` lists every lot holding a saved jot); a deleted message's saves
are deleted with it (handler and importer), a cascade takes the rest; in a
group one by a profile the viewer blocks isn't listed, can't be saved, can
be taken back. `MessageViewer.saved` is an `EXISTS` in the page query, as
is `owner`, which `render_messages` read from an argument before, now a
column, so a saved page from several conversations is right for each.
`owner` is a group's owner only, as `Membership::owns_group` has it.
`listConversations` takes `filter=saved`, for NEO's Saved section, which
lists talks holding saved messages, hidden ones too: the inbox's partial
index holds only conversations not hidden, so that filter reads its page's
ids from the viewer's memberships and then their rows (`view::rows_for`).
`listMessages`' bounds and `listSavedMessages`' cursor are written as
`COALESCE` to the end they stand for, and the saved list is two statements
(with and without `conversation_id`), so generic plans keep them on their
indexes. Budgets: `searchMessages` 4 warm and 6 cold (membership, the
hits, the messages as `listMessages` reads them, the uploads),
`listSavedMessages` 3 and 5, `listConversations` with `q` 2 and 4 and with
`filter=saved` 3 and 5, `listMessages` the newer way 3 and 5. The
importer brings `bx_messenger_saved_jots` (`saved_message`), dated as their
messages, since UNA keeps no date, for members of the conversation here
(`not_a_member` otherwise), following UNA as the reactions do: remembered
by jot and profile, read whole each run (the table has no ids; its pages
are `jot_id > ? OR (jot_id = ? AND profile_id > ?)`, which MariaDB reads
as a range where a row comparison reads from the index's start), what UNA
dropped taken back on a full run while it is as written, what a member
changed here left alone. NEO's `messenger.ts` answers the talks search,
the Saved section (talks and their saved messages), a talk's search and
the jot's bookmark from these routes. Not done: a hint to the viewer's
other devices when they save (none is sent; see `docs/sync-design.md`),
searching across conversations at once, search in the Saved section
(UNA's `term` there), and a bound on the walk for a word just past 2,000
hits in a very long conversation, or one whose hits are mostly by
profiles the viewer blocks; NEO's talk search pages by its own offset over
una-rs's cursor, and cuts a term by code point, as una-rs counts it.

MS4 (22 November) gives the messenger clearing a talk for oneself,
mentions, and talks of groups and events, and closes what MS2 and MS3
left. **Clearing** (`POST /conversations/{id}/clear`, `clearConversation`)
writes `conversation_members.cleared_message_id`, the conversation's
newest message then, and moves the member's read marker to it: their
history starts after it and the others keep theirs. UNA's `clear_convo`
deleted the whole talk's history for everyone, its author's or an
admin's to do; the brief chose the member's own view, as a modern
messenger's "clear for me". Everything the member reads follows the one
column: `listMessages`, the last message and the unread and mention counts
in both inbox queries, `searchMessages` (both branches), `getMessage`,
`listSavedMessages` and `filter=saved`, and `find`, so a cleared message is
`404` to react to, save, edit or delete; a reply to one shows no words of
it. Saves of cleared messages are deleted with the clearing (after
review: hidden, they couldn't be taken out, since `unsave` finds no
cleared message). Staff with
`messages.moderate` read the whole history. Clearing again with nothing
new writes nothing; it stamps the member's row, so the change stream sends
the conversation to their devices (`viewer.cleared_message_id` is in its
digest), and `messages.cleared` goes to their own topic; what waited to be
emailed or pushed is dropped (`caught_up`). **Mentions**: `@handle` as
content's mentions read it (`una_social::extract_mentions`), resolved when
a message is sent or edited to the conversation's current members who
belong to its group or event, not the author, nobody blocking either way,
into `message_mentions` (message, profile, conversation, the text after
the `@`). The body isn't rewritten: `Message.mentions` gives clients what
to link (NEO's `messenger.ts` turns each `@text` into UNA's `bx-mention`
link, in text and outside links), so a handle changed later still links
the right profile, and the words and search are as written. An edit
writes them again and announces only whom it adds; a deletion deletes
them (handler and importer). The new kind `messages.mention`
(`MentionNote`) is a standing notification per recipient and
conversation, as `messages.message` is, worded by its own describer from
the newest unread message mentioning them, marked by its id so none goes
out twice, ended by reading past it, and timed by the messages settings.
It goes past mute (a decision: UNA's code skips muted talks for mentions
too, but a mention is what one mutes a busy group talk for) and isn't
shown in the app, since una-notify gives a kind with a describer no
in-app channel; `Conversation.mentions` (unread messages mentioning the
viewer, capped at 99, a lateral count in the same queries) stands for it
there. A mentioned recipient isn't in `MessageSent.recipients` for that
message, so one message is one push. **Talks of groups and events** are
group conversations with `group_id` or `event_id` (unique, keys `ON DELETE
CASCADE`, added `NOT VALID` and validated, indexes built concurrently):
UNA's lots of types 4 and 5. Opening one (`PUT /groups/{id}/conversation`,
`PUT /events/{id}/conversation`) starts it, with everyone who belongs, the
first time any member asks, rather than with every group at creation, so a
site's groups don't each carry an empty talk; its title is the group's
name or the event's title then, and doesn't follow a rename (not done).
Who belongs: a group's active members; an event's organizer and everyone
who answered it, going or maybe. Three SQL functions
(`migrations/*_messages_talk_rights.sql`) answer at every read and write
whether a profile belongs now (`messages_context_member`, in `membership`,
both inbox queries, `getMessage` and the notification queries), may write
(`messages_context_writer`: a group whose `post_policy` is `admins` lets
its owner and admins write, `403 admins_only`) and moderates
(`messages_moderator`: a group's owner, admins and moderators, an event's
organizer, a group conversation's owner; after review a group's only
delete the messages of those its roles put below them,
`messages_may_delete`, which `owner` in the page queries reads), so
leaving, removal, a ban or a role change counts at once.
The talk's own rows follow through subscribers to `groups.member_joined`,
`groups.member_left` and `events.attendance_changed`, which ignore what the
event says and bring the one profile's row in line with whether it belongs
now. That alone wasn't idempotent (review): a late `member_joined` put
back a member who had left the talk themself. They now put back only
whom they took out (`conversation_members.left_by_self`, below), so a
second delivery, a late one, or two out of order change nothing more,
still without an `Envelope::id` record. Starting a talk and following a member take one advisory
lock per group or event, so a member who joins while it starts is either
in its first rows or added after. Nobody owns a talk: adding, removing
others and renaming are `409 context_conversation` (new code); a member
may leave it (`hideConversation`) and stay in the group, and opening it
again brings them back; answering the event again doesn't (review). Talks are
deleted with their group or event, not archived (a decision: an archive
would be a read-only conversation nobody belongs to, which only staff
could read): `groups.deleted`, a new event the groups module publishes
when a group is deleted, and `events.deleted` take everyone out at once
and queue `messages.delete_talk`, which removes the messages a thousand at
a time under `in_batches`, then the conversation, and touches no talk with
a current member; a cascade from the group's profile or the event's row
does the rest if it comes first. A message's uploads are now let go by a
statement trigger on `message_media` however its row goes, so a cascade
no handler sees doesn't keep them claimed for ever. `max_members` doesn't
bound a talk; after review `max_talk_members` does (below). **From before**: saving
and unsaving tell the viewer's own topic (`messages.saved`, only when
something changed); every device of the profile gets it and the one that
saved ignores it, as no connection id is known to leave out. The search
backfill's cron stays, and a run that finds no note reads that one row and
returns. Reading one message by id as staff still waits for A5. **Budgets**
are unchanged: clearing, mentions and context are columns and lateral
counts of the queries there were, and the guardrails pass as they were.
The **importer** brings a jot's mentions (UNA's editor writes `<a
class="bx-mention" data-id data-value>`; `message_mention`: `not_a_member`,
`no_profile` counted), written again with UNA's edits and gone with its
deletions, quietly. After review it brings UNA's group and event talks
too (below). NEO's `messenger.ts` answers `clear_convo` (the gear
menu offers "Clear history"), renders mentions, leaves "Edit participants
list" out of a talk's menu, and takes `messages.cleared` and
`messages.saved` from the socket; NEO has no way to open a group's or an
event's talk yet (the group and event pages would need a button calling
the `PUT`), and its talk list shows one once opened. Open for the user:
whether a group's owner should also clear a talk for everyone, as UNA did;
whether mentions should be shown in the app list of notifications too,
which needs una-notify to let a described kind have that channel; whether
UNA's "mentions" list of talks (`getReactionsMentionsLots`) is wanted as a
`filter=mentions`; and whether a talk should start with its group.

MS4 after review (round 1, 22 November). **Leaving a talk sticks**: a
member who leaves a group's or an event's talk themself
(`hideConversation`, or removing themself) has `left_by_self` set, a new
column of `conversation_members` (`migrations/*_messages_talks_left_and_rights.sql`),
and the subscribers put back only rows they took out, however often or
late `groups.member_joined` or `events.attendance_changed` comes (a worker
that died before acking, an answer changed from going to maybe). Opening
the talk brings them back; so does leaving the group or the event and
joining it again, since being out of it clears the mark (a decision: a new
membership is a new start). Chosen over an `Envelope::id` record, which
would catch the same envelope again but not a later one of the same
membership. **Access at once everywhere**: `listSavedMessages` (both
statements), `filter=saved` and the unread badge (`unread_count`) now ask
`messages_context_member` too, so a ban takes a talk's saved messages and
unread count at the moment it commits, not when the subscriber runs; each
inbox statement skips the function for an ordinary conversation, where it
is always true. **Closing without an event**: an event deleted by a report
(`set_state` to `deleted`, no `events.deleted`) or by the importer, and a
group deleted another way, are closed by a sweep, `messages.close_talks`,
every ten minutes: talks whose group profile is `deleted` or whose event
is, with a current member, closed as `close` does (everyone out, the
deletion queued), a hundred at a time within a minute; it reads talks only,
through their partial indexes. A suspended group's talk is hidden by
`messages_context_member` and kept, as the group may come back (a
decision). **A talk is bounded**: `messages.max_talk_members` (default 500,
2 to 2000) is the most members a talk has. Opening one of a group or event
with more is `409 talk_too_large` (new code); one who joins a full talk's
group isn't added, and opening it answers the same. Measured in
`load/results.md` (2026-11-22): each message's update of every member's
row is a few ms at 50 or 500 members, 25 to 54 ms at 2,000 and up to
200 ms at 5,000, under the conversation's lock. Joining or leaving a talk
now tells only who joins or leaves, and bumps the conversation once so a
connection holding it sees the new count; the others' lists learn the
member count with the next message (a decision: no write of every row per
join). The member count stays a window over the members' rows, bounded by
the setting; a stored counter wasn't worth a trigger at 500. **Rights**:
editing asks `check_writes`, so a member of a group whose posts became its
admins' doesn't edit (and mention through) what they wrote; reacting
doesn't ask it (a decision: as members react to a group's posts they may
not write). A group's moderators delete the messages of members, its
admins those of moderators and members, its owner anyone's, as they may
ban (`messages_may_delete`); listing reads it per message only when the
viewer moderates at all. Sending without an `@` no longer reads the new
message's mentions. **Importer**: a lot of type 4 or 5 is the talk of the
group or event its `url` names (`i=<page>&id=<item>`; the page's module
from `sys_objects_page`, else the default pages'), its members the item's
author and accepted fans, following UNA's on every run as any talk's do,
with no owner; a space's or another page's stays counted (`context_talk`),
one of a group or event not brought is `context_not_imported`, and a
second for the same group or one that has a talk here is
`context_talk_taken`. Who reads it is asked of the group or the event, so
an event's talk reads only once its answers are imported, later in the
same run. A jot's `bx-mention` links become their words (`@Ada`), which
clients link here; mentions are counted only for messages a run writes,
split into `author`, `not_a_member`, `blocked` and `no_profile`, with
`imported_total`. **NEO**: `messenger.ts` links a mention only at the
start of a word (`a@bob.org` is none), matches names escaped as the server
writes text (`&amp;`, quotes as they are), and on `messages.cleared` from
another device drops the cleared messages from the open talk. **Seeded
for the guardrails**: the direct conversation's messages mention each
other, the groups' welcomes mention Bob, and the first club's talk is
open with a message mentioning Ana; budgets are unchanged. **The generated
client** (`neo/packages/una-rs-client`) isn't regenerated here: the slice
may not touch it, so `check-generated` fails until the merge into
`m11-neo` runs `yarn workspace una-rs-client generate` from `neo/`, as
wave 3's did.

MS4 after review (round 2, 22 November). **A talk never goes by
cascade**: `groups.delete` used to run before `groups.deleted`'s
subscriber had closed the group's talk, and its last statement (or the
batch that removed an event posted in the group) took the talk and every
message by `ON DELETE CASCADE`, in one statement, without telling the
event talk's members. `una_groups` now has a registry of `Dependent`s,
what another module removes of a group itself, and the group's removal
waits (queued again 30 s later, each wait under a key of its own so a run delivered twice waits once) while any of it is left; the messages
module installs its talks there: the group's and those of the events
posted in it, until `messages.delete_talk` has removed them a batch at a
time. Closing a group's talk closes its events' talks too, the sweep
closes an event's whose group is deleted, and `messages_context_member`
counts nobody into such an event's talk (`migrations/*_messages_talks_of_a_groups_events.sql`),
so an answer to the event in the meantime puts nobody back. Chosen over
keys `ON DELETE SET NULL` with a `closed_at` column (a decision): a talk
whose group had gone before it was closed would have looked like an
ordinary conversation, a new marker needed an index built concurrently in
a file of its own, and the keys could only be added back `NOT VALID`; the
cascade stays as the last resort for a group removed by hand. **The
importer keeps the bound**: a lot of a group or event with more imported
members than `messages.max_talk_members` isn't brought
(`context_talk_too_large`, its jots `no_conversation`), as opening one
here answers `talk_too_large`, and a talk brought before takes the fans
UNA adds only while it has room (`talk_full`), the rest on a later run
that finds it.

MS4 after review (round 3, 22 November). **A wait never outlasts a dead
deletion**: the group's removal waited for as long as a talk of it was
there, but only closing the talk queued `messages.delete_talk`, once, and
the sweep looked only at talks with someone still in them, so a deletion
that ran out of attempts (or ran while someone was briefly back in, and
did nothing) left the group waiting every 30 s for good. `Dependent` now
has `release`, which `Dependents::hold` asks of each module that still
holds something before every wait: the messages module closes the group's
talk and its events' again, which queues each deletion unless one is
queued already (the unique key ignores dead jobs, and done ones are
gone). The sweep likewise takes every talk still there whose group or
event is deleted, members or not, paged by id, so an event's talk whose
deletion died is queued again too; it counts only the talks it changed,
so a run while the deletions are queued counts none. A removal that has
waited ten minutes says so in the log every ten minutes (a decision:
a warning rather than a metric, since a stuck one now means a deletion
failing on every attempt, which the dead job and its error show).

MS4 after review (round 4, 22 November). **One deletion a talk, however
many runs it takes**: round 3's "unless one is queued already" held only
for a deletion's first run. A run whose 60 s ran out with messages left
queued the next with no key and, done, gave up its own, so the group's
removal (every 30 s) and the sweep each found the key free and queued
another deletion of the same talk, which did the same: a large talk
gathered a chain of runs every 30 s, all deleting the same rows. Every
run now holds one of the talk's two keys (`messages.delete_talk:<talk>`
and `…:next`), taken in turn because a run can't queue the next under its
own, which it holds until it is off the queue; closing a talk queues a
deletion only when no job that isn't dead holds either, read in one
statement. A run that finds the next one's key held by a job not queued
(the run before it, done and not yet off the queue) fails and is tried
again rather than ending the chain. A run queued before this, with no
key, goes on under the keys from its next run.

I4 (19 November) closes the importer's list. The pages a site made in
UNA's Studio come with their blocks: html and lang blocks as text blocks
(sanitized as an admin's own, `{url_root}` links to the site's pages
rewritten), menu blocks as menus, and the list blocks that have a kind
here (posts, discussions, groups, people, media, hot); raw, custom,
image and other blocks, and services with no kind here, are counted by
name. The site's own menu items join the main, footer, add, account and
settings menus after the shipped ones, with links to brought pages
rewritten. Who sees a page, block or item is never wider than UNA's
levels: a level shut out takes away the roles its members hold here. An
admin's edit here holds, and a Studio save of a menu that only reorders
it doesn't stop its items following UNA; `--full` removes what UNA
deleted, and the importer's links to it. The report counts what a site
changed of UNA's own pages and menus and its own language strings, for
an admin to redo by hand. Pages can no longer take a path a client or
the server answers itself (`/api`, `/admin`, `/messenger`…), from Studio
either (`reserved_uri`). Not done: moved stock blocks and stock strings
edited in Polyglot can't be told from UNA's (it keeps no shipped copy);
page meta, injections and submenus aren't held by una-rs pages; a menu
item's place among UNA's own items isn't kept.

B1 (19 November) makes blocks between members whole; UNA has none. A
profile blocks another and nothing passes between them either way:
follows, friendship and requests go, as do pending group invitations;
neither can follow, befriend, invite, message, comment on, react to,
vote on, favorite, repost or answer the other's items, and each one's
items, comments, reactions and memberships leave the other's lists. The
blocker's notifications of the blocked's doing are taken back, their
direct conversation leaves the blocker's inbox (kept, for when they
write again), and in a group conversation the blocker no longer sees
the blocked's messages; open sockets of both drop what they hold. The
blocked side isn't told: it gets the blocker's profile as a restricted
copy, `404` on what it directs at the blocker and `contact_restricted`
on messages, and its own notifications stay; only the blocker is
answered `blocked`, so a client can offer to unblock. Every check that
a write makes is ordered with blocks of the same pair by a lock, and an
account blocks at most `graph.max_blocks` (1000). Staff can't be
blocked and see past blocks. `GET /me/blocks` lists them. Not done:
NEO's buttons, the Blocked tab and its wording; a grouped notification
("Bob and 4 others") stays as it is; what the blocked side can still
infer (counts against lists, silence in a shared group, the signed-out
view) is listed in `docs/api-shared.md`.

P2 (20 November) adds UNA's specific friends and levels as an audience,
`selected`: an item shown to friends its author picks, to holders of
roles it picks, or both. A picked person still has to be the author's
friend when they look, as UNA checks; the author and staff always see
it. Who was picked is told to the author and staff only, never kept in
the cards every viewer shares; an un-picked viewer's copy goes at once,
and a new item reaches the picked people's home feeds, also those
picked in a later edit. Roles that everyone signed in or restricted
accounts hold can't be picked (`role_not_selectable`), the database
refuses them too, and a deleted role leaves every item's picks. The
importer brings UNA's groups 6 and 9 as picks, never wider: picks who
aren't friends here, and levels with no role or a role anyone holds, drop
out, and an item with nothing left stays private. Relations (7, 8) stay
private, and so does UNA's custom group, which UNA itself shows to
nobody. Not done: NEO's picker (`docs/neo-pending-privacy-lists.md`);
reusable lists such as close friends; profiles can't be `selected`.

Access model (planned 20 November, [access-model.md](access-model.md)):
member roles on profiles and Studio roles on accounts, an owner in place of
UNA's Master, permissions instead of role names with no bypass for anyone,
sensitive permissions that need a stated reason and leave an audit row per
item opened (GDPR), and one audit log written in each change's transaction.
Its slices A1 to A6 join the blockers: A1 first; A2 and A3 before the
web track's Studio; A4 before payments; A5 and A6 before the pilot. UNA's
side is in [una-php-access-alignment.md](una-php-access-alignment.md).

A1 (20 November) stops the importer widening access and keeps a site's
last admin. Only an operator holding UNA's Master Studio role (role 1, by
its bit) becomes `admin`; other operators get no role until Studio roles
exist (`operator_without_master`), and a UNA without Studio roles makes
every operator admin, as it gave them all of Studio. Level 8 becomes
`moderator`. Levels count as `BxDolAcl` counts them: begun and not ended
(ends past 2038 read without `UNIX_TIMESTAMP`), on active person and
organization profiles of confirmed accounts, the latest begun first and
back-to-back rows run on; level 6 suspends the profile, not the account.
The importer remembers each role it inserted with its `granted_at`: it
changes or removes only those rows, a `--full` run takes away what UNA
took away, a role removed in una-rs isn't given back, and a grant or
re-grant here is never touched. An account deleted here stays deleted
(before, a re-import brought a deleted admin back, able to sign in with
the UNA password). One guard in `una_acl`, taken under locks on the admins
and their grants in one order, keeps a site that has a permanent admin
from losing it through the admin API, the CLI, account deletion (which
also keeps the last admin of any kind) or the importer, which keeps such
an account and notes `last_admin_kept`; `admin` can't be switched off.
`una admin grant-role` and `revoke-role` write audit rows in the change's
transaction. Not done: the guard counts an admin who can't act (unverified
email, suspended profile); admin roles 0.6 gave level-8 members and
scoped operators stay until removed (`admin_wider_than_una`); the lock
order in the importer's accounts batches has no test of its own.

A2 (21 November) takes role names out of checks. `Acl::grant` has no
`is_admin()` branch: `admin` holds every declared permission with no quota
by declaration, so an override counts for it as for any role, and its
storage limits are its row's (a migration clears the overrides and limits
a site had for it, which were never applied). Each check by role name became a
permission held by default by the roles that passed it: `content.view_any`
(the visibility predicate's staff clause, with the same shape and
budgets), `content.reveal_anonymous`, `content.view_picks`,
`social.view_hidden_results`, `social.skip_spam_check`,
`identity.profiles.view_inactive`, `graph.block_exempt` and
`agents.chat_any`; deleting another's poll asks `social.moderate`, and a
feed post's delete answer `timeline.moderate`. Tests take each of them
from moderators, and most from admins too, by override and see the power
go; one granted to guests reaches guests. The guardrail
`role_names_are_not_checked` fails the build for a role tested by name
(a method, a constant of `una_kernel::roles` by path or imported, a
literal compared, matched or listed, SQL picking `account_roles` by role)
outside a list of files with how many uses each has, so that a new use
in an allowed file fails too. `graph.block_exempt` reads the target's
roles from its standing and from the roles granted to its account. Not
done: the admin API still refuses overrides for `admin`, and storage
limits for it, until A3; `Acl::set_grant` refuses to take
`admin.manage` from `admin`, but a row written by SQL would still take
it; notifications go by an item's audience and don't ask the view
permissions; NEO derives its staff controls from role names (client
track).

A3 (21 November) gives Studio its own roles. Studio roles belong to
accounts (`studio_roles`, `studio_role_permissions`,
`account_studio_roles`, with `granted_by`, `granted_at` and an optional
end), apart from member roles: `owner` holds every Studio permission by
declaration and can't be narrowed or scoped, `operator` starts with UNA's
operator's seven categories, and sites add their own. The Studio
permissions are a family of keys under `studio.`, declared with
`Registrar::permission` (any module may; none names default holders):
UNA's seven categories, `studio.roles` and `studio.apps`. Member roles
never hold them, `admin` included, so the member role `admin` keeps its
member-staff powers and opens no part of Studio; `admin.manage` is gone,
and every account that held `admin` became an owner for as long as its
admin role lasted. Every admin route names what opens it in its document
(`x-una-permission`): a Studio permission, `studio` for any, or a
module's member permission (the categories, `admin.assign_roles`); the
mapping, by UNA's categories, is in [access-model.md](access-model.md).
Two guardrails hold it: one fails for an admin route that names nothing
declared (its checker has a test of its own), and one calls every admin
route as an account with every other part of Studio (refused `403
permission_denied`) and as one with any one of what it names (let in).
Sessions carry the account's Studio roles, so no list costs a query more.
`owner` is given and taken only by another owner, with a recent
confirmation, never from the site's last owner (`409 last_owner`, through
one guard under the admins' and owners' locks, for the admin API, the
CLI, account deletion and the importer), and every owner and the account
are emailed once when the owners change. `admin_holds_everything` is
lifted: `admin`'s member permissions and storage limits change like any
role's. `GET /me` adds the Studio permissions to `permissions` and lists
`studio_roles`. `una admin grant-studio-role` and `revoke-studio-role`
are audited and how a site with no reachable owner gets one. The importer
makes Master `owner` (as well as `admin`), UNA's other roles Studio roles
of their names with the categories their actions name, gives an operator
with no Studio role none (counted), follows UNA with `--full` as A1 does,
and emails nobody. The Next Studio gates its launcher and pages by the
Studio permissions. Decided where the brief left room: the passkey is a
setting, `studio.owner_changes_need_passkey`, off, since una-rs has no
passkeys (on, owners change from the command line only); the two-factor
switch is `studio.require_two_factor`, moved from `admin.require_two_factor`
with its stored value, and stays on by default, since off would have
turned two-factor off for every site on the default; the member role
keeps the key `admin` rather than becoming `administrator`; an owner
can't take their own owner role; the `studio` settings group is changed
by owners only; moderators keep Studio's frame (launcher, bookmarks,
notices), with no two-factor asked as before, for the moderation app;
listing modules
needs any Studio permission, as the launcher shows their apps; the audit
log is `studio.extensions`, as UNA files it. Not done: a Studio roles app
in the Next Studio (the API is there), NEO web's Studio link (it lives in
`neo/packages/app`), passkeys themselves, owners whose grant runs out
aren't announced, and UNA's `use mcp` has no part of Studio here.

A3's review (21 November) closes the ways to lose the last owner and the
apps a part of Studio couldn't use. A site keeps an owner with no end
date: an owner may go, be given an end or lose their account only while
another active owner holds the role with none, a first owner can't come
with an end, and the migration makes the active owner whose admin role
lasts longest permanent where every owner would end, so the last owner
can't expire. Giving an owner an end date, or an earlier one, emails every
owner and the account (`acl.email.owner_ending`, keyed jobs) rather than
letting the role lapse unheard; an owner can't change their own role at
all; owner grants take the owners' locks first, so two at once are one
change; only owners reword `owner`; Studio roles go to active accounts
only (`409 account_not_active`). The importer counts only active accounts
as owners it may rely on (UNA moving Master to an account it locked
doesn't take `owner` from the last active one), gives a role of UNA's name
that it never wrote only while it holds no more than UNA's
(`studio_role_not_ours_not_granted`), and audits the owners it gives and
takes, as account deletion audits an owner leaving. Holders of a member
role a site had given `admin.manage` keep all of Studio through a Studio
role of that key. Settings groups name their part of Studio
(`SettingsGroup::STUDIO`, UNA's category of their app): Designer's and
the site's default language are appearance, content modules' content,
timeline's and invitations' extensions, configuration every group, and
`listSettings` lists what the viewer's parts open, `studio` to owners
only. The category routes name `studio.content` with their member
permission, and the guardrail now fails for an admin route that names no
part of Studio. Studio's frame opens to `admin.assign_roles` too, for the
accounts app; the Next Studio shows module apps to their part, the
notification defaults to extensions, and a module app's permissions, blocks
and switch only to the parts that open them. Decided: the two-factor
default stays on, for the coordinator to confirm; an import still emails
nobody, its owner changes are in the report and the audit log. Still not
done: a Studio roles screen in the Next Studio (API and CLI only), and
NEO web has no Studio link anywhere to gate.

Its second round (21 November): `una admin grant-studio-role` refuses a
suspended or deleted account (`account_not_active`, naming the address),
as the API does, since such an owner can't sign in and the owners' guard
doesn't count it; the check moved into `una_acl::grant_studio_role_in`,
under a share lock on the account, so both paths keep it. Decided: no
flag to reactivate the account from the command line, since una-rs has no
reactivation of its own yet and an import that suspended the account would
suspend it again; an operator reactivates first. A module app's extra
tabs show only to what their routes check: Categories to `studio.content`
or the module's `manage_categories`, Requests to `studio.extensions` or
`invites.manage`.

Its third round (21 November): invitation requests can be handled only in
the Invitations app's Requests tab (`queue.invites` is that tab's live
topic, not a moderation queue; the Moderation app has none for them), so
`listInviteRequests` and `decideInviteRequest` now open to
`studio.extensions`, the Invitations app's part, as well as to member
staff with `invites.manage`, and name both in `x-una-permission`. A site's
first owner, made with `una admin grant-studio-role`, holds no member
staff role and handles requests through Studio. Decided: the Studio path
asks what Studio asks (two-factor where `studio.require_two_factor` is
on, and a recent confirmation to decide); the member path asks what it
always has, so a moderator isn't newly asked for two-factor. Every
decision is audited (`invites.request.approve`, `invites.request.reject`)
in its transaction, by whichever path. `queue.invites` opens to the same
two. The permission guardrails check a route outside `/admin/` that names
`x-una-permission` as they check an admin route (it must name a part of
Studio, and `admin_routes_need_what_they_name` calls it), rather than
refusing the extension there. Still not done: a moderator with
`invites.manage` and no Studio role can't open the Invitations app, since
the app's frame reads admin routes no member permission opens; they can
call the routes, and no client but Studio shows the requests. After merging: the
launcher's count of invitation requests follows the same pair as the
routes (`studio.extensions` or `invites.manage`), so a first owner sees
it; and the ACL's overrides and Studio roles' permissions reload from
statement triggers on `role_permissions` and `studio_role_permissions`
(`ext:acl`), so a change by SQL or the importer reaches every server, not
only one the API made.

A4 (21 November) puts member roles on profiles, as UNA's levels are.
`profile_roles` holds the roles of person and organization profiles (a
group holds none), and `account_roles` stays for the account itself, what
stands for UNA's account profile: a request's roles are its active
profile's and its account's, so switching profile changes them, and the
session cache follows through triggers on `profile_roles` and on the
session. An account acting as no profile holds the new derived role
`account` (UNA's level 2) in place of `member`: it sees what everyone
sees and may make a profile (`identity.profiles.create` is held by
`account` and the members), and nothing that needs one; `account` can't
be granted or picked. The migration moved every role but `admin` to each
of its account's person and organization profiles, whatever their status,
with `granted_by`, `granted_at`, the end and the reminder, kept it on an
account with no such profile, and left `admin` the account's (it came from
`una admin grant-role` or UNA's Master, both the account's); the
importer's records moved with the rows, so a `--full` run takes a copy
away from a profile UNA gives no level to. Quotas stay per account:
`consume` counts in `permission_usage` by account, every caller passes the
viewer's account, and only the quota's size follows the acting profile's
roles. `grantRole` takes `profile` in its body and `revokeRole` as a query
parameter; without it the role is the account's own, as before, so
nothing broke for clients (`breaking.mjs` finds none). `listAccounts`
answers each account's `profiles` with their roles in the same two
queries, and `role` lists the accounts holding it either way; `listRoles`
counts an account once. The last-admin guard counts an account's own
admin grant and its profiles', once per account, and refuses losing a
grant only when no other permanent one of that account is left; `una
admin grant-role` and `revoke-role` take `--profile` (a handle or an id)
and change the account's own role without it. Reminders and grant emails
name the profile. The importer gives UNA's levels to the profile they are
on, never the account's other profiles, with A1's rules per profile
(`profile_role`), Master's `admin` to the account (`account_role`), and
doesn't import a level on UNA's account profile, which UNA doesn't count
(`level_on_account_profile`). The role-name guardrail reads SQL on
`profile_roles` as on `account_roles`. Decided where the brief left room:
the account's own roles stay, as UNA's account profile and the
compatibility path for the API and the default of the CLI, rather than
every grant naming a profile; `admin` stays on the account in the
migration; `account` replaces `member` only while no profile acts, so a
site's overrides on `member` still count for profiles; a level on UNA's
account profile isn't imported, since UNA ignores it and giving it to the
account would widen access; a profile's status doesn't stop its admin
grant counting for the guard, as before; the member role keeps the key
`admin`, and `studio.require_two_factor` stays on by default. Not done:
Studio's accounts screen still shows and gives the account's roles only
(the API has the profiles; the client is regenerated after merging), and
a site's own UNA levels don't become roles of their name yet.

A4's review, round 1 (21 November): taking a role without naming a profile
now takes it from the account and every profile of it, the meaning it had
before A4 (`una_acl::take_role_everywhere_in`), since after the migration
the old request matched no row and still answered 204, leaving a demoted
moderator moderating; `account_only` (`--account-only`) takes the
account's own grant alone, and Studio's "Whole account" row uses it. The
last-admin guard counts a profile's `admin` only while the profile is
active, since a pending or suspended one acts without it (suspending a
profile that holds the last one isn't refused yet: an open question in
access-model.md). The migration copies a row the importer gave only to the
account's imported profiles, with the record, so `--full` can take it
away, and none to a profile made in una-rs; upgrade.md says to run
`--full` once after upgrading, and names `accounts` and `roles` beside
`profiles` among the tables whose writes wait for it. Also: one reminder
per migrated term (the first copy keeps it), a trigger refusing a group's
`profile_roles` row, derived roles refused on every grant path
(`roles::DERIVED`), `account` placed before `member` with the later roles
moved down, a session's profile roles read only for its own account and a
moved profile dropping both accounts' sessions, `level_on_account_profile`
counted once per imported account with a level in effect, and tests for
the migration on a filled database (`profile_roles_move.rs`) and for a
quota shared across profiles over HTTP. Decided: the fix edits
`20261121000320` in place, since no database outside tests has applied it
(the slice isn't merged), rather than adding a correcting file.

A6 and A5 (22 November 2026) make the audit log the record GDPR sites need
and put members' private data behind a permission, a reason and a record
([access-model.md](access-model.md), "How A6 built it" and "How A5 built
it"). A6: one writer (`una_acl::Record`), always in the change's
transaction; the after-commit `audit()` is gone and its thirty callers do
their change and their row together, caches reloaded after the commit. Rows
name the acting profile and whom they are about (account, profile, item);
moderation decisions, staff edits and deletes of others' items, elevations
and private reads are recorded. The database refuses to change a row or
remove one younger than `audit.retention_days` (a trigger, every role),
retention runs daily in batches through a `SECURITY DEFINER` function, and
`listAudit` filters by action or family, actor, subject and time on its
keyset, each with an index and a guardrail budget; the web app's Audit log
filters on the server and keeps the filters in the address. A5: sensitive
permissions are declared (`PermissionSpec::sensitive`), held by nobody by
default, opened per session with a reason for 15 minutes
(`POST /me/elevations`), each read audited with the reason; the visibility
predicate lost its staff clause (`content.view_any` split into
`content.view_unpublished`, by id only, and the sensitive
`content.view_private`); moderators read reported items by id without an
elevation, audited; staff read a conversation they aren't in through the
same audited read, one row per member, and still can't search, react or
save there; hidden profile fields need the elevation in `getProfileInfo`.
Decided where the brief left room: the append-only guard is a trigger that
holds for every role, with a privileges recipe for sites that run the app
as a role that doesn't own the tables (docs/upgrade.md), rather than a
second database role una-rs itself needs; retention is 30 to 3650 days,
read by the database too, and with the elevation settings an owners' group;
a reason is always written (10 to 500 characters) and, where a site lists
reasons, one is also chosen; an elevation is per session and replaced by a
new one for the same permission; a holder without an open elevation gets
`404`, not a code saying elevation would help; a read's row is written
before what was read is served and stays if serving fails after (tested);
`messages.moderate` keeps its key and becomes sensitive rather than a new
`messages.read_any`; a page of messages is audited once per member, naming
the messages, rather than once per message; picks shown in feeds go to the
author only; discussions' restricted categories and events' attendees
follow the viewer's roles and blocks, staff included; account email
addresses in Studio's accounts screen stay `studio.users`' (a question
in access-model.md). Not done: profile edit forms and writes still ask
for `fields.view_hidden` held, not open; no client opens elevations yet;
the Next Studio's audit screen uses no filters until its client is
regenerated; una-rs has no suspension route to audit; passkeys.

Review round 1 of A6 and A5 (22 November 2026). What an elevation or report
access opens is read, never joined: every write that takes part in an item
(comments, reactions, votes, favorites, polls, views, reports, reposts,
event answers, discussion subscriptions) asks the audience rule alone
(`una_content::visible_to_take_part`), so a moderator can't comment on a
private diary or report an item they read under an elevation and so open
it to every moderator. The review queue records reading a waiting item
whose audience leaves the moderator out (`moderation.read`), and report
access is read from the primary. Profiles' audiences and blocks bind staff
(the new sensitive `identity.profiles.view_restricted` opens them, each
read recorded), and the edit form's hidden field values wait for an
elevation of `fields.view_hidden`, recorded. Staff in groups are recorded
(`group.*`) and can't make themselves members as staff. Discussions'
staff edits, deletes, locks, pins and resolutions are recorded. A sensitive
permission is the owners' to give, never to a role everyone or every
member holds, and a role copied from one that holds it is a grant, mailed.
The retention's history is kept by the database and a shorter retention
waits for the longer one, so shortening it erases nothing; pruning and
`listAudit`'s time range read id ranges; subject queries are recorded
(`audit.read`); the audit migrations are split so that the key's drop is
the only lock on `accounts`. Decided where the brief left room: staff
reading a profile past its audience needs an elevation rather than only a
record, since a profile's `visible_to` is a member's privacy choice like an
item's audience, and starting a conversation stays `edit_any`'s; the
review queue records rather than withholds, since a moderator can't judge
what they can't read; a subject query's own `audit.read` row is written
first and shows in its own answer; staff joining a group by a link they
made as staff is refused, not only recorded; `content.reveal_anonymous`
stays a plain permission (an open question), as do the several
`report.read` rows of one view (operations.md, "Size"). Not fixed here:
the NEO generated client, which the coordinator regenerates after the
merge (this slice may not change `neo/packages/una-rs-client`).

Review round 2 of A6 and A5 (22 November 2026). Staff can't walk around
the group rule: a link made by any profile of their account lets none of
them in, and staff who opened a group's visibility or join policy as staff
can't then join it (`staff_self_membership`); any other join of theirs is
recorded in its transaction (`group.join`). Handing out a role that holds a
sensitive permission is owners' only, recorded with what it reaches, and
every owner is mailed the new holder's name. Other accounts' addresses in
`listAccounts` are masked unless the new sensitive
`identity.accounts.view_email` is open, each account on the page recorded.
Decided where the review left room: the "opened it" rule reads the staff
member's own `group.edit` rows rather than a new column, so it needs no
migration and holds for as long as the log keeps the edit; an owner may
give a sensitive role to themselves (recorded, mailed), since they could
give the permission to a role they hold; an address searched for is shown
whole and records nothing, since the row only confirms what the searcher
typed; the masked form keeps `email` a string, so Studio's clients don't
break. Still not done here: the NEO generated client and the web Studio's
local `AuditEntry` widening, both waiting for the coordinator's
regeneration after the merge.

Review round 3 of A6 and A5 (22 November 2026). A search of Studio's
accounts by address is recorded as a lookup of the account it finds
(`account.lookup`, `by: email`), so the member's data access query shows
who found them by their address; an address that matches no one, or the
viewer's own, records nothing. `listAccounts?id=` reloads one account, and
the web Studio's cards reload that way after a role change: by the
address, which is masked on a page listed by role, Studio role or handle,
they found nothing and kept the old roles (an e2e step now changes a card
reached by handle). Decided where the review left room: the lookup is
recorded rather than put behind an elevation, since finding the account
of a member who wrote in is Accounts' everyday work and the record is what
the rule asks; a card that showed a whole address keeps showing it after
its reload, which doesn't search for the address again and so records no
second lookup. Not fixed here, as before: regenerating the NEO client,
which the job's rules leave to the coordinator after the merge (no
`neo/packages/una-rs-client` change and no `package.json` version bump on
a slice branch); the web app's two local widenings (`AuditEntry`,
`AdminAccount.email_shown`) go with it. The browser check's setup gives
`member` with `una admin grant-role ... member --verify-email`, which A4's
derived-role rule refuses (`role_not_assignable`), so `npm run e2e` stops
before its first check on this base; with that step verifying the address
instead (a local wrapper, not committed) it passed 118 of 118. The setup
lines are outside what this slice may edit.

O1 and O2 (21 November) lay the base for social and OIDC sign-in
([sign-in-providers.md](sign-in-providers.md)). O1: every call to an
address someone else supplied goes through one pinned client in the kernel
(`outbound::pinned`, no proxy, no redirects, bounded bodies), which link
previews and agents now use, and one JOSE module (`una_kernel::jose`) signs
push's tokens and verifies RS256 and ES256 id tokens through aws-lc-rs, with
no JWT crate. O2: providers are declared in `una.toml`
(`[sign_in.providers.<id>]`: Google, Apple, Microsoft or any OIDC issuer),
checked at start without the network, their secrets never settings or
logged; `SignInSettings` holds what Studio switches; the registry fetches
each provider's discovery document and keys lazily through the pinned
client, refuses a document of another issuer, keeps keys as the provider
says and fetches them again at most once a minute for an unknown key, and
handles Microsoft's per-tenant issuer and `allowed_tenants`. Discovery
says `password` and `registration`; `providers` stays empty until O3.
Decided where the plan left room: linking by verified email is on by
default for Google and Apple and off for Microsoft and other OIDC
providers; password sign-in can be switched off (`password_sign_in_off`
on login, sign-up and resets), and `una admin password-sign-in on` is the
way back; no provider profile pictures in v1; no identity provider in
compose yet, tests stand one in on this machine. A provider entry with an
unknown key stops the start, unlike a section's. After review: issuers
are compared exactly as configured (a trailing `/` too) and Google's tokens
may name `accounts.google.com`; a Microsoft tenant is a GUID or one of the
shared directories, never a domain, `organizations` refuses personal
accounts, and a key whose JWK names an `issuer` signs only for it, so a
key of personal accounts or of another tenant can't vouch for a victim
tenant; `iat` is required and at most a day old, `aud` may hold no party
but ours, and a missing or empty nonce never matches; keys without a kid
are tried for a token whose kid none has, and every candidate is tried;
a malformed answer's error never quotes it; lookups time out; more
non-public IPv6 ranges are refused; Studio may turn passwords off only
while another way in is offered (never before O3), the CLI regardless, and
the 2FA step of a password sign-in is refused once they're off; a secret of
digits from the environment is refused without its value. Agents' own base
URLs are no longer called through `HTTP(S)_PROXY` and refuse credentials
in the URL, since a proxy defeats the pinning. The generated client is
regenerated after merging, not on the slice's branch. Not done: the sign-in
routes and everything after them (O3 to O9); the sign-in block still shows
the password form when passwords are off.

O3 (21 November) signs people in and up through a provider from the
browser ([sign-in-providers.md](sign-in-providers.md), "O3").
`external_identities` links a provider's person to an account and
`external_flows` holds a sign-in under way, ten minutes and once: `start`
answers the provider's URL (state, nonce, S256 PKCE) and a `flow` secret
the client keeps, and the callback, which the web app posts as JSON with
the code and state it got, finds the flow by the state's hash, spends it,
and goes on only for the client holding that secret, so a code and state
planted in another browser sign nobody in. The code is exchanged with the
verifier and the client secret, and the id token held to the provider as
O2 does. A linked person signs in (two-factor asked as for a password); an
email an account has links only when both the provider and the account
verified it and `link_by_verified_email` is on, otherwise
`external_link_required`; anyone else signs up where the site and the
provider allow it, finishing on a form when the provider gave too little.
Accounts made this way have no password (`has_password`): they confirm
with their provider (`purpose: confirm`, a fresh sign-in there, the code
first when two-factor is on), which stands for the password at
`/me/email`, `/me/password` (a first password), `/me/delete`, TOTP's
disable and admin changes for ten minutes. Discovery lists the providers
offered, and Studio may turn passwords off once one is. Decided where the
brief left room: Microsoft's person is `(provider, oid, tid)` with
`tenant` its own column, null elsewhere and one tenant for uniqueness; an
account's links go by a trigger when it is marked deleted, by any path;
the state is spent by its first callback, passing or not; Apple isn't
offered until O6 (form post and a signed secret); the provider's email,
when given, is the account's, and one typed on the form is unverified; no
handle is required; `/me/confirm` never opens a window for an account
without a password, it answers the provider's; a provider switched off
ends its sign-ins under way; the plan's `apple_refresh_sealed` waits for
O6. Not done: the Solid web app's provider buttons (they need a callback
page and route, not only the sign-in page), linking from settings (O4),
native and Apple flows, NEO and Studio, the importer. After its review (same day):
a link that never vouched for the account's address (its provider didn't
verify it or isn't trusted to, or the address was typed on the form) goes
at a password reset with the sessions, and an account holding one isn't
joined to anyone by a verified email, so signing up through Microsoft with
another's address no longer pre-hijacks their account; verification alone
leaves links, since it gives nobody the account. Linking by email compares
the addresses in ASCII case only (citext folds U+212A to `k`), needs the
account active, and for a two-factor account waits for the code, the
person riding in the challenge. A confirmation needs the token's
`auth_time` after the flow's `started_at` (new column, the server's
clock), Google gets `max_age=0` without `prompt=login`, and any linked
account may confirm through its provider. Microsoft tokens without a
`tid` are refused; userinfo must name the token's `sub`. A challenge from
a provider switched off since doesn't finish; provider sign-ups count
against `register:ip`; Studio turns passwords off only for an admin linked
to a provider offered; `identity.external_signup` carries the site's
sign-up fields and the agreement; flows are pruned in batches; the
requests carrying secrets have no `Debug`, and `Flow`'s hides them. Round
2 (same day): where passwords are off, `forgotPassword` mails a recovery
link and `resetPassword` without a password recovers the account (address
confirmed, unvouched links, sessions and any old password gone), so the
mailbox's holder takes an address back from a provider that never proved
it and signs in through one that links by it; reset links confirm the
address they went to. Accounts without a password may confirm by a link
mailed to their verified address (`sendConfirmationEmail`, then
`confirmIdentity` with `email_token` from the session that asked, the
code too with two-factor), since a provider that doesn't send `auth_time`
(Entra ID without the optional claim) can't confirm; the Entra claim is
documented. Decided: recovery by mail rather than a provider's verified
address taking the account at sign-in; the link confirms only the session
that asked; discovery doesn't say which providers can confirm. Not
checked: whether Google and Entra send `auth_time` for real. Round 3 (same
day): the recovery signs the mailbox's holder in (`200` with a
`LoginResult`, or a second step, `method: recovery`), so a site none of
whose providers link by email, or a holder whose only link the recovery
dropped, still gets back in without an operator; a reset that is what
confirms the address also clears the authenticator and recovery codes,
whoever set them never having proved it; a reset and a password change
retire open two-factor challenges and mailed confirmations; and a
challenge through a link holds the link's id and finishes only while the
account keeps it and is active. Decided: a session from the recovery
rather than refusing recovery where nobody links by email; the second
factor goes only when the reset confirms the address, in both modes; a
reset with passwords on stays `204` without a session.

O4 (22 November) links and unlinks providers from a signed-in account
([sign-in-providers.md](sign-in-providers.md), "O4"). `start` takes
`purpose: link` from a session confirmed in the last ten minutes, and the
callback, finished only by that session with its `flow` secret, links
whoever the provider names, never by a matching email: someone another
account has is `external_identity_taken`, and an account has one link to
a provider (a unique index; `external_provider_linked`). `GET
/me/external-identities` lists the links and `DELETE` removes one, also
confirmed, keeping the last way in (`last_sign_in_method`): a password
where passwords sign in, or a link to another provider offered; a link to
a provider removed or switched off is no way in. Removing one ends the
account's other sessions. The staff remove a link through Studio's API
(`studio.users`, audited as `external_identity.remove`) or `una admin
unlink-provider`, the last way in too. The address is mailed when a way
in is added or removed, once. A provider that vouches for the account's
address verifies it where it links, signs in or confirms. Not done: the
pages for it in NEO, the web app and Studio; a link from settings that
doesn't vouch still goes, with the second factor, at a reset by mail.

Finish NEO's move in the same phase: delete the translation back into PHP
shapes and the silent `{}` fallback, and use the generated client everywhere.

### Web client track: a Solid app served by una-rs (alongside Phase 4)

Planned 20 November from [web-solid-evaluation.md](web-solid-evaluation.md)
and [web-client-candidates.md](web-client-candidates.md). Stages 0, 1 and
2a (the frame) done 21 November, stage 2b's first batch of Studio
screens the same day and its second batch on 22 November; the others not
started.

2a (the frame) done 21 November, and stage 2b's first batch of Studio
screens; stage 3 (public pages) built 22 November; the others not started.

One Solid 2 app with Solid Router, built to static files that una-rs serves
on its own origin. No Node runs in production. Studio becomes a section of
the app. NEO native stays on Expo. Desktop stays Tauri 2, which can show the same bundle
and run the sync core natively (Phase 5).

The track is about 5 to 7 months for one engineer, most of it stage 4. Each
stage ships on its own.

**NEO web and the Next Studio stay** (decided 20 November). They are kept
working and in step with the API alongside the Solid app, as a second
client that tests the server: a change to a route or its data is made in
both, and their checks keep running in CI. Retiring either is a later
decision of the user's, not the end of a stage.

| Stage | Size | Ends with |
|---|---|---|
| 0. UI library check and NEO gap audit | 3 to 5 days | UI SDK adopted or Ark UI instead; `docs/neo-ui-gap-audit.md` |
| 1. `una-web` crate | 1 to 2 weeks | The release image serves the shell and hashed assets |
| 2. Studio in the Solid app | 7 to 10 weeks | Studio in the Solid app, the Next Studio kept in step |
| 3. Public pages from una-rs | 3 to 4 weeks | Guests served with no Node; purge by tag |
| 4. The member app, route by route | 8 to 12 weeks | The member app at NEO web's parity, NEO web kept in step |
| 5. Offline | 3 to 4 weeks, then ongoing | Outbox hardened, then a local store fed by `POST /sync` |

**Stage 0: the UI library.** The evaluation named Ark UI for accessible
components. The plan now uses Vercel's UI SDK (`@ui-sdk/solid`,
0.1.0-beta.13, Apache-2.0, peers `solid-js ^2`; it has combobox, dialog,
menu, listbox, drawer, hover card and more). The app imports it only through
thin wrappers in its own `ui/` folder, so a beta that breaks, or a switch
back to Ark UI, changes the wrappers and nothing else. Before adopting it:

- Build a combobox with async options and typeahead, and a dialog that traps
  focus and returns it on close, in `spike/solid/web-router`. Drive both with
  the keyboard in headless Chrome and check focus order, `aria-*`, Escape and
  outside-click dismissal, and reduced motion.
- Measure what they add, gzipped, to the first load (39 KB today) and to a
  lazy chunk. If the first load passes 50 KB, the components load lazily or
  the choice is reopened.
- Write `docs/neo-ui-gap-audit.md`: NEO's components (`neo/packages/app/ui`)
  against UI SDK's behaviours (keyboard, focus, ARIA, dismissal, typeahead,
  reduced motion, RTL), with what each lacks. It's a reference for NEO's
  owners. Nothing in NEO adopts UI SDK, and no file under `neo/` changes.

Done 21 November ([web-ui-sdk.md](web-ui-sdk.md),
[neo-ui-gap-audit.md](neo-ui-gap-audit.md)): UI SDK adopted behind the
wrappers, loaded lazily. The combobox, the dialog and a radio group passed
all 84 asserted keyboard, focus, ARIA, dismissal, rtl and reduced-motion
checks; 4 further rows record behaviour nothing is expected of. Imported
eagerly they take the first load to 105 KB gzipped; on a lazy route it's
45.1 KB and the route's chunk 60.9 KB (`spike/solid/sizes.mjs` rebuilds every
variant). Screen readers, Safari, Firefox and touch weren't tested.

**Stage 1: the `una-web` crate.**

- A crate beside `/api/v1` that owns the page route table and asks `layout`
  for pages, so `Module::register` stays API-only. A `Registrar` hook for
  page routes waits until a module outside the repository needs one. Built:
  `una_web::WebModule` (a platform module) declares `[web]` and loads the
  build when the server starts, and `una_api::app` mounts it as the API's
  fallback, so its answers pass through the same middleware stack.
- The app's source lives in `web/` at the repository root, its own package
  beside `neo/`, typed from `openapi.json` like `una-rs-client`. CI builds it
  and the release image embeds it (`include_dir!`). `[web] dir` serves a
  directory instead, which is how a site ships its own build.
- Hashed files under `/assets/` are `public, max-age=31536000, immutable`.
  `/sw.js` and the shell are `no-cache` with an `ETag` of the build. Every
  other GET outside `/api` answers the shell; a missing asset is a 404, never
  the shell. Only `una serve` reads the build; workers and commands don't.
- CSP `script-src 'self'` with no nonce, so pages stay cacheable. An inline
  script, if one is ever needed (a theme bootstrap), is allowed by a hash the
  build computes and writes into its manifest. Embedded data goes in
  `<script type="application/json">` with `<` escaped.
- Configuration in a declared `[web]` section (`enabled`, `dir`) and
  `una.example.toml`. `http.app_url` becoming `public_url` is left for a
  later slice: NEO web still reads it. Metrics for shell and asset answers
  go in `METRICS` and `docs/operations.md` (`una_web_answers_total`).
- Tests: the shell for unknown paths, `304` on a matching `ETag`, the cache
  headers, CSP on every HTML answer, `/api` never answered by the shell, a
  missing asset. `web/scripts/budget.mjs` fails when the first-load JS
  passes 50 KB as served (the larger of gzip 6 and brotli 4); the `Web`
  workflow and both image builds run it. The first build loads 26.8 KB.

**Stage 2: Studio moves into the app.** Studio is client-only and admin-only,
so it carries the least accessibility and SEO risk. It's also the first app
on the new frame, so it pays for the frame:

- The app frame (2 weeks): router, session and CSRF, the `/me/confirm`
  dialog, translations from the catalog, problems rendered by `code`, the
  realtime socket, design tokens.
- The UI wrappers (1 to 2 weeks): dialog, menu, tabs, combobox, toast,
  popover.
- Studio's 58 screens (4 to 6 weeks), 70 to 80% mechanical. The languages
  editor, the page and menu editors with drag and drop, and the agent chat
  need real rework.
- One app, one session: Studio is a section under `/studio` of the same
  app, as Studio and the site share an install and a session in UNA, so an
  operator moves between them without signing in again. It shows, and
  loads, only for accounts holding a `studio.*` permission
  ([access-model.md](access-model.md)); the server checks every route
  anyway. Its code and heavy dependencies (drag and drop, schema forms, the
  languages editor, the agent chat) are lazy chunks, and a build check fails
  when a Studio module is a static import of the member entry.
- Admin tools on member pages (an "edit this page" control, moderation on
  the item, a module's settings from its page) use the same permissions.
- A site that wants Studio apart sets `[web] studio_origin`, and the same
  build answers there with its own session. M10's separate origin kept
  script in the member app away from admin routes; with one session that
  rests on the strict CSP, on Trusted Types where browsers have them, and
  on a passkey for owner and role changes.

Stage 2a, the frame and the wrappers, built 21 November 2026
([web-frame.md](web-frame.md)): Solid Router with lazy routes, the typed
client (session cookie, `X-CSRF-Token`, `Idempotency-Key` per intent),
sign-in with the authenticator step, the `/me/confirm` dialog that sends the
refused write again with a new key (una-rs keeps the 403 under the first),
problems and the app's own words (`web.*`, added to the catalog by
`una_web::WebModule`, English and Russian) from `GET /i18n/{locale}`, the
realtime socket with backoff, tokens for light, dark, rtl and reduced
motion; dialog, menu, tabs, combobox, toast and popover in `web/src/ui/`,
loaded on intent; a Studio skeleton behind `canOpenStudio(me)`, the one place
A3's field replaces. The first load is 49.3 KB of the 50 KB gate: about 12
KB of it is Solid code only the lazy UI SDK chunks use. `check-build` fails
on a Studio module or UI SDK in the first load and on `@ui-sdk` outside
`src/ui/`, proven over fixtures and a real build; a browser check against
`una serve` passes 52 of 52 and made the screenshots in `web/docs-shots/`.
Decided here: stage 0 and 1 merged into the slice's branch; the app's words
in the server's catalog, not the bundle; busy buttons `aria-disabled`;
guests at `/studio` asked to sign in, members without access told so; the
member home and the socket lazy. The main navigation is B from web-frame.md (a rail
and a phone bottom bar, plus a ⌘K palette), decided 21 November, filled from
the site's menus and their settings as UNA's are. After review: writes refused for
confirmation at once share one dialog and are all sent again; writes that
carry a password or a one-time code (`/me/confirm`, the password, email,
two-factor and deletion routes) go without an Idempotency-Key and aren't
repeated, since una-rs keeps a SHA-256 of keyed bodies (the server should
stop recording them; noted in web-frame.md); `csrf_failed` asks `/me` again;
an unknown session (`/me` failing at boot) isn't taken for a guest;
check-build follows lazy imports too, so a Studio module reachable from a
member page fails, and fails on inline styles; page titles, focus on
navigation, a skip link that moves focus, the unread count in the account
button's name, contrast tokens for focus, fields and errors, the people
search's two-character minimum; e2e.mjs owns its Chrome and checks 74 things,
the combobox, popover, toast region, 320-px reflow, two tabs and the unknown
session among them. First load 49.8 KB.

Stage 2b, first batch of Studio screens, built 21 November 2026
([web-studio.md](web-studio.md)): Studio's home (notices with counts, the
viewer's areas with pins shared with the Next Studio's dock, the
dashboard), Configuration (every settings group the viewer's parts open,
forms made from their schemas, a search over every field's words, field
errors at their fields, saves through the confirm dialog), Permissions
(roles by permissions grouped by module, a keyboard grid where a press
flips a hold and leaves an override only where the site differs, Delete
back to the default, quotas), Roles (member roles in a table with dialogs;
Studio roles in the same grid, `owner` read only), Accounts (a person by
name, an email or handle, or a role's holders, a page at a time; member and
Studio roles given and taken in place, una-rs's owner rules in its words)
and the Audit log (keyset pages, narrowed by kind and text over what is
loaded). Each area is a lazy chunk shown only to viewers holding what its
routes name: `web/src/studio/permissions.gen.ts` is generated from
`openapi.json`'s `x-una-permission`, and `npm test` fails when they
disagree. Server side: `una_kernel::idempotency` keeps no `403
confirmation_required` or `two_factor_required` under a key (the web
client now sends a confirmed write again with the same key), and routes
whose body or answer carries a secret are marked `x-una-secret` and
recorded not at all (no body fingerprint, no answer), with a guardrail
for unmarked ones; the problems the app worded itself moved to
`problem.*` in `una-admin` and `una-api`; settings schemas are
self-contained (`$defs`); every settings group and field is worded in its
crate's catalog, English and Russian. Decided here, where the brief left
room: the secret mark is an OpenAPI extension the kernel reads when it
mounts the routes (documented to clients, checked by a guardrail) rather
than a request extension, and a marked route records nothing rather than
a body-less fingerprint, since some answers are secrets too (a TOTP
secret, recovery codes, a webhook key); the web client keeps those routes
unkeyed; settings words are `settings.<group>` (title, `.about`) and
`form.<group>.<field>` (`.help`, `.<value>`), owned by the crate that
declares the group, the kernel's (`site`, `kernel`) by `una-api`'s system
module; field codes are worded once as `problem.<code>` in `una-api`;
Studio's home is titled Overview; the people search stays in Accounts as
the way to find an account by name; the audit filter narrows only loaded
rows, and says so, until `listAudit` takes filters. Each screen group's
alternatives for the user to pick are in web-studio.md. The browser check
passes 103 of 103 (an owner through every area, an editor holding
`studio.content` alone, a plain member denied); first load 49.9 KB.
Review round 1, same day: `una openapi` writes the same bytes every time
(utoipa's extension maps had made the operations carrying both
`x-una-permission` and `x-una-secret` come out in random order, so CI's
"document is current" check would have failed most runs; `x-*` keys now go
last in name order, and a test makes the document eight times);
`createInviteLink` is marked `x-una-secret` (its answer is the link's
token, which was kept in `idempotency_keys` for a day) and the guardrail
looks for `token` too, the high-entropy request tokens listed with why;
the settings validators' field codes have `problem.*` words in their
crates, with a test that reads every `validate` for codes without them.
Review round 2, same day: Studio's number fields refuse a comma before
groups of three digits (`1,000`, `10,000`) as ambiguous, with words of
their own (`web.studio.settings.ambiguous_number`), where round 1's
decimal comma had read `1,000` as 1 and sent a quota of one use with
"Saved"; decided here: refusing rather than reading the separator from the
viewer's language, since English writes `1,000` for a thousand and Russian
for one, and an admin may read Studio in one and type the other way;
`0,500` and `1,25` still read as fractions. The NEO generated client is
behind `openapi.json` (the `x-una-secret` operations) and its check in the
NEO workflow fails until it is regenerated in a commit the user approves,
since this branch may not change `neo/`; web-frame.md, "Open questions",
says so.
Review round 3, same day: the same misread with a point. Whole-number
fields (a quota's uses, a role's files and order, a Studio role's order,
whole-number settings) refuse any point or comma, in words that say so
(`web.studio.settings.whole_number`), where `10.000` had read as 10 and
`1,0000` or `01,000` as 1; decimal fields refuse a point before groups of
three digits (`1.000`, `10.000`, `1.000,5`) as ambiguous, as they did a
comma; decided here: refusing `1.500` in a decimal field too (it is 1500
in German and 1.5 in English) rather than reading it as 1.5, so a
megabyte limit is never off by a thousand; `0.500` and `1.25` still read.
The NEO generated client is regenerated with the merge into m11-neo.
In the web app: rows of lists and maps in settings forms keep their
controls while typed into (keyed by an id of their own, a map's by its
keys); a list shows the errors about its items; numbers people type
(storage, quotas, orders) go through one parser that takes a decimal
comma and refuses what isn't a number at its field instead of sending NaN,
which JSON makes `null`, "no limit"; a dialog's field keeps what was typed
when an error comes (Solid 2 sets `value` again whenever any attribute in
the same binding changes, so the dialog's fields set it only when `value`
itself does). Decided where the round left room: Studio opens to whoever
an area's routes let in, member permissions such as `admin.assign_roles`
too, from a first-load list generated with the route map
(`studio-openers.gen.ts`); a permission that opens no area yet opens no
Studio; a Studio role's parts are read just before each press rather than
versioned; taking a role from one's own account asks first, any other
account's doesn't; on a phone the settings groups are a select; a role's
icon and order and a Studio role's words and order are edited in the
dialogs; arranging and featuring the launcher, notification defaults and
names in the audit log are listed as not done in web-studio.md.

Stage 2c, the main navigation and the boot's resilience, built 22 November
2026 ([web-frame.md](web-frame.md), "The main navigation" and "The boot's
resilience"): B with the ⌘K palette, filled from the site's menus by
settings rather than code. Server side: `GET /layout/navigation` answers
the layout and the rail's, the phone bar's and the account's menus for the
viewer in one request, from the new settings group `navigation`
(`rail_menu` `main`, `bar_menu` `application`, `account_menu` `account`,
`bar_items` 4, `layout` `rail` or `top`; UNA's `sys_site`,
`sys_application`, `sys_toolbar_member`, `more-auto` and the page type /
`sys_api_menu_top`), which `studio.structure` changes too; an
`application` menu seeded as UNA installs `sys_application` (Home, About;
its `more-auto` is the client's More); menus kept in memory with pages and
reloaded by the menu tables' existing triggers, so menus cost no query;
every menu link says where its count is read (`count`: the sync stream's
`notifications` badge on `/notifications`, `messages` on `/messenger`,
`GET /admin/studio/notices` for Studio); `listGroups` takes `q` for the
palette. Web: the rail (icons and labels, counts, the current item marked,
folding to icons, kept per browser), the phone bar (four items and More as
a sheet, 56 px over the safe area), the account menu from the site's
menu, `top` as the 2a bar, Studio's own rail beside the app's folded one;
the palette (menu items, Studio's areas and settings by Configuration's
words for those who may open it, people and groups after a 250 ms pause at
two characters, write a post, act as, theme), a combobox over a listbox
with focus returned; every boot request with a 6 s limit and retries from
1 s to 30 s, and the frame shown after the first failure with an error
screen in the bundle's only words (English and Russian by the browser's
languages), never blank. First load 49.9 KB of 50, paid for by loading
the plural renderer only when a plural shows, moving sign-in out of the
first load and one chunk fewer. The browser check passes 142 of 142 (it
failed at its setup on this base: `member` can't be given since A4, so the
run gives `premium` with `--verify-email`). Decided where the brief left
room: Studio's area list reaches the palette through a second lazy gate
that check-build ties to the palette's chunk; the app's rail stays in
Studio folded to icons, Studio marked, beside Studio's rail (one rail per
meaning, 64 px); counts are a table of targets in `una-layout`, not a
module registry; the layout is a navigation setting; groups by a `q` on
`listGroups`; the stalled boot is tested with CDP's Fetch domain holding
the catalog's requests, not a proxy or a debug hook in una serve; the
palette matches words, not letters in order (fuzzy matching found every
setting for "pass"). For the user to pick: the phone bar's default
(`application` as UNA installs it, Home and About, or NEO's `tabbar`),
Studio in the rail or only in the account menu, and icons or the phone bar
on tablets. NEO web doesn't ask for `application` and needs the generated
client regenerated to read `count` (web-frame.md, "Open questions").

Stage 2c's review, round 1 (22 November 2026). The palette's code (68 KB
with its UI SDK chunks) loads with ⌘K's K, or as the search field is
pointed at or focused, no longer with ⌘ or Ctrl alone or ⌘C; what is typed
while it comes is kept for its field (`frame/shortcut.ts`, in the
navigation's chunk). A Mac takes ⌘K only (its Ctrl+K is the text fields'),
and the shortcut does nothing on the Offline screen or over another
dialog. `npm run budget` counts the first view too, the first load and the
navigation the frame asks for at once: 55.9 of a 57 KB gate, where the
49.9 had left out 5.6 KB every first visit downloaded; the first load is
49.6, paid for by moving writes into `app/send.ts`. index.html draws the
frame's outline without words, so a stalled boot is never blank, even for
the first 6 s (chosen over drawing the frame after a grace period, which
would call a slow site down). Boot attempts get 6 s, then twice the time
each up to a minute, and Try again drops the one under way. The Offline
screen is an alert, not a busy region, with the page's `lang` its words';
focus goes to the page when the app replaces it. The `top` layout's
sections scroll inside the bar and take a row of their own below 1024 px
(chosen over UNA's `more-auto`, which needs measuring); the fold button is
hidden on tablets; the phone bar follows the page in the document; More
says its count and that it holds the page shown in words; the viewport has
`viewport-fit=cover`; the palette's row shows focus; the fold arrow and the
shortcut's `kbd` read right in right-to-left; one emoji is one character
for the search's minimum, and `HTTPS://` links open as links. Studio's
count is asked when the navigation shows for an account, on focus and each
minute, per account, and not again after a refusal. The navigation is
asked again after Studio saves it and when a tab comes back after a
minute; a version in the sync stream is left as not done. Server: the bar
falls back to the rail when no item of its menu shows on a phone and leads
somewhere, and the client does the same; `updateSettings` refuses a
navigation menu name no menu has (`unknown_menu`, through a new
`una_admin::SettingsChecks` a module installs for its group), names kept
from before excepted. Not fixed here: the generated NEO client, which
whoever may change `neo/` regenerates with this merge; `listGroups`' `q`
ranking by size rather than match, noted in web-frame.md. The browser
check passes 155 of 155.

Stage 2c's review, round 2 (22 November 2026). A chunk that failed to
come is no longer kept failed (`web/src/app/chunks.ts`): Solid's `lazy`
kept the rejected import, so after one failure (a moment offline, or a
deploy that removed the tab's hashed files) the palette never opened again
in that tab, and Vite's preloader never asks twice for a stylesheet it
failed to load. Stylesheets that failed are now asked for again before the
chunk; the navigation, toasts, the routes' and Studio's pages and the
socket's code are asked for with the boot's backoff until they come; the
palette, More, the confirm dialog, the account menu and the display
popover make one attempt per press, stay closed on failure (the confirm
dialog answers "not confirmed") with a toast in `web.problem.network`'s
words, and the next press asks again. Chosen over offering a reload,
which loses what the page holds for a moment offline. The shortcut takes
the K by its key's place (`KeyK`) when the layout's letter isn't Latin, as
Chrome and Firefox off a Mac report `л` with the Russian layout on. First
load 49.9 of 50 KB (0.3 for the retries), first view 56.4 of 57. Not fixed
here: the generated NEO client, as in round 1, since this slice may not
change `neo/`; the coordinator regenerates it with the merge, and then
`web/src/app/navigation.ts` can take `Schemas['Navigation']` and
`Schemas['ItemCount']` instead of its own types. The browser check passes
163 of 163.

Stage 2c's review, round 3 (22 November 2026). Asking a stylesheet that
failed again no longer holds up the chunk (`web/src/app/chunks.ts`): round
2 waited for every one and gave up when one failed again, so a stylesheet
gone for good kept the palette, More, the confirm dialog (which then
answered "not confirmed" to every write that needs it), the menus and every
route and Studio area from loading in that tab. Now it is best effort,
within an attempt's time, at most three times for each. A deploy is told
apart from being offline: after a chunk fails the page asks for its own
entry script with HEAD, and a 404 means its build is gone. Then a note at
the foot of the page says a new version is out, with Reload (`web.update.*`,
en and ru); a press says nothing about the connection; a route's chunk
stops being asked every 30 s; and a link is followed by the browser, which
loads the new build's page. Chosen over a Reload action on the toast (it
leaves in 8 s, and its chunk may be gone after a deploy) and over reloading
unasked (a draft lost); docs/web-frame.md has the reasoning. First load
49.9 of 50 KB, the note paid for by moving the socket's start into its
chunk and the palette's and confirm dialog's wiring into theirs; first
view 56.4 of 57. The browser check adds a stylesheet answered 404 (the
confirm dialog, More, the palette and a route still come) and a deploy (the
note, no toast, the link, the route, Reload) and passes 175 of 175. Not
fixed here: the generated NEO client, as in rounds 1 and 2; the
coordinator regenerates it with the merge, then `web/src/app/navigation.ts`
takes `Schemas['Navigation']` and `Schemas['ItemCount']` and drops its own
types.

Stage 2b, second batch of Studio screens, built 22 November 2026
([web-studio.md](web-studio.md), "Second batch"): Languages (every
language with how much is worded and its plural forms, switched on and
off, renamed, made the default, put in order, added and deleted; one
language's words, every key searched by name or words, narrowed by module
or to what's left, changed here or left over, the built-in words beside
the site's, a plural's forms and a template of them, the site's own
`custom.` keys, and the whole language out as a file and back, all or
none with the refused entries listed), Pages and menus (the pages by path;
a page's builder with its layout as pictures, its blocks per cell opened
in place with their words, icons, audience, platforms, screens, frame and
parameters from the kind's schema, a preview of the unsaved page as una-rs
resolves it, and a link to the saved one; the menus, one level deep, with
where each item leads and whom it shows to), Modules (each with its
version, what it needs and what needs it, its settings groups linking into
Configuration, its blocks, permissions and words, switched on and off) and
Agents (agents and providers, runs, a run now, a webhook key shown once;
the provider and key writes go unkeyed as `x-una-secret`). Blocks, menu
items and languages move by one handle three ways: dragged, picked up by
keyboard (arrows, Enter), or pressed and moved with buttons, each move said
in a live region. Follow-ups: Permissions' "only what this site changed";
unsaved changes in Configuration and the new editors asked about before an
in-app navigation (the router's own guard slot, filled from Studio's chunk,
so the first load stays 49.9 KB) and before the tab closes. Server side:
`una seed` gives its first person the Studio role `owner` when the site
has none (audited as the command line's), and the layout, message, module
and agent problem codes the screens meet have words in English and
Russian; no new routes. Decided here, where the brief left room: one area
"Pages and menus" with two tabs and editors under its path
(`/studio/pages/<id>`, `/studio/pages/menu/<name>`); the default language
is set from Languages by saving the `site` group as Configuration does,
rather than a new route; a language's order is saved as soon as a
language is put down, a page and a menu only on Save; new blocks start
with their kind's required parameters; a page editor without `listRoles`
types role keys; the seed's owner only when the site has none; Profile
fields stays a placeholder. Questions for the user are in web-studio.md
(whether `listRoles` should accept `studio.structure`; each screen
group's alternatives). The browser check's setup confirms emails with a
role that can be given, since A4 refuses `member` on every grant path.
Review, round 1: a word's box follows what is stored whenever nothing is
typed over it, so an import or a reload reaches a key on screen; the
plural template is written into the plural the shipped or English message
has, on the argument that plural counts, keeping the text around it and
its `=N` branches (plurals.ts, unit-tested); a select that started a held
navigation (the language, Configuration's group) shows the page's value
again after Stay; typed words the search no longer lists are said, with a
way to list only them; an import over 2 MB or 5000 entries is refused
before it is read; a block's refused parameter holds the save only while
its block is open and in the page; the last platform checked can't be
unchecked (Shown switches something off); the move handle is a `span`
with the button role, since Firefox drags nothing from a `button`; a new
language takes its direction in the add dialog. Decided: the import's
size check uses `http.body_limit_bytes` as shipped (2 MB), so a site that
raised it imports a larger file through the API; `una seed` keeps making
seed1 the owner on a site with none, also on a database seeded before,
and says loudly on stderr that it did, the seed being for development
sites only. The browser check adds the import with its key on screen, the
template, hidden drafts, Stay on a select, Back with an unsaved builder,
no question once a page and a menu are saved, a removed block's refused
parameter, una-rs's own 403s and 200s for the page editor, and 390 px
shots of an open block and a menu item.

Review, round 2: every way the open block changes (its toggle, Add, a
refusal that opens the block una-rs names, a save) goes through one
function that lets go of the previous block's refused parameter, so a
block opened again shows the parameters it last took and Save sends them;
round 1 had covered only the toggle and Remove. Decided: when a refused
parameter is held but no field on screen shows it (its block moved to
another cell, which draws the form again), Save lets go of it and sends
the parameters the form shows, rather than a note asking the viewer to
look for what isn't there. The browser check adds a count refused, another
block added, the first opened again and saved (a PUT, nothing unsaved),
which fails without the change, and presses a word's Back to built in by
script, since the import's toast could take the press.

Review, round 3: an edit made while a save is on its way is no longer
lost. Pages, menus and a word each take what they send once, before the
request, and count only that as saved: the page's builder takes the
server's answer as its draft only when nothing changed since it was sent,
a menu marks the items it sent as saved, and a word's draft goes only when
the box still holds what was sent (or what una-rs stored), the same for
Back to built in. Decided: a saved page keeps its blocks under the keys
they were sent with rather than the stored ids, since the keys are only
the builder's and a new key remounted the open block's card, which took
the focus and the panel; the other way the brief offered, a builder made
read-only while it saves, would have stopped the typing instead of keeping
it. Deleting a page or a menu still marks what is on screen as saved,
since nothing is left to save it to and the app goes to the list. The
browser check holds each PUT with CDP's Fetch domain, types, lets it go
and expects the typing on screen, unsaved and guarded by `beforeunload`,
then saves it (165 of 165; without the change the three checks and their
saves fail).

**Stage 3: public pages rendered by una-rs.**

- Post, discussion, profile header, group header, feed, media, landing text
  and menus: about 12 to 15 block kinds, rendered with minijinja by calling
  services in-process as a guest. Nothing reads the cookie, so the HTML is
  the same for everyone and varies only on `Accept-Encoding`. A route the
  guest can't see answers the shell, and the client asks again as the
  viewer.
- Each page embeds its block data; the client starts from it and replaces the
  server's markup. Templates stay plain, with no menus or live state.
- `public, max-age=0, s-maxage=60, stale-while-revalidate=600`, an `ETag`
  from the documents' `version` and the build, and
  `Cache-Tag: content:<id>,profile:<id>`.
- Purging by tag (3 to 5 days): a subscriber turns `content_docs` version
  changes and profile changes into purge calls to one CDN provider, deduped
  by `Envelope::id`, configured in `[web.cdn]`. Without a CDN the `ETag`
  still saves the bytes.
- A snapshot guardrail from the first template: each template and its Solid
  component render the same fixture, the trees are normalized and compared,
  and a template with no component fails too.
- Member routes get their first answer (layout, `/me`, the first page)
  embedded in the shell as `private`, which removes a round trip after the
  JS.
- Phase 4's sitemap, page meta and redirects from UNA URLs land on this
  stage's routes and templates.

Stage 3 built 22 November 2026 ([web-public.md](web-public.md)): a page of the
site's layout a guest may see is resolved in-process as a guest (no cookie
read) and rendered with minijinja, 15 renderers for 23 block kinds (text and
the splash, post, discussion, profile and group headers, feeds and one
activity, media and media lists, post, discussion and people lists, comments,
profile information); `public, max-age=0, s-maxage=60,
stale-while-revalidate=600`, `Vary: accept-encoding`, an `ETag` of the build,
the templates and the page's data (a `304` skips the render), `Cache-Tag:
content:<id>,profile:<id>`; a page a guest can't see, or with a query string,
answers the shell, and a signed-in browser's shell carries `/me` and its page
(`una-first`, `private, no-store`). Purges: triggers queue tags on
`content_docs` versions, an item's audience, state and moderation, a
profile's public fields and a group's privacy; `web.drain_purges` publishes
`web.pages_changed`, whose subscriber purges Cloudflare (`[web.cdn]`, off by
default) once per event. Page meta (title, description, canonical, Open Graph,
Twitter, branding), paged sitemaps named by their first id with an index,
`robots.txt` from the `web` settings, `301`s from UNA's `page.php`, `/page/`,
friendly profile links and module homes through `import_ids` (the importer now
keeps UNA's profile page ids, `profile_url:<module>`), cached until an import or
a handle changes. The app replaces the server's markup with Solid components of
the same trees (no hydration), starting from the embedded data; the snapshot
guardrail renders each template and its component from one fixture, on both
sides, and fails on a difference, a template with no component and a
component with no template. First load 49.0 KB (the message format is a chunk
fetched beside the catalog), browser check 119 of 119, render 0.2 to 1.4 ms in
a debug build (load/results.md). Decided where the brief left room: Cloudflare
as the provider; a takeover by replace, not hydration; the `ETag` from the
page's data rather than document versions alone, since counts and comments
change the HTML without a new version, with signed media URLs' signatures left
out and a ten-minute step instead; a query string other than a link's
tracking answers the shell, so a CDN keeps one page per path; a page about
something (`{id}`) whose subject block refuses a guest, or is a restricted
profile, is the shell, other failed blocks are left out; purges from a queue
drained into events, so triggers catch every path and the subscriber dedupes
by `Envelope::id`; sitemaps cover the kinds with pages here and use the
guests' visibility rule; comments, counts and branding aren't purged and wait
out `s-maxage`; the splash replaces the home page's blocks for guests and
carries the guest home's hook; `/robots.txt` is the setting's even when a
build ships one; e2e.mjs verifies accounts' emails beside a role given and
taken back, since A4 made `member` a role nobody is granted, and strips
`una-first` for its "/me failed" check. Screen groups' alternatives are in
web-public.md.

Stage 3's review, round 1 (22 November 2026). The first load stays under its
50 KB (49.1), but the takeover of a rendered page waits for more than the
first load: `npm run budget` now counts the resolved page's chunk and the
message format with what they import, which stage 3's 49.0 had left out, and
holds them to a budget of their own, **55 KB (54.7 measured)**, raised here
on purpose: a rendered page shows its HTML before any script runs, so the
takeover only replaces it, and Solid and its router are 43.0 of it. Under 50
needs one of: a router lighter than Solid Router, a takeover deferred until
the page is idle (the server's HTML stays until then), or Solid's store moved
out of what the entry shares with UI SDK upstream (excluding it from the
`solid` chunk changes nothing, since Solid's core imports it). For the user
to pick; 55 holds until then. The not-found page and the failure words left
the takeover's chunks. The page's `ETag` is now the digest of its HTML, so the
site's words, `http.public_url` and the path asked for change it as a
document does, and a `304` costs the render (about a millisecond). Every page
carries a `site` tag; triggers queue it for the layout (pages, their roles,
blocks), the roles' permissions, field definitions, the branding's images, the
site's words and settings, queue a comment's item for the comment (written,
edited, hidden, deleted) and a profile for its fields' values and who may see
them; the drain publishes an event per 100 tags (one Cloudflare call each,
which now takes 100), or one of `site` past 1,000 waiting; a `429` waits its
`Retry-After`; and the triggers queue nothing while no CDN is configured
(`web_cdn`, set by the drain). The sitemap index (and `pages.xml`, which now
lists the layout's guest pages that name nothing) is kept in memory by each
node for an hour, made by one request while others wait; a sitemap whose
first row went lists from the next. The canonical address is the layout's
pattern with the subject's id; `og:image` of an item is `/og/<media id>`, a
`302` to a freshly signed copy while guests may see the item; the signed
URLs' step is a tenth of `media.url_ttl_secs`. On `/` and the app's own pages
a member gets their shell, not the guests' splash; elsewhere the app keeps the
guests' HTML on screen until the member's own page has arrived, and the
server markup holds the frame's place (`frame.html`) so nothing moves. The
tab keeps the subject's heading after the takeover, the branding comes in
`una-page`, and the shell's `me` leaves out `csrf_token` (the app reads the
cookie). The snapshot guardrail takes several fixtures per renderer
(`media.video`, `media.file`, `profiles.groups`, `activity.text`). The
`[web.cdn]` token is left out of `Debug` and `api_url` must be https.
operations.md says to bypass the CDN on the session cookie and never to
override the origin's TTLs. Decided where the review left room: redirects keep
revealing that an old id exists, as UNA did, so members' old links to private
items work; `HEAD` renders, since its `ETag` and length are the HTML's; purging
`site` rather than the zone keeps the build's assets cached; the page routes'
query budgets live in una-web's tests, the guardrails' being for the API's.

Stage 3's review, round 2 (22 November 2026). The takeover is back under the
brief's 50 KB, and its budget with it: **46.0 KB** (the first load 40.4),
where round 1 had measured 54.7 and raised the budget to 55 on its own. The
app's own router (`web/src/app/router.tsx`, 1.5 KB) replaces Solid Router,
which with what it used of Solid was 10.3 KB of the `solid` chunk: the app
read the path, navigated and read `?next=`, and nothing else of it. This
departs from the plan's "Solid 2 with Solid Router", so it is for the user to
pick: keep the app's router (what this does), go back to Solid Router with
the takeover at 55, or Solid Router with the takeover deferred until the page
is idle (web-public.md, "Open questions"); the browser check passes 120 of
120 with it. Sitemaps are answered only at the starts the held index names,
any other number a `404` with no query (one request for `/sitemaps/content/1.xml`
read 50,000 rows and sent 5 MB), and each is kept by the node for the
index's hour, up to 64 MB of them. A deploy purges by itself: each
`una serve` records its build's tag in `web_cdn.build` as it starts and
queues `site` when the tag is new, and one stopping while another build is
recorded (a rolling deploy's old build) queues it again, so pages a CDN kept
stop naming chunks the new build doesn't have; operations.md drops the manual
step. Decided where the review left room: the processes that serve pages
announce the build, not the drain, since a worker never reads it; tests
announce it themselves.

Stage 3's review, round 3 (22 November 2026). A link in the page to an
address una-rs answers itself no longer shows the app's not-found page: the
router leaves `/robots.txt`, `/sitemap.xml`, `/sitemaps/`, `/og/` and `.php`
paths to the browser, and an in-page navigation the layout can't resolve is
loaded from the server once (`location.replace`), which answers UNA's `301`s,
the files or the app; a first load never does, so it can't loop. Imported
posts keep UNA's links as they were, and `/page.php?i=persons-home` and
`/persons-home` clicked on a taken-over page now land on `/people`. The page
title's effect ignores a failed page, which had printed the `not_found`
problem as an uncaught error on any in-page link to nothing. Sitemap paths
answer only in their exact form (a query string or a zero-padded start is a
`404` with no query), and a node makes each start at most once an hour: one
dropped from its 64 MB for room is a `503` with `Retry-After` until its hour
is up, so a rotation over more starts than fit costs one pass over the site
an hour. Decided where the review left room: the fallback to the server over
a list of `redirect.rs`'s shapes in the bundle (which would drift and cost
the first load), and the once-an-hour rule over holding every named sitemap
(5 MB a start in each node). The takeover is 46.0 KB and the first load 40.4;
the browser check passes 123 of 123.

**Stage 4: the member app.** Route by route behind `[web] member_routes`, the
list of route patterns the Solid app answers for members. The catch-all on
`layout/resolve` sends a member on any other route to NEO web
(`[web] neo_url`). Order by traffic: feeds and item views, the composer and
comments, notifications, profiles, groups, the messenger, search, settings.
It ends when the Solid app covers what NEO web does; NEO web stays.

Slice 4a built 23 November 2026 ([web-member.md](web-member.md)): the gate
(`[web] member_routes` and `neo_url`, one list carried by every HTML answer,
a `302` at the server and the same rule in the app, "Not here yet" when
there is no other client), the feeds (the layout's page with `timeline.*`
blocks live: keyset pages by scrolling and by a button, "N new posts" from
the change stream's `home` list, held activities and tombstones, Back
keeping every loaded page and the scroll) and the item view (one view for
every kind, started from what the feed held, the media viewer, "no longer
available"). No route or schema changed. First load 42.4 KB, the member
app a lazy chunk of 11.7. Left for the user: the default list with no
`neo_url`, lists for the public feed and timelines in the stream, and what
stays beside the home feed (web-member.md, "Open questions").

**Stage 4, first slices** (joined 23 November 2026). Three slices built side
by side are one member app now: 4a's gate, feeds and item view, 4b's
notifications ([web-member-notifications.md](web-member-notifications.md))
and 4c's writes ([web-member-compose.md](web-member-compose.md)). A
signed-in member can read their home feed, the public and trending feeds
and a profile's or a group's timeline, with older pages as they scroll and
new posts behind a counted button; open any item on its own page; write a
post with pictures, files, a poll and a link's preview from above their
home feed, their own timeline and a group they may post into, and see it on
top of every open feed at once; edit a feed post's text in place and delete
what is theirs; react, vote on a discussion, repost, save and report from
the bar under every card and item; comment, reply, edit and delete in a
thread where others' comments arrive by the stream; see their
notifications in the bell's quick view and on `/notifications`, with the
count in the bar and the tab's title, and choose what reaches them on
`/settings/notifications`. The socket has one way in for all of it
(`hold`, `keepList`, `onChange`, `onFrame` in `web/src/app/realtime.ts`),
and a guest's pages are as stage 3 left them. The gate's default list is
4a's thirteen patterns and the two notification routes. First load
42.9 KB, takeover 49.0, first view 49.4; the browser check, one run with every
scenario of the three, passes 456 of 456 with nothing stood in for the
server's catalog, on seven registered accounts (ten sign-ups with the
provider scenario's, the hourly limit) and eight owner sign-ins. Not built:
the long post (the Posts module's form) and editing any kind but a feed
post, friends picked for an audience, the blocks of an album's items and an
event's attendees, browser push, new posts by strangers on the public feed and on timelines (the stream
has only the `home` list), and the rest of stage 4's order: the messenger,
search, settings.

**Stage 4d, 4e and 4f: profiles, groups, links** (built side by side and
joined 23 November 2026). A member now does on a profile's, a group's and an
item's page what the first slices left to NEO web.

Slice 4d, profiles ([web-member-profiles.md](web-member-profiles.md)): a
profile's page for a member. In its header they follow and unfollow, add a
friend, cancel a request, accept or decline one, and end a friendship after
a question; mute, block (after a question, the page asked for again) and
unblock; write to the profile (a link to the messenger's address) and share
it; staff feature it. Its sections are the page's `?section=` in place of
the timeline, which stays as it was left: About, Content by kind (each
module's list with `author=`), Followers, Following, Friends, keyset-paged.
One's own profile is edited in its header's place from the profile's form
(`GET /forms/identity.profile`), the site's fields included, with the
picture and the cover replaced or taken off at once. People (`/people`, now
in the gate's list) pages the layout's list and searches `/search/profiles`.
No server change. Left for the user: sections as a query or as paths,
Message's address, editing in place, and handle addresses
(web-member-profiles.md, "Open questions").

Slice 4e, groups ([web-member-groups.md](web-member-groups.md)). A member
finds groups and their own on `/groups`, creates one on `/groups/new`,
joins, asks, cancels, accepts or declines an invitation and leaves from the
group's header, shares it, invites people, opens its conversation, and reads
its About, Members and Content, each an address under one header. A group's
moderators, admins and owner answer requests, change roles, remove, ban and
lift bans, make an invite link, edit the group, give it away and delete it
on the group's own page, the admin tools in its Members section. The
group's `viewer` now says `can_moderate`, `can_invite` and `can_delete`.

Slice 4f, links, polls and who reacted
([web-member-notifications.md](web-member-notifications.md),
[web-member-compose.md](web-member-compose.md)). A notification about an
item is a link to its page with the comment in view and says what the item
is called (`Notification.item`, worked out on read with the visibility
rule, so one about an item the member may no longer see is plain). A poll
on a card and on its page is voted in, its results shown after the vote or
when asked, live by the stream, its author removing it. The reaction count
opens who reacted, a tab for all and one a kind, a page at a time.

Each part is a lazy chunk, so a guest's pages are as stage 3 left them.
The gate's default list adds `/people`, `/groups`, `/groups/new` and a
group's `/about`, `/members`, `/content`, `/edit` and `/join`. First load
43.0 KB, takeover 49.0, first view 49.5. The browser check, one run with
every scenario, passes 552 of 552: 4d's 35 and 4e's 40, and 4f's 21 inside
the notifications scenario, on the same seven registered accounts and
eight owner sign-ins; the other member signs in five times.
Not built: Follow
on a list's rows (a list doesn't say the viewer's ties), staff's powers on
a group they don't run, listing a group's invite links, a guest's invite
link, and a live poll on an item's page that holds no activity (a post, a
discussion: the poll is as the page came).

**Reports of everything people write (R1, 23 November).** The rule: what
can hold someone's words or pictures may be reported, marks may not. A
report names its subject by type and id, and the types are a registry
(`una_social::reports::Reports`, installed in `Registrar::install`):
`content` (items and comments), `profile` (people and organizations),
`group` and `message`, each saying who may report one (only who sees it,
as themselves), what moderators are shown of it and what they may do.
`POST /reports` files any of them, `report` stays for items; the queue
lists every type with the subject's kind, author, title, words and page,
recorded as `report.read` where its audience leaves the moderator out, but
a message's words need an elevation of `messages.moderate`, recorded per
member, and are withheld without one. Moderators dismiss, hide or delete
an item or a comment, delete a group or a message; a person is only
dismissed, since una-rs has no suspension a moderator could reach. Three
migrations: the type, a unique index built concurrently, and triggers in
place of the foreign key to `content`. The web app reports from a profile's
menu and a group's header (comments had it), and Studio gained Moderation,
open by `social.moderate`. Budgets per type, warm and cold: items 3 and 8,
people, groups and messages 2 and 4. The browser check passes 563 of 563,
13 of them new (profiles, groups, Studio's Moderation), on no new account
or owner sign-in; first load 43.0 KB, takeover 49.0, first view 49.5.
Not done: suspending a person, a
message's pictures in the queue, opening an elevation from Studio, and
importing UNA's reports of profiles.

**Slice 4g: typed profile addresses** (23 November 2026,
[web-member-profiles.md](web-member-profiles.md), "Types of profile and
their addresses"). As in UNA, a profile's type is in its address: a
person's page is `/people/{id}`, an organization's `/organizations/{id}`,
a group's `/groups/{id}`, and each section a path under it
(`/people/{id}/followers`, `/people/{id}/content?kind=photos`). The module
that owns a type declares it (`Registrar::profile_type`: kind, segment,
sections), and every address una-rs writes asks the registry: guests'
pages, the sitemap, emails and pushes, the dashboard's tiles, the
redirects from UNA's addresses. `/profiles/{id}`, a section under it and
`?section=` answer a `301` to the typed path, and so does a profile's page
under another type's segment. Each type has its own layout page (the
organizations' a copy of the people's), and `GET /layout/resolve` answers
a section without a page of its own as the profile's page, naming the
section, and the old `/profiles/{id}` as the typed page, so NEO and guests
never get "not found". `profiles.kind` stays the platform's enum, so a
module outside this repository can't add a type's data yet (open question
8 there). By the user's rule that addresses go by the content's name, the
profile's Message and a group's Group chat now lead to `/messages`
(`?profile_id=`, `/{id}`), still the messenger slice's to build. First
load 43.2 KB, takeover 49.2, first view 49.7. The browser check passes 554
of 554, 37 of them the profiles' (two new: the old address lands on the
typed page, and on a section's path for a guest).

**Slice M1: row actions** (23 November 2026; docs/web-frame.md, "Row
actions"). The buttons on a list's rows are a menu Studio's navigation
builder composes: menus have a kind, `links` or `actions`; modules declare
row actions (`una_identity::row_actions`: `graph.follow`, `graph.friend`,
`identity.dismiss`, `groups.join`) with what decides them, read in one
query a page; the lists' rows (People, search, a profile's connections, a
group's members, the groups list) carry what their menu (`profile_row`,
`group_row`) offers the viewer, and the web app draws it, two buttons at
most and the rest in a menu, each press shown at once. "Follow on a list's
rows" above is done; Dismiss hides a person from one's People. Signed-in
lists cost one query a page more for each module whose actions the menu
holds. First load 43.0 KB, takeover 49.0, first view 49.5, unchanged. The
browser check passes 564 of 564 with 13 checks of its own (Studio's row
menu editor and Dismiss in the owner's Studio scenario, Follow on People's and
Following's rows in the profiles', a card's Ask and withdraw in the groups'),
adding no account and no sign-in; two earlier runs each failed one or two
of 4f's timed checks, different ones.


**Stage 4h: the messenger** ([web-member-messenger.md](web-member-messenger.md),
built 24 November 2026; the user took the plan's recommendations for every
variant and question). First a server slice: Messages after Home in the
seeded rail and phone bar menus with the unread conversations' count,
`/messages` kept for the app, the messages emails and pushes leading
there, a guest on a `/messages` address sent to sign in and NEO's
`/messenger` addresses moved to theirs; the direct conversation with
someone found without making it (`findDirectConversation`); whether the
viewer may write and why not (`viewer.can_send`, `send_refusal`); a
conversation's members a page at a time (`listConversationMembers`, 2
queries warm, 4 cold); and the other member's read marker in a direct
conversation, for "Seen". Then the app: everything under `/messages`, the
content type's name. A member reads the inbox (All, Unread, Starred, and
by name), live by the stream; writes to someone from their profile or to
several people, the first message making the conversation; opens a
group's and an event's chat; reads a conversation from the first unread
or a message's address, older history keeping the scroll; sends with
Enter, a message on its way shown at once and never twice, a lost one
tried again with the same key, a refused one saying why; attaches files,
replies, reacts, edits, deletes, saves; sees typing and "Seen"; the read
marker posted only for what is in view in a shown, focused tab. On a phone
the bar gives way to the composer in a conversation. Saved messages and a
conversation's details are there in a first form; 4i completes them with
search in a conversation, renaming, adding and removing people, clearing
and leaving. All of it is lazy chunks: first load 43.0 KB, takeover 49.0,
first view 49.5. The gate's default list adds the six `/messages`
addresses. The browser check, one run with every scenario, passes 585 of
585, the messenger's 33 among them, in the owner's session after the
groups', with no account or sign-in of its own (the other side writes
from Node with its token); `scripts/test-messages.mjs` has 32 unit tests.
Not built: Report on a message (the server takes one since R1, merged
beside it),
search across conversations, Mentions as a filter, the outbox (stage 5).

Merged on m11-neo (24 November), reports, 4g, M1 and 4h run together:
their migrations are `20261123000414` to `000416` (reports), `000417`
(4g's pages), `000418` and `000419` (row menus, whose seeded items are
252 and 253) and `000430` to `000432` (the messenger, items 250 and 251).
The queue links a reported person or group to its typed page, and
Message on a profile is the messenger's `/messages/new?to=`. The browser
check passes 610 of 610 in one run; first load 43.2 KB, takeover 49.2,
first view 49.8.

**Stage 4i: finding and keeping** ([web-member-messenger.md](web-member-messenger.md),
"Stage 4i, built"; 24 November 2026). The server gives the inbox
`filter=mentions` (gap 7), one more condition in its query. A member
filters the inbox by Mentions; opens a conversation's details with three
tabs that are addresses: About (a group's name renamed in place by its
owner, Mute and Star, the members a page at a time with their roles, Add
people and Remove for the owner, a talk's link to its group or event, Clear
history for me, and Leave, Leave chat or Hide, each after a question),
Search (hits newest first, each opening history at it, beside the pane or
in place of the sheet) and Saved; reads Saved messages as one list with the
conversation each is in, Unsave, and the other devices' saves live;
reports another's message from its menu; edits a refused message; opens
pictures in the item view's viewer; opens a message's menu with a long
press on touch; and mentions anyone in a talk of hundreds. The messenger's
chunk is warmed when the pointer reaches the rail's Messages, by a listener
in the member's chunk, so first load (43.2 KB), takeover (49.2) and first
view (49.8) are as they were. `scripts/test-messages.mjs` has 36 unit tests;
the browser check adds 21 to the messenger's 33 and passes 631 of 631 in one
run. Not built: choosing a talk's moderators (no route), who reacted,
search across conversations, a talk's title following its group.

**Stage 4j: search** ([web-member-search.md](web-member-search.md), built
24 November 2026, on a design pass over UNA's header popup and keyword page
and NEO's box and sections; the recommended pattern built, seven questions
left with recommended answers). The palette jumps and the page answers:
⌘K's last entry, once people and groups have come, is "All results for
“…”", which leads to `/search?q=`, one page for every kind, the kind in
`&kind=` by its addresses' name (`people`, `groups`, `feed-posts`, `posts`,
…). Everything is the best three people and groups, each with See all, and
content of every kind newest first, a page at a time; each kind is a tab of
its own address, a page at a time, people and groups as their lists' rows
with their row actions, content as rows that mark the words searched; only
the kinds whose module is on are tabs. The field searches when submitted, a
history entry each; without words the page lists the browser's recent
searches for the account signed in (or a guest's), removable. Guests search
too and find what guests may see; una-rs answers `/search` with
`X-Robots-Tag: noindex`. One server change: `GET /search/people`, the people
search a page at a time in its own order (2 queries warm, 3 cold), and
`searchProfiles` no longer ranks a profile without a handle first. The gate's
default list adds `/search`. First load 43.3 KB, takeover 49.4 (a guest's
page knows `/search` by a door of its own, 0.1 KB), first view 49.8; the
page is a lazy chunk of 5.3 KB. `scripts/test-search.mjs` has 20 tests; the
browser check, one run with every scenario, passes 636 of 636, the search's 26
in the owner's session after the messenger's, with no account or sign-in of
their own. Not built: Back keeping the results, search by fields, tags and
handles, comments and messages across conversations, relevance order.

**Stage 4k: settings, the frame, account and security, confirming**
([web-member-settings.md](web-member-settings.md), "4k as built"; 24
November 2026, on server slice S1). `/settings` is the app's own screen
through the member's page: the list beside the open section from 720 px
(the checkup in the pane at `/settings`), one pane at a time below with
Back, the phone bar kept; two groups, Account and the acting profile by
name with Switch; the site's own `settings` menu items after them. A
member sees what needs attention (an unconfirmed address with Resend,
Studio's two-factor, a link that doesn't vouch while two-factor is on, one
way in, a provider gone); changes the address (kept until the new one's
link is opened, with Cancel), the language and the theme; sets a first
password or changes it; links and removes sign-in providers, the last way
in refused before it's pressed and the vouch warning on the row; sets up
two-factor from a QR code drawn in the page, renews and downloads recovery
codes, turns it off; signs out a session, every other one, or a push
device; and moves `/settings/notifications` into the frame. The confirm
dialog offers whatever the account confirms with: the password, its linked
providers in a window of their own (a `BroadcastChannel` hands the window
the flow and the dialog the answer; a blocked window falls back to this
tab), or the mailed code and its link (`/confirm`). The callback page learns
`linked` and confirmations; the API client stops taking a mailed link's
`invalid_token` for the session ending. The default `member_routes` gain
`/settings`, `/settings/account`, `/settings/security` and `/confirm`, which
turns on S1's redirects for them; 4l's sections stay out of the list until
built. No API change. First load 43.2 KB (the entry lost a route), takeover
49.3, first view 49.7; settings is a 3.7 KB chunk, its sections 2.5 to 6.0,
two-factor with the QR encoder 4.2, the dialog 5.5 with the model it shares.
`scripts/test-settings.mjs` has 30 tests and `test-external.mjs` 9 more; the
browser check runs settings' 40 last and passes 697 of 697 in one run (a rerun: the first had the links scenario's vote focus, a known flake). Not
built: 4l's privacy, blocked and muted, your profiles and your data; Send
again's countdown; how many sessions in the checkup's summary.

**Stage 4l: privacy, people, profiles, data** ([web-member-settings.md](web-member-settings.md),
"4l as built"; 24 November 2026, on server slice S2), the last of stage
4's screens. A member sees and sets, for the profile acting, who sees it,
who may write to it, who sees each field they may choose for, and who sees
a new post by default, which the composer now starts from outside a group;
undoes a block, a mute or a hiding from People on one page of three short
lists, with Undo; lists the account's profiles, switches, makes an
organization (or another person) from una-rs's form and acts as it, and
deletes one after a question in its row, with what it wrote if asked, the
last one kept with why; and deletes the account, at once and said so, with
what they wrote if asked, the site's word for delete typed, the password or
the confirm dialog, the blockers said before the button. Download your data
says it isn't here yet (S3). The default `member_routes` gain
`/settings/profiles`, `/settings/profiles/new`, `/settings/data`,
`/settings/privacy` and `/settings/blocked`, which turns on S1's redirect of
NEO's `/settings/delete`; the identity and groups catalogs gain
`problem.last_profile` and `problem.owns_groups`. No route or schema change. First load
43.2 KB, takeover 49.3, first view 49.7, unchanged; the sections are chunks
of 1.7 to 3.1 KB. `scripts/test-settings.mjs` has 38 tests; the browser
check's settings scenario adds 20 checks (60 now, last in the run) and the
whole run passes 717 of 717. Server changes beyond the list and the words:
`getMe`'s `profiles` no longer holds a group the account created, which the
account menu and Switch offered and `setActiveProfile` refused; and 4k's
blocked-window check, which raced the page it was leaving, waits for the new
one.

What stage 4 leaves before stage 5: export (S3, gap 11) and Your data's
download; Send again's countdown and the checkup's session count (4k); and
the stage's earlier "not built" lists. Of those, the long post (the Posts
module's form) and editing every kind but a feed post are what NEO web still
does that the app doesn't, so a site keeps `neo_url` for them; the others
(friends picked for an audience, search across conversations and in
fields, who reacted to a message, a talk's moderators) are smaller.

**Stage 5: offline.** First the spike's outbox, hardened: a write queued
under an expired session waits for sign-in instead of being dropped, a write
the server refuses is shown, sign-out clears the API cache and IndexedDB,
layouts are precached by route pattern, and an offline navigation answers
with the current shell. Parts of this land with stage 4's writes. Then a
local store fed by `POST /sync`, which is an open decision:

- the Rust sync core in WebAssembly: one implementation of cursor, holds,
  tombstones and the outbox, shared with Tauri natively and with Swift and
  Kotlin through UniFFI; estimated at 150 to 400 KB gzipped with SQLite on
  OPFS in a worker, loaded after first paint;
- TanStack DB: TypeScript, no Solid 2 binding yet (one would be written), and
  the sync logic written again for each native app.

The evaluation leans to the Rust core. A spike that builds it and measures
its size decides, before the stage starts. The spike (25 November,
[stage5-spike.md](stage5-spike.md)) recommends the Rust core, for the one
implementation more than for speed. The same crate ran in a browser worker,
natively and from Swift. It is 393 KB gzipped with SQLite built lean, against
TanStack DB's 91 KB. It applies a 1,000-change answer in 36 ms in a worker,
against 72 ms for TanStack DB on the page, and reopens to the first page in
24 ms against 59. Its open questions are the user's.

**Decided** (25 and 26 November 2026, [stage5-spike.md](stage5-spike.md),
"Open questions"): the Rust core; lean SQLite, about 393 KB gzipped,
loaded after first paint and for signed-in members only; the server on
sqlx 0.9.1, so the store and bindings join its workspace; UniFFI's eight
MPL-2.0 crates allowed in `deny.toml`, as `cssparser` is;
`synchronous = FULL` for the local database; and one leader tab, chosen
with Web Locks, owning the database, with the other tabs talking to it.

**Stage 5.0, the groundwork** ([web-offline.md](web-offline.md); 26
November 2026). The server is on sqlx 0.9.1 (`.sqlx` unchanged by a fresh
prepare; examples/site moved the same way). `una-sync-sqlite`,
`una-sync-wasm` and `una-sync-ffi` are workspace members beside
`una-sync-core`, with one lockfile; `cargo tree -p una` shows no SQLite,
UniFFI or wasm crate; `cargo deny` passes with UniFFI's exceptions and
RUSTSEC-2026-0374 ignored for the bindings generator alone. The store sets
`synchronous = FULL` and refuses one that didn't take it.
`scripts/build-sync-core.sh` builds the worker's chunk into the app's build
under hashed names, which nothing loads yet; `npm run budget` holds it to
420 KB of its own (387.0 KB as sent), apart from the first load, takeover
and first view (43.2, 49.3 and 49.7 KB, unchanged). CI builds it, lints the
core on wasm32 and runs the store's checks in wasm. The browser gate
([stage5-spike.md](stage5-spike.md), "The browser gate") ran the lean
build in Chrome and WebKit on the Mac and in Firefox on Linux in Docker
(Playwright's Firefox didn't start in the agent's session on the Mac):
OPFS sync access handles in a worker,
SQLite 3.54.1 under FULL, Web Locks leader election with a follower
reading through the leader over a `BroadcastChannel`, and the follower
taking over when the leader's tab closed, pass in all three. Firefox is
much slower (the answer applied in 271 ms against Chromium's 46 in the same
VM), all in the worker. Safari wasn't run, since its remote automation is
off on this Mac. What it changes for 5.1: the app's CSP refuses the
worker's wasm in every browser, and the worker script's own policy is the
one that counts, so `'wasm-unsafe-eval'` on that one response would do,
the pages' policy unchanged (the user's to decide); FULL nearly doubles the outbox's cost in Chrome on
macOS (100 writes in about 590 ms against 315), so slice 3's write in
flight kept in memory matters more; and Firefox's apply is to look at on a
Mac.

**Stage 5.1, the worker behind the realtime API** ([web-offline.md](web-offline.md),
"The worker"; 26 November 2026). The user decided `'wasm-unsafe-eval'` on the
worker script's response alone, pages keeping their CSP, and accepted the
RUSTSEC-2026-0374 ignore. una-web sends that policy on `/sync-worker.js`,
which `scripts/build-sync-core.sh` now builds beside the core and names in
`.vite/sync-core.json`. `realtime.ts` keeps its API; underneath, the tab
holding a Web Lock starts the worker after first paint, which opens the
account's store (an OPFS directory per account, the profile as its owner),
keeps the one socket for every tab, tells it the union of what the tabs
hold, applies each frame to the store and passes it on. Closing the
leader's tab hands over in 32 to 61 ms to a worker ready (the lock in 5);
4401, 4403 and a sign-out in any tab close the store; a page kept in the
back-forward cache stops streaming, and a page ends its worker in
`pagehide` (one going into that cache while its worker opened the store
hung Chrome's renderer for two minutes). Where it can't run (no Web Locks or
OPFS, the script didn't load, the store didn't open) each tab keeps its own
socket. The browser check (`E2E_ONLY=sync`) sees one connection for two
tabs, a message in both, the handover, the fallback's two connections, and
no CSP refusal; the whole run's realtime checks now go through the worker.
Budgets unchanged (43.2, 49.3, 49.7 KB); the worker's chunk is 390.3 KB of
420. The check found a change lost as a socket says `hello`, a page's own
socket's too: the round read the held conversation before the commit, left
it out of the list since the cursor as held, and the connection watched it
only after the round; una-realtime now reads such holds again once the
watch is set ([web-offline.md](web-offline.md), "A change as a socket says
hello"). The release images build the core in a stage of their own (decided 26
November; about 100 s the first time, 20 s after a change, 0.4 MB more
image). Pages still read the API: reading the
store, and wiping it, are 5.2.

**Stage 5.3, the outbox** ([web-offline.md](web-offline.md), "The outbox";
27 November 2026). A post, a comment, a reaction, a message, notifications
marked read by their ids and following go through `send.ts`'s `queue` into
the worker's outbox, keyed where they are made, and are drawn at once where
they belong, in every tab, after a reload and offline, until the server's
version takes their place; everything else is disabled offline with why.
The worker sends as the session its own `GET /me` answers for, with that
answer's token, so a queue is never sent as another account. The core keeps
the write being sent in memory (two commits a write: 100 in 329 ms under
FULL in Chrome, against 497), keeps a week-old write as not sent, and sends a
write that may have run again by itself only where una-rs still holds its
key (a day, one session); elsewhere the member says. A 401 holds the queue
until sign-in; signing out or switching profile asks first while writes
wait. Budgets 43.6, 49.8 and 50.2 KB (49.7 and 50.1 in other builds); the worker's chunk 402.6 of 420.

**Stage 5.5, the desktop app, first slice** ([desktop.md](desktop.md); 2
December 2026). A Tauri 2 app in `desktop/`, outside the cargo workspace,
that shows a una-rs server's own web app, so its bundle is always the
server's, its session the web session's cookie in the system web view's
store, and stage 5.2's service worker opens it offline at launch (a spike
found WebKit in Tauri runs it, with OPFS, Web Locks and view transitions).
The sync core runs natively: the web app's worker is unchanged but for its
store, which in the app is `crates/una-sync-host` (the wasm store's calls by
name over a SQLite file per account, under FULL), relayed by the leading
page one call at a time; the worker and the outbox's sender await every
call, which leaves the browser as it was. Only the server's origin may call
the store's commands. Tray with the unread count, the dock's badge,
notifications of how many came (English and Russian), `una-rs:` links, a
window that hides on close. Checked by the host's tests, the commands
through Tauri's IPC and access control, the seam in Node, a driven run of
the real app (sign-in, the stream, launching offline, a write sent once on
reconnect, wiping on an account switch and sign-out, choosing the server;
the window hidden; 18 of 18 in one run before the hidden window's check was
added, which passed in two later runs cut short by another session's server
on the same port; an older server's build on the wasm core) and the
browser check (816 checks, sync to store, before settings stopped on a
provider link, which passes alone). Nothing added to the first load or the takeover
(51,196 B, one more than main's from the chunk names the entry carries).
Not built: the updater, signing, the keychain, CI for the app. Open: the app
serving the bundle itself with a keychain token, and whether the worker's
logic moves to Rust for Swift and Kotlin.

**Stage 5.6, the desktop layout** ([desktop.md](desktop.md), "The desktop
layout"; 3 December 2026). A detail pane beside feeds and the notifications
in a window 1360 px wide or more, in the app and in a browser alike: the
list's address with `?pane=` replaced in place, the member page's own item
view and comments, one `same pane` view transition each way, Escape to
close, a narrow window showing the item's page. In the app: a post,
conversation, profile or group opens in a window of its own (⌘-click,
⌘Enter, a double-click, a row's context menu), on the server's origin with
a capability that reads and replies and no more (no store removal, no
windows, no server change; sign-in pages load in the main window; a
sign-out or an account switch closes them). Every window's page joins one
leader election, so one worker and one native store serve them all. A
macOS menu bar and the page's keys come from one command table
(`web/src/desktop/commands.json`, read by Rust at build time), and the
page's menus and a row's context menu open as the system's through one
bounded command whose item ids Rust makes with the window's label. The
layer loads after the first paint, only where it does something; the first
load, the takeover and the first view are unchanged (44,904, 51,441 and
51,557 B against 44,907, 51,446 and 51,560 on the branch before, the
difference being hashed names). Checked by the commands through Tauri's IPC
(19 tests: the item window refused what it may not do), the model and the
command table in Node (10), the whole browser check (851 of 851, seven of
them the pane's transitions) and the driven app (31 of 31 twice in a row: a
second window, one native store and one lock holder across both, the stream
reaching both, the handover both ways, the refusals, a pop-up menu and a
row's context menu, a menu bar command reaching the page). No window chrome
(it would fight the web header) and no tab strip (proposed: the system's
tabs).

**UI SDK & WebMCP adoption plan** ([web-ui-sdk.md](web-ui-sdk.md), "Adoption &
WebMCP loading strategy"; 28 November 2026). Verified side by side in the
non-production `/ui` showcase (`web/src/showcase/`, gated to 404 in
production). Adoption follows a three-tier boundary that protects the 50 KB
first-load and takeover budgets (43.8 / 50 KB and 49.9 / 50 KB) while keeping
interactive screens directly usable by agents via WebMCP:

- **Guest SSR & read-only feeds:** stay 100% plain semantic HTML +
  `controls.css`, with zero `@ui-sdk/*` bytes in the entry chunk.
- **Interactive routes (Settings, Compose, Group/Profile editors, Studio):**
  already route-split lazy chunks outside the 50 KB budget; mount the
  `@ui-sdk/solid` wrappers directly so controls are live immediately for both
  users and `agent.snapshot()` / `agent.query()` / `agent.act()`, with no
  DOM swap mid-typing.
- **Frame & feed-level interactive popups (account menu, theme popover, card
  action menus):** keep lazy-on-intent for normal browsing, plus an
  idle/WebMCP preload (`requestIdleCallback` after `boot()`, or immediately
  when `navigator.modelContext` / `document.modelContext` is present) so
  agents still see the full control tree without slowing first paint.

**A design pass in every stage.** Parity means the jobs people can do, not
UNA's screens. Before a group of screens is built, the user sees what UNA
and NEO do there, the job each screen does, a proposed pattern where a
better one exists, and variants side by side when the choice isn't
obvious; the user picks, then it's built. Candidates already seen: admin
tools on the page instead of separate Studio screens, a command palette
(UI SDK has `command`), inline editing where UNA has edit pages, and
whether Studio's launcher of apps still earns its place.

**Access before Studio.** Studio's sections are gated by the Studio roles
and permissions of [access-model.md](access-model.md), so its slices A2
and A3 land before stage 2.

**How it fits with Phase 4.** Phase 4's blockers are server work and touch
other code, with two exceptions that are mostly client work: the messenger
and the rich editor. The editor's core should be one that doesn't depend on
React (ProseMirror, or Tiptap's or Lexical's core) so NEO web and the Solid
app share it, and una-rs's sanitizer defines the HTML both produce. The
pilot cutover can run on NEO web; it doesn't need stage 4. The order is the
user's decision (open, 20 November).

### Developer experience and update service track (planned 2 December)

Planned 2 December after reading Laravel Rust (laravel.com/rust, a 0.x
beta announced 1 December 2026): a new framework in Rust that keeps
Laravel's conventions and claims near feature parity with Laravel PHP,
without running PHP Laravel apps. una-rs takes the same position
([rewrite-plan.md](rewrite-plan.md), "Positioning"): a new generation
of UNA, not a drop-in replacement, with a free path off UNA PHP and an
assured update service instead of compatibility with PHP modules,
`api.php` or templates. This track builds what that promise rests on and
what makes una-rs as quick to start with as Laravel Rust is. How it is
announced is in [marketing-plan.md](marketing-plan.md).

What una-rs already does better, and keeps: every query checked whole
against the schema (Laravel Rust's raw escapes aren't), the guardrails
(query budgets, jobs delivered twice, indexed foreign keys, the breaking
check), the outbox, the versioned change stream, migrations that give up
on a lock. Not taken: an Eloquent-style query builder, Inertia, Jinja for
member pages.

Developer experience, in order:

- **D1 Scaffolding.** `una new site <dir>` writes a client repository
  from `examples/site` (workspace, lockfile, `.sqlx/`, `sqlx.toml`, CI,
  `AGENTS.md`). `una make module <name>` adds a module crate with its
  `Module` impl, `sqlx.toml`, a `build.rs` printing
  `cargo:rerun-if-changed=migrations`, a first migration versioned in UTC
  outside hour `00`, a test on a `LazyLock` migrator, and its line in the
  site's list. A CI job generates a site and a module and runs their
  tests and guardrails. This is the template repository left in Phase 3.
- **D2 Jobs from the command line.** `una jobs list` (by status and kind),
  `show <id>` (payload, attempts, `last_error`), `retry` (one, a kind, or
  every dead job), `forget`, and `pause`/`resume <kind>`, kept in the
  database so every worker honours it. Today a dead job is a gauge and a
  row only SQL can bring back. Each change is audited.
- **D3 `una dev`.** One command for `serve --with-worker --migrate`, the
  web app's Vite server and, optionally, Studio and NEO, with one prefixed
  log stream. Rebuilds and restarts on a change to the crates, modules,
  migrations or `una.toml`. Refuses a database that isn't local.
- **D4 Test kit.** `TestApp::travel(duration)` over the `ManualClock` it
  already holds; builders per kind (`app.posts().by(&m).with_cover()`) so
  module tests stop writing their own setup; `app.published::<E>()` and
  `app.queued::<J>()` beside `app.emails()`.
- **D5 Debounced jobs.** `Enqueue::debounce(key, wait)`: one run once the
  key has been quiet for `wait`, for reindexing, card rebuilds and digest
  mail. Delivered twice in tests like every job.
- **D6 Agent skills.** The long rules in `AGENTS.md` split into short
  skills under `.agents/skills/` (a module, a content kind, checked
  queries and migrations, sync sources, notifications, the guardrails,
  web controls), loaded when a task needs them; `AGENTS.md` keeps the
  rules and points at them. The site template ships them, so a client
  project's agents read the rules of the version it pins.
- **D7 `una routes`.** Method, path, operation id, whether guests may
  call it, the permission and the list budget, from the document the
  binary already builds.
- **D8 Build speed.** A shared Cargo `build-dir` for worktrees, measured
  first: a cold build in a new worktree and the size of
  `target/debug/deps` after a day, before and after, in
  `load/results.md`.
- **D9 Durable workflows, only if needed.** Count the flows that wait days
  or for someone outside (exports, scheduled publishing, invites, the
  grace period before deleting an account, reminders). Only if three or
  more need it, add steps that run once, sleeps and waits over the jobs
  table; otherwise jobs and cron stay enough.
- **D10 Code shape.** The rules in [code-style.md](code-style.md). Done
  2 December: `?` in place of the 703 `.map_err(Error::from)?`, and the
  `code_shape_holds` guardrail, which refuses them and lists the long
  functions (128, 81 outside the importer) and `too_many_arguments`
  allowances (14) with counts that only shrink. Then `una_core::Validate`
  and the `Valid<T>` extractor, with `posts`' `NewPost` the first body on
  them. Left: the other bodies moved onto `Validate`, structs in place of
  the allowances, typed durations, and the long functions split.

The update service and the free migration path:

- **U1 Upgrades tested from every supported release.** A CI job restores
  a seeded database migrated at each release in the support window,
  migrates it to the change under test and runs a smoke set. A migration
  that can't run on the shapes real sites have fails before it ships.
- **U2 Channels and a support window.** Which releases get fixes and for
  how long, written in `docs/api-versioning.md` beside the client
  deprecation rule. Needs a decision: the window's length and whether
  there is a long-term release.
- **U3 `una upgrade --check`.** Before an upgrade: the migrations that
  will run, the tables they lock with their row counts, the sections of
  `docs/upgrade.md` that apply from the site's version, config keys
  removed or renamed. Non-zero when a step is manual.
- **U4 `una import --check`.** Reads a UNA PHP database and writes
  nothing: per module what moves, what una-rs doesn't have yet (modules
  installed on the site that aren't ported), counts and manual steps. The
  first step of the free migration path, and what a site owner runs
  before talking to us.
- **U5 A published benchmark against UNA PHP.** The 4 November comparison
  again on Linux without Docker Desktop, on the same imported site: a
  guest page with and without the guest cache, a signed-in feed, a post,
  memory per node and the time from start to ready. Method and scripts in
  `load/`, so anyone can run it again.

D1, D2 and U4 come first: the first two are the gaps a client project
meets in its first week, and U4 is what the migration offer starts with.

### Phase 5: more clients

- **Desktop (Tauri):** already on the shared shapes. Once Phase 2 lands it can
  point at una-rs by changing the server URL; add the WebSocket where una-rs
  offers it. Its frontend becomes the Solid app from the web client track,
  with UNA's `src-tauri` (tray, notifications, deep links, updater) kept and
  the sync core running natively behind Tauri commands. First slice built 2
  December 2026 in `desktop/` ([desktop.md](desktop.md)): the server's web
  app with the core native, tray, notifications and links; the updater and
  signing are left.
- **A shared client core in Rust.** The desktop app already has auth, sync,
  uploads and deep links in Rust. Extracting those into one crate (sign-in,
  token storage hooks, the change stream, the offline write queue, uploads)
  with UniFFI bindings gives Swift and Kotlin the hardest client logic for
  free and keeps three apps from re-implementing sync three ways. The cost is
  a build step on each platform; I think it's worth it, and it's the main
  judgment call in this plan.
- **Swift (iOS, macOS) and Kotlin apps:** generated API types plus the shared
  core, native screens built from resource endpoints, menus and discovery.
  Don't make them render server-driven pages at first; add that later for the
  pages Studio users actually edit.
- **Operator SDKs:** versioned TypeScript first, then Swift and Kotlin from
  the same pipeline, with personal access tokens, webhooks, a mock server from
  the spec, an example app and a small conformance suite.

### After that

The long tail of modules (spaces, channels, courses, tasks, market and the
rest), each a thin crate on the content-kind layer.
