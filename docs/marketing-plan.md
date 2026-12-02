# Marketing plan: the next generation of UNA

How una-rs is announced and sold, kept beside the development plan
([review.md](review.md)) so that nothing is claimed before it is built and
measured. Written 2 December 2026. Internal: the repository stays private
until every score in `review.md` is 10/10, and this file is reviewed
before it is made public.

## Positioning

**A new generation of UNA, at near feature parity. Not a drop-in
replacement.** una-rs is UNA rebuilt: the same kinds of communities, the
same jobs for members, moderators and site owners, on a new server, a
typed API, new web, native and desktop apps. It doesn't run UNA PHP's
modules, templates or `api.php`, and doesn't try to. Keeping them would
bring back what the rewrite fixes (`docs/rewrite-plan.md`, "Context").

What we promise instead of compatibility:

1. **A free migration path.** The importer brings a UNA PHP site's
   members, content, files, groups, roles and pages across, can run again
   and again until the day of the switch, and leaves the PHP database
   untouched for rollback. A pre-flight check (U4) tells a site owner what
   moves and what doesn't before anything is changed.
2. **An assured update service.** Every release is tested upgrading from
   every release still supported (U1), with a stated support window (U2)
   and a check that says what an upgrade will do before it runs (U3).

Laravel took the same line on 1 December 2026: Laravel Rust is "an
evolution and reimagining", listed by what it does at near parity
(routing, validation, models, sessions, auth, authorization, caching,
queues, mail), with no promise that PHP code runs on it. The response was
strong (about 62,000 views and 1,700 likes on Taylor Otwell's post in its
first day). Their pattern to follow: one name, one short parity list, one
image of real code, and numbers with their method stated.

## Who it is for

| Audience | What they need to hear | What moves them |
|---|---|---|
| Owners of UNA PHP sites | Their site moves for free and keeps its members and content; they won't be stranded on a release | `una import --check` on their own database; a migrated site like theirs |
| Agencies and developers building client projects on UNA | A custom module is a crate, not a fork; upgrades are tested; clients are generated from the API | `una new site` and `una make module` working in minutes; the guardrails |
| New community builders | Fast, private, works offline, has native apps | A demo site and the apps |
| Rust developers (once public) | A large real-world Axum and sqlx codebase with checked queries and performance tests | The repository, the guardrails, the benchmark method |

## What we feature

Each claim has its proof. A claim whose proof is "not yet" stays out of
public material until it is.

| Improvement | Proof | Ready |
|---|---|---|
| Faster, with the method published | U5: guest page, signed-in feed, post, memory, start to ready, on Linux, against UNA PHP on the same imported site | Not yet. The 4 November run on one Mac (211 against 114 req/s without the guest cache; 18,790 with it) is not fair enough to publish |
| Stays fast as it grows | Every list has a fixed query budget held by tests; seeded at 1M people | Budgets yes; scale run not yet |
| Secure by default | argon2id, rotated sessions, 2FA that can't be skipped, CSRF, no writes over GET, an append-only audit log | Yes; an outside review would strengthen it |
| Private by design | Visibility checked in the query, so pages are never short; per-item audiences; GDPR-style audited access to private data with a reason | Yes |
| Realtime and offline | The change stream, the socket, the offline store in the web app | Yes, measured in `load/results.md` |
| Every client from one contract | OpenAPI 3.1, generated TypeScript, Swift and Kotlin; a breaking change can't ship unannounced | Yes |
| Extend without forking | A site is a binary listing its modules; a module brings its migrations, config and metrics | Yes; scaffolding (D1) makes it a demo |
| Apps everywhere | Web (Solid), iOS and Android (NEO), desktop (Tauri) | Web and NEO yes; desktop in Phase 5 |
| Free migration | `una import`, re-runnable, with counts and checksums; `una import --check` | Importer yes; pre-flight (U4) not yet |
| Assured updates | Upgrades tested from every supported release, a support window, `una upgrade --check` | Not yet (U1 to U3) |
| Near feature parity | A published list by job (members, groups, posts, discussions, timeline, messages, media, events, moderation, Studio) | Not yet: payments are missing and NEO-site parity is about 60%. Claim it when Phase 4 is done |

## Offers

- **Free:** the importer, the pre-flight check, the cutover runbook and
  its documentation.
- **Assured update service:** tested upgrades within the support window,
  security fixes, the upgrade check, and help when an upgrade has a manual
  step. To decide: price, the window's length, response times, and whether
  we run upgrades for sites we don't host.
- **Assisted migration (optional, paid):** we run the import, the
  verification report and the switch for a site.

## Timeline

Tied to the plan's phases, not to dates, so the launch waits for the proof.

1. **Now (private): build the proof.** U4, U5 and D1 from the
   development plan. A demo site on una-rs with imported content. A
   short landing page draft and the parity list as it stands.
2. **Preview: two or three real sites.** Invited UNA site owners and
   agencies run `una import --check`, then a full migration with us.
   Each becomes a case study with before-and-after numbers. Starts when
   Phase 4's blockers for their sites are closed.
3. **Launch: 1.0, repository public.** When every score is 10/10:
   - an announcement post: what una-rs is, the parity list, why it isn't a
     drop-in, the two promises;
   - one image of a real handler or module (as Laravel did), and a short
     video of a migration from `--check` to the switch;
   - pages for the benchmark (with its method), migration, the update
     service, and the parity list;
   - the docs, the site template and the published images and crates.
4. **After launch.** Release notes with each release, a migration story a
   month, office hours for agencies, talks at Rust and community-software
   events.

## Channels

UNA's own site, blog, newsletter and community forum first: existing
owners hear it from us before anywhere else. Then GitHub (the public
repository and releases), X and LinkedIn, the Rust community (This Week in
Rust, r/rust, Rust conference talks) for the engineering story, and direct
outreach to the agencies building on UNA.

## What we measure

Pre-flight checks run, migrations started and finished, sites on the
update service, preview sites that became case studies, and, once public,
benchmark and migration page visits, repository stars and forum threads.

## Risks

- **Claiming parity early.** Payments and part of what NEO sites run are
  missing. Say "near parity" only with the published list, and only after
  Phase 4.
- **UNA PHP owners fearing they are left behind.** State how long UNA PHP
  gets security fixes, and lead with the free migration.
- **Benchmarks that look staged.** Publish the method, the scripts and the
  machine; compare the uncached path as well as the cached one.
- **Comparisons with Laravel.** Learn from its announcement; don't market
  against it. The audiences barely overlap.

## Decisions needed

- The product's public name and version (UNA 15, "UNA Next", or una-rs).
- The update service's price, support window, response times and whether
  there is a long-term release.
- How long UNA PHP gets security fixes after 1.0.
- Whether assisted migration is paid, free for early sites, or both.
