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
| `conversation` | A conversation as the viewer sees it: members, last message, unread count | a digest of that, in every answer that carries it |

Each type is declared with `Registrar::sync_type`, which names the type of its `data`; the API document's `Change` is the union of them, tagged by `type`.

Messages are not a type: clients read a conversation's messages a page at
a time (`listMessages`) and learn of changes to them from `messages.*`
hints, which carry ids. A `conversation`'s digest covers its last message's
excerpt, not the messages, so what doesn't change that (an edit of an older
message, a reaction, 21 November 2026) doesn't touch it: a reaction is
told with `messages.reacted` to the members who see the message, and a
client that missed the hint has the reactions with the next page it reads.
Making messages a type, if a client wants to hold them, means a version per
message that its reactions are part of. A message the viewer saves
(`saveMessage`, 21 November 2026) is theirs alone: since MS4 (22 November)
the viewer's own topic gets `messages.saved` (ids and `saved`), which only
their devices receive and the one that saved ignores, and a device that
missed it sees `viewer.saved` on the next page it reads, or from
`getMessage`, which answers one message as a page does and is how a client
refreshes a message after a hint. Clearing a conversation
(`clearConversation`) writes the member's own row, so the change stream
sends that conversation to their devices with `viewer.cleared_message_id`,
and `messages.cleared` goes to their topic: a client drops the messages it
holds up to that id. A talk of a group or an event is held like any
conversation; a member the group or the event no longer has gets its
tombstone at once, as the conversation's rows are read only for members
who belong now (`messages_context_member`), before the subscribers write
their rows. A member joining or leaving a talk writes their own row and
the conversation's `updated_at`, not every member's: the one who joins or
leaves learns of it from the stream, a connection holding the talk is
pushed it (`una_items_changed`), and the others' lists show the new member
count with the next message that writes their rows.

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
  Tombstones are what make a local copy safe to keep. A change to who
  may see what that no held item's row records, a block, has every open
  connection of both profiles check all it holds and its lists at once
  (`una_realtime::recheck`), as on `hello`; a client that polls checks
  its holds on every round anyway.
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
answer is stored by account and key for a week (`http.idempotency_key_days`,
never less), and a retry from any session of the account, one signed in
since included, gets it again (`Idempotent-Replayed: true`) instead of
running twice. Another account's same key is a key of its own. The same
key with another body is refused (`422 idempotency_key_reused`), and so is
one sent acting as another profile than the first (`422
idempotency_key_other_profile`); one still running answers 409. Server
errors, conflicts and rate limits aren't stored, so they can be retried.
The answer is stored after the handler commits, so a server dying in
between leaves the key pending; once it is older than twice the request
timeout (a minute at least) a retry runs again, the one way a key's write
can run twice. (Until 1 December 2026 keys were kept a day, per session.)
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

**Views** (2 December 2026, for the web app's stage 5.4,
[web-offline.md](web-offline.md), "Pages from the store"). Some of what a
client keeps isn't one entity but one of the API's own answers: a page and
what it shows. These are held as views, each named by what it is about:

| Type | What | Named by | Answered by |
|---|---|---|---|
| `page` | An item's, a profile's or a group's layout page, as `resolvePage` answers it for the web | the item's or the profile's id (a group is a profile) | `GET /layout/resolve?platform=web&path=…`, the path the id's kind or type has its page at |
| `messages` | A conversation's newest messages, as `listMessages` answers them with `limit=30` | the conversation's id | `GET /conversations/{id}/messages?limit=30`, for its members only |
| `connections` | A profile's counts and the acting profile's ties to it | the profile's id | `GET /profiles/{id}/connections` |

A view's version is a digest of the answer as this viewer gets it
(`una_realtime::view_version`), with what changes on every read left out:
a signed file link's `expires` and `signature` (the rest of the link names
the file) and view counts, as for activities. `resolvePage` carries it as
`ResolvedPage.version`, so a page is held at the version it came with;
`listMessages` and `getConnections` carry none, so a client holds what it
read at `""`, and the first check sends it whole once, with its version.
Checking a held view asks its GET again, in the process, as the viewer
(`una_realtime::ViewSync`): who may see it is the endpoint's own rule, and
a `403`, `404` or `410` is its tombstone, as is a page whose own item,
profile or group block answers one (a profile that blocks the viewer is
answered its restricted copy instead, which replaces the kept one). A
`page` for an id the server has no page for is a tombstone too.

A view is checked when it is held (a `hold`, and every `hello` and `sync`),
and never pushed when its items change: a page shown keeps itself current
as before (its activities, its thread, the messenger's hints), and
rendering a whole page again for every viewer holding it at every reaction
would cost a page a viewer, where an activity costs a few queries for all
of them. So a view says "what changed since the copy I keep" each time a
page shows it again. A client holds at most 64 views of a type in one
request (`422`, `holds: too_many`). `una_sync_core::HELD` lists every type a
client holds, and a test of the core fails when it differs from the
document's `x-una-sync-types` (less `notification`).

**Not yet in the stream:** profiles held on their own (a rename already
reaches held activities through their version, and a profile's page as a
view), memberships, live comment threads and group and profile feeds
(their first pages come in their page's view when it is shown again), and
Studio's topics.

## 3. Local-first clients

NEO keeps what the viewer has seen on the device and sends its changes
through a queue that survives a lost connection (slice 4). The network
brings the local copy up to date; the change stream (section 4) keeps it
current.

- **Storage** (`neo/packages/app/lib/una-rs/store`). SQLite through
  `expo-sqlite` on native, in the app's sandbox; IndexedDB on web
  (SQLite over OPFS needs a cross-origin-isolated page, and IndexedDB is
  enough for a few hundred items). Both hold four tables of keyed JSON
  rows: `entities` (activities by id, stored once however many lists show
  them, and pages as una-rs resolved them), `lists` (each list's first
  three pages, up to 120 items, by endpoint), `pending` (writes waiting)
  and `meta` (the owner, the stream cursor, the viewer, menus, catalogs).
  Sixty lists and forty pages are kept, the least recently saved dropped
  first; activities no list shows are dropped once a session.
- **Keeping it.** Lists are written a second after they load or change,
  and the stream's cursor after them, so the stored cursor never runs
  ahead of the stored lists: after a restart `hello` sends the stored
  cursor with the restored holds and gets whatever happened since. A
  tombstone deletes the stored activity.
- **Reading.** Pages come from una-rs as before, each with its lists'
  first page. When una-rs can't be reached, the app shows the page as it
  was last resolved, with its lists as the device keeps them (the stream
  kept those current), the viewer, menus and catalog as last seen. On
  native the "No internet connection" screen gives way to a notice. On
  the web a service worker (`apps/next/public/una-rs-offline.js`, in
  production builds, and not where OneSignal's worker holds the site's
  root) keeps the pages seen and the app's built assets: network first,
  the kept copy when there's none. It's emptied with the store.
- **Writing** (`lib/una-rs/pending.ts`). Reactions, saves, reposts,
  comments and posts are applied on screen first and sent with an
  `Idempotency-Key`, kept in `pending` before the first try, so a restart
  mid-request sends the same key again. When una-rs can't be reached the
  write waits and goes out, in order, when the socket opens, the device
  is online again or the app returns; una-rs asking to wait (5xx, 409,
  429) is retried with backoff. Writes to one slot (an item's reaction)
  replace each other while waiting. A refusal rolls the change back and
  marks the held activity stale, so the stream sends it as una-rs has it.
  Posts and comments waiting show under the box they were written in, with
  why if una-rs refused them, until dismissed. A write still waiting after
  a week is dropped. Following, joining and leaving groups, discussion
  subscriptions, poll votes and edits (the forms' PATCH) wait the same way;
  an edit made offline says so under its form and moves on once sent.
- **Privacy on the device.** The store belongs to one profile: another
  profile opening it wipes it, as do signing out, a guest page and a 401
  on a queued write (the session ended). Nothing is kept for guests.

## 4. Realtime as the open stream

The WebSocket carries the same stream, so a connected client never polls
and a reconnecting one catches up from its cursor. Slice 2 built the
server side.

- **Protocol.** The client sends `hello {protocol, cursor, holds, heads}`
  and always gets a `sync` frame shaped like `POST /sync`'s answer, which
  says the frames' version in `protocol`, then more as things change. `hold` and `release` change what it holds; `sync` asks for a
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
- **What the viewer may do.** A change to an account's roles or
  standing (its email confirmed, a suspension, a profile approved; the
  `identity.sessions` change the triggers send with the account's id)
  makes each of that account's sockets read its viewer again, and when its
  roles, Studio roles or confirmed email changed, send a `me` frame:
  `getMe`'s answer, with `csrf_token` `null` (the socket isn't the
  cookie's). The half-minute check sends one too when it finds a change
  the signal missed, and a client that reconnects while limited asks
  `/me` again. Clients draw the account's standing from it
  ([web-frame.md](web-frame.md), "Standing").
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
- **Between servers** (slice 5). Postgres `NOTIFY` takes a lock for the
  whole cluster as each transaction that sent one commits, and every
  reaction sends one. With `[realtime] valkey_url` set, servers open their
  database connections with `una.realtime = 'outbox'`, and
  `una_realtime_send` (which `publish`, topics and the item triggers all
  call) writes to the unlogged `realtime_outbox` table instead. Every server
  drains it in batches (`FOR UPDATE SKIP LOCKED`, so a row goes out once),
  merges the batch's item ids, publishes over Valkey and deletes the batch
  only once Valkey took it; every server subscribes. Channels are named
  after the database, so sites can share a Valkey. Servers keep listening
  on Postgres too: connections without the setting (psql, scripts,
  PgBouncer in transaction mode, which can't carry it) still `NOTIFY`, and
  are still heard. `NOTIFY` stays for cache invalidation. What a client
  receives never depends on the transport: a lost message is made up by
  its next round.
- **Rounds under load.** A connection's item changes are gathered into a
  set until its next round, so one whose rounds fall behind covers
  everything at once and never misses a change. Rounds share the database
  pool with requests, so a server runs at most half its pool's worth at
  once; the rest wait their turn, and gather more while they wait, which
  keeps writes fast and makes batching grow with load. Sockets read 8 KiB
  at a time and write frames as they're made (the library's 128 KiB
  buffers cost a quarter megabyte a connection).
- **A hold read twice.** A connection learns an item changed only once it
  watches it, and it watches what a round answered only after the round, so
  a change committed between the round's read and the watch went to no one
  (and a conversation the round held was left out of its list since the
  cursor). Every hold a round read while none of its items was watched is
  read again at once, after the watch is set (`newly_watched` in
  `socket.rs`; docs/web-offline.md, "A change as a socket says hello").
- **One batch per change.** Rounds over held items only (the ones a
  change to an item starts) go to a batcher on each server, which waits
  3 ms for the connections that saw the same change and answers up to 64
  of them at once (`SyncSource::held_many`). The timeline answers a batch
  in three queries, however many viewers: who may see what from one
  statement over a row per viewer (`jsonb_to_recordset`, with the same
  visibility rule as feeds written once, `push_visible_as`, checked
  against the batch's activities read first), the
  activities' rows once, and every viewer's reactions, saves, reposts and
  votes in one query; each viewer's copy is then put together in memory.
  Rounds with lists (hints, `hello`, `sync`) still run one connection at a
  time.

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
4. **Local store** (done). The device's store (SQLite on native,
   IndexedDB on web) keeps pages, lists, activities, the cursor, the
   viewer, menus and catalogs; pages fall back to it when una-rs can't be
   reached; reactions, saves, reposts, comments and posts go through the
   pending queue with idempotency keys; wiped on sign-out and when the
   viewer changes.
5. **Scale** (done). The Valkey transport, rounds that gather changes and
   wait their turn, smaller socket buffers, and `load/fanout`, a load test
   with thousands of sockets, run on macOS and on Linux
   (`load/results.md`).

## Open questions

- How many held entities a client sends on `hello` before it's cheaper to
  resend lists whole. The cap is 2,000; `load/fanout` measures 20 a
  socket so far.
- Whether comments threads and discussion replies are entities in the
  first pass or stay fetched on open.
- Whether queued posts show in the feed itself (as a draft card) rather
  than under the composer.
