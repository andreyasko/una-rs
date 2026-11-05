# Load results

## 2026-11-05: prebuilt item documents

Same machine, data and method as the item cache below (3,000 requests at
concurrency 20 after a warm-up, signed in as one seeded person), both with
`[cache] items_seconds = 60`. The item-cache build ran against `una_seed`
and the documents build against a copy migrated for it, alternated, three
runs each. The machine was busier than for the runs below, so the baseline
came out lower than it did then; compare within this table.

Queries a page makes, from `pg_stat_statements` over 50 requests:

| Feed | Item cache | Documents |
|---|---|---|
| home | 11 | 3 |
| for-you | 17 | 4 |
| public | 10 | 2 |
| hot | 9 | 2 |

| Feed | Item cache | Documents |
|---|---|---|
| home | 598, 708 and 514 req/s, p99 57, 45 and 178 ms | 1,849, 906 and 1,871 req/s, p99 21, 155 and 17 ms |
| for-you | 373, 473 and 337 req/s, p99 158, 63 and 186 ms | 991, 920 and 913 req/s, p99 40, 33 and 67 ms |
| public | 651, 774 and 755 req/s, p99 77, 39 and 47 ms | 1,407, 810 and 1,077 req/s, p99 29, 144 and 78 ms |
| hot | 755, 816 and 859 req/s, p99 42, 56 and 35 ms | 1,370, 1,367 and 1,315 req/s, p99 45, 37 and 42 ms |

Roughly twice the throughput, and more than that for home and For You.
The single slow runs on each side came with p99 spikes from the busy
machine. Every feed's response, signed in and as a guest, was identical
between the two builds apart from URL signatures.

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
