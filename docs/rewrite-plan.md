# The plan

una-rs is a Rust backend for [UNA](https://github.com/unacms/UNA) sites. It matches what UNA does for the core and the modules sites run, on an architecture of its own, built for many users at once and for more than one server.

This page says what is built and what is left. How una-rs works is in [architecture.md](architecture.md), why it works that way in [decisions.md](decisions.md), and what each UNA feature has here in [una-parity.md](una-parity.md).

## Decisions the plan rests on

| Topic | Decision |
|---|---|
| Positioning | A new generation of UNA at near feature parity, not a drop-in replacement (2 December 2026). It doesn't run UNA PHP's module code, `api.php`, templates or alerts. |
| Database | A new PostgreSQL schema, and an importer from UNA's MariaDB that can be run again and brings over what changed |
| API | Versioned REST at `/api/v1`, described by OpenAPI 3.1, with clients generated from the document |
| Migration | Site by site, in one cutover. UNA PHP serves for comparing behavior during development, never as a live fallback. |
| Pages | Pages, blocks and menus stay data the server sends, as typed descriptors a client draws |
| Location | A repository of its own. UNA's is read for behavior only. |

## Milestones

| Milestone | Scope | State |
|---|---|---|
| **M0 Foundation** | The binary, configuration, telemetry, ids, pools, migrations, outbox, jobs, cron, settings, translations, the OpenAPI document, CI | Done |
| **M1 Identity** | Accounts, sessions, passwords with UNA's hashes upgraded, two-factor, profiles, roles, permissions, quotas, email | Done |
| **M2 Social core** | Follows, friends, blocks, mutes; the visibility rule; comments, reactions, votes, favorites, reports; uploads; notifications; realtime; search | Done |
| **M3 Posts** | Drafts, scheduling, anonymous posts, covers, attachments, categories, revisions | Done |
| **M4 Groups** | Join policies, membership, roles, invitations, bans, posting into groups | Done |
| **M5 Discussions** | Categories, locking, pinning, resolving, subscriptions, unread tracking | Done |
| **M6 Timeline** | Activities, reposts, fan-out, every feed, pinned, sticky and promoted | Done |
| **M7 Layout and admin** | Pages, blocks, menus, forms, the admin API | Done |
| **M8 Migration and scale** | The importer, the parity harness, synthetic data, load tests | Done; what isn't imported is in [parity/EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#not-imported) |
| **M9 NEO pilot** | A generated client, and NEO on una-rs through an adapter | Done, replaced by M11 |
| **M10 Studio** | The admin app `neo/apps/studio` | Done; Studio is also a section of the web app ([web-studio.md](web-studio.md)) |
| **M11 NEO on una-rs** | NEO reading una-rs's API natively, in four slices: reading; actions; forms and accounts; realtime, uploads and translations | In progress: the slices are built; left are the rest of the adapter (`neo/packages/app/lib/una-rs/page.ts`) and publishing the client package |
| **M12 Core gaps** | Polls, link previews, video transcoding, invitations, a spam check | Done |
| **M13 Media** | Photos, videos, files, albums | Done |
| **M14 Events and spaces** | Events, spaces, channels | In part: events are built; spaces and channels aren't started |
| **Threads** | Channels in groups, where every reply can head a thread of its own | In progress: the API is in 0.7.0 ([threads.md](threads.md)); the web app's pages are left |
| **Workspaces** | Several communities on one server that know nothing of each other, each with its members, roles and guests; off by default | In progress: nothing is merged yet |
| **M15 Messaging** | Private and group conversations | Done; calls come later |
| **M16 Payments** | Prices and checkout for paid roles, subscriptions, refunds, sellers | In progress: PAY1, PAY2, PAY2b and the refunds of PAY3 are built against a fake of Stripe's API and haven't run in Stripe's test mode ([payments.md](payments.md)) |
| **M17 Paid content** | Donations, ads, market, jobs, courses and classes, paid group roles | Not started; needs M16 |
| **Web client** | The Solid 2 app in `web/` that una-rs serves: Studio, guests' pages rendered by the server, the member app, offline | Built ([web-frame.md](web-frame.md), [web-public.md](web-public.md), [web-member.md](web-member.md), [web-offline.md](web-offline.md)). Pages it doesn't answer yet go to NEO web, or say they aren't here. |
| **Sign-in providers** | Signing in with OpenID Connect and OAuth providers | In progress: O1 to O4 are built; Apple, native apps and the import of linked accounts aren't ([sign-in-providers.md](sign-in-providers.md)) |
| **Native and desktop apps** | `desktop/`, `ios/`, `android/` | Early |
| **Deploy** | Images, health checks, migrations as a release step, and a staging run on Linux before the first site moves | In part: the server's image is built from the `Dockerfile`, and a release's tag publishes it, 0.7.0 first ([operations.md](operations.md#the-image)) |

The web app was planned on Solid Router. It has a small router of its own (`web/src/app/router.tsx`) since, for what a first visit downloads.

una-rs is itself an OAuth 2 provider for public clients (authorization code with PKCE), which a site lists in its `oauth` settings.

**Worth doing between milestones, each small:** reputation (points and levels from events that exist), and text types such as a glossary, reviews and stories.

**Not planned:** themes, developer tools, UNA's importers from other platforms, and integrations with outside services such as Xero or Mailchimp until a site needs one.

## Cutover

How a UNA site moves, once its import has been rehearsed ([parity/README.md](../parity/README.md)). [cutover.md](cutover.md) is the runbook, with the way back and a rehearsal script:

1. freeze writes on PHP;
2. run the final import with `--full`, which brings over what changed since the last and removes what was deleted;
3. read its report, which accounts for every row;
4. point the site at una-rs, with its clients and Studio;
5. keep the PHP database read-only, to go back to.

Sessions don't move: people sign in again, with the passwords they have.

## Performance targets

On one Postgres primary and a replica, with M8's synthetic data (1M people, 50M activities):

- a feed page: p99 under 50 ms;
- one item: p99 under 15 ms;
- at least 10,000 cached reads a second from each server.

`load/README.md` says how they're measured, and `load/results.md` what was measured.

## UNA files to read for behavior

Paths in a checkout of UNA.

- **Permissions:** `modules/base/general/classes/BxBaseModGeneralModule.php`
- **Privacy:** `inc/classes/BxDolPrivacy.php` and `modules/base/groups/classes/BxBaseModGroupsPrivacy*.php`
- **Timeline:** `BxTimelineDb.php`, `BxTimelineResponse.php`, `BxTimelineCronHot.php` and `BxTimelineModule.php` in `modules/boonex/timeline/classes/`
- **Groups:** `modules/base/groups/classes/BxBaseModGroupsModule.php`
- **Discussions:** `BxForumModule.php` and `BxForumCmts.php` in `modules/boonex/forum/classes/`
- **Posts and other text types:** `modules/base/text/classes/BxBaseModTextModule.php`
- **Comments, votes, connections:** `BxDolCmts.php`, `BxDolVote*.php` and `BxDolConnection.php` in `inc/classes/`
- **Accounts:** `inc/profiles.inc.php`, `template/scripts/BxBaseServiceLogin.php` and `BxBaseServiceAccount.php`
- **Schemas:** `install/sql/system.sql` and each module's `install/sql/`

## Decisions made during implementation

The log is in [decisions.md](decisions.md).
