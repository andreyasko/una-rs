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

**Counts.** `content_stats` stays its own row, joined in the page query,
so a popular post's reactions don't rewrite its document a hundred times a
minute. In the stream they're part of the activity's version (below).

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

Built in slice 2: `POST /sync` and the WebSocket's `hello`
(`crates/una-realtime/src/sync.rs`). Modules answer for their own
entities and lists through the `SyncSource` trait, as they do for cards.

| Entity | What it is | Version |
|---|---|---|
| `activity` | A feed entry with its item, as the viewer sees it | a digest of that, in every feed answer |
| `notification` | One notification | the transaction that last wrote it |

**Versions are digests for what's per viewer.** An activity's `version`
is a hash of the activity as this viewer sees it: its document version,
the item's row, its counts, the viewer's reaction, save, repost and vote,
the poll's counts and the author's profile. View counts are left out, and
signed media URLs are stood for by the document version. Sequence-numbered
versions per entity would need a version per viewer for the viewer's own
state, and triggers on every counter; a digest is exact and costs nothing
to keep. The price is that checking held entities renders them, which is
cheap now that documents are prebuilt: one round costs the same few
queries for one held activity or two thousand (a test holds it there).

**Reading the stream.** `POST /sync` (a body, since it carries holds)
takes `{cursor, holds, heads}` and answers `{cursor, changes, lists,
badges, more, reset}`:

- **Entities the client holds.** The client sends what it shows: types,
  ids and versions, at most 2,000. The server answers the ones whose
  version differs, rendered, and **tombstones** (`gone`) for ones the
  viewer may no longer see: deleted, hidden, blocked either way, a group
  gone private. Who may see what is the feeds' rule, mutes aside.
  Tombstones are what make a local copy safe to keep.
- **Lists the viewer owns, since the cursor.** Notifications are read by
  database snapshot: rows remember the transaction that last wrote them
  (`xact`), the cursor holds the snapshot the last round read with, and
  the next round sends the rows that snapshot couldn't see
  (`pg_visible_in_snapshot`). Nothing is missed however transactions
  interleave. Transaction ids are cluster-wide, so a snapshot with more
  than 32 transactions in flight is kept as its oldest one, and rows after
  it may come twice; clients drop repeats by version. The unread count
  comes as a badge.
- **New entries at the top of lists.** `heads` names the newest entry the
  client shows per list (`home`); the answer has the entries above it,
  read with the feed's own query (so accounts too large to fan out are
  included), with `gap` when more arrived than fit and the client should
  reload from the top.
- Without a cursor the answer starts one and carries no list changes:
  clients take it before loading lists. A cursor for another profile
  starts over with `reset`.

**Writing.** Changes go through the REST API as they do now. A signed-in
request that changes something may carry an `Idempotency-Key`: the first
answer is stored by session and key for a day, and a retry gets it again
(`Idempotent-Replayed: true`) instead of running twice; the same key with
another body is refused, and one still running answers 409. Server
errors, conflicts and rate limits aren't stored, so they can be retried.
The answer is stored after the handler commits, so a server dying in
between leaves the key pending; a minute later a retry runs again.
Uploads are left out: they're multipart, and upload sessions make them
safe to retry.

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

**Not yet in the stream:** profiles held on their own (a rename already
reaches held activities through their version), memberships, comment
threads, group and profile feeds, and Studio's topics.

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
and a reconnecting one catches up from its cursor. Slice 2 built the
server side.

- **Protocol.** The client sends `hello {cursor, holds, heads}` and gets
  a `sync` frame shaped like `POST /sync`'s answer, then more as things
  change. `hold` and `release` change what it holds; `sync` asks for a
  round now (the app returning to the foreground). Today's hints
  (`notification`, `feed.new`) still arrive as before. Server-sent events
  as a fallback where WebSockets are blocked are still to come; `POST
  /sync` every so often is the last resort.
- **What starts a round.** A hint for the connection's profile starts a
  round over its lists. An item it holds changing starts a round over the
  entities concerned: triggers on items, their documents, counts,
  reactions, polls and activities send the item ids on `una_items`
  (coalesced per statement; view counts don't), and each node re-renders
  them only for its connections holding them, which checks again who may
  see them. Rounds within 250 ms share one. Nothing is pushed that the
  viewer's own `POST /sync` wouldn't answer.
- **Topics.** For what isn't one profile's, a connection sends
  `subscribe {topics}`. Modules install each topic with the check a viewer
  must pass (`una_realtime::Topics`); it's checked on subscribe and every
  half minute after, and a topic lost is answered with `unsubscribed`.
- **Studio** (slice 3). The dashboard subscribes to `admin.dashboard`
  (admins): each node reads the dashboard every ten seconds while someone
  on it watches and pushes it when it changed. The queues are
  `queue.moderation` (moderators: reports, and items waiting for
  approval), `queue.invites` and `queue.agent_runs`: triggers on their
  tables send a hint, whichever path wrote them, and Studio refetches what
  it shows. Reload buttons are gone. Failed jobs show on the dashboard.
- **Between servers.** Postgres `NOTIFY` takes a global lock at commit and
  caps payloads at 8 KB, which is fine for small sites and for invalidation
  but not for fan-out at scale. With `[realtime] valkey_url` set (the
  compose file already runs Valkey), servers exchange messages over Valkey
  pub/sub, and `NOTIFY` stays for cache invalidation. What a client receives
  never depends on the transport: a lost message is caught up from the
  cursor. Every write to an item's counts sends a `NOTIFY` today; that's the
  first thing to move.

## Order of work

Each slice ships on its own and is measured.

1. **Prebuilt documents** (done). `content_docs` with versions bumped
   in the change's transaction, built from card sources, a warming job;
   the viewer's state in one query; the viewer's context in memory. Feeds
   in two or three queries, benchmarked against the item cache.
2. **The stream, server side** (done). Activity versions, `POST /sync`
   with tombstones, notifications by snapshot cursor, new home entries,
   `Idempotency-Key` on every signed-in write, and the socket protocol
   (`hello`, catch-up, pushes) next to today's hints.
3. **Live NEO and Studio** (done). NEO says `hello` with the activities in
   its cached lists and its home head, holds lists as they load and
   releases them as they go, and applies what comes back: changed
   activities replace their cached copies everywhere, gone ones are
   dropped, new home entries go on top, notifications and the unread count
   follow, and coming back to the app asks for a round. For You still
   refetches on `feed.new`. Studio's dashboard and queues follow topics.
4. **Local store.** SQLite on native and web, reads from the store,
   optimistic writes with the pending queue, offline reading and queued
   writes, wipe on sign-out.
5. **Scale.** The Valkey transport, a fan-out load test with many
   connections, and the Linux run.

## Open questions

- How many held entities a client sends on `hello` before it's cheaper to
  resend lists whole. The cap is 2,000; measure it in slice 5.
- Whether comments threads and discussion replies are entities in the
  first pass or stay fetched on open.
- Whether the web store is SQLite over OPFS or IndexedDB first; OPFS needs
  a cross-origin-isolated page for its fastest mode.
