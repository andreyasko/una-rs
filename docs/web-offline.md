# The web app offline: the sync core in a worker (stage 5)

Stage 5 of the web client track ([review.md](review.md), "Stage 5:
offline") gives the web app a local store fed by `POST /sync`. The store
is the Rust sync core ([stage5-spike.md](stage5-spike.md)) compiled to
WebAssembly, with SQLite on OPFS, in a dedicated worker. This document
says how it is built and checked, and what the first slices build on.
Stage 5.0, 26 November 2026, is the groundwork: the build, the budget, CI,
and the browser gate. Stage 5.1, the same day, puts the worker behind the
app's realtime API: one socket for every tab of a member's browser, kept by
the worker of the tab that leads, which applies the stream to the store
("The worker", below).

## What the user decided (25 and 26 November 2026)

- **The Rust core**, not TanStack DB ([stage5-spike.md](stage5-spike.md),
  "Recommendation").
- **Lean SQLite, about 394 KB gzipped, loaded after first paint and for
  signed-in members only.** A guest never downloads it, and a member's first
  load, takeover and first view don't wait for it.
- **The server moves to sqlx 0.9.1**, so the core's SQLite store and its
  bindings share the server's workspace and lockfile.
- **UniFFI's eight MPL-2.0 crates are allowed** in `deny.toml`, as
  `cssparser` is.
- **`synchronous = FULL`** for the local database: every commit is flushed
  before it returns. The entities can be fetched again; the outbox can't.
- **One leader tab.** The tab that holds a Web Lock runs the worker and owns
  the database; the other tabs talk to it over a `BroadcastChannel`.
- **`'wasm-unsafe-eval'` on the worker's script alone** (26 November 2026).
  una-web sends it in `script-src` on the response of the script a page
  starts the worker from, and nowhere else: the pages, the core's glue and
  wasm and every other file keep the policy they had
  (`crates/una-web/src/csp.rs`). It allows compiling WebAssembly; `eval`
  stays refused.
- **RUSTSEC-2026-0374's ignore is accepted** (26 November 2026): `basic-toml`
  is unmaintained, and only UniFFI's bindings generator, a tool run to write
  the Swift and Kotlin bindings, reaches it; no library an app ships links
  it. `deny.toml` says so; the entry goes when a release of
  `uniffi_bindgen` is without it.

## The crates

All four are members of the server's workspace, under `crates/`, so
`cargo test --workspace`, clippy, `cargo fmt` and `cargo deny` cover them.
None is a dependency of `bin/una`: `cargo tree -p una` (all features, all
targets) shows no SQLite, rusqlite, UniFFI or sqlite-wasm-rs.

| Crate | What it is |
|---|---|
| `una-sync-core` | The core: cursor, holds, lists, the outbox, behind a `Store` trait. No I/O, no clock, no C. Its tests read and write una-realtime's own `SyncRequest` and `SyncResponse`. |
| `una-sync-sqlite` | The store in SQLite (rusqlite 0.43, SQLite 3.54.1 bundled, without RUSTSEC-2026-0459). A file natively; a database in the `opfs-sahpool` pool in a browser. Opening it sets `synchronous = FULL` and refuses a store that didn't take it. |
| `una-sync-wasm` | `SyncStore` for a Web Worker (wasm-bindgen). Empty on anything but wasm32. `info()` says which SQLite it runs and how it flushes. |
| `una-sync-ffi` | The same calls through UniFFI for Swift and Kotlin, and the library a Tauri app links. Its `uniffi-bindgen` binary writes the bindings (`build.sh`). |

The workspace forbids `unsafe`. wasm-bindgen's glue and UniFFI's
scaffolding are `unsafe` by nature, so those two crates deny it instead,
with the same clippy lints, and allow it in their `lib.rs`.

Two profiles are for these crates alone: `wasm` (opt-level `z`, fat LTO,
one codegen unit, `panic = "abort"`), what the spike measured, and `ffi`
(opt-level 3, fat LTO) for the native library.

## The build

`scripts/build-sync-core.sh` builds the worker's chunk:

1. cargo builds `una-sync-wasm` for `wasm32-unknown-unknown` with the
   `wasm` profile. SQLite is compiled by sqlite-wasm-rs with the flags of
   the variant (`lean` by default; `trim`, `sqlite` and `core` are the
   spike's others).
2. `wasm-bindgen --target web` writes the JS glue.
3. `wasm-opt -Oz` shrinks the wasm and strips debug info and producers.
4. With a build of the app in `web/dist` (`npm run build` first, since Vite
   empties `dist`), the two files go to `web/dist/assets/` under
   content-hashed names (`sync-core-<hash>.wasm`, `sync-core-<hash>.js`),
   which una-web serves as immutable.
5. `web/scripts/build-worker.mjs` bundles the worker's script
   (`web/src/sync/worker.ts`, with `src/sync/hub.ts`, `src/sync/protocol.ts`
   and `src/app/socket.ts`; Vite's library build, minified) into
   `web/dist/sync-worker.js`, naming the glue and the wasm by their hashed
   paths. It stays at that path in every build, beside `sw.js`, so a page
   needn't know the hashes; una-web answers it `no-cache` with its `ETag`,
   and with the worker's own policy (below).
6. `web/dist/.vite/sync-core.json` names the three (`js`, `wasm`,
   `worker`). una-web never serves a name starting with a dot, and reads
   this one for the worker's name; one that names no `.js` file of the build
   stops the server at start. una-web puts `<meta name="una-sync-worker"
   content="/sync-worker.js">` before the shell's `</head>`, and the app
   starts the worker from it: a build without the core names none, and no
   page asks for the script. Without a build of the app the core's files
   are left in `target/sync-core/lean/pkg/`, and no worker is built.

`--check` also runs the store's checks (`conformance::run`) in wasm under
node, with SQLite built as the variant's. `--pkg DIR` writes plain names
for the spike's harness; `crates/una-sync-wasm/build.sh` builds all four
variants that way.

With the build in `dist`, an embedded build (`--features embed-web`)
carries the chunk too, about 880 KB.

The release images (`Dockerfile`, `deploy/railway/una.Dockerfile`; the user
decided on 26 November 2026) build it in a stage of their own, `sync-core`,
between the web app's stage and the server's: the pinned toolchain with the
wasm target and `llvm-tools`, `wasm-bindgen-cli` 0.2.130, binaryen 133's
release for the build's architecture, clang, and node from the web stage,
then `scripts/build-sync-core.sh` over the web stage's `dist` and the budget
with `--require-sync`; the server embeds that `dist`. The tools are layers
before the sources, so a change to the code reuses them. Measured on the
M1 Max (Docker on arm64): the stage takes about 100 s the first time
(`wasm-bindgen-cli` 52 s, the toolchain's target 20 s, the core 17 s with
its budget) and about 20 s after a change to the sources, in the path of
the server's build, which waits for the `dist` it embeds; the image grows
by 0.4 MB (335.3 MB to 335.7 MB as Docker counts it). Built so, the image
answers `/sync-worker.js` `200` with the worker's policy and its shell names
it. In the image the chunk measures 394.0 KB against the Mac's 390.3, as
Debian's clang compiles SQLite a little larger.

## The budget

`npm run budget` reports the worker's chunk on a line of its own, with a
budget of its own: **420 KB** (`--sync-kb`), the worker's script, the wasm
and its glue at the larger of gzip 6 and brotli 4, as the server sends
them. Since 5.1: 390.3 KB (the script 2.7 KB, the glue 7.7, the wasm
379.8). It is in none of
the first load, the takeover or the first view, which are unchanged (43.2,
49.3 and 49.7 KB). Lean measures 387.0 KB that way (KB of 1,024 bytes;
394,727 bytes at gzip -9, the spike's measure). Without the chunk in the
build the line says it isn't built; `--require-sync`, which CI passes, fails
then.

## What CI needs

The web workflow (`.github/workflows/web.yml`) builds the chunk after
`npm run build` and before the budget, and the main workflow's `sync-core`
job lints the core on wasm32 and runs the store's checks in wasm. Both
need:

- the pinned toolchain with the `wasm32-unknown-unknown` target and the
  `llvm-tools` component (`rustup target add`, `rustup component add`).
  Its `llvm-ar` writes the wasm symbol table SQLite's archive needs; Apple's
  `ar` doesn't, and lld then finds none of SQLite's symbols. On Linux the
  system's `llvm-ar` would do too.
- `wasm-bindgen-cli` at the crate's wasm-bindgen version, 0.2.130 (`cargo
  install wasm-bindgen-cli --version 0.2.130 --locked`), whose
  `wasm-bindgen-test-runner` runs the checks under node.
- binaryen's `wasm-opt`, version 133, as the sizes were measured with: CI
  downloads the release, since Ubuntu's package is older; Homebrew's
  `binaryen` on a Mac.
- clang, which sqlite-wasm-rs compiles SQLite with for wasm32.
- node 24, already there for the app.

The server's own jobs need none of this: `cargo test --workspace` builds the
sync crates natively, with SQLite compiled by `cc` as any C dependency.

## For 5.1: what the gate found

The gate ([stage5-spike.md](stage5-spike.md), "The browser gate") ran the
lean build in Chrome and WebKit on a Mac and in Firefox on Linux in
Docker, since Playwright's Firefox didn't start in the session that ran
the gate on the Mac (it may from a person's own terminal). All three
pass. Safari
wasn't run: its remote automation is off on the Mac it ran on
(`safaridriver --enable`, then `node web/spike/gate.mjs safari`).

- **The app's CSP refuses the worker's wasm.** una-web sends `script-src
  'self'` on every answer, assets included. Chrome, WebKit and Firefox all
  refuse `WebAssembly.instantiateStreaming` under it, and all run the
  worker with `'wasm-unsafe-eval'` added. The worker's script's own policy
  is the one that counts: added to that response alone, the wasm runs under
  the pages' policy as it is; added to the page alone, it's refused. So the
  pages can keep theirs, and una-web would send `'wasm-unsafe-eval'` on the
  worker's script only (crates/una-web/src/csp.rs). It allows compiling
  WebAssembly, not `eval`. It is the one change to the app's security
  policy the store needs; the user decided for it on 26 November 2026, and
  5.1 sends it ("The CSP", below).
- **Leader election works as designed.** A second tab waits on the lock
  and reads the first page through the leader over the channel in 1 to 6
  ms. When the leader's tab closes, the follower has the lock within 17 ms
  and has opened the store on its first try 47 to 195 ms after the close.
  It should still try again on `NoModificationAllowedError`, since a
  closing worker may hold the access handles a moment longer
  (`web/spike/sync/leader.html` does).
- **FULL costs the outbox.** In Chrome on macOS 100 writes take about 590
  ms under FULL against 315 under NORMAL; the apply is unchanged (35 ms, one
  transaction). Slice 3's change, a write in flight kept in memory rather
  than a transaction of its own, matters more now. WebKit's outbox is the
  cheapest, 88 ms.
- **Firefox is slow in the worker.** In the same Linux VM it applies the
  1,000-change answer in 271 ms against Chromium's 46 and reopens to the
  first page in 126 ms against 69. The page isn't held up, but it wants a
  look on a Mac with a release Firefox.

## The worker (stage 5.1)

26 November 2026. The worker runs behind `web/src/app/realtime.ts`, whose
API for pages (`hold`, `keepList`, `onChange`, `onFrame`) is as it was; no
page changed. The frame loads realtime.ts once the session acts as a
profile, so a guest never reaches any of this.

### One socket for the browser

- **The leader.** Every tab asks for the Web Lock `una-sync-v1` and joins
  the `BroadcastChannel` of the same name (`web/src/app/shared.ts`). The
  tab that gets the lock starts `/sync-worker.js` once the page is idle
  (`requestIdleCallback`, two seconds at most), after the first paint, with
  who the session is: the account and the profile it acts as.
- **The worker** (`web/src/sync/worker.ts`) loads the core, opens the
  account's store, announces itself on the channel, and opens the socket
  30 ms later, so the tabs' joins are in its first `hello`. It keeps the
  socket as realtime.ts kept its own (`web/src/app/socket.ts`, shared by
  both: the doubling wait, 1013, 4400).
- **Tabs join.** Every tab, the leader's own included, answers the
  announcement with all it holds and the heads of the lists it shows, and
  then sends what it takes and lets go, batched as before. The worker tells
  the socket the union (`web/src/sync/hub.ts`): an entity is held while any
  tab holds it and released when the last one does; a tab holding another
  version has the server told that one; a list's head is the oldest any tab
  shows, so the server answers what each lacks (a feed already drops what
  it has, `member/model.ts`'s `arrive`). The heads move with each frame's
  list entries. A tab's own Web Lock tells the worker when it went, however
  it went.
- **Frames.** Each frame is passed on to every tab as the server sent it,
  and then a `sync` frame is applied to the store (cursor, badges,
  notifications, lists' new entries). In that order a worker ended between
  the two leaves the stored cursor behind what the tabs heard, and the next
  worker's `hello` answers the frame again, which a tab takes as it took it
  the first time; the other way round the cursor would be past a frame no
  tab heard. Each tab reads a frame as its own socket's: badges, held
  entities' changes, then the listeners. A store that fails to keep a frame
  logs it once and the frames still go to the tabs: pages don't read the
  store yet.
- **`protocol` for a tab that joins late.** Pages take the first frame
  after a `hello` (it has `protocol`) to read again what they read before
  the socket had a cursor (notifications, the inbox, an open thread). A tab
  joining a socket that is open already gets a frame like it, with the
  badges, so nothing between its page's load and its join is missed.
- **The socket's state** (`live.ts`'s status) comes from the worker.
  Visibility and `online` in any tab ask it for a round.

### The handover

When the leader's tab closes, its worker ends with it and the lock goes to
the next tab in line, which starts a worker at once (no idle wait), asks
`GET /me` before it opens the socket, and says the stored cursor in its
`hello`, so what happened in between comes in the
first frame; every tab joins the new leader. The new worker tries the store
again for up to three seconds while the old one's access handles are let go
(it opened on the first try in every run). A tab whose leader went waits
up to ten seconds for the next one, and keeps a socket of its own if none
announces itself. A tab that ever joined a leader takes over as above
however the leader went, with a `gone` from its `pagehide` or without one
(a crashed or discarded tab: the browser check crashes the leader's
renderer).

A page the browser keeps in its back-forward cache stops its stream as it
is hidden and starts it again when it is shown: kept with its worker
running, it would hold the lock and a socket for a tab nobody sees (the
browser check found exactly that, a third connection, before this). Shown
again, it asks who is signed in before it streams, since someone else may
be by then; only a page that just loaded skips that question.

The page ends its worker with `terminate()` in `pagehide`, and on every
stop, rather than asking it to close. Every commit is flushed as it
returns, so nothing kept is lost, and a transaction cut short is rolled
back at the next open. A page that went into the back-forward cache while
its worker was opening the store's access handles hung Chrome 158's
renderer for about two minutes (Runtime.evaluate unanswered, the next page
never loading); with the cache off, or the worker ended in `pagehide`, it
never did, in a harness of its own and in the app. The browser check
leaves a page eight times while its worker boots, 0 to 120 ms after it
loads, and fails if the next page takes over five seconds.

### One store per account

The pool is in an OPFS directory of the account's own,
`.una-sync-<account id>`, and the database in it is opened for the profile
the session acts as (`SyncStore.open(name, owner, directory)`; another
profile of the account finds the store wiped, as the core does for another
owner). One account's worker never opens another's files, and wiping an
account's store (5.2) is removing its directory.

Who the cookie is can change under an open store: a sign-in as someone else
or a profile switch in another tab. The worker never writes the store for
anyone else:

- After 4401 or 4403 it closes the store and stays closed, and tells the
  tabs; each asks who is signed in (`GET /me`), and the leader's starts a
  worker for whoever that is, or none.
- Every opening of the socket after its first, and a takeover's first, asks
  `GET /me` and goes ahead only for the account and profile it was started
  for. A first start's first opening doesn't ask: the page that started it
  knows who the session is from the shell, and a member's first page asks
  for no `/me`.
- A tab of someone else joining makes the leader's page ask who is signed
  in (at most every five seconds).
- **Sign-out** in any tab tells every tab at once, so the leader's page
  closes its worker and the store with it, rather than when the server's
  next look at the session (every 30 seconds) closes the socket. The
  browser check signs out in a follower and sees the worker go.

### A change as a socket says hello (fixed in the server)

The browser check found a message lost after a handover: sent as the new
worker became ready, it never reached the tab (2 of 15 runs, and 2 of 13
handovers of a check that sends one 0 to 80 ms after each). What the tab
heard on the channel showed the cause: the `hello`'s answer had no change
to the conversation, but its unread badge already counted the message, and
no frame came after. It is the server's, and any socket that says `hello`
or `hold` meets it, a page's own too:

1. The round that answers a `hello` reads the held conversation (the old
   version), and the message commits.
2. The same round's list of conversations since the cursor leaves out the
   ones it holds (they are "covered"), and its new cursor's snapshot is past
   the commit, so later rounds over the lists don't answer it either.
3. The connection watches the conversation only once the round is done
   (`hub.watch`), so the item change sent at the commit went to no
   connection.

`una-realtime` now reads again, at once, every hold a round read while no
item it concerns was watched (`newly_watched`, crates/una-realtime/src/
socket.rs): the watch is set before that second read, so a change lands in
one or the other. A `hello` or a `hold` costs one more round over what it
holds, through the batcher; a hold whose items were watched already costs
nothing more, and the second read asks for no third. After the fix the
check of twelve handovers misses none (see load/results.md for the runs).

### Where the worker can't run

Each tab keeps a socket of its own, as before 5.1, when:

- the shell names no worker (a build without the core), or the page lacks
  Web Locks, `BroadcastChannel`, module workers or OPFS (`capable()`);
- the worker's script doesn't load (a server of 5.0, a dropped request), the core doesn't compile, the store doesn't open
  (no sync access handles, a private window that refuses OPFS), or it takes
  more than 15 seconds;
- or no leader answers a tab within ten seconds.

A leader whose worker failed tells the other tabs, and answers any tab
joining later, so they don't wait. Nothing is remembered between pages: a
browser where the worker fails tries again on its next page.

### The CSP

una-web answers `/sync-worker.js` with the pages' policy plus
`'wasm-unsafe-eval'` in `script-src`, from the name in
`.vite/sync-core.json` (`crates/una-web/src/build.rs`), and every other
file as before. Its tests check the worker's script gets it, on a `304`
too, and that the shell, pages, the glue and the wasm don't. The browser
check sees no refusal in the pages or the worker (the worker passes its
own `securitypolicyviolation` events to its page).

### The browser check

`E2E_ONLY=sync` (`web/scripts/e2e-sync.mjs`; in the whole run, just before
settings'), as the other member, in tabs of the run's Chrome driven over a
browser-level DevTools connection, counting connections by the server's
`una_realtime_connections`:

- a guest loads no worker, no core and no realtime module;
- leaving a page while its worker boots never holds the next page up;
- twelve handovers more, each with a message sent 0 to 80 ms after the new
  worker is ready: every message shows;
- the first tab leads: SQLite 3.54.1 on OPFS under FULL, started after the
  first paint; the second joins and starts no worker; **one connection**;
- a message sent through the API shows in both tabs' inboxes from the
  stream;
- closing the leader's tab hands over (the other takes the lock and opens
  the store, resuming), the remaining tab still hears of the conversation
  it holds, and there is still one connection;
- crashing the leader's renderer hands over the same way;
- going back to a page starts its stream again: one connection, and a
  message shows. Chrome didn't keep the page in these runs (its reason:
  `masked`), so this checks the page loaded again; the path of a page
  restored from the back-forward cache (`pageshow`, asking `GET /me`, then
  streaming) has no check that reaches it;
- signing out in a follower ends the stream in every tab: the leader's
  worker closes and goes, and the server has no connection;
- without Web Locks, and with the worker's script failing to load, each
  tab keeps its own socket: **two connections**, and the message shows in
  both;
- nothing refused or thrown in the tabs or their workers.

Against a build without the worker, as the release images are,
`E2E_ONLY=member` and `E2E_ONLY=messages` pass whole (91 and 57 checks) on
each tab's own socket, and the member scenario checks the shell names no
worker and no page starts one.

The whole run also attaches to the pages' workers, so the worker's socket,
errors and CSP refusals count as the page's in every scenario, and the
run's realtime checks go through the worker. A worker's other events
(requests, responses) reach no scenario's handlers: passed to them, they
broke the composer's checks, which read the page's own.
`web/scripts/test-sync.mjs` (in `npm test`) checks the hub's rules and that
the worker imports nothing of the app but the socket.

### What it measured

In headless Chrome 158 on the Mac, `E2E_ONLY=sync` runs and whole runs,
ranges (load/results.md):

| | |
|---|---:|
| First paint to the worker started (a cached page; it waits for the first contentful paint, then an idle moment) | 18 to 33 ms |
| First paint to the worker ready (a cached page) | 45 to 106 ms |
| The worker's start to ready: glue, wasm compiled, store opened | 24 to 73 ms |
| The first worker of a fresh profile: start to ready (core not cached, the pool made) | 95 to 125 ms |
| First paint to the first frame: through the worker / the page's own socket | 96 to 167 ms / −19 to 25 ms |
| Handover: the leader's tab closed to the other holding the lock | 4 to 7 ms |
| ... to its worker ready, store open on the first try | 32 to 61 ms |
| The leader's renderer crashed to the other holding the lock / its worker ready | 333 to 397 / 368 to 437 ms |
| JS heap, leader's page / follower's page / a page with its own socket | 2.35 / 2.33 / 2.37 MB |
| JS heap, the worker | 0.59 to 0.60 MB |
| The core's linear memory at ready | 1.4 MB |

The socket now opens after the page is idle and the worker is up, about
a tenth of a second later than the page's own did; a member's pages show what they
loaded from the API meanwhile, and the first frame says what changed since.

### Known limits

- **A build without the core falls back.** Its shell names no worker, so
  no page asks for one, and each tab keeps its own socket.
- **A slow link waits for the core.** The leader's tabs have no realtime
  until the 390 KB arrive (once; it is cached as immutable after). After
  15 seconds the leader falls back and its tabs keep sockets of their own;
  the next page tries the worker again.
- **The 2,000 holds the server takes on one connection are shared by all
  the tabs now** (the core's `MAX_HOLDS`); a browser with many feeds open
  reaches it sooner than one tab did.
- **A list a tab stopped showing stays in the worker's `hello`**, as it
  stayed in a tab's own (`keepList` has no undo, and the protocol no message
  to stop a list); a tab that goes takes its lists with it.
- **Two handovers can't be told apart by order.** Messages of two senders
  on a channel may come in either order, so each worker has an id, and a
  tab ignores a `gone` of a worker other than the one it last heard from.
- **The store grows** with what the stream brings (notifications, `home`'s
  new entries) until 5.2 keeps and wipes it.

### For 5.2

- **Pages still read the API, not the store.** The store keeps what the
  stream says (cursor, badges, notifications, `home`'s new entries) but no
  page reads it, and `home` in the store holds only what arrived since the
  worker started: a feed's pages aren't kept (`keep`) yet, so the store's
  `home` has gaps until 5.2 keeps the first page with `fresh`.
- **Holds aren't in the store.** Tabs hold entities without their data, so
  the worker keeps the union in memory, takes only the cursor from the core
  and writes `hello` itself; the core's `Config::held` is `activity` while
  the app holds `conversation` too. 5.2, keeping pages, can let the core
  answer `hello` again, once it holds a conversation's data.
- **Wiping.** Sign-out closes the store; it doesn't remove it. 5.2 removes
  the account's directory on sign-out and on another account's sign-in.
- **A cold start says no cursor**, as a page's socket did, so a page isn't
  answered a day's catch-up (or a `reset`) on load; only a takeover says
  the stored one. Opening offline from the store will want the cursor said
  whenever the store's lists are shown.
- **Firefox and Safari** weren't run against the app's worker (only
  Chrome, in the browser check); the gate ran the same pieces in WebKit
  and Firefox in 5.0.
