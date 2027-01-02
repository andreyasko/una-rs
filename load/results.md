# Load results

## 2027-01-01: search in the threads of every group

`GET /threads?q=` over the same site as below, its messages indexed for
search beside 300,000 posts, measured the same way, the median of eight after
the first. "Before" is the first version of the query, which was never
released.

| Words | Before, ms | After, ms |
|---|---:|---:|
| In 100 messages | 2,207 | 17 |
| In 200 | 1,816 | 17 |
| In 3,000 | | 44 |
| In 3,000, all in the oldest threads | | 35 |
| In 14,000 | | 207 |
| In 200,000 (1 message of 5) | 3,384 | 93 |
| In every message | 5,139 | 131 |
| In 50 messages and 300,000 posts | | 219 |
| In none | 66 | 6 |
| In 100, one group's threads | 1,760 | 18 |
| In 200,000, one group's threads | | 347 |
| In 200,000, of the threads followed | | 58 |
| In 200,000, a member of 10 groups | | 408 |
| No search | 23 | 19 |

- Asked for the threads with such a message, PostgreSQL read every message to
  join them, and again for each thread of the page to say which it was.
- Now the messages with the words are read first, each by its id, and up to
  20,000 of those in the viewer's groups are kept. Where there are no more,
  only their threads are looked into; where there are, the newest threads are,
  until the page is full.
- With a limit of 2,000, a word said 3,000 times and not for long took 2.6 s:
  the newest threads were read for it one after another. A word said over
  20,000 times in the viewer's groups and not for long still is the slowest
  case, and isn't measured.
- The index doesn't know a message's group, so a common word in few groups
  costs the reading of every message that has it.

## 2026-12-31: threads of every group in one list

`GET /threads` over 1,000 channels of 200 groups with 1,000,000 messages
(200,000 threads of 4 replies each), read by a member of all 200 groups who
follows 20,000 threads, 250 of them unread. The same machine; a development
build, one request at a time, the whole request, the median of five after the
first.

| Request | Request, ms | The page's statement, ms |
|---|---:|---:|
| All threads, a page of 20 | 16 | 6.5 |
| The same, 2,000 threads down | 15 | |
| One group's | 7 | |
| Unread | 10 | 0.2 |
| Following | 13 | 2.4 |
| The badge, in a sync round | 10 | 0.6 |

- What each thread of the page says, with its last reply, is a second
  statement: 1.1 ms.
- "All" costs with the viewer's channels, not with their messages: it reads
  the top of each channel's index, then the threads of the channels that can
  be on the page.
- A new message changes the list of everyone who has it open. They are
  answered together: for 64 viewers in 20 groups of 5 channels each, 255 to
  266 ms for the pages and 7 to 12 ms for what they show, about 4 ms a viewer.

## 2026-12-31: channels of 300,000 messages

A group with 50 channels and 300,000 messages, 200,000 of them in one
channel and 20,000 under one message, 1 in 100 deleted; 430,000 follows,
100,000 of them of that one thread. The same machine, Postgres alone, one
request at a time; each figure is the statement of a page of 20 for a member
of the group, the median of three runs. "First written" is the query before
it was measured, which was never released.

| Page | First written, ms | Now, ms |
|---|---:|---:|
| Newest threads of the busy channel | 787 | 1.1 |
| The same, generic plan | | 0.7 |
| The same, far down | | 0.8 |
| Newest threads of a small channel | 6 | 0.9 |
| Threads by their last reply | 677 | 0.6 |
| Replies, 20,000 of them | 653 | 0.5 |
| The same, generic plan | | 0.7 |
| The same, last page | | 0.7 |
| Replies, 9 of them | 0.5 | 0.3 |

- The first version joined the channel's rule to every message and sorted
  what was left. The rule is now asked once for each message of the page, and
  the page is read in the order of its index (`thread_messages_started`,
  `thread_messages_active`, `thread_messages_replies`).
- "Now" has whether the viewer follows each message, looked up on the way
  from it to the thread's first: 1.0 ms for a page of 20 messages 30 to 50
  replies deep.
- Whom to tell of a reply 50 deep in the thread 100,000 follow takes 75 ms,
  in a job. Each job of 500 then reads its own in 18 ms.
- Measured with `jit` off, as servers connect. With it on, the generic plan
  of the replies took 50 to 90 ms, all of it compiling.

## 2026-12-27: timelines and feeds over a million activities

The database of the entry below with a million feed posts, one every five
seconds: 200,000 by one person, 200,000 in one public group, and 60,000 by
another person who then went quiet, with 100,000 newer ones by others. The
same machine, a debug server, one request at a time; each figure is the
statement of a page of 20 as the server's log of plans has it, once under
`force_custom_plan` and once under `force_generic_plan`. Everything is
public here.

| First page | Custom plan, ms | Blocks | Generic plan, ms | Blocks |
|---|---:|---:|---:|---:|
| Person, guest | 1.1 → 0.4 | 276 → 495 | 945 → 1.8 | 2,014,722 → 495 |
| Person, member | 1.4 → 1.5 | 546 → 1,017 | 1,351 → 1.7 | 4,415,280 → 1,017 |
| Group, guest | 1.2 → 1.0 | 292 → 290 | 916 → 0.8 | 2,013,332 → 290 |
| Group, member | 1.3 → 1.2 | 574 → 572 | 1,472 → 2.3 | 4,413,128 → 572 |
| Person gone quiet, guest | 76 → 1.5 | 14,335 → 282 | 245 → 1.0 | 601,608 → 282 |
| Person gone quiet, member | 94 → 1.6 | 14,587 → 558 | 366 → 1.1 | 1,321,692 → 558 |
| Public feed, guest | 0.7 → 0.2 | 238 → 238 | 410 → 2.5 | 369 → 369 |
| Public feed, member | 1.7 → 0.3 | 487 → 487 | 405 → 2.1 | 615 → 615 |

- A timeline was `owner_id = $1 OR (actor_id = $1 AND NOT actor_hidden)`,
  which no index has in order: a page sorted all the profile's activities, or
  walked the site's newest until it had enough. It is now two lists, what is
  on the timeline and what the profile did elsewhere, each read in its
  index's order (`activities_owner`, and the new `activities_actor_elsewhere`,
  6 MB here). The next pages cost what the first does. The old and the new
  build answered the same first six pages of five feeds, for a guest and a
  member under both plans, with posts by one profile on another's timeline,
  hidden actors and pins among them.
- A person who only posts on their own timeline and in a busy group reads
  both lists for a page, twice the blocks at most.
- The public feed's 0.4 s under a generic plan was Postgres compiling the
  query (`jit`), whose plan it thought dear; it ran in milliseconds. Servers'
  connections now start with `jit = off`. Behind PgBouncer in transaction mode
  that is for the database user to set (`una.example.toml`).
- Not solved: a feed whose newest activities the reader may not see still
  reads past them. With everything for members only, a guest on the person's
  timeline waits 139 ms (custom plan; 70 before) to 767 ms (generic; 531
  before) for an empty page. With only the oldest 1% public, a member's public
  feed took 3.3 s and 10 million blocks. No index of activities knows whom an
  item is for.
- `RankHot` scored 28,572 activities, a 48-hour window at this rate, in
  0.6 s. All million in the window (857,143 scored) took 15.5 s and then
  17.1 s, past the statement's 15; with `jit` off, and the test suite running
  beside it, 0.7 s and 20 to 22 s.

## 2026-12-27: deep pages under a generic plan

A database of 100,010 people (`una seed --people 100000 --follows 2 --posts 0
--groups 10`) in which one person has about 100,000 followers, friends, friend
requests, mutes, dismissed people and notifications, follows as many, and is in
50,000 conversations; another blocks 100,000, and 33,000 others block one
each. One group has 90,000 members, one item 100,000 reactions and one event
as many replies; there are 50,000 groups, 50,000 featured people and 100,000
workflows. M1 Max, Postgres 18 in a container, no tuning, other work running.
Each figure is the handler's statement, prepared, with `force_generic_plan`,
the second of two runs; the deep page starts nine tenths of the way down
(the inbox, the groups and featured people nine tenths of their 50,000).

| List | Blocks, first page before | Blocks, deep page | Deep page, ms |
|---|---:|---:|---:|
| Followers | 214 | 1,002 → 214 | 4.0 → 0.10 |
| Following | 214 | 1,010 → 214 | 4.1 → 0.10 |
| A post to followers | 9,010 | 9,801 → 9,013 | 10.6 → 6.7 |
| Friends | 759 | 759 → 759 | 6.4 → 5.7 |
| Friend requests | 262 | 705 → 88 | 4.3 → 0.06 |
| Blocks | 4 | 447 → 4 | 3.7 → 0.03 |
| Mutes | 4 | 447 → 4 | 3.7 → 0.05 |
| Dismissed | 4 | 447 → 4 | 3.8 → 0.03 |
| Notifications | 4 | 1,999 → 5 | 8.9 → 0.05 |
| Notifications, export | 4 | 1,999 → 5 | 7.8 → 0.03 |
| Group members | 13 | 2,794 → 11 | 7.4 → 0.05 |
| Reacted people | 10 | 1,114 → 10 | 6.7 → 0.05 |
| Attendees | 10 | 1,467 → 10 | 7.1 → 0.05 |
| Inbox | 192 | 968 → 192 | 4.3 → 0.54 |
| Groups to discover | 261 | 434 → 87 | 3.6 → 0.05 |
| Featured people | 210 | 1,122 → 208 | 4.2 → 0.24 |
| Workflows | 3 | 1,177 → 4 | 6.8 → 0.03 |
| Sync, notifications | 11 | 1,655 → 13 | 19.6 → 0.61 |
| Sync, conversations | 9 | 610 → 10 | 8.4 → 0.45 |

- The cursor was `$2 IS NULL OR (created_at, id) < ($2, $3)`, which a custom
  plan folds away and a generic one can't use as the index's condition: it
  walked the index from the start and threw away what came before the cursor.
  It is now a bound that is always there, `(created_at, id) <
  (COALESCE($2::timestamptz, 'infinity'), $3)`. Custom plans read what they
  did, and both forms gave the same rows, first and deep, under both plans.
- Left to choose, Postgres took the generic plan after the usual five runs for
  the followers, the following, the blocks and a post's fan-out, 7 of 12 runs
  each, and kept to custom plans for the rest. Which it takes depends on the
  data's statistics, so on another site's data it may be other lists.
- Friends are read whole for each page under either plan, 23 ms of 100,000: no
  index holds a person's friends in the order they were made.
- With only one person blocking anyone, the planner expects every viewer to
  block as many, and under a generic plan a page of a group's members reads
  400,000 blocks before and after. With the blocks spread as above it reads 13.
- The same change was made to the lists of manifests, packs, signals, agent
  approvals and rules, and configuration revisions, which were not measured.
  `cursors_stay_index_conditions` in the guardrails refuses the old form.

## 2026-12-27: emails held for many

The same machine and method as the next entry: 5,000 recipients who take the
notification in the app and by email, 500 a call, two runs of each.

| Emails already held | Statements for each recipient, before → after | Time for all, before → after |
|---|---:|---:|
| None | 2.24 → 0.30 | 2.0 to 2.1 → 1.0 s |
| One for each | 2.24 → 0.32 | 1.9 to 2.0 → 1.3 to 1.5 s |

- Fifty are queued together, under a lock for each of their recipients, all
  taken in one statement first. For those who have one waiting, two more
  statements hold and bring forward theirs; one that is being sent is still
  followed by itself.
- `una-notify`'s `redelivery.rs` holds that three cost what one does.

## 2026-12-26: notifications to many

The same machine and database server as below (load average 9 to 10), a
release build of a test on a database of its own. 5,000 recipients, one in
ten with a role of its own, are told of one members' item, 500 a call, one
call after another as one job would make them; three runs, each about
another item. The statements are what `pg_stat_statements` counted.

| Channels | Statements for each recipient, before → after | Time for all, before → after |
|---|---:|---:|
| In the app | 13.0 → 0.24 | 12.2 to 12.9 → 0.9 to 1.5 s |
| And by email | 15.0 → 2.24 | 13.6 to 15.2 → 1.9 to 3.5 s |
| And pushed | 17.0 → 2.28 | 14.7 to 15.1 → 2.1 to 2.3 s |

- Fifty are read for and written together: twelve statements, and one more
  for their pushes' jobs with its notice to the workers. `una-notify`'s
  `redelivery.rs` holds that three cost what one does.
- An email was still held for each by itself, two statements. Since
  27 December they are held together too ("Emails held for many").
- With only the reads together, a recipient took 8 statements in the app, 10
  with an email and 12 with a push.
- A discussion's subscribers are told by a job for each 500, which run side
  by side; the times here are of one after another.
- `bin/una/tests/fan_out.rs` tells 50 recipients of 13 kinds of items: whom,
  on which channels, and the rows, jobs and realtime messages left were the
  same before and after.

## 2026-12-26: claiming jobs from a long queue

The same machine and database server as below. 100,000 light jobs of twenty
kinds are due; each claim is the worker's statement, prepared, run and rolled
back, 15 times or more for each row; the pages are what all but a session's
first read.

| Claim | Queue | Pages before → after | Time before → after |
|---|---|---:|---:|
| Heavy lane, 2 jobs | Light jobs only | 1,831 → 15 | 7 to 16 → 0.1 to 0.2 ms |
| | One of the kinds paused | 1,832 → 12 | 7 to 25 → 0.1 to 0.2 ms |
| | 5,000 heavy jobs due first | 1,918 → 38 | 9 to 20 → 0.1 to 0.3 ms |
| Light lane, 14 jobs | Light jobs only | 2,000 → 171 | 35 to 75 → 0.2 to 0.5 ms |
| | One of the kinds paused | 2,003 → 173 | 35 to 43 → 0.1 to 0.3 ms |
| | 5,000 heavy jobs due first | 2,065 → 258 | 36 to 51 → 0.7 to 1.0 ms |

- The light lane was the slower one: the table of paused kinds, empty and so
  never analyzed, had the planner expect no job to be left, and it read and
  sorted the whole queue for each claim. Taking those 100,000 is some
  7,000 such claims.
- What a light claim still reads is every job it passes over, heavy or of a
  paused kind, that is due before those it takes: with 5,000 of them, 87 pages
  more. A kind paused for long with a large backlog slows the lane by as much
  as it holds, as it did before.
- The heavy lane has an index of its own (`jobs_ready_kind`). It costs what is
  queued: 100,000 jobs inserted in one statement take 335 to 444 ms where they
  took 154 to 265, about 2 µs a job, and with 400,000 queued the table's
  indexes hold 54 MB where they held 21.
- Until a queue that was empty when Postgres last analyzed it is analyzed
  again (a minute, by its defaults), a heavy claim may still read all that is
  due: 28 to 32 ms here.

## 2026-12-26: old view marks, found by the day

M1 Max, Postgres 18 in Docker through Kiri, on databases of their own, while
other builds ran (load average 20 to 30): the pages read are the firm
numbers, the times are ranges over three runs. The clean-up's statement was
called from a procedure, 5,000 rows a batch, before and after the key of
`view_marks` began with the day.

| `view_marks` | | Before | After |
|---|---|---:|---:|
| 3M rows, 1M of them old | All 201 batches | 1.4 to 2.0 s | 1.9 to 2.6 s |
| | Slowest batch | 95 to 124 ms | 36 to 53 ms |
| 5M rows, 20,000 of them old | All 5 batches | 410 to 482 ms | 17 to 19 ms |
| | The last, which finds nothing | 200 to 264 ms | 0.5 to 0.6 ms |
| | Pages that last one reads | 38,186 | 243 |
| 200,000 more marks inserted | | 228 to 257 ms | 258 to 267 ms |
| Indexes, after filling the 5M | | 248 MB | 385 MB |

- Before, a batch cost what the table holds, and the last one always read all
  of it; now it costs what it drops. Where a third of the table is old the
  whole run is no faster.
- The table keeps one index, so a counted view writes no more of them. It is
  larger as filled here, because the rows came in the old key's order.

## 2026-12-24: statements saved in jobs and sessions

Counted by tests on an M1 Max against the compose Postgres, which hold the
new numbers; no throughput or latency was measured, and none of it under
load.

| What | Before | After | Held by |
|---|---|---|---|
| Inserts into `jobs` for a batch of 3 events with 3 subscribers | 9 | 1 | `una-kernel/tests/batches.rs` |
| Statements of a notification job run again for a recipient it had reached | 8 | 1 | `una-notify/tests/redelivery.rs` |
| Writes of `last_seen_at` for 6 requests of an idle session at once | 6 | 1 | `una-identity/tests/last_seen.rs` |

- The first run of a notification job makes one more lookup by primary key.
- The daily clean-ups of `view_marks`, the spam checks, rate limits, dead
  jobs and mail deliveries delete 5,000 rows a statement in place of all at
  once. On a copy of `view_marks` with 3M rows, 1M of them old, the old rows
  went in about 1.1 s. The table still has no index on `day`, so each batch
  searches it.
- Password hashing takes one turn a core, and link previews decode two
  pictures at a time within 128 MiB each (512 MiB before, 16 at a time). What
  that does to sign-in under a burst isn't measured.

## 2026-12-22: how many items each category holds

`GET /discussions/categories` counts what the viewer would find in each
category (`crates/una-social/src/categories.rs`): at most 99 of each, among
its latest 500, in one query. M1 Max, Postgres 18 in Docker Desktop, a debug
build, a copy of a demo site with 300,000 discussions; each route asked 100
times one after another once warm, p50 / p95.

| Site | Viewer | Categories | Counting them | The list's first page |
|---|---|---:|---:|---:|
| Mostly public | Guest | 11 | 12.3 / 31.1 ms | 17.7 / 38.6 ms |
| Mostly public | Member | 11 | 7.0 / 14.2 ms | 8.3 / 9.7 ms |
| All for members | Guest | 11 | 12.3 / 15.6 ms | 250 / 263 ms |
| All for members | Member | 11 | 5.9 / 10.3 ms | 8.1 / 9.3 ms |
| All for members | Guest | 60 | 46.9 / 53.6 ms | 268 / 283 ms |
| All for members | Member | 60 | 17.9 / 23.3 ms | 8.7 / 9.6 ms |

The posts' two categories take 2 ms. In SQL alone, for the 11: counting all
of them exactly took 303 to 335 ms; stopping at 100 of each, 2.1 to 2.4 ms,
but 440 ms for the guest who may see none of them, which looking through only
the latest rows bounds. Past some 50 categories the planner's estimate went
over `jit_above_cost` and compiling the query took it from 8 ms to 25 to
36 ms, so it runs with `jit` off.

## 2026-12-02: stage 5.4, pages from the store

Client numbers ([docs/web-offline.md](../docs/web-offline.md), "Pages from
the store"). Headless Chrome 158 on the M1 Max (macOS 27.2.1), the run's
server (`scripts/e2e-server.sh`, a debug build), `MEASURE=1
E2E_ONLY=store` three times before (on 3dd0c33dc, with the scenario's
measuring part alone) and three times after; ranges. A tab opens the home,
follows a link to the page, a link back to the home, then Back: the
requests are the tab's and its worker's from Back until 1.5 s after the page
is drawn, the time from `history.back()` to the page drawn (a
`MutationObserver` in the page), and the transfer the bytes DevTools counts
(`encodedDataLength`; the socket's frames aren't counted, and every API
answer of the runs before measured 303 B, the size of a `304 Not Modified`
to the browser's revalidation, not a body). "After a reload": the tab
reloaded at the home, then a link to the page it had opened.

| Back to | Requests before → after | Time to drawn before → after | Transfer before → after |
|---|---|---:|---:|
| An item | 0 → 0 | 6.8–9.4 → 7.1–7.8 ms | 0 → 0 |
| A profile | 1 (`/connections`) → 0 | 22.4–25.1 → 4.3–7.8 ms | 303 B → 0 |
| A group | 0 → 0 | 4.4–10.8 → 4.5–7.0 ms | 0 → 0 |
| A conversation | 1 (`/messages?limit=30`) → 0 | 17.6–23.3 → 10.2–13.1 ms | 845–849 B → 0 |

| A link after a reload to | API requests before → after | Time to drawn before → after | Transfer before → after |
|---|---|---:|---:|
| An item | 1 (`/layout/resolve`) → 0 | 31.3–42.9 → 16.6–26.1 ms | 303 B → 0 |
| A profile | 2 (`/layout/resolve`, `/connections`) → 0 | 32.5–77.2 → 17.0–26.8 ms | 606 B → 0 |
| A group | 1 (`/layout/resolve`) → 0 | 38.3–56.5 → 21.3–25.3 ms | 303 B → 0 |
| A conversation | 4 → 3 (no `/messages`) | 27.7–69.9 → 23.2–36.2 ms | 2,338–2,345 → 2,040–2,048 B |

The other requests after a reload are the pages' chunks, from the
browser's cache (0 B). Every Back drew in one view transition (`back`,
ready), as before.

What it costs the server instead: each page shown holds its view, and the
stream checks it with the page's own GET, in the process (a page's resolve,
its blocks' GETs; the messages' or connections' query), once a showing:
Back to an item or a group, which asked for nothing before, now costs the
server one resolve to say the page is current, and nothing when it is.
Views are never pushed while shown, so a reaction to an item costs nothing
more for those who have its page open.

Budgets: first load 44,923 B (44,911 on 3dd0c33dc, built here), takeover
51,195 (51,184; 5 bytes under its 51,200), first view 51,575 (51,563): the entry's and the message
renderer's chunks have the same bytes (20,415 and 2,869) before and after;
the difference is the gzip of the hashed chunk names the entry carries. What
5.4 adds for pages is in `app/views.ts` and `member/views-model.ts` (the
member's chunk and those loaded with it), `app/shared.ts` and `realtime.ts`
(after sign-in) and the worker. The sync worker's chunk is 406.1 KB of 420
(402.6 in 5.3): its script 5.9 KB, the wasm 391.1 (views, `about`, void),
the glue 9.2. `sw.js` 2.9 KB of 8.

## 2026-11-27: stage 5.3, the outbox

Client numbers ([docs/web-offline.md](../docs/web-offline.md), "The
outbox"). Headless Chrome 158 on the M1 Max (macOS 27.2.1).

The core's outbox in the worker, `RUNS=5 node web/spike/measure.mjs lean`
(the spike's harness, the lean build, a fresh Chrome profile a run, store
on OPFS under `synchronous = FULL`; medians). Before is the core of 5.2:
queue, take and settle each a transaction (three commits a write). After,
the write being sent is kept in memory and taken in the transaction of the
enqueue or of the last write's settle (two commits a write).

| 100 writes | Before (5.2's core) | After |
|---|---:|---:|
| Queued, then sent | 496.5 ms | 328.6 ms |
| Sent as each is made (enqueue takes it, settle lets it go) | (as above: three commits each) | 331.6 ms |

The rest of the harness's numbers moved within their runs' spread (boot
156.5 → 168.1 ms, of which the store opened 98.8; the apply 39.5 ms).

Offline, from the press to the pending item drawn, timed in the page by a
`MutationObserver` (`E2E_ONLY=outbox`, ten runs; ranges):

| | |
|---|---:|
| A post: the composer's submit to its pending card at the top of the home | 8.1 to 11.6 ms |
| A reaction: counted on the item's bar | 0.5 to 0.7 ms |
| A comment: in its thread | 5.0 to 18.2 ms |
| A message: in its conversation | 3.4 to 8.3 ms |
| Layout shift on the home as the server's post takes the pending card's place | 0 |

A reaction is drawn before the write reaches the worker (the bar's own
state, then the outbox's entry); the others once the worker has kept the
write (one commit) and told the tabs.

Budgets ([docs/web-offline.md](../docs/web-offline.md), "Budgets"): first
load 43.6 KB, takeover 49.8, first view 50.2 in the last build (49.7 and
50.1 in others, by the hashed chunk names the entry carries); the sync
worker's chunk 402.6 KB (395.8 in 5.2) of 420.

## 2026-11-27: view transitions, Back to a held page as one transition

The same check and measures as the entry below, on m11-neo with stage 5.2
(nine `E2E_ONLY=transitions` runs of five navigations each way;
[docs/web-transitions.md](../docs/web-transitions.md), "Ready to draw").
Back to the profile's held feed used to start a transition, find the page
not yet drawn (it asks for the header's connections again), skip it and
start a second when the draw came: 41 to 42 ms to its first frame, and under
load the second could miss `READY_MS` and Back swapped plainly (the whole
run of 27 November, once in five). Now the address changes outside a
transition and the draw starts the one transition: all 45 Backs ran one, none
skipped, none fell back.

| | Before this change | After |
|---|---:|---:|
| Back to the feed, drawn (runs' medians, single navigations in brackets) | 41 to 42 ms (34 to 61) | 26 to 43 ms (23 to 53) |
| Back to the feed, animated | 242 to 246 ms | 229 to 246 ms |
| Card → item, drawn | 21 to 30 ms (16 to 37) | 19 to 32 ms (17 to 41) |
| Card → item, INP | 16 to 32 ms | 16 to 24 ms |

## 2026-11-27: view transitions in the web app

Client numbers ([docs/web-transitions.md](../docs/web-transitions.md)).
Headless Chrome 158 on the M1 Max, the browser check's own server and data
(`E2E_ONLY=transitions scripts/e2e-server.sh`), 1280 × 800: a card's time
on the viewer's own profile → its item, and `history.back()` to the feed,
five times each a run. Each run's median, over the runs (the range of the
single navigations in brackets). "Drawn" is the click (or the call to
Back) to the first animation frame in which the next view is in the
document, timed in the page from the event's time stamp; with a transition
that is its first frame, in which the leaving picture still covers most of
it. "Animated" is the click to the transition's `finished`. "INP" is the
click's Event Timing duration (input to the next frame painted), which
reports in steps of 8 ms and not at all under 16 ms. Before is the tree at
de03010bf, built the same way, with the same check (two runs); after, the
four final runs (and three earlier ones for INP).

| | Before | After, transitions | After, reduced motion |
|---|---:|---:|---:|
| Card → item, drawn | 9 ms (3 to 22) | 21 to 30 ms (16 to 37) | 13 ms |
| Card → item, animated | – | 224 to 233 ms | – |
| Card → item, INP | 16 ms | 16 to 32 ms (16 in four runs of seven) | 16 to 24 ms |
| Back to the feed, drawn | 11 to 17 ms (11 to 24) | 41 to 42 ms (34 to 61) | 9 to 23 ms |
| Back to the feed, animated | – | 242 to 246 ms | – |

A transition draws the next view one or two frames later than a swap: the
leaving picture is taken on the next frame, the update runs, and the
coming picture on the one after. Back costs a frame more: the held feed's
chunks come back through `import()`, a task after the update, so its first
transition is skipped before it drew anything and the draw starts the one
that runs. The click's own time (INP) shows no difference that Event
Timing's 8 ms steps can tell from the runs' spread. With reduced motion the
numbers are the swap's.

## 2026-11-26: stage 5.2, opening the app offline from the store

Client numbers, not a server load test ([docs/web-offline.md](../docs/web-offline.md),
"Opening offline"). Headless Chrome 158 on the M1 Max (macOS 27.2.1), the
browser check's own server and data (`E2E_ONLY=offline scripts/e2e-server.sh`,
ten runs, and two whole runs), ranges over the runs. "Offline" is
DevTools' emulation on the tab, its workers and the service worker; each
page opens alone in its tab, so its tab leads and starts the worker from
the service worker's cache. Times are from the page's navigation start:
first contentful paint, the `una-offline-kit` mark (the kit read from the
store), and the first row of its list in the DOM (a `MutationObserver`
installed before any script).

| | The home | The notifications | The inbox |
|---|---:|---:|---:|
| Offline open to first contentful paint | 96 to 120 ms | 80 to 112 ms | 88 to 128 ms |
| ... to the kit read from the store (worker started, core compiled, store opened, read) | 66 to 90 ms | 65 to 89 ms | 62 to 98 ms |
| ... to the list drawn | 97 to 123 ms | 83 to 110 ms | 97 to 136 ms |
| Layout shift while it opens | 0 | 0 | 0 |

| | |
|---|---:|
| Back online to a message sent meanwhile shown in the inbox (the worker's socket opens, says the kept cursor, and its first frame carries it) | 77 to 161 ms |
| ... and to a post made meanwhile reaching the home drawn from the store | 77 to 162 ms |
| A cold start's worker catching the store up from the kept cursor (`POST /sync`, applied) | 16 to 35 ms |
| The account's OPFS directory after the check's session (the pool's files: the home's page and feed, a notification, the inbox, the documents) | 364,616 to 372,808 bytes (413,776 in the whole runs, with more of the run's data) |
| The service worker's cache after it (106 files of the build and the shell and the sync worker's script, and what pages fetched since: 115 entries) | 1,911,432 bytes |

The page is drawn in the frame the first paint is in or the next: the kit
comes before the first contentful paint, which is the frame with the
page's content. Opening from the store costs about what a takeover's
worker costs (5.1: 32 to 61 ms to a worker ready), plus the shell and the
chunks from the service worker's cache. The directory hardly grows with
what is kept: most of it is the pool's own files
(`opfs-sahpool` makes six), and the database in it holds a few dozen rows.

Download: the sync worker's chunk is 395.8 KB as the server sends it
(budget 420; 5.1's 390.3), `sw.js` 2.7 KB (budget 8), and the first load
43.5 KB, the takeover 49.6 and the first view 50.0, 260, 271 and 265 bytes
over 5.1's. In the release image (Debian's clang) the chunk is 399.1 KB.

## 2026-11-26: stage 5.1, the sync worker behind the realtime API

Client numbers, not a server load test ([docs/web-offline.md](../docs/web-offline.md),
"What it measured"). Headless Chrome 158 on the M1 Max (macOS 27.2.1), the
browser check's own server and data (`E2E_ONLY=sync scripts/e2e-server.sh`,
fifteen runs, and whole runs), ranges over the runs; times from the
pages' `una-sync-*` and `una-realtime-live` performance marks, heaps from
`Runtime.getHeapUsage` after a collection.

| | Before 5.1 (each tab its own socket) | 5.1 (the worker) |
|---|---:|---:|
| Realtime connections for two tabs of one member | 2 | 1 |
| First paint to the first frame | −19 to 25 ms (it may come first) | 96 to 167 ms |
| First paint to the worker started / ready (a cached page) | – | 3 to 33 / 45 to 106 ms |
| The worker's start to ready (glue, wasm, store) | – | 24 to 73 ms |
| The same, the first worker of a fresh profile | – | 95 to 125 ms (wasm 30 to 40, store 66 to 75) |
| Handover: the leader's tab closed to the lock / to the new worker ready | – | 4 to 7 / 32 to 61 ms, the store open on the first try |
| Handover: the leader's renderer crashed to the lock / to the new worker ready | – | 333 to 397 / 368 to 437 ms |
| JS heap of a tab's page | 2.37 MB | 2.35 MB (leader), 2.33 MB (follower) |
| JS heap of the worker | – | 0.59 to 0.60 MB, in the leader's tab alone |
| The core's linear memory at ready | – | 1.4 MB |

A change sent as a new worker's socket says `hello`, before and after
una-realtime reads such holds again (docs/web-offline.md, "A change as a
socket says hello"): before, the handover check missed 2 of 15 runs, and
twelve handovers in a row with a message 0 to 80 ms after each new worker
was ready missed 2 of 13 handovers in a run; after, 40 `E2E_ONLY=sync` runs
(13 handovers each, 520 in all) missed none.

The page's heap barely moves: realtime.ts is the same module either way,
and what the worker adds is in the worker, once per browser. The socket opens
later, as the worker waits for the page to be idle; the spike measured the
store itself ("2026-11-26: stage 5.0" below). Download: the worker's chunk is
390.3 KB as the server sends it (budget 420), the script 2.7 KB of it.

## 2026-11-26: stage 5.0, the sync core under `synchronous = FULL`, in four browsers

Client numbers again, not a server load test
([docs/stage5-spike.md](../docs/stage5-spike.md), "Stage 5.0", has every
row). The lean build, the same Mac and data as the entry below, medians of
7 fresh profiles. Chrome over CDP as before (`RUNS=7 node web/spike/measure.mjs
lean`); the rest through `web/spike/gate.mjs`, Firefox and its Chromium
baseline in Docker's Linux VM, since Playwright's Firefox didn't start in
the agent's session on the Mac.

| | Chrome 158, NORMAL (the spike) | Chrome 158, FULL | WebKit 27.2, FULL | Chromium 159, Linux VM, FULL | Firefox 159, Linux VM, FULL |
|---|---:|---:|---:|---:|---:|
| Apply the answer | 36 ms | 35 ms | 29 ms | 46 ms | 271 ms |
| 100 writes through the outbox | 315 ms | 591 ms | 88 ms | 261 ms | 1,135 ms |
| Reopen to the first page | 24 ms | 25 ms | 27 ms | 69 ms | 126 ms |

Download, lean, wasm and glue: 394,727 bytes at gzip -9; 387.0 KB as the
server sends it (`npm run budget`, budget 420). Natively FULL changes
nothing measurable (100 writes in 73 ms against 71).

## 2026-11-25: stage 5 spike, a client's sync core in a browser worker

Not a server load test. These are the client numbers that decide stage 5's
store ([docs/stage5-spike.md](../docs/stage5-spike.md), which has the method
and every row). Apple M1 Max, Chrome 158 headless, a fresh profile for each
of 7 runs, medians. The data is 1,000 activities of 1.9 KB each, and an
answer with 1,000 changes (50 of them tombstones) and 100 new home entries
(`node web/spike/fixture.mjs && RUNS=7 node web/spike/measure.mjs`).

| | Rust core, lean SQLite on OPFS (worker) | TanStack DB, sync API, IndexedDB (page) |
|---|---:|---:|
| Download, gzip | 393 KB | 91 KB |
| Boot, cold | 154 ms | 107 ms |
| Apply the answer | 36 ms | 72 ms |
| Reopen to the first page | 24 ms | 59 ms |
| 100 writes through the outbox | 315 ms | 67 ms |
| UI thread in long tasks, cold run | 0 ms | 0 ms |
| Memory | 0.5 MB page + 0.6 MB worker JS + 7.5 MB wasm | 4.4 MB page |

TanStack DB written through its mutation API instead takes 333 ms to apply
the answer and blocks the page for 490 ms. Natively (`examples/bench.rs`, a
SQLite file) the core applies the answer in 31 ms.

## 2026-11-22: pages for guests, a release build, after review round 1

The same method as the entry below (`load/public-pages.mjs`, 200 requests in a
row per path as a guest), against a **release build** (`cargo build --release
-p una`) on 127.0.0.1:8270, `[web] dir` the app's build, the guests' layout
cache at its default 5 seconds, on the M1 Max with Postgres 18 in Docker
Desktop and other slices' builds and tests running (load average near 100
while this ran). The database: `una seed --people 30 --follows 5 --posts 3
--groups 3`, a post with a comment and a discussion. A `304` now renders the
page before comparing (its `ETag` is the HTML's digest), so it saves the bytes,
not the render.

| Path | HTML p50 / p99 | its JSON p50 / p99 | HTML bytes | 304 p50 |
|---|---|---|---|---|
| `/updates` (20 activities) | 3.0 ms / 31.8 ms | 1.1 ms / 21.3 ms | 32,572 | 2.1 ms |
| `/posts/{id}` (and its comment) | 1.8 ms / 5.9 ms | 0.7 ms / 3.5 ms | 4,966 | 0.9 ms |
| `/discussions/{id}` | 1.2 ms / 4.6 ms | 0.3 ms / 0.7 ms | 4,569 | 0.8 ms |
| `/profiles/{id}` (header, info, timeline) | 1.2 ms / 4.3 ms | 0.3 ms / 2.9 ms | 6,500 | 1.2 ms |
| `/` (the splash) | 1.3 ms / 3.4 ms | 0.4 ms / 2.5 ms | 4,783 | 1.8 ms |

What the server logged (`resolve_us`, `render_us`; 401 pages a path, the
`304`s included):

| Path | resolve p50 / p99 | render p50 / p99 |
|---|---|---|
| `/updates` | 1.0 ms / 3.6 ms | 0.4 ms / 1.3 ms |
| `/posts/{id}` | 0.6 ms / 3.1 ms | 0.1 ms / 0.3 ms |
| `/discussions/{id}` | 0.5 ms / 1.3 ms | 0.1 ms / 0.2 ms |
| `/profiles/{id}` | 0.6 ms / 2.0 ms | 0.1 ms / 0.3 ms |
| `/` | 0.7 ms / 2.9 ms | 0.1 ms / 0.4 ms |

Rendering is 0.1 to 0.4 ms at the median in a release build, a tenth to a
third of the page's data; the frame's place and the branding now in the page
add about 250 bytes. A first run while this slice's importer tests ran beside
it gave 5 to 10 ms for the same resolves and 0.2 to 0.7 ms for the renders:
the machine's load, not the server's, moves these most.

## 2026-11-21: pages for guests, rendered by una-rs

Web client stage 3 ([web-public.md](../docs/web-public.md)): each path asked
for 200 times in a row as a guest by `load/public-pages.mjs`, as HTML and as
the JSON it is made from, against `una serve` on 127.0.0.1:8270, a **debug
build** (`cargo build -p una`, no release build was made for this slice),
`[web] dir` the app's build, the layout's guests' cache at its default 5
seconds, on the M1 Max with Postgres 18 in Docker Desktop and four other
slices' builds and tests running. The database: `una seed --people 30
--follows 5 --posts 3 --groups 3`, a post with a comment and a discussion.
The figures are an upper bound on the release build's; they say what
rendering adds, not what a server serves.

What the client sees (HTTP, wall time):

| Path | HTML p50 / p99 | its JSON p50 / p99 | HTML bytes | 304 p50 |
|---|---|---|---|---|
| `/updates` (20 activities) | 12.3 ms / 59.8 ms | 2.7 ms / 11.8 ms | 32,306 | 6.6 ms |
| `/posts/{id}` (and its comment) | 4.8 ms / 20.2 ms | 1.6 ms / 6.7 ms | 4,713 | 4.5 ms |
| `/discussions/{id}` | 7.2 ms / 46.6 ms | 1.6 ms / 7.9 ms | 4,263 | 5.9 ms |
| `/profiles/{id}` (header, info, timeline) | 5.4 ms / 19.5 ms | 1.7 ms / 8.4 ms | 9,457 | 3.6 ms |
| `/` (the splash) | 3.7 ms / 40.5 ms | 1.7 ms / 108.7 ms | 4,417 | 4.0 ms |

What the server logs for the same pages (`resolve_us`: the page's data and the
branding asked for in the process; `render_us`: the decision, the tag, the
templates, the meta and the page put together):

| Path | resolve p50 / p99 | render p50 / p99 |
|---|---|---|
| `/updates` | 6.1 ms / 45.0 ms | 1.4 ms / 6.3 ms |
| `/posts/{id}` | 2.4 ms / 9.0 ms | 0.3 ms / 1.1 ms |
| `/discussions/{id}` | 4.3 ms / 24.7 ms | 0.3 ms / 1.0 ms |
| `/profiles/{id}` | 2.7 ms / 11.9 ms | 0.5 ms / 1.7 ms |
| `/` | 1.9 ms / 17.9 ms | 0.2 ms / 1.2 ms |

Rendering is a small part: a feed page of 20 activities renders in 1.4 ms in a
debug build. The page's data costs more than the JSON route alone because the
branding is asked for beside it, a query each time (`GET /branding` reads
`site_images`); a `304` saves the render and the bytes, not the resolve. What would move these
next: the branding kept in memory (it changes only in Studio), and a release
build measured on Linux.

## 2026-11-22: a message in a talk of a group or an event

What one message in a talk costs by the talk's members, for MS4's bound
on them (`messages.max_talk_members`). A scratch database with the
migrations and 5,000 profiles; four group conversations of 50, 500, 2,000
and 5,000 members, 200 messages each. Same machine as below (M1 Max,
Postgres 18 in Docker Desktop, no tuning), with four other slices' builds
and tests running, so the spread is wide. `EXPLAIN ANALYZE`, three runs
each, ms.

| Members | Each member's row moved to the message (`insert`'s update) | The member count and first members (`view::render`) |
|---|---|---|
| 50 | 2.0-6.7 | 0.15-0.28 |
| 500 | 6.9-11.8 | 0.49-0.68 |
| 2,000 | 25-54 | 1.6-4.8 |
| 5,000 | 49-200 | 3.7-4.3 |

The update runs with the conversation locked, so it is how long the next
message waits. Each message also sends `messages.created` to every member
in `ceil(members / 250)` notifications and puts every recipient's id in
`MessageSent` (about 20 bytes each: 40 KB at 2,000). The default, 500,
keeps a message near what a group conversation of the old limit cost; the
setting goes to 2,000, past which a message would hold the lock for tens
of ms. A larger talk needs a fan-out that doesn't write every member's row
per message (a per-conversation version read by the inbox), which is not
built.

## 2026-11-21: message search, history at a message and saved messages

Slices MS2 and MS3 after review, in a scratch database of 1,000,000
messages: one conversation of 200,000 (`meeting` in each, `xylo` in 4,
words such as `w12` beginning about 4,400) and 20,000 of 40, the
messages' words few and repeated. One profile is in 1,000 conversations
and has 3,833 saved messages. Same machine as below (M1 Max, Postgres 18
in Docker Desktop, no tuning), with three other slices' builds running.
Each figure is the statement the handler sends, prepared, the second of
three runs, with custom plans and with `force_generic_plan`. Times in ms.

`searchMessages` in the large conversation, 21 rows fetched. Before, the
words as they are with one GIN index over all of them, the tsquery built
in the statement (an InitPlan, which the planner can't see into): a rare
word read the whole conversation, every word of a query was a prefix
over the whole site's index (`a` alone matches every word beginning
`a`, everywhere), and a generic plan walked the conversation for a
common word one row at a time until it had read most of it.

| `q` | Before, custom | Before, generic | After, custom | After, generic |
|---|---|---|---|---|
| `xylo` (4 hits) | 108 | 4.5 | 0.9 | 0.5 |
| `nothinghere` (none) | 144 | 13 | 1.1 | 0.4 |
| `meeting` (every message) | 0.6 | 262 | 10.2 | 9.9 |
| `w12` (about 4,400) | 1.2 | 25.7 | 3.5 | 1.9 |
| `a b c d e f 1 2 3 4` | 845 | 298 | 0.8 | 0.5 |
| same, in a conversation of 40 | 289 | | 0.9 | |
| `a.`, in a conversation of 40 | 67 | | 1.2 | |

After: each word in the document is its conversation's
(`<conversation id>:<word>`, `message_search_document`), so the GIN
index keeps a conversation's entries apart and a search, a prefix too,
reads only its own conversation's (`message_search_query`); a
one-character word matches only itself and at most the ten longest words
are looked for. The statement reads the hits through that index in a
materialized CTE, planned for all of its rows so it always takes the
index, and counts at most 2,001 of them: up to 2,000, it orders those;
past that, it walks the conversation newest first testing each with
`ts_match_vq` (the function `@@` stands for, which no index serves, so
the planner can't trade the walk for the index there either). Each hit's
message is read by a lateral lookup kept apart with `OFFSET 0`, since a
join was planned as a merge walking all messages backward from the
newest. A cursor bounds the hits after the index, not in it, where a
generic plan ANDed it with the whole primary key. What a common word
costs is the index's entries for it in that conversation (`meeting`:
200,000 of them, 10 ms); a word just past 2,000 hits in a very long
conversation walks about conversation/2,000 rows a hit. The words' index
is larger: 194 MB for these million messages, against 19 MB for the
global one, whose few distinct words compressed well.

After the second review, the walk past 2,000 hits in a large
conversation that is not the newest: a scratch database of the
migration's functions, trigger and indexes, the conversation's 200,000
messages the oldest (`oldword` in its oldest 2,001, `meeting` in every
one), then 800,000 in 20,000 conversations whose ids are in no order of
their messages. The statistics count the large conversation as common,
and a custom plan took `s.conversation_id = $1` as the order: it walked
`message_search_pkey` backward from the site's newest message. Written
as `= (SELECT $1::bigint)` (as the review proposed), the conversation was
guessed an average one (55 rows), and a custom plan read all of it
through a bitmap to sort it. Written as a range of one value from a
subquery and ordered by it, the conversation's index is the only order
and the range is guessed at a fixed share of the table, so every plan
walks it. Warm runs, ms (the first cold run in brackets):

| `q` | `= $1`, custom | `= (SELECT $1)`, custom | Range, custom | Range, generic |
|---|---|---|---|---|
| `oldword` (2,001 hits) | 97-155 (364) | 26-48 (221) | 21 (25) | 20.5 |
| `meeting` (every message) | 88 | 285-288 (330) | 9.3 | 8.9 |

The plans: `= $1`, `Index Scan Backward using message_search_pkey`;
`= (SELECT $1)`, `Bitmap Index Scan on message_search_conversation`
(200,000 rows) and a sort after each row's lateral lookup; the range,
`Index Scan using message_search_conversation`, 21 rows out. On the same
data with the large conversation's messages every third of the oldest
600,000, `= (SELECT $1)` for `meeting` was 278-309 ms and the range
10 ms; with the heap shuffled, 804-929 ms and 15-17 ms. A word whose
2,001 hits are the conversation's oldest still walks the conversation:
with a shuffled heap that is 200 ms, every row a page read.

`listMessages`'s page of ids, and `listSavedMessages`:

| Statement | Before, custom | Before, generic | After, custom | After, generic |
|---|---|---|---|---|
| `from` an old message, `older` | 0.8 | 14.5 | 0.4 | 0.3 |
| `from` the middle, `newer` | 0.8 | 7.7 | 0.8 | 0.5 |
| saved, first page | 1.2 | 7.6 | 0.9 | 0.5 |
| saved, one conversation's | 0.8 | 1.2 | 0.7 | 0.4 |

`$2 IS NULL OR x.id < $2` isn't an index condition in a generic plan;
`x.id < COALESCE($2, 9223372036854775807)` (and `> COALESCE($2, 0)` the
other way) is. The saved list was one statement with `$2 IS NULL OR` for
the conversation, which a generic plan started from the viewer's
memberships, joining and sorting all 3,833 saves; it is now two, each
walking the viewer's saves in their index's order with the cursor as
`(saved_at, message_id) < (COALESCE($2, 'infinity'), $3)` and each save's
message, conversation and membership checked by a lateral lookup.

## 2026-11-17: people found by their fields, a million people

`GET /people?where=...` (slice F6) on `una seed --people 1000000
--follows 2 --posts 0 --groups 10` (3.5 minutes with `--jobs 6`):
1,000,000 people and 2,600,031 field values (`profile_field_values`
514 MB with its indexes). Gender for 80% (half each), a birthday for 60%
(aged 18 to 79), `seed_country` for 70% (`seed_rand^4` over 249
countries: `AF` 175,650 people, the rarest about 700) and `seed_height`
for 50% (150 to 200, about 9,800 people a centimetre).

Same machine and Postgres as below (M1 Max, Postgres 18 in Docker
Desktop, no tuning), but busy: other work kept the load average near 9
during the final runs, so these figures are on the high side. Each is
`EXPLAIN (ANALYZE, BUFFERS)` of the statement the handler sends, for a
guest's first page of 20 (21 rows fetched), prepared and run twice, the
second run reported, with `plan_cache_mode` as it comes (custom plans) and
again with `force_generic_plan`, which a server's prepared statement may
settle on after five runs. Times in ms.

The first shapes tried, for the record: walking people newest first and
testing each until a page is full is fine for common conditions and as
slow as a condition is rare, and with no bound at all a filter no one
meets reads everyone.

| Filter | Walk everyone, unbounded | Walk the value's index, unbounded |
|---|---|---|
| none (`/people` as before, unchanged) | 0.06 | |
| `gender:eq:2` (400k) | 0.27 | 0.63 |
| `seed_country:eq:VI` (693) | 43.7 | 0.87 |
| `birthday:age:95..99` (none) | 2,012.9 | |

An unbounded walk of a common value's index was also tried and dropped:
a review found guests could make it read every entry (`gender:eq:1` with
`gender:eq:2` took 2,140 ms, seven `gender:eq:2` and a `gender:eq:1`
7,423 ms, two disjoint birthday ranges 2,223 ms walking everyone).

What is shipped bounds every page:

- Conditions on one single-valued field are combined into one (sets
  intersected, ranges narrowed); when nothing is left, as in each of the
  three cases just named, the answer is an empty page without a query.
- Each condition's values the viewer may find (by audience: the indexes
  include it) are read first, at most 2,001 each (`FEW_CANDIDATES`); when
  some condition has no more than 2,000, only the profiles of the one
  with the fewest are tested.
- Otherwise people are walked newest first, each tested, 3,000 at most
  (`SCAN_LIMIT`), shared out over the conditions (1,500 a page with two,
  375 with eight). A page that reaches the limit first holds the matches
  it found, maybe none, and a `next_cursor` from which the next page walks
  on: it may be shorter than `limit`.
- A profile is tested with one lookup of its values per condition,
  matched against that condition's values alone.

One statement, two branches gated on what was read, a lateral join
keeping the first driven by the candidates:

| Filter | Custom plan | Generic plan |
|---|---|---|
| `gender:eq:2` (400k: walks, page full at once) | 2.70 | 3.37 |
| `seed_country:eq:VI` (693: read) | 1.72 | 1.74 |
| `seed_country:eq:AF` (176k) | 4.16 | 4.30 |
| `seed_country:any:US,VE,VI` (2,088: walks, page of about 10) | 30.9 | 24.7 |
| `birthday:age:25..35` (about 100k) | 4.30 | 5.08 |
| `birthday:age:95..99` (none: read) | 0.47 | 0.46 |
| `birthday:eq:1990-06-01` (27) | 1.39 | 0.92 |
| `birthday:age:79..79` (about 10k) | 21.2 | 29.3 |
| `seed_height:eq:175` (about 10k) | 13.7 | 27.5 |
| `gender:eq:2` and `birthday:age:25..35` | 10.5 | 13.1 |
| `gender:eq:2` and `seed_height:eq:200.5` (none) | 1.75 | 2.09 |
| `gender`, `seed_country:eq:VI` and an age | 24.9 | 12.5 |
| `gender`, `birthday:age:18..79`, `seed_height:range:150..200` | 8.63 | 11.7 |
| `birthday:age:18..79` and `seed_height:range:150..200` | 4.79 | 5.12 |
| `birthday:age:79..79` and `seed_height:eq:175` (103 meet both: page empty, cursor set) | 15.6 | 26.0 |
| `birthday:age:18..19` and `seed_height:eq:150` (rare together) | 16.6 | 25.9 |
| 8 conditions of 20 common list values each | 25.0 | 23.8 |
| 7 of them and `seed_height:eq:150` (the heaviest page) | 45.1 | 61.9 |
| a boolean no one has (nothing to read: walks 3,000) | 32.8 | 23.8 |
| `gender:eq:1` and `gender:eq:2`, and the reviewer's other two | no query | |

The cost of a page is now bounded by what it may read: at most 2,001
values a condition, and then 2,000 candidates or 3,000 profiles walked,
each tested once per condition. What it trades is completeness of a page:
conditions that are each common but rarely met together, or a rare
boolean, give short or empty pages with a cursor, and the client pages on
(about 330 pages to walk a million people with one condition).
The caps are a trade too: reading candidates costs about 0.7 µs a value
(at a cap of 20,000 a common condition cost 10 ms more), and each profile
walked about 5 to 10 µs a condition here. A page costs one query whatever
it holds (`a_filtered_page_costs_the_same_whatever_it_holds` in
`crates/una-fields/tests/search.rs`, and the `listPeople` budgets in
`bin/una/tests/guardrails.rs`); `a_walk_reads_a_bounded_number_of_profiles`
pages through a walk that finds nothing on its first page.

The plan for `seed_country:eq:VI`, abridged (the same with a generic
plan): the candidates are index-only scans, and the walk is never
executed.

```
Merge Append (Sort Key: id DESC)
  CTE cand -> Limit -> Append (per condition, at most 2,001)
                -> Index Only Scan using profile_field_values_field_text_profile (rows=693)
                -> Index Only Scan using profile_field_values_field_n / _d / _ts (rows=0)
  CTE pick -> Limit -> Sort (by the count of each condition's candidates)
  -> Limit (rows=21) -> Result (One-Time Filter: few enough)
       -> Nested Loop: Unique <- Sort (cand.profile_id DESC)
                       -> Index Scan using profiles_pkey (loops=21), then for each
                          condition one Index Scan using profile_field_values_field
  -> Limit -> Result (One-Time Filter: false)
       -> WindowAgg <- Index Scan Backward using profiles_pkey, Limit 3,000 (never executed)
```

## 2026-11-16: k6 against a streaming replica, 20k people

The first k6 results, and the first with a replica: the compose
`replica` profile's standby, two release servers reading from it and one
worker, run with `load/run.sh` (method in `load/README.md`, "Reading from
a replica"), then the same scenarios with no replica.

Machine: M1 Max (10 cores, 64 GB). Postgres 18 primary and its streaming
standby in Docker Desktop's VM (10 CPUs, 8 GB), configured as
`docker-compose.yml` has them (no tuning); the two servers on the host
(`target/release/una`, ports 8181 with the worker and 8182, 40
connections a pool); k6 1.3.0 in the compose `k6` service. Everything
shares the one machine, and every query crosses Docker Desktop's port
forwarding.

Dataset from `una seed --people 20000 --follows 30 --posts 5 --groups 50`
(72 s with `--jobs 4`): 20,000 people, 587,934 follows (median 16
followers; the most followed has 13,548, the one account above the
fan-out limit), 100,000 feed posts and activities, 1,491,157 inbox rows
(the 30-day horizon), 50 groups. Tables: `feed_inbox` 217 MB, `follows`
105 MB, `content` 33 MB, `activities` 25 MB. Earlier passes had built
the documents of what they read, but a feeds run still built about 800
more. Seeded accounts all count as active.

What the scenarios offer is fixed by their think time (`feeds.js`: 50
members and 20 guests, about 245 requests a second; `writes.js`: 20
users; `posting.js`: 10 posts a second by 50 authors), so the figures
are latency at that load, not capacity.

`feeds.js`, p50 / p99 in ms (target: pages under 50, a post under 15):

| Page | Replica, first run | Replica, second run | Primary only |
|---|---|---|---|
| home | 7.6 / 49.7 | 7.7 / 31.3 | 7.7 / 53.9 |
| for-you | 9.5 / 34.9 | 10.1 / 36.6 | 9.5 / 40.9 |
| public | 8.9 / 26.8 | 8.3 / 28.3 | 6.0 / 30.0 |
| hot | 8.1 / 27.6 | 8.4 / 31.4 | 6.3 / 22.6 |
| timeline | 6.0 / 28.1 | 5.4 / 23.1 | 5.3 / 23.8 |
| post (`/feed-posts/{id}`) | 8.4 / 26.5 | 8.0 / 24.5 | 7.2 / 34.9 |
| requests, failed | 29,999, 0 | 30,260, 0 | 30,435, 1 |

`writes.js` (20 users, each iteration the next of 100 people), p50 / p99
in ms:

| Request | Replica | Primary only |
|---|---|---|
| post | 21.8 / 65.7 | 24.2 / 81.5 (one at 12.4 s) |
| react | 7.3 / 18.4 | 8.5 / 24.5 |
| comment | 15.1 / 32.4 | 17.2 / 43.3 |
| iterations, requests | 2,202, 13,284 | 2,022, 12,188 |
| fan-out lag p50 / p99 (`una_timeline_fan_out_lag_seconds`) | <= 0.1 s / <= 0.1 s | <= 0.1 s / <= 0.25 s |
| fan-out job's wait in the queue, p99 | <= 0.1 s | <= 0.1 s |

`posting.js` (1,201 posts in 2 minutes; authors' median 15 to 19
followers, at most 176):

| | Replica | Primary only |
|---|---|---|
| own post on own home, after the post's answer, p50 / p95 / max | 31 / 37 / 50 ms | 31 / 38 / 56 ms |
| posts not on home within 10 s | 0 | 0 |
| post p99, home p99 | 29.3 ms, 10.2 ms | 29.6 ms, 12.5 ms |
| fan-out lag p50 / p99 | <= 0.025 s / <= 0.1 s | <= 0.025 s / <= 0.1 s |

The histograms' buckets are 5, 25, 100 and 250 ms around these values, so
the lag figures are bounds.

The replica: `replay_lag` in `pg_stat_replication`, sampled every second,
averaged 0.4 to 1.0 ms in every scenario and peaked at 8.6 ms (feeds) and
3.2 ms (writes); at most 8.7 kB of WAL was unreplayed at a sample. Reads
went there: during a feeds run the replica's 15 busiest statements ran
81,635 times (the home inbox streams, feed pages, viewers' marks) against
11,241 for the primary's (a post's activity, documents being built and
stored, profiles, sessions, jobs). At that
lag no scenario saw a write missing from a read after it: the time from
posting to seeing the post on one's own home is the fan-out job's (it
waits for the worker, then writes the author's row first), and is the
same with and without the replica. What a reader sees when the replica
is further behind is tested with a held snapshot
(`modules/timeline/tests/replica.rs`) and was checked on this standby with
replay paused (`docs/operations.md`, "A read replica").

What the runs found:

- **Concurrent document builds deadlock.** Two requests that build
  documents for overlapping items insert into `content_docs` in different
  orders (`modules/timeline/src/docs.rs`, `store`), and Postgres cancels
  one after `deadlock_timeout` (1 s): 19 answers of `500` (a page that
  had waited a second first) over the runs above, with and without the
  replica, most of them in `writes.js`, whose public pages show new posts
  that many readers build at once. Storing the rows in id order would give every builder the
  same lock order. Not changed here.
- Home's p99 swings between 31 and 54 ms from run to run, with one-off
  requests of 0.4 to 1.3 s in each; the p50 doesn't move. `GET
  /feed-posts/{id}` misses its 15 ms target at p99 in every run (24 to
  35 ms), with a p50 of 7 to 8 ms. On one machine with Docker's forwarding
  in every query this is not yet a measure of either; the Linux run is.
- A load tool is one address: sign-ins stopped at 30 in ten minutes
  (`login:ip`), so the first runs measured the limit. The scenarios now
  sign each person in from an address of their own in
  `X-Forwarded-For`, which `run.sh` has the servers trust.
- Members may write 60 feed posts and 120 comments an hour. The first
  `writes.js` posted as 20 people, and half its posts were refused
  (`429`); it now takes each iteration's writer from 100 people. In the
  run above with the replica, 44 posts and 24 comments were still refused:
  two of the 100 drawn had used their hour in those first runs.

## 2026-11-10: guests' pages kept as HTML

SpeedVitals (South Carolina, desktop) measured NEO's home on Railway at
207 ms TTFB. Most of it is distance (every service runs in us-west2); from
Australia, a static file and the page differed by 40-70 ms, the page's
render, while una-rs answered its requests in 0-17 ms.

NEO's proxy now keeps a guest's page as HTML and serves it again once
una-rs confirms, with `If-None-Match`, that the resolved page, the menus
and the sign-in form haven't changed (`neo/apps/next/lib/guest-page-cache.ts`).
Local production build (`neo-una-rs-prod`, M-series Mac), guest home:

| | Before | After |
|---|---|---|
| Server time, rendered | 28 ms | 28 ms (a miss, then kept) |
| Server time, kept | | 2-4 ms; 10 ms when it asks una-rs (once a second) |

An edit to a public post showed on the kept `/updates` as soon as
una-rs's own answer changed (5 s after the SQL update, una-rs's own lag).

Lighthouse (mobile, simulated 4x CPU) gave TBT 190-256 ms and LCP
4.8-6.2 s, before and after loading the interface sounds on demand (no
measurable change, so not kept). Script time is React hydrating the page
(Next's runtime chunk, ~460 ms) more than NEO's own chunks, and LCP is the
splash text waiting in a streamed Suspense boundary for the first free frame.

## 2026-11-09: NEO web asks less after a page arrives

UNA Bench's wave 0 audit (una-rs `5825f4b2e`, NEO web, a fresh browser)
counted the API calls each page made after the server had rendered it.
Counted again with a fresh headless Chromium on the local stack
(`neo-una-rs`, guest and member):

| Page, viewer | Before | After |
|---|---|---|
| `/posts`, guest | menus `main` and `footer`, `i18n/en`, three more `posts?cursor=` pages without scrolling | none |
| `/`, guest (splash) | menus `main` and `footer`, `i18n/en`, `forms/identity.login` | none |
| a post opened from the list, guest | `/me` and `/notifications/unread-count`, both 401 | none |
| `/posts`, member | menus `main`, `footer`, `account`, `add`, `i18n/en` | `/me`, the two unread counts |

The server render now carries the catalog, the menus the header and footer
draw and the splash's sign-in form, and the browser starts its caches from
them; guests (no `una_csrf` cookie, or no stored token on native) skip `/me`
and the unread count; and the web list loads its next page only when the
page's end is within one and a half screens, where Virtuoso's 3,000 px
pre-render had reported it reached on a short first page. The local stack
has no public posts, so that last change waits for the bench's recheck with
its 600.

## 2026-11-06: one batch per change

The same Linux run as below (`load/linux`, Valkey, two servers, 20
activities held by every socket, 200 reactions at 20 a second), after
item rounds were batched: each server answers the sockets due at once
together, in three queries a batch (`docs/sync-design.md`, section 4).

| Sockets | Reactions | Write p50 | Delivery p50 / p90 / p99 | Changes delivered | Memory per server |
|---|---|---|---|---|---|
| 1,000 | 19.9/s | 5 ms | 202 / 313 / 365 ms | 200,000 (all) | 129 MiB |
| 5,000 | 15.3/s | 51 ms | 277 / 425 / 546 ms | 1,000,000 (all), 77,000/s | 220 MiB |
| 10,000 | 9.3/s | 88 ms | 1,435 / 2,082 / 2,371 ms | 1,878,000, 87,000/s | 470 MiB |

Before (per-socket rounds): p99 383 ms, 1.8 s and 3.6 s, and at 5,000 and
10,000 sockets rounds coalesced most changes (571,000 and 613,000
delivered) because they couldn't keep up. Every socket ended with every
final count in every run, before and after.

The first try joined the viewers' rows straight to `activities` and
`content`; the planner hashed all 200,000 `content` rows for every batch
(296 ms a batch), and delivery got slower than per-socket rounds. Reading
the batch's few activities into a materialized CTE first takes a batch of
250 viewers holding 20 items to 19 ms. Batches of 256 sockets held more
memory in flight than batches of 64 (252 against 129 MiB at 1,000 sockets)
and delivered no faster, so batches are 64.

At 10,000 sockets the VM's 10 CPUs are the limit: the two servers use about
two cores each, beside Postgres, Valkey and the load tool, and the writer's
reactions slow (p50 88 ms) as they share Postgres with the rounds.

## 2026-11-06: the change stream, fan-out and Valkey

`load/fanout` (`load/README.md`) against the 50k-person dataset
(`una_seed`), two una servers (the first with the worker), 40 database
connections each. Every socket holds the same 20 public activities; one
writer reacts to them at 20 a second, 200 reactions in all, so every
reaction changes an item every socket holds. Latency is from the
reaction's answer to the frame carrying the new count, for the newest
count each frame carries; rounds coalesce changes over 250 ms, which is
the floor. "Complete" is the share of sockets that ended with every
item's final count.

**macOS**: M1 Max, servers on the host, Postgres and Valkey in Docker
Desktop (every query crosses its port forwarding).

Before the round changes, 1,000 sockets on one server: reactions ran at
8.8 a second (the writer asks for 20) at 101 ms each; delivery p50 366 ms,
p99 851 ms. Each change started a round on every socket, three queries
each (57,000 rounds for 200 reactions), and rounds took the pool from the
writes. Item changes reached a socket through a bounded queue, so a socket
whose rounds fell behind could miss one. Now changes are gathered into a
set per socket until its next round, and a server runs at most half its
pool's worth of rounds at once; the others wait and cover more when they
run.

| Sockets, servers | Reactions | Write p50 | Delivery p50 / p90 / p99 | Complete | Memory per server |
|---|---|---|---|---|---|
| 1,000, one | 20.0/s | 19 ms | 254 / 442 / 548 ms | 100% | 255 MiB |
| 1,000, two | 19.5/s | 33 ms | 238 / 409 / 525 ms | 100% | 238 and 163 MiB |
| 5,000, two | 19.1/s | 42 ms | 611 / 1,356 / 2,352 ms | 100% | 590 MiB each |
| 10,000, two | 17.6/s | 50 ms | 729 / 2,414 / 3,629 ms | 47% after 3 s | 981 and 957 MiB |
| 5,000, two (8 KiB) | 17.5/s | 49 ms | 674 / 1,760 / 2,898 ms | 100%, 3.0 s after | 240 MiB each |
| 10,000, two (8 KiB) | 16.0/s | 57 ms | 995 / 5,311 / 6,648 ms | 100%, 6.8 s after | 369 and 362 MiB |

The first four rows ran with the socket library's default 128 KiB
buffers, the last two with 8 KiB reads and eager writes. Those buffers cost each
connection about 190 KB; now it's about 30 KB. The 47% at 10,000 was the
tool stopping 3 seconds after the last write; it now waits for two quiet
seconds.
At 5,000 sockets and more the servers deliver 36,000 to 43,000 item
changes a second between them, using about one core each; the rest is
waiting on Postgres through the port forwarding.

**Linux**: the same Mac, una and the load tool in one container on the
compose network (`load/linux`), so database traffic stays on Docker's
network. The VM has 10 CPUs and 8 GB, shared with Postgres and Valkey.

| Sockets | Reactions | Write p50 | Delivery p50 / p90 / p99 | Complete | Memory per server |
|---|---|---|---|---|---|
| 1,000 | 19.8/s | 15 ms | 183 / 307 / 383 ms | 100%, 0.3 s after | 92 MiB |
| 5,000 | 17.4/s | 34 ms | 626 / 1,166 / 1,823 ms | 100%, 1.8 s after | 210 MiB |
| 10,000 | 17.0/s | 41 ms | 768 / 2,601 / 3,629 ms | 100%, 3.6 s after | 344 MiB |

At 10,000 sockets the servers deliver 52,000 item changes a second (on
macOS 36,000). What limits fan-out now is that each socket's round
renders its items on its own: three queries (visibility, the rows, the
viewer's own reactions and saves) for every socket that holds a changed
item. Rendering a changed item once per server and only the viewer's part
per socket is the next step.

**Writes, `NOTIFY` against Valkey.** 32 people toggling reactions on items
of their own, 15 seconds, no sockets, one server, alternating runs. Every
reaction sends one realtime message from a trigger.

| | `NOTIFY` | Valkey |
|---|---|---|
| macOS, one run each | 711/s, p50 40 ms, p99 165 ms | 984/s, p50 32 ms, p99 97 ms |
| Linux, three runs each | 1,700, 1,658 and 1,366/s; p50 17 to 20 ms | 2,082, 2,202 and 2,388/s; p50 12 to 13 ms |

With Valkey, commits no longer queue on `NOTIFY`'s lock: 41% more
reactions a second on Linux. An idle server polls the outbox 20 times a
second and uses 0.4% of a core doing it.

## 2026-11-05: prebuilt item documents

M1 Max on mains power, release builds on the host against the compose
Postgres and the 50k-person dataset (`una_seed`), Apache Bench with 3,000
requests at concurrency 20 after a 1,000-request warm-up, signed in as one
seeded person with one session for every run. The item-cache build
(`38cff362b`) and the documents build (`7be195359`), both with
`[cache] items_seconds = 60`, alternated, three runs each. An earlier
run on battery was discarded: both builds slowed together as it drained.

Queries a page makes, from `pg_stat_statements` over 50 requests:

| Feed | Item cache | Documents |
|---|---|---|
| home | 11 | 3 |
| for-you | 17 | 4 |
| public | 10 | 2 |
| hot | 9 | 2 |

| Feed | Item cache | Documents |
|---|---|---|
| home | 734, 728 and 697 req/s, p99 36, 36 and 90 ms | 1,877, 1,871 and 1,957 req/s, p99 19, 21 and 18 ms |
| for-you | 476, 462 and 467 req/s, p99 57, 68 and 55 ms | 1,065, 990 and 1,083 req/s, p99 33, 35 and 34 ms |
| public | 797, 775 and 750 req/s, p99 34, 35 and 78 ms | 1,340, 1,285 and 1,400 req/s, p99 37, 68 and 42 ms |
| hot | 873, 843 and 829 req/s, p99 33, 38 and 40 ms | 1,739, 1,538 and 1,598 req/s, p99 24, 36 and 30 ms |

Home is 2.6 times faster, For You 2.2, hot 1.9 and public 1.7. Every
feed's p99 is under the plan's 50 ms target in all but one public run.
Every feed's response, signed in and as a guest, was identical between
the two builds apart from URL signatures. This dataset has no albums;
their documents aren't kept yet, and a page with albums makes about five
queries more (`bin/una/tests/guardrails.rs` budgets).

## 2026-11-05: the item cache

Same machine, data and method as the session cache below (3,000 requests
at concurrency 20 after a warm-up), `UNA_CACHE__ITEMS_SECONDS=0` against
`60`, alternated, two runs each. Cards, items' media and link previews and
profiles come from memory: a page makes 12 queries instead of 16.

| Feed | Cache off | Cache on |
|---|---|---|
| home | 519 and 557 req/s, p99 74 and 55 ms | 798 and 766 req/s, p99 35 and 40 ms |
| for-you | 287 and 339 req/s, p99 270 and 89 ms | 500 and 495 req/s, p99 57 and 58 ms |
| public | 541 and 595 req/s, p99 71 and 49 ms | 822 and 872 req/s, p99 35 and 34 ms |
| hot | 564 and 643 req/s, p99 214 and 45 ms | 803 and 914 req/s, p99 40 and 33 ms |

Every feed but For You is now under the plan's 50 ms p99 target with the
queries still crossing Docker Desktop's port forwarding.

## 2026-11-05: the session cache

M1 Max, release build on the host against the compose Postgres, the
50k-person dataset (`una_seed`), Apache Bench with 5,000 requests at
concurrency 20 after a 1,000-request warm-up, signed in as one seeded
person. The same binary with `UNA_SESSIONS__CACHE_SECONDS=0` and `30`,
alternated, two runs each:

| Request | Cache off | Cache on |
|---|---|---|
| `GET /me/permissions/posts.create` | 3,909 and 5,157 req/s, p99 10 and 6 ms | 8,277 and 9,077 req/s, p99 4 ms |
| `GET /me` | 2,547 and 3,513 req/s, p99 16 and 10 ms | 4,819 and 4,628 req/s, p99 7 ms |
| `GET /feeds/home` | 577 and 663 req/s, p99 73 and 46 ms | 635 and 669 req/s, p99 63 and 48 ms |
| `GET /feeds/hot` | 730 and 657 req/s, p99 41 and 50 ms | 583 and 643 req/s, p99 160 and 47 ms |

Light requests, where the session query was much of the work, roughly
double. Feed pages make about ten queries of their own, so one fewer is
within the noise; the hydrated-card cache is what would move them.

## 2026-11-04: una-rs and UNA PHP on the same request

M1 Max, both from Docker on one Mac. The same content: una-rs's database
is an import of the local UNA site. The request is the one NEO makes for a
guest opening the home page: UNA's `system/get_page_by_request` page
service, una-rs's `/layout/resolve?path=/`, each returning the page with
its blocks' data (una-rs's answer is larger: it carries every block's first
page). Apache Bench, release build of una-rs on the host, UNA's PHP-FPM
and MariaDB in UNA's own compose stack, measured with `compare.sh`:

| | Requests | Concurrency | req/s | p50 | p99 |
|---|---|---|---|---|---|
| UNA PHP | 2,000 | 20 | 114 | 165 ms | 292 ms |
| una-rs, before (pages read per request) | 2,000 | 20 | 188 | 96 ms | 421 ms |
| una-rs, pages in memory, no guest cache | 2,000 | 20 | 211 | 89 ms | 213 ms |
| UNA PHP | 5,000 | 50 | 108 | 450 ms | 710 ms |
| una-rs, guest pages kept 5 s (the default) | 5,000 | 50 | 18,790 | 2 ms | 5 ms |

Without the guest cache una-rs is held back the same way as below: every
query crosses Docker Desktop's port forwarding (35 queries for this page,
about half a millisecond each), while UNA's PHP sits in the same network as
its database. Keeping pages and blocks in memory (reloaded when they change,
through a trigger that notifies every node) took two queries off every page
and halved the tail. Guests all get the same page, so una-rs answers them
from memory for `layout.guest_cache_seconds` (5 by default; 0 turns it off),
which is where the 10,000 req/s target for cached reads is met with room to
spare.

Signed-in feeds on the 50k-person dataset, same machine, server on the
host (the Mac was also running NEO, Studio and two more servers):

| Feed | req/s | p50 | p99 |
|---|---|---|---|
| home | 487 | 34 ms | 118 ms |
| for-you | 334 | 56 ms | 111 ms |
| public | 546 | 33 ms | 119 ms |
| hot | 593 | 31 ms | 73 ms |

The same feeds with the server in the compose network next to Postgres
(`docker build -t una-rs:bench .`, only HTTP crosses the forwarding):

| Feed | req/s | p50 | p99 |
|---|---|---|---|
| home | 1,051 | 15 ms | 74 ms |
| for-you | 821 | 23 ms | 51 ms |
| public | 1,077 | 17 ms | 49 ms |
| hot | 1,295 | 14 ms | 32 ms |

For You gained a fifth on the last run here (672 req/s). Two una-rs nodes
on the same database, loaded at once, served 1,316 req/s together against
1,242 for one: on one Mac the nodes, Postgres, Apache Bench and Docker's
forwarding share the same cores, so this can't show horizontal scaling.
That needs the nodes on their own machines (a Linux staging run).

## 2026-11-03: M1 Max, Docker Desktop, 50k people

Dataset from `una seed --people 50000 --follows 40 --posts 4 --groups 200`:
50,000 people, 1.97 million follows (median person: 22 followers, 40
followed; the two most followed have 33,000 and 12,000, above the fan-out
limit, so their posts are read on demand), 200,000 feed posts and
activities, 3.9 million inbox rows, 4,936 hot posts.

Apache Bench, 2,000 requests at concurrency 20, one signed-in member, 20
items per page, release build:

| Feed | Server on the host, Postgres in Docker |
|---|---|
| home | 603 req/s, p50 31 ms, p99 56 ms |
| for-you | 420 req/s, p50 46 ms, p99 68 ms |
| public | 663 req/s, p50 29 ms, p99 42 ms |
| hot | 668 req/s, p50 28 ms, p99 59 ms |

With the server on the host, the limit is Docker Desktop, not una-rs: during
the run its VM and port-forwarding process used about 560% CPU against
85% for the server, and the same server answers `/healthz` (no database) at
29,000 req/s. Every query crosses the forwarding layer, so throughput
follows queries per request (about ten for a home page) and not their cost:
in Postgres, a home page takes about 1 ms in total
(`pg_stat_statements`), and every query plan uses indexes. EXPLAIN of the
home feed's visibility filter over 60 candidates: 1.2 ms, primary-key and
index lookups only.

The latency targets in the plan (feed pages under 50 ms at p99) assume
Postgres on the same network as the API, which a Mac with Docker Desktop
doesn't give. Measure on Linux, or with the server inside the compose
network (below).

### Server inside the compose network

`docker build -t una-rs:load .`, run on the `una-rs_default` network with
`UNA_DATABASE__URL=postgres://una:una@postgres:5432/una_seed`, published on
port 8094. Only HTTP crosses Docker's forwarding now.

| Feed | Server next to Postgres |
|---|---|
| home | 1,025 req/s, p50 16 ms, p99 97 ms |
| home, following popular accounts | 1,099 req/s, p50 17 ms, p99 36 ms |
| for-you | 672 req/s, p50 25 ms, p99 79 ms |
| public | 1,127 req/s, p50 16 ms, p99 46 ms |
| hot | 1,016 req/s, p50 16 ms, p99 66 ms |

`/healthz` through the same published port: 7,354 req/s, p99 11 ms, so the
forwarding still caps these figures. During a home run the server used
1.8 cores and Postgres 3.0, for about 10,000 small queries a second.

What would move these numbers next, in order:

1. Fewer queries per request. A home page makes about ten: the session,
   the viewer's profiles and groups, the feed, then authors, cards, media,
   reactions and reposts. The session is now cached (2026-11-05, above);
   the hydrated-card cache the plan puts in Redis would remove most of the
   rest.
2. For You runs the home and hot pipelines both; caching the hot page for a
   few seconds, as it's the same for everyone with the same filters, halves
   its work.
3. A Linux run with Postgres on the host network, to measure without
   Docker Desktop at all.

Changes made from this run: the home feed's three sources became one query,
and a page's author, card, media and viewer lookups run concurrently.

## 2026-12-27: friends in order, hot scores a batch at a time

M1 Max, Postgres 18 in a container, no tuning, other work running.

**Friends.** 100,001 people, one of them with 100,000 friends, half of whom
signed up before them, and 900,000 friendships in all. The handler's statement
for a page of 20, prepared, the second of two runs; the deep page starts nine
tenths of the way down.

| Plan | Page | Blocks, before → after | Time, before → after |
|---|---|---:|---:|
| Generic | First | 301,028 → 74 | 138 → 0.1 ms |
| Generic | Deep | 31,028 → 74 | 22 → 0.2 ms |
| Custom | First | 1,164 → 74 | 15 → 0.6 ms |
| Custom | Deep | 1,164 → 74 | 7.6 → 0.1 ms |

- A pair of friends is one row, so a person's friends are two lists. Each has
  an index in the order the page is in now, and each stops at a page; the two
  indexes alone changed nothing, since the lists were joined and then sorted.
  Both forms gave the same rows. One of the indexes takes the place of
  `friendships_b`, so a friendship costs one more index, not two.
- For a viewer who blocks 90,000 of the 100,000, with 33,000 other blocks on
  the site, the old statement had not finished under a generic plan after
  6 minutes 42 seconds. It takes 53 ms now. Under a custom plan that viewer
  waits longer than before: 14 → 36 ms, and 13 → 152 ms when nobody else on
  the site blocks anyone.
- "Neither blocks the other" as two `NOT EXISTS` in place of one with an `OR`
  was tried and left: for that viewer a page of followers went from 0.26 s to
  over 15 s under a generic plan.

**Hot scores.** `RankHot` scores 5,000 posts a statement, not the whole window
in one, which gave up at the statement's 15 seconds with about 850,000 posts
to score. The statements run from a function in the database, on rows scored
before; two runs each.

| Posts in the window, of 858,572 | A statement | Statements | In all | Longest statement |
|---:|---:|---:|---:|---:|
| 28,572 | all | 1 | 0.6, 0.6 s | 0.6 s |
| 28,572 | **5,000** | 6 | 0.7, 0.6 s | 0.2 s |
| 28,572 | 50,000 | 1 | 0.6, 0.6 s | 0.6 s |
| 858,572 | all | 1 | 16, 17 s | 17 s |
| 858,572 | **5,000** | 172 | 17, 18 s | 0.2 s |
| 858,572 | 50,000 | 18 | 17, 20 s | 1.3 s |

- A batch is found first and scored by its range of ids. Joining the found rows
  themselves was tried: Postgres read all of `content_stats` for each batch (44
  s in all at 5,000), and on tables it had no statistics of, as after an
  import, it compared each post with every other: 25 to 80 s for 50,000.
