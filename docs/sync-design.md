# Prebuilt feeds, local-first clients and live data

A design for three connected changes: feeds served from prebuilt entries
rather than assembled from every module on each read; NEO and Studio
keeping a local database that answers at once and works offline; and data
that arrives by itself, with no reload buttons. They share one piece: a
per-viewer stream of versioned changes. Prebuilt entries are what the
stream carries, the client's database is where it lands, and realtime is
that stream kept open.

## Where things are

- **Feeds.** UNA builds every feed at read time from up to nine UNION'd
  queries plus per-item calls into each module. una-rs already fans out on
  write: a new activity goes into each follower's `feed_inbox` row
  (pull for large accounts), so finding a page's ids is one indexed query.
  But turning ids into cards is still assembly at read time: the activity
  rows, each kind's card, authors, media, links, polls, the viewer's
  reactions, saves and reposts, group moderation. That was 16 queries a
  page; the item cache (`[cache] items_seconds`) took it to 12.
- **Realtime.** One WebSocket per app, per profile only (unlike UNA's
  public Pusher channels). It carries hints ("a new notification",
  "something new in home"), sent over Postgres `NOTIFY`. Nothing is
  numbered, so a client that was disconnected can't tell what it missed;
  it refetches whole lists.
- **Clients.** NEO fetches with React Query, keeps shared per-item state
  for reactions and saves, and patches cached lists after its own changes.
  Nothing survives a restart, nothing works offline, and Studio's
  dashboard has a reload button.

## 1. Prebuilt feed entries

The idea: everything about an item that's the same for every viewer is
built once, when it changes, and stored ready to send. Reading a feed is
then "which entries, are they still visible, and what did this viewer do
with them", in a fixed number of queries whatever kinds the page mixes.
Built in slice 1 (`modules/timeline/src/docs.rs`).

**Item documents.** `content_docs (content_id, version, built, doc)` holds
each item's prebuilt document: its card, media rows (signed as they're
sent), link previews and poll definition. It doesn't hold counts, the
item's own row (audience, state, context) or the viewer's state; those
change far more often or decide visibility, and are read live. Authors
aren't in it either: a rename would rewrite every document they wrote.
Profiles are their own entity, kept in memory.

- Modules describe their items through the `CardSource` trait they
  already implement, as UNA modules plug into the timeline today
  (`get_timeline_post` hooks), moved from read time to write time. A kind
  whose card shows other items, such as an album's first photos, is kept
  too, with triggers on what it shows: albums watch their items' membership
  and order, the items' shared rows and their media. A kind that can't say
  when its card changes opts out (`cacheable() == false`) and is built for
  every page.
- **Versions, not deletion.** Triggers give an item a new version from
  one sequence in the same transaction as any change to its card, media,
  links or poll. A feed's page query reads each item's current version,
  and a document is used only if it was built at that version. A missing
  or outdated one is built from the primary, never from in-memory caches
  that may not have heard of the change, and stored only if the item is
  still at the version it was built for. So a stored document is never
  stale, and the in-memory copies (keyed by version) need no
  notifications at all.
- A job builds the document when an activity is created, so the first
  reader rarely pays.

**The viewer's context** (their account's profiles, their groups and the
ones they moderate) is kept in memory by acting profile and dropped by
triggers on `group_members` and `profiles`. It answers "may they delete
this group post" without a query.

**Per-viewer state in one query.** The viewer's reactions, favorites,
reposts and poll votes for a page come from one `UNION ALL` query, with
the polls' counts; guests skip it unless the page has a poll.

**Counts.** `content_stats` stays its own row, joined in the page query.
Counts travel separately in the sync stream (`stats:<id>`), coalesced, so a
popular post's reactions don't rewrite its document a hundred times a
minute.

**Visibility.** The page query keeps the visibility predicate: inboxes may
hold rows the viewer can't see, and a block or a group leaving can change
that after fan-out. Fan-out could pre-filter (skip followers who can't see
a friends-only post), which makes the read check cheaper but never
replaces it.

**A feed page then costs** one query for the page's rows (ids, visibility,
item columns, counts and document versions joined, with sticky, pinned or
promoted activities in the same query on the first page) and one for
what's live, plus the home feed's inbox read. Documents, profiles, the
session and the viewer's context come from memory when warm.

## 2. One change stream per viewer

Each thing a client shows is an *entity* with a type, an id and a version:

| Entity | What it is | Version |
|---|---|---|
| `item` | A content document | bumped when its document changes |
| `stats` | An item's counts | bumped on change, sent coalesced |
| `mine` | The viewer's reaction, save, repost or vote on an item | per viewer |
| `profile` | A profile | bumped on change |
| `entry` | One place in one of the viewer's lists (home, a group's feed, notifications) | its activity id |
| `notification` | One notification | bumped when read |
| `membership` | The viewer's groups and roles | per viewer |

Versions come from one database sequence, so "everything after N" is well
defined, and every entity carries the version it was sent at.

**Reading the stream.** `GET /sync?since=<cursor>` returns what changed for
this viewer since the cursor, newest last, with a new cursor. It's made of
two parts:

- **Lists the viewer owns.** New home entries since the cursor are new
  `feed_inbox` rows, notifications are their own table, memberships are
  the viewer's rows. These are already per viewer, so no per-viewer log
  table is needed.
- **Entities the client holds.** The client sends what it has: ids with
  versions, capped at a few thousand recent ones. The server returns newer
  versions and **tombstones** for ones the viewer may no longer see (an
  unfollow, a block, a deletion, a group gone private). Tombstones are what
  makes a local copy safe to keep.

**Writing.** Changes go through the REST API as they do now, each with a
client-made `Idempotency-Key`, so a retried request after a dropped
connection never posts twice. The answer carries the new entity versions,
and the stream carries them to the viewer's other devices.

**Why not a ready-made sync engine.** Postgres-replication sync tools
(ElectricSQL, PowerSync, Zero) replicate rows to clients through filters.
Who may see what here depends on follows, friendships, blocks, group
membership and moderation, decided per viewer in SQL, and the right unit
for a client is the prebuilt document, not raw rows. A replication tool
would need that whole visibility model rebuilt in its own permission
language, and its own server next to una-rs. The stream above is a small
protocol on top of what una-rs already has. On the client, TanStack DB
(collections, live queries and optimistic changes over a custom sync
source) is worth evaluating against a thin store of our own; both sit on
the same protocol.

## 3. Local-first clients

NEO and Studio read from a local database and render from it at once; the
network only brings the local copy up to date.

- **Storage.** SQLite through `expo-sqlite` on native. On web, SQLite in
  the browser (wa-sqlite over OPFS) where available, IndexedDB otherwise.
  Tables: `entities (type, id, version, doc)`, `lists (list, position, id)`,
  `pending (mutation, key, body, tries)` and `cursors`.
- **Reading.** Components ask the store, not the network. A page shows
  what's stored straight away (the last home feed, a profile seen before,
  notifications) and updates in place as the stream brings changes. React
  Query stays for things that aren't entities (forms, search).
- **Writing.** A change is applied to the local copy first (an optimistic
  version), queued in `pending`, and sent in the background with its
  idempotency key; when the server answers, its version replaces the
  optimistic one, and a refusal rolls it back and says why. Offline, the
  queue waits and drains when the connection is back. The server decides
  conflicts: the latest accepted write wins per field, and since everything
  is per author, real conflicts are rare.
- **What works offline.** Reading anything already seen, and reacting,
  saving, commenting, posting and editing your own items (queued).
  Searching, browsing what was never loaded, and admin changes (which need
  a recent confirmation) need the server.
- **Privacy on the device.** One database per account, wiped on sign-out
  and when the server says the session ended. Tombstones remove what the
  viewer lost access to. Nothing is stored for guests beyond public pages.
  Native keeps the database in the app's sandbox; web storage is per
  origin and cleared with the site's data.

## 4. Realtime as the open stream

The WebSocket carries the same stream, so a connected client never polls
and a reconnecting one catches up from its cursor, with nothing lost and
nothing refetched whole.

- **Protocol.** The client opens with `hello { cursor, holds }` (`holds` is
  the ids and versions it has). The server answers with what changed since
  the cursor (as `GET /sync`), then pushes changes as they happen, each with
  its version and a new cursor. Server-sent events are the fallback where
  WebSockets are blocked; a plain `GET /sync` every so often is the last
  resort.
- **What a connection receives.** It gets its own lists and its own state;
  entities it holds (an edit, new counts, a rename); and topics it may
  read. A topic like `admin.dashboard` is checked against the viewer's
  permissions when subscribed and again when roles change. Public items'
  documents are pushed whole. For anything else the connection gets the id
  and version, and the client fetches it through the API, which checks
  visibility. That keeps one change to a popular private item from needing
  thousands of visibility checks at push time.
- **Studio.** The dashboard subscribes to `admin.dashboard`; a debounced job
  recomputes the counters when the events behind them happen and pushes
  them. Queues (moderation, invitation requests, failed jobs) and badges
  work the same way. Reload buttons go.
- **Between servers.** Postgres `NOTIFY` takes a global lock at commit and
  caps payloads at 8 KB, which is fine for small sites and for invalidation
  but not for fan-out at scale. With `[realtime] valkey_url` set (the
  compose file already runs Valkey), servers exchange messages over Valkey
  pub/sub, and `NOTIFY` stays for cache invalidation. What a client receives
  never depends on the transport: a lost message is caught up from the
  cursor.

## Order of work

Each slice ships on its own and is measured.

1. **Prebuilt documents** (done). `content_docs` with versions bumped
   in the change's transaction, built from card sources, a warming job;
   the viewer's state in one query; the viewer's context in memory. Feeds
   in two or three queries, benchmarked against the item cache.
2. **The stream, server side.** Entity versions, `GET /sync` with
   tombstones, idempotency keys on every create, and the socket protocol
   (`hello`, catch-up, pushes) next to today's hints.
3. **Live NEO and Studio.** The clients apply pushed changes to what they
   show. Feeds, counts, notifications, profiles and Studio's dashboard and
   queues update by themselves.
4. **Local store.** SQLite on native and web, reads from the store,
   optimistic writes with the pending queue, offline reading and queued
   writes, wipe on sign-out.
5. **Scale.** The Valkey transport, a fan-out load test with many
   connections, and the Linux run.

## Open questions

- How many held entities a client sends on `hello` before it's cheaper to
  resend lists whole (a few thousand is the starting guess).
- Whether comments threads and discussion replies are entities in the
  first pass or stay fetched on open.
- Whether the web store is SQLite over OPFS or IndexedDB first; OPFS needs
  a cross-origin-isolated page for its fastest mode.
