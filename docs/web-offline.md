# The web app offline: the sync core in a worker (stage 5)

Stage 5 of the web client gives the web app a local store fed by
`POST /sync`. The store is the Rust sync core
([stage5-spike.md](stage5-spike.md)) compiled to WebAssembly, with SQLite on
OPFS, in a dedicated worker. This document
says how it is built and checked, and what the first slices build on.
Stage 5.0, 26 November 2026, is the groundwork: the build, the budget, CI,
and the browser gate. Stage 5.1, the same day, puts the worker behind the
app's realtime API: one socket for every tab of a member's browser, kept by
the worker of the tab that leads, which applies the stream to the store
("The worker", below). Stage 5.2, the same day, opens the app with no
network: the store keeps the home, the notifications and the inbox and what
the frame needs, a service worker keeps the shell and the build's files,
and signing out wipes both ("Opening offline", below). Stage 5.3, 27
November, keeps the writes a member makes offline in the store's outbox and
sends them, each once, when it can ("The outbox", below). Stage 5.4, 2
December, keeps an item's, a profile's, a group's and a conversation's page
in the store with the versions the stream checks them by, so Back and a
link back draw them at once with no request, and they open offline with
the writes waiting for them in place ("Pages from the store", below). Stage
5.5's first slice, 2 December, is the desktop app: the same web app from
the server, its worker on the core running natively on a file rather than
in wasm on OPFS ("Desktop", below, and [desktop.md](desktop.md)).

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

All five are members of the server's workspace, under `crates/`, so
`cargo test --workspace`, clippy, `cargo fmt` and `cargo deny` cover them.
None is a dependency of `bin/una`: `cargo tree -p una` (all features, all
targets) shows no SQLite, rusqlite, UniFFI or sqlite-wasm-rs.

| Crate | What it is |
|---|---|
| `una-sync-core` | The core: cursor, holds, lists, the outbox, behind a `Store` trait. No I/O, no clock, no C. Its tests read and write una-realtime's own `SyncRequest` and `SyncResponse`. |
| `una-sync-sqlite` | The store in SQLite (rusqlite 0.43, SQLite 3.54.1 bundled, without RUSTSEC-2026-0459). A file natively; a database in the `opfs-sahpool` pool in a browser. Opening it sets `synchronous = FULL` and refuses a store that didn't take it. |
| `una-sync-wasm` | `SyncStore` for a Web Worker (wasm-bindgen). Empty on anything but wasm32. `info()` says which SQLite it runs and how it flushes. |
| `una-sync-ffi` | The same calls through UniFFI for Swift and Kotlin. Its `uniffi-bindgen` binary writes the bindings (`build.sh`). |
| `una-sync-host` | The wasm store's calls by name, as JSON, over a SQLite file per account: what the desktop app answers the worker's calls with ([desktop.md](desktop.md)). |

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
them. Since 5.2: 395.8 KB (the script 3.4 KB, the glue 8.5, the wasm
383.8; 5.1's was 390.3). It is in none of
the first load, the takeover or the first view (43.5, 49.6 and 50.0 KB
since 5.2, 260 to 271 bytes over 5.1's: "Budgets", under "Opening offline").
The service worker, `sw.js`, has a line and a budget of its own, 8 KB
(`--sw-kb`): 2.7 KB. Lean measures 387.0 KB that way (KB of 1,024 bytes;
394,727 bytes at gzip -9, the spike's measure). Without the chunk in the
build the line says it isn't built; `--require-sync`, which CI passes, fails
then.

## What CI needs

The main workflow (`.github/workflows/ci.yml`) runs `sync-core` once—linting
the core on wasm32, running the store's checks in wasm, and uploading the
built `sync.js` and `sync_bg.wasm` artifact—and `web-app` injects that
prebuilt artifact via `scripts/build-sync-core.sh --prebuilt` before checking
the budgets. Building the chunk needs:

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
(a crashed or discarded tab: the browser check ends the leader's renderer
with `chrome://kill`, which posts nothing. Not with `Page.crash`: on CI's
Ubuntu runner the crashed renderer held the lock and its socket for over a
minute, its tab closed, most likely while the host's crash handler took
the process in; no Mac or Linux container here reproduced it).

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
nothing more, and the second read asks for no third. After the fix 40
`E2E_ONLY=sync` runs, 13 handovers each, missed none (load/results.md).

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
- ending the leader's renderer without a word hands over the same way;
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
- **The store grew** with what the stream brought (notifications, `home`'s
  new entries) until 5.2 bounded its lists and wiped it ("What the store
  keeps", "Wiping").

### For 5.2 (what 5.1 left, and where 5.2 took it)

- **Pages still read the API, not the store.** Online they still do; a
  page opened with no network reads the store ("Opening offline", below),
  and the pages' own GETs now fill it ("What the store keeps").
- **Holds aren't in the store.** Still so: the worker keeps the tabs' union
  in memory and writes `hello` itself, which the 5.1 handover runs prove;
  the core now holds `conversation` too (`Config::held`) and keeps the
  inbox, and its own holds go with the catch-up's `POST /sync`.
- **Wiping.** Done ("Wiping", below).
- **A cold start says no cursor.** Still so, so online pages are answered
  as before; a page drawn from the store says it, and a cold start catches
  the store up by itself ("The catch-up").
- **Firefox and Safari** still weren't run against the app's worker, nor
  the service worker (only Chrome, in the browser check).

## Opening offline (stage 5.2)

26 November 2026. A signed-in member who opened the app on this browser
online before opens the home, the notifications and the inbox with no
network: the frame, the page and its list are drawn from the account's
store at their final size, a calm line at the foot of the window says it
is what was saved and when, and once the network is back the stream brings
what changed meanwhile. Online, nothing a member sees changed: pages are
the network's and the API's as before, and the store is only written.

The frame, the page, its list and the line come in one task. Before the
app shows, the boot asks the service worker's cache for what the first
view draws (app/offline.tsx's `firstView`). That is the message renderer, the
route's lazy component and the member page's lazy screen there (the
messenger). A lazy component whose chunk has come draws in the same task
as what holds it; one still being fetched draws a task or more later,
after the frame has painted. So there is one lazy component for the member
page, in `pages/home.tsx`, for the home and every other path. Until 3
December 2026 the frame and the line painted first and the list 100 to
200 ms later on CI's runner. The browser check's "draws its list at once"
caught that.

### What the store keeps

The core keeps, for the profile it was opened for (`Config`,
`crates/una-sync-core`; the bound on a list is each host's, and the web
app's worker opens the store with 60, `SyncStore.open`'s `max_list`; the
spike's harness and the native hosts keep every entry):

| What | From | Bound |
|---|---|---|
| `home`: the home feed's activities, newest first | the home's layout page as it arrives (the shell's first answers or `GET /layout/resolve`): its feed's first page, `fresh`; then the stream's new entries | 60 entries |
| `notifications` | `GET /notifications` pages (the first `fresh`, older ones below); the stream's new ones (owned) | 60 |
| `inbox`: conversations | `GET /conversations` pages of the whole inbox (no filter, no search); the stream's conversations, held or not (owned since 5.2) | 60 |
| Documents, whole: `me` (without the CSRF token), `navigation`, `branding`, `languages`, `catalog` (the member's language), `page:/` (the home's layout page, its feed's items taken out, as they are on `home`), `saved` (when the store was last brought up to date) | the page, once a stream starts, and the home as it arrives | a fixed set of seven names (`Config::docs`), each at most 1 MiB (`MAX_DOC`); another name is refused |
| The cursor and the badges | the stream | – |

Older home pages ("Load more") aren't kept: the first page and what the
stream adds. A list past its bound loses its oldest entries at once, and
`prune` at each worker's start trims every list and forgets the entities no
list shows, so the store stays the size of what its lists show. Kept pages
reach the worker over the channel once the tab has joined it (after the
first paint); a page left sooner keeps nothing, and the next one reads its
own. A page drawn before the stream started (the member page, drawn in the
boot's own task once its chunk is in) hands its list and document to
`app/realtime.ts`. Realtime holds the newest of each until the stream
starts for the same profile, which keeps them.

**No hole in a kept list.** A list's new entries are those above the head
the server was told (the oldest any tab shows). When that head is newer
than the list's kept one, what lies between was never sent, and the core
starts the list over from what came (`apply_with`'s `told`), as on a `gap`.
So `home` is always one unbroken run from its newest.

### The catch-up

A first start still says no cursor in its `hello`, so the pages are
answered as before. Its store, though, may have last been brought up to
date yesterday: the worker keeps the socket's frames without their cursor
until it has caught the store up from the kept one with `POST /sync` (the
store's own holds and heads, at most ten rounds, sent with the session's
CSRF token, which the page hands the worker), applied as frames are and
seen by no tab; then it keeps the socket's cursor. It asks after the
socket's first frame, so the catch-up's answer is past it and nothing in
between is missed. It is tried once a socket opening: a catch-up that
fails (no network, a stale CSRF token's `403`) leaves the kept cursor where
it was, and the next opening or start tries again. A takeover, and a page
drawn from the store, say the kept cursor in `hello`, as 5.1's takeover
did.

### The page drawn from the store

`main.tsx` asks `GET /me` as before. When nothing answers (no network, or
no answer in the attempt's six seconds; an answer such as a `5xx` or a `429`
is the network's, and the page goes on as before) and this browser noted a
member for this session, it loads `app/offline.tsx`, which:

1. Checks the pointer (`una.offline` in local storage: the account, the
   profile, and a SHA-256 of the session's `una_csrf` cookie, which una-rs
   derives from the session): another session's cookie, or none, draws
   nothing. So does a store that isn't there.
2. Starts the stream as the worker's (`fromStore`): a tab that leads starts
   the worker at once, not after the first paint, and its worker asks
   `GET /me` before its socket opens and says the kept cursor.
3. Reads the store's kit (one JSON object the worker joins from the kept
   texts without parsing them) and draws it only when it is that account's
   and profile's, has the words and the navigation, and was saved within
   30 days (`MAX_AGE_MS`).
4. Gives the frame what the boot asks for: who is signed in, the
   languages and the catalog, the navigation, the branding, the badges;
   the home's page with `home` in its feed's place, through the same seam
   as the shell's first answers (`holdPage`); and the notifications' and
   the inbox's first pages (`app/kept.ts`), which their lists take instead
   of asking. The page is drawn once, from that.

What is drawn from the store is held at no version, so the first round
once the network is back sends every one of those activities and
conversations as the server has them, with media links that work (the
kept ones' signatures have expired). The notifications mark nothing read
while there is no network to say so.

**The line.** "You're offline. Showing what was saved at 21:48." (a date
on another day), with Try again (`button small ghost`), fixed at the foot
of the window above the phone's tab bar, so neither its coming nor its
going moves the page (`app/offline.css`, `web.offline.*` in en and ru).

**Back online.** The page asks `GET /me` when the browser goes online,
every five seconds while it says it is, and on Try again. When it answers
for the same person the line goes, the stream is asked for a round now, the
navigation and the catalog are read again and kept, and the home's page is
asked for again behind what is shown (its feed's new posts behind "N new
posts", as for a page this tab held), or, if the page opened was another,
the kept home is let go, so the home is the network's from then on; each
list's first frame reads its first page again (`covered`). Someone else's
session by then reloads the page; none shows the guests' view. The kept
notifications are drawn newest first, as the page sorts them.

Pages the store doesn't keep (an item, a profile, a thread) aren't drawn:
the service worker answers only the three, and a link to another inside the
app shows that page's failure with Try again.

### The service worker

`web/src/sync/sw.ts`, built by `web/scripts/build-sw.mjs` into
`dist/sw.js` inside `scripts/build-sync-core.sh` (so the release images,
which run that script, build it with no step of their own), named in
`.vite/sync-core.json` as `sw`, which una-web checks at start (it must be
the build's `sw.js`). A member's page registers it after the first paint
(`app/realtime.ts`, `updateViaCache: 'none'`), where the sync worker can
run; a guest never does.

- **What it keeps**, in one cache named by the build (`una-app-<id>`, an id
  of the shell, the file list and the sync worker's script): the bare shell
  (`/app-shell`), the sync worker's script, and every JS and CSS file of
  the build but Studio's, with the core's glue and wasm: 106 files, 1.75 MB
  (1.91 MB and 115 entries after the browser check's session, with what
  pages fetched since), fetched six at a time, so an install never asks the
  server for more at once than a browser's own page loads do. Files a page
  already has come from the browser's cache or the last build's cache. The
  worker takes over only once all are in; an install that fails leaves the
  last worker in place, and the next try goes on from what it kept.
- **Nothing of anyone.** It answers no `/api` request, keeps no page as the
  network answered it (a member's shell carries their first answers), and
  keeps only `200`s of this origin that aren't `private` or `no-store`. The
  shell is fetched without cookies and refused if it carries `una-first` or
  `una-page`. una-web answers `/app-shell` with the same bytes whatever
  cookie comes (`the_app_shell_is_the_same_for_everyone`). Per-account data
  lives only in the account's OPFS directory.
- **A page** is the network's (navigation preload, so it waits for no worker
  to start). Only when the network doesn't answer, and the path is `/`,
  `/notifications` or `/messages` and the kept shell's gate answers it, is it
  the kept shell. Sign-in, Studio, settings (security among them) and
  `/confirm` are never the kept shell: they are the network's or nothing. A
  page the network answered fetches the kept shell again behind it once the
  kept one is an hour old by its own `Date` (a gate list changed without a
  new build). Redirects are the server's (`/profiles/<id>` to
  `/people/<id>`, checked).
- **A hashed file** (`/assets/<name>`, no query) is the cache's, else the
  network's and then kept; **the sync worker's script** is the network's,
  else the kept copy, which keeps the policy it was answered with, so the
  core compiles offline.
- **A new build**: its `sw.js` differs, so the next page's check installs
  it; it takes over at once (`skipWaiting`, `clients.claim`) and deletes
  every other build's cache. A reload is then the new build's, online and
  offline.
- **The CSP needs no change.** `/sw.js` is served as the build's other top
  files are, `no-cache` with its `ETag` and the pages' policy, and
  `worker-src` falls back to `script-src 'self'`, which allows it
  (`the_service_workers_script_is_revalidated_under_the_pages_policy`).

Chrome logs "The service worker navigation preload request failed" on each
page the worker answers offline; it is Chrome's word on the emulated
offline, and the page is answered from the cache.

### Wiping

`app/local.ts`:

- **Signing out** (the account menu) removes the account's OPFS directory
  (`.una-sync-<account>`, retried for five seconds while the worker that
  held it lets go: the stream stops as `me()` goes in every tab, which ends
  the worker wherever it runs), every other account's, the service worker
  with its caches, the pointer, and what the settings menu knew of payments
  (`una.payments`). The account is noted first (`una.wipe`)
  and the note dropped once its directory is gone, so a removal that didn't
  finish (the tab closed, the worker held on) is done by the next page: a
  guest's page, or a leader before it starts its worker (`wipePending`).
- **Another account signing in**: every worker's start removes every other
  account's directory (`sweep`), so the next member's browser holds their
  store alone. The caches hold nothing account-specific, so they stay.
- **Another profile of the account**: the core wipes the store when it is
  opened for another owner (5.1), documents and all
  (`documents` in the conformance suite), and the pointer is written anew.
- **The session ending otherwise** (a `401`, a sign-out on another device)
  drops the pointer and the service worker, so nothing is drawn offline and
  a guest's pages are as they were; the directory stays for the same
  account's next sign-in, where 5.3's queued writes will wait. Another
  account's sign-in sweeps it.
- **A guest's page** with a service worker a session left unregisters it
  and deletes its caches (`frame.tsx`). The page stays that worker's until
  it leaves, so the worker keeps a file only while the build's cache is
  there: a chunk the page loads after (the view transitions' helper, asked
  for once the page is up) doesn't make it again.

### The browser check

`E2E_ONLY=offline` (`web/scripts/e2e-offline.mjs`; in the whole run after
sync's), as the other member and then the writer, who sign in once each.
"No network" is DevTools': `Network.emulateNetworkConditions` offline on
the tab, on each worker it starts (held at their start until they are
offline too) and on the service worker. It checks:

- a guest gets no service worker, no caches, no pointer, and nothing of a
  member drawn (in the whole run an earlier scenario left a store, ending its
  session by clearing its cookies: it stays, drawn for nobody);
- online, the member's page registers the service worker, whose cache has
  `/app-shell`, `/sync-worker.js` and `/assets/…` alone, the shell with no
  first answers, name or email; the store is in the account's directory;
- a page in a tab of its own (a cold start, its socket's cursor its own):
  its worker catches the store up from the kept cursor (`una-sync-caught`;
  a failure would be `una-sync-behind`, with why);
- under the service worker, `/profiles/<id>` is the server's redirect to
  `/people/<id>`;
- offline, each alone in its tab: the home, the notifications and the inbox
  are drawn from the store with the line, from the kept shell (no
  `una-first`), with no layout shift (e2e-layout.mjs's budget, 0.02), the
  list in the first paint's frame or the next;
- offline, `/sign-in` and `/settings/security` are the browser's error page,
  not the kept shell;
- back online, with the home (leading, its worker started from the store)
  and the inbox (joined to it) both open: a message sent meanwhile shows in
  the inbox from the stream, a post made meanwhile reaches the home (behind
  "N new posts"), the home's worker said the kept cursor (`resumed`), the
  member home says Connected, and the line goes from both;
- a page with another session's CSRF cookie draws nothing;
- a new build (a copy of `dist` with a marker in its shell, its `sw.js` built
  again, served by a server started on the same port in the run's place, by
  PID): a reload is the new build's and its worker takes over with its own
  cache, the old one gone; offline, a reload draws the new shell; then the
  run's build is put back;
- the first member's session ending without the app's sign-out (its
  cookies cleared) and the writer signing in: the first's directory is
  removed, the writer's is the only one and the pointer is theirs, and
  offline the writer's three pages are drawn from their store with nothing
  of the first's (the first's conversation the writer isn't in, the first's
  address);
- signing out in a tab that joined the worker of another tab removes the
  directory, the service worker, its caches and the pointer, with nothing
  left to retry (`una.wipe`);
- nothing refused or thrown in the tabs, their workers or the service
  worker.

`E2E_ONLY=sync` passes as before; its "the worker's script doesn't load"
case now bypasses the service worker, which would answer the script from
what it kept. The whole run's own page goes past the service worker too
(`Network.setBypassServiceWorker`), so what the other scenarios hold back,
fail or count (chunks, a cold cache in the layout check, the requests a
page makes) is the network's, as before there was one; the sync and offline
scenarios' tabs are under it.

### What it measured

Headless Chrome 158 on the M1 Max, ten `E2E_ONLY=offline` runs, ranges
(load/results.md), each page opened alone in its tab, times from its
navigation start:

| | |
|---|---:|
| Offline open to first contentful paint (home / notifications / inbox) | 96 to 120 / 80 to 112 / 88 to 128 ms |
| Offline open to the list drawn | 97 to 123 / 83 to 110 / 97 to 136 ms |
| ... of which the kit read (worker started, store opened, read) | 66 to 90 / 65 to 89 / 62 to 98 ms |
| Back online to the change made meanwhile shown | 77 to 162 ms (a message in the inbox, a post on the home) |
| A cold start catching the store up from the kept cursor (`POST /sync`) | 16 to 35 ms |
| The account's OPFS directory after the run's session | 364,616 to 372,808 bytes (413,776 in whole runs), most of it the pool's own files |
| The service worker's cache | 1,911,432 bytes |

### Budgets

First load 43.5 KB, takeover 49.6, first view 50.0: 260, 271 and 265 bytes
more than 5.1's 43.2, 49.3 and 49.7 (44,236 → 44,496, 50,491 → 50,762,
50,898 → 51,163 bytes as the server sends them; the entry chunk 7,256 →
7,523, the shared chunk 7 bytes smaller), all in modules the first load
already has: `main.tsx`'s lazy import of `app/offline.tsx`, which only an
unanswered `GET /me` asks for, and the wait for it before the error screen;
the setters a page drawn from the store gives the frame what it would have
asked for with (`adoptMe`, `adoptWords`, `adoptNavigation`); and
`frame.tsx`'s removal, on a guest's page, of a service worker a session left
and of a store a sign-out left. The service worker's registration is in realtime.ts, which loads for
members after the first paint. The sync worker's chunk is 395.8 KB (budget
420): its script 3.4 KB (the kit, the keeps and the catch-up), the wasm
383.8 (documents, trimming, pruning, `apply_with`), the glue 8.5. `sw.js` is
2.7 KB, with a line and a budget of its own (`--sw-kb`, 8).

### Known limits (5.2)

- **Three pages.** Only the home, the notifications and the inbox open
  offline; an item, a profile, a group or a thread don't, nor the home's
  older pages.
- **Reading only.** Nothing written offline is kept or sent later: that is
  5.3's outbox (built: "The outbox", below). Marking notifications read waits
  for the network.
- **The home's other blocks are as last kept**, the feed as the stream
  left it.
- **A session that ended where this browser didn't see it** (expired, or
  signed out on another device, while this one stayed offline) is still
  drawn offline, for up to 30 days from the last save: offline nothing can
  say it ended. The first answer once the network is back does, and the
  page becomes the guests' and drops the pointer.
- **The pointer is in local storage**: the account and profile ids and a
  digest of the CSRF cookie, nothing a page shows. It goes with the session
  (sign-out, a `401`) and is written anew at each stream's start.
- **Kept pages need a joined tab.** A page left before its tab joins the
  worker (the first fraction of a second) keeps nothing.
- **The data stays at rest after a session ends without a sign-out** (not
  drawn, the pointer gone), for 5.3's writes; it goes with the next sign-out
  or another account's sign-in.
- **Chrome only**, as in 5.1.

### For 5.3

- **The outbox in the core** can go into this worker as it is: the store is
  open whenever a member's tab is, a page drawn from the store has the
  worker started at once, and the channel has request and answer (`read`,
  `answer`) for a tab to ask the worker for its queue.
- **Waiting for sign-in** after an expired session: the store survives a
  `401` (only the pointer and the service worker go), so queued writes do
  too; an explicit sign-out removes them with everything else, so 5.3 must
  say, before signing out, that writes are waiting.
- **A refused write shown with its `code`** needs a page to show it on:
  offline that is one of the three pages above, or the line at the foot of
  the window.
- **`POST /sync` from the worker** now carries the session's CSRF token,
  which the outbox's writes need too; after a sign-in as the same account
  the token changes, and the worker must be told the new one (today a new
  worker starts with it).
- **A write made offline that the stream contradicts** (a reaction to a
  post since deleted): the catch-up's tombstones reach the store before the
  outbox sends, so 5.3 can drop a write to a gone entity.

## The outbox (stage 5.3)

27 November 2026. A member's writes that make sense made offline are kept in
the account's store, in the sync worker, and sent from there once the
network and the session allow: shown at once where they belong, in every
tab, after a reload and in a page opened offline, and replaced by the
server's version when it is accepted. Online a write looks as it did: sent at
once, its answer put in place by the page that made it, its toast the same.

### What waits and what doesn't

`web/src/sync/writes.ts` names them by method and path; the tab asks it
before it queues a write, and the worker asks again before it keeps one, so
a tab of another build can't queue anything else.

| Write | Route | Slot |
|---|---|---|
| A post: its words, a poll, files already uploaded | `POST /feed-posts` | – |
| A comment or a reply | `POST /content/{id}/comments` | – |
| A reaction, or taking it back | `PUT`, `DELETE /content/{id}/reaction` | `reaction:{id}` |
| A message | `POST /conversations/{id}/messages` | – |
| Notifications marked read | `POST /notifications/read` with `ids` | – |
| Following, unfollowing | `POST`, `DELETE /profiles/{id}/follow` | `follow:{id}` |

A later press of a slot replaces an unsent one (one reaction an item).

- **Uploads don't wait.** A file goes up as it is picked, which needs the
  network; a post or a message waits with the files it already has (their
  ids), and Attach is disabled offline. Keeping a file's bytes in OPFS until
  the network is back would be a store of its own, with its own bound.
- **"Mark all read" offline is the rows shown**, by their ids: sent later,
  "all" would mark ones the member never saw. Online it is "all", as before.
- **Everything else is sent at once or not at all**: `send` refuses it at
  once when the browser says it is offline (`offline`, "You're offline. This
  needs a connection."), and the controls of the offline pages disable
  themselves with the reason ("This needs a connection.", `app/online.ts`):
  saving an item, voting, reposting, an item's menu (editing, deleting,
  reporting), attaching a file in the composer and the messenger. None of the
  writes that wait asks for a recent confirmation (`confirmation_required`),
  and none is sent without a key.

### One API for pages

`queue` in `app/send.ts` takes a write and what the page keeps to draw it
(`meta`: a post's author and text, a message's text, files and reply), makes
its `Idempotency-Key` there, hands it to the worker and resolves once the
worker kept it (one commit). Its `first` says how the first try went:
accepted with the server's answer (online), kept for later (offline, or no
answer), or refused, which throws the problem as `send` does, so a composer
shows a field's refusal at the field as before (and dismisses the write).
Where no worker runs, or none answers in three seconds (a tab not joined
yet, a leader of another build), the page sends it itself with the same
key and keeps it among the entries while it does: the messenger's Not sent
and Try again are that, one behaviour with the worker's. Both paths use the
one key, and una-rs answers a key once per account, so a write the worker
kept after all and the page sent too is done once.

`app/outbox.ts` is what a tab knows of the outbox: the worker's whole queue
after every change (`writes` on the channel), with why it waits (`offline`,
`sign_in`), as entries pages draw (`app/outbox-model.ts`, pure):

- **a post** at the top of the home (and of the mix made of it) and of the
  timeline it goes to, as its card will be, with what became of it where the
  card's action row is (`member/feed.tsx`);
- **a comment** in its thread (`social/thread.tsx`), **a message** in its
  conversation (`messages/store.ts`), **a reaction** counted on its item's
  bar, **a follow** on the profile's header, **notifications** drawn read;
- **the calm line** at the foot of the window (`app/outbox-line.tsx`, loaded
  the first time there is a write to speak of): offline, how many changes
  will be sent once the network is back; after the session ended, that they
  will be sent after signing in; a reaction, a follow or a mark refused,
  unsure or a week old, with Discard (and Send again). It and the offline
  line share the foot: whichever comes while the other holds it is drawn
  above it (`data-above`, `app/offline.css`) and stays there until it goes,
  so neither one's going moves the other. Back online, the offline line can
  go first (the page's `GET /me` answers before the worker says nothing
  waits for the network); the outbox's line dropped into its place then,
  a shift of 0.021 on CI's slower runner.

The worker sends every answer to every tab with the queue (`answer`: the
key, the status and the server's text), before the entry goes from what is
drawn, so a page puts the server's version where the pending one was in the
same draw: no second copy, nothing moved. A post the composer is waiting on
is the composer's to put in place, with its transition; any other (sent
later, in another tab, after a reload) comes in through the feeds' store,
with none, at the top of what is shown and alone (`placeOwn`): what waits
behind "N new posts" stays there, as it would for a post the stream
brought.

### The worker's sender

`web/src/sync/pump.ts`, in the worker beside the socket:

- **Who it sends as.** Before its first write, and after any `401` or
  `403 csrf_failed`, it asks `GET /me` itself and goes on only for the
  account and profile the store is theirs, taking the CSRF token from that
  same answer. una-rs binds the token to the session, so a write can only
  run as the session `/me` answered for: never another account's, whatever
  the cookie became meanwhile. Another account signing in on the browser
  starts a worker of their own, which removes every other account's store
  first (`sweep`, as in 5.2): the first's queue is neither seen nor sent.
- **Nothing is tried offline** (`navigator.onLine`), so a write made offline
  isn't counted as tried; going online, the socket opening and a tab coming
  back to the front send what waits. Online with nothing answering (the
  server down, a `/me` or a write that got no answer), writes are said to
  wait as offline, not to be on their way.
- **In place, then by the core.** A try that gets no answer goes again at
  once, twice at most (half a second, a second), as `send` does, and so does
  a `409 idempotency_in_progress` or a `503` that says to come back within ten
  seconds; only then does the core say when it goes next (a second, doubling
  to five minutes, or the server's `Retry-After`).
- **The session ended**: a `401` (or `403 csrf_failed`) holds the write and
  the ones after it, and the line says they will be sent after signing in;
  the sign-in page says it too (`una.outbox` in local storage: "1", no
  content, no count, no account). When the page stops the stream for an
  ended session, the worker lets a write that is out settle first (two
  seconds at most), so its `401` is kept and the next session sends it.

### What the core does (`crates/una-sync-core`, outbox.rs)

- **The write being sent is in memory**, not a state written to the store:
  taking it is written in the same transaction as the enqueue (when nothing
  is ahead of it) or as the last write's settle (`enqueue_then_next`,
  `settle_then_next`). A write sent as it is made costs two commits, not
  three.
- **A key queued twice is one write** (a tab that heard no answer and asks
  again).
- **A week unsent is `expired`**, kept to show as not sent (5.2's core
  dropped it), sent again only when the member asks (`resend`).
- **A key protects a resend only where the server keeps it.** una-rs keeps
  an `Idempotency-Key` a week for the account that sent it, bound to the
  profile it acted as, whichever session sends it again
  (`crates/una-kernel/src/idempotency.rs`; since 1 December 2026, a day per
  session before). A write that may have run (tried, and no answer said it
  didn't: nothing answered, a gateway's `502` or `504`, a host stopped while
  it was out, a `409` still running) is sent again by itself as the same
  account and profile it was first tried as (the worker names them,
  `keysOf` in `sync/pump.ts`; the store is theirs anyway) and within
  `KEY_KEPT` of that try: a week less an hour, so after a new sign-in, the
  next day or six days later it goes by itself, with its key, and una-rs
  answers it once. Past that, or when una-rs answers that the key was first
  sent as another profile (`422 idempotency_key_other_profile`: a profile
  switch that raced the write), it is `unsure`: drawn as "May not have been
  sent" with Send again and Discard, for the member to say. A write a week
  old is `expired` first, whatever its key: one tried an hour or more after
  it was made reaches its week before its key's. A write that got a `401`, a
  `429`, a `500` or a `503` didn't run, and goes in the next session by
  itself. A write a store kept before this (tried under a session's digest)
  and that may have run is `unsure` once: its record may be the session's.
- **The store's schema is 2**: the outbox keeps what draws a write (`meta`),
  and whose keys it was first tried with and when. A 5.2 store (schema 1, no
  write ever queued) is brought to 2 in place at open. The FFI host has the
  same calls (`enqueue` with `meta`, `next_write` naming the account and
  profile, `writes`, `dismiss`, `resend`).

### Signing out, another profile

Signing out deletes the account's store, the outbox with it, and another
profile's store is another owner's, which the core wipes: both ask first
while writes wait ("1 change hasn't been sent", the app's own dialog,
`frame/unsent.tsx`, Cancel focused), wherever the app signs out or switches
(`app/auth.ts`). A refused write isn't counted: it won't be sent.

**A profile switch holds the outbox.** The session's CSRF token stays the
same as it acts as another profile (`PUT /me/active-profile`), so a write
the worker sent after the switch would run as the new profile. Before the
switch the tab asks the worker to hold (`hold` on the channel: nothing new
goes, for fifteen seconds at most or until released) and to say whether a
write is still out; while one is, unanswered, the switch is refused ("A
change is still on its way. Try again in a moment.", `outbox_busy`) and the
outbox goes on. A tab whose worker is still booting (as right after another
switch) holds at once and hands the hold over as it joins. After a hold the
worker asks `GET /me` again before anything goes, which names the profile
the session acts as by then.

### Writes to what is gone

A write to an item deleted meanwhile is the server's to refuse: its `404`
is drawn where the write was made, with Discard, rather than dropped
silently when the catch-up's tombstone arrives. Nothing in the store says
which entity a queued write is about, and the server's answer says it as
well.

### View transitions

A post kept for later comes in at the top of its feed as a new one does
(`same list`, the composer closed); the server's card takes its place with
no transition, as anything the stream brings does
([web-transitions.md](web-transitions.md), "Lists"). `E2E_ONLY=transitions`
checks both, dropping the post's first tries so it is kept. A comment, a
message and a reaction appear as they did before there was an outbox.

### The browser check

`E2E_ONLY=outbox` (`web/scripts/e2e-outbox.mjs`; in the whole run after
offline's), as the other member and the writer, in tabs of the run's Chrome
with DevTools' "no network" on the tabs and their workers, and `Fetch` on
the leader's worker to hold or drop its requests:

- offline, a post (the home's composer), a reaction (a card of the home), a
  comment (an item's thread) and a message (a conversation) each show at
  once, marked as waiting; the line says 4 changes will be sent;
- saving an item and attaching a file are disabled offline, with the
  reason;
- another tab shows the pending post and the reaction; the home reloaded
  offline still has them, and the line its four;
- a notification that came by the stream, seen offline on the notifications
  page (drawn from the store), is marked read, drawn read when the page is
  opened again, and a follow on a profile is drawn as made: the line counts
  six;
- back online each is sent once (one post, one comment, one message, the
  reaction, counted through the API), the notification is read and the
  follow made on the server, and the marks go in every tab;
- the offline line going first (the leader's worker held at a pause as
  the network comes back) moves nothing: the outbox's line, drawn above it,
  stays where it was until it goes;
- the server's post takes the pending card's place with no layout shift
  (the home in front and painting; a shift put there on purpose is seen);
- a message held at its answer (the server has it) while its worker's tab
  closes: the next worker sends it again with the same key, stored and
  shown once; a message whose answer is dropped after the server had it:
  sent again with the same key, once;
- a message refused once back online (4,100 characters) says "This is too
  long." under its bubble, and Discard takes it away;
- online with nothing answering (the worker's requests refused), a message
  says it waits, not "Sending", and Try again sends it once the server
  answers;
- the session ending (every session but the check's own revoked) sends
  nothing, the sign-in page says the changes wait, and signing in again
  sends the comment, once;
- a comment whose answer is held after the server had it, its tab (and
  worker) closed, the session ended and the same member signed in again:
  the next worker sends it again by itself with its key, una-rs answers
  with the kept answer (`Idempotent-Replayed`), it is stored once, and
  nothing shows "May not have been sent";
- a tab where no worker runs sends a message itself, once;
- another account signing in on the browser sees nothing of the first's
  queued post, and nothing of it is sent;
- with a post held on its way (no answer yet), acting as another profile
  asks first, is refused while the post is out, and the post is the
  profile's it was made as: nothing posted as the organization;
- signing out with a reaction held on its way asks first ("1 change hasn't
  been sent"); Cancel stays signed in; signing out anyway removes the store;
- nothing refused or thrown in the tabs or their workers.

The whole run's own interception reaches the worker's requests too
(`Fetch` on every worker of the page, each paused request answered in the
session it paused in), and the worker's writes count as the page's in the
requests a check counts: the composer's and the messenger's checks of a lost
answer, a refusal and a held comment run on the outbox unchanged.

### What it measured

Headless Chrome 158 on the M1 Max. Ten `E2E_ONLY=outbox` runs, offline, from the
press to the pending item drawn, timed in the page (ranges over the runs):

| | |
|---|---:|
| A post (the composer's submit to its pending card) | 8.1 to 11.6 ms |
| A reaction (counted on the bar) | 0.5 to 0.7 ms |
| A comment (in its thread) | 5.0 to 18.2 ms (5.0 to 10.6 in nine of ten) |
| A message (in its conversation) | 3.4 to 8.3 ms |
| Layout shift on the home as the server's post takes the pending card's place | 0 in every run (the home in front, a shift put there on purpose seen) |

The core's 100 writes in the worker under FULL (`RUNS=5 node
web/spike/measure.mjs lean`, medians): 496.5 ms before (three commits a
write), 328.6 ms after for 100 queued then sent, 331.6 ms for 100 sent as
each is made (two commits a write). load/results.md has the runs.

### Budgets

First load 43.6 KB, takeover 49.8, first view 50.2 in the last build (49.7
and 50.1 in others: the hashed chunk names the entry carries move them by a
few bytes). What the first load gained is a few dozen bytes (`notify` saying
nothing for a dismissed problem, and the outbox's note dropped at sign-out);
the takeover has 0.2 to 0.3 KB of room. The outbox's code for
pages is in chunks members load after the first paint (`app/outbox.ts` with
`app/send.ts` and `app/realtime.ts`); the line and the sign-out question
load when needed. The sync worker's chunk is 402.6 KB of 420: its script
5.8 KB (the sender and the rules), the wasm 387.9 (the outbox's new calls),
the glue 8.9.

### Known limits (5.3)

- ~~**A key a day, per session.**~~ Since 1 December 2026 una-rs keeps a
  key a week per account, and a write that may have run goes by itself
  after a new sign-in of the same account and profile, for a week less an
  hour from its first try ("What the core does", above).
- **A tab closed while a write is out** leaves the server holding its key
  for a minute (twice `http.request_timeout_ms`, a minute at least): the
  next worker's resend answers `409` until then, and goes once it has. A
  server that died after the write committed and before it stored the
  answer runs it again then: the one way a key's write is done twice.
- **Writes are sent one at a time, in order**: a queue of a hundred after a
  day offline takes a hundred round trips.
- **No tab without a worker keeps a write across a reload**: the page's own
  sending is in memory, as before.
- **The item, profile and thread pages aren't drawn offline** (5.2's three
  pages only): a comment or a message made there before the network went is
  kept and sent, but after a reload offline it is seen only in the line's
  count until 5.4.
- **Chrome only**, as before.

### For 5.4

- **Pages read the store.** The outbox's entries are drawn over what the
  page read from the API; with items, profiles, groups and conversations in
  the store, a pending comment or message is drawn in its thread after a
  reload offline too, and the server's version replaces it in the store
  rather than in each page.
- **What a write is about** (the item, the conversation) could be kept with
  it, so a tombstone in the catch-up marks the write void before it is sent.
- **Back without a refetch** needs the store's versions to say a held page is
  current; the outbox's entries already reach every tab without asking.

## Pages from the store (stage 5.4)

2 December 2026. The store keeps, besides 5.2's three lists, the pages a
member opened: an item's (with its first page of comments), a profile's
(its header, its timeline's first page and its connections), a group's
(its header and first page) and a conversation's newest messages. Each is
kept as the API answered it, at a version the change stream checks it by,
so a page drawn from it is put right by the stream without the page asking.

### Views

What a page is made of isn't one entity: it is one of the API's answers. So
the server holds these as **views** ([sync-design.md](sync-design.md),
section 2, "Views"), each named by what it is about:

| View | The API's answer | Named by | Bound in the store |
|---|---|---|---|
| `page` | `GET /layout/resolve?platform=web&path=…`, carrying `version` | the item's, the profile's or the group's id | 20, the most recently kept first |
| `messages` | `GET /conversations/{id}/messages?limit=30` | the conversation | 20 |
| `connections` | `GET /profiles/{id}/connections` | the profile | 20 |

Each is at most 512 KiB (`MAX_VIEW`; a page with a feed of twenty
activities is about a tenth of it), on a list of its own (`view:<type>`),
so the store holds at most 60 views, 30 MiB at the very most and a few
hundred KB in practice. A view carries no time of its own: a page opened
offline is drawn only from a store saved within 5.2's 30 days (the kit's
`saved`), but a view in it may be older than that save, as only a page
showing it or a leader's catch-up checks it again. A view past its list's bound is forgotten at once, and
`prune` at each worker's start keeps the lists at their bounds. The types
the store holds are the server's: `una_sync_core::HELD` is checked against
the document's `x-una-sync-types` by a test of the core
(`held_are_the_servers_sync_types`), and the worker and the native hosts
take it from the core (`Config::default`); no host lists them again.

- **Version.** A digest of the answer with what changes on every read left
  out (a signed file link's expiry and signature, view counts). A page
  carries it (`ResolvedPage.version`); messages and connections don't, so
  what a page read is kept at `""`, and the first check sends the server's
  copy once, at its version.
- **Checked when shown, never pushed.** A page shown holds its view at the
  version kept (`app/views.ts` `holdView`): the server asks the same GET
  again, as the member, and answers only when it differs, or with the
  view's tombstone (a `403`, `404` or `410`; for a page, also its own
  item, profile or group block refusing them). A view isn't pushed while
  shown: the page's own parts (its activities, the thread, the messenger's
  hints) keep it current as before, and re-rendering whole pages for
  everyone holding them at every reaction would cost a page a viewer. The
  catch-up at a worker's start holds every kept view too, so what went
  while no page showed it is checked then.
- **Put in place.** A newer page whose blocks are the same is put in place:
  its feeds take what is new behind "N new posts", its item view the new
  answer, its thread the new comments as its own reading would (below the
  reader, or behind "Show n new comments"), and a group's or a profile's
  header the group or the profile as it is now, so that a name, a picture or
  somebody joining closes nothing that is open on the page. A page whose
  other blocks changed is drawn anew, as stage 4's `revalidate` did, but not
  while the profile or the group is edited on it or its cover is being
  changed: once that is over. A newer messages
  page is merged in as a page read again would be; connections replace the
  header's.
- **Tab and store.** `app/views.ts` keeps them in the tab's memory too (20
  of each), for Back; the worker keeps them in the account's store (`keep`
  with a view, `read` with one) for another tab, a reload and a page opened
  offline. `member/views-model.ts` (pure, tested in `test-sync.mjs`) says
  which pages are views (`subjectOf`), whether a kept page is the one at an
  address (`pageIs`), and what is put in place (`shape`).

### Drawing from the store

- **Back** to a page this tab showed draws it from the tab's copy, as stage
  4 did, and holds its view: the stream says what changed since. A
  profile's connections and a conversation's messages, which Back asked
  for again, are views now: no request.
- **A link** to a page this tab doesn't hold reads the store's copy first
  (`fromStore` in `member/page.tsx`, at most 100 ms; a read is a few
  milliseconds once the tab has joined the worker), draws it through
  `arrive` as a held page is (its view transition starts with the draw, and
  no placeholder is shown), and holds it; with none, it asks the network as
  before. A conversation opened at its read marker (it has unread
  messages) reads around the marker as before, online: what came since the
  kept copy is what is unread, and only the server's answer says where the
  line goes. Offline the kept page serves, the line above the first unread
  it has.
- **Only what the stream can check.** Outside a page opened offline, a kept
  copy is drawn only while the stream is live (it checks the copy as soon as
  it is held); with the stream down (the server gone, a socket still
  connecting, the network lost after the page opened, which no line says) a
  page is asked for as before, and fails as before, rather than drawn from a
  copy nothing checks (`drawable` in `app/views.ts`). Online, a copy whose signed
  file links have stopped working (they last an hour, `media.url_ttl_secs`,
  and a view's version leaves their expiry out) isn't drawn either: the page
  asks for itself anew (`linksExpire` in `member/views-model.ts`). Offline
  the copy is drawn as it is, under the line, its pictures as 5.2's are.
- **Nothing moves once drawn.** What the stream brings after the draw goes
  in place as above.
- **Where the worker can't run** (no OPFS, a build without the core) nothing
  is kept, and pages are drawn as in stage 4: Back from the tab's memory, a
  link to a held page asking again behind it.

### Offline

The service worker draws the kept shell, with no network, for a kept page's
address too (`/<segment>/<id>`, an id of digits: an item's, a profile's, a
group's, a conversation; never a path of the app's own pages, whose second
segment is a word; `sw-rules.ts`). The page reads its view from the store
(four seconds at most, there being no other way) and draws it under the
offline line; a conversation opened offline takes its row from the kept
inbox. The outbox's writes are drawn in place as online: a pending comment
in its item's thread, a pending message in its conversation. A page never
opened here says so plainly ("Not saved on this device", with Try again;
`web.offline.unsaved.*`, en and ru) rather than a network error.

### Writes to what is gone, again

5.3 left a write to a deleted item for the server to refuse. Now each write
says what it is about (`about`: the item of `/content/{id}/…`, the
conversation of `/conversations/{id}/…`, the profile of `/profiles/{id}/…`,
read from its path by the core, `una_sync_core::about`; no schema change),
and a tombstone for that id, applied in the same transaction, makes every
write about it that hasn't gone out **void** (`WriteState::Void`): kept to
show, never sent. The write being sent settles as the server answers it. A
tombstone also takes out whatever else is kept of the same thing (a
conversation's messages with it, a profile's connections with its page). An
item's deletion reaches the store through its activity's tombstone, in
every tab that held the activity and read the item's page or has a write
about it waiting: the tab holds the item's page again at no version for a
few seconds (`recheckView`, from `member/store.ts`, eight at a time at most:
a block takes a feed's worth of cards away at once), so the server answers
the page's own tombstone, and the store does the rest. A void write is
spoken of by the outbox's line at the foot of the window ("A change wasn't
sent: what it was for is no longer there.", with Discard), whatever its
kind, since the page it was made on no longer draws it; where its place is
still drawn (a comment's thread, a message's conversation) it says "Not
sent: it's no longer there", with Discard.

**Edit on a refused post**, as on a refused message: its words, audience
and poll go back into the composer of the place it was written for, as that
place's draft, the pending card goes, and the composer opens with it (the
browser check refuses a poll of one option and edits it). Its attachments
don't go back (a draft keeps none: una-rs deletes an upload not attached in
time), and where no composer for that place is on the page (a post into a
group, refused while the home is shown) the draft waits for that place's
composer.

### Privacy

- A tombstone or a lost access takes the kept copy out of the store at once
  (the core, in the frame's transaction) and out of every tab's memory
  (`app/views.ts` hears every frame, whether or not that tab held it); a
  profile that blocks the member is answered its restricted copy, which
  replaces the kept one.
- The store is one per account and owned by the profile acting (5.1):
  another profile of the account finds it wiped, views and all, and a tab's
  memory forgets its views when a stream starts for someone else
  (`onWho` in `app/realtime.ts`). The browser
  check opens the first profile's pages offline as the second and sees
  nothing of them.
- Signing out and another account signing in wipe as in 5.2.

### On the server

A view is checked by its GET in the process (`una_realtime::ViewSync`),
which reads the primary as every source reads what it compares
(`una_kernel::http::ReadsPrimary` on the request, which the API's router
honours for a GET, and the layout's block GETs pass on): a replica that is
behind would answer "unchanged", and nothing checks a view again until it is
shown again. Each check costs what its GET costs: a page's resolve (its
blocks' GETs), the messages' or connections' query. A page is checked when
it is shown (Back, a link, a hold at `hello` or a `sync`), and at a worker's
catch-up for every kept view (at most 60); never while it is shown. Rounds
over held items are batched for many connections: one holding more than 64
views of a type there has its first 64 checked, and nobody else's round
fails for it (a `hello` or `POST /sync` over the cap is refused to that
client alone). A check
reads attachments and link previews past the copies in memory too, which
hear of a change a moment after it: two queries more for each list of items
on the page (a post's page takes 18 where it took 16, a profile's 21 where
it took 17). Neither the time a check takes the server nor the catch-up's with
sixty views was measured. `ReadsPrimary` has no test of its own (it needs a
replica), and Studio's page preview, whose blocks are filled for a POST,
reads the primary now too.

### Tabs of two builds

The channel's messages kept their version (`una-sync-v1`): what 5.4 added
is ignored by a tab or a worker of 5.3 (a `keep` of a view, a `read` of
one, which an older worker answers with nothing), so a page of the new
build whose leader is of the old one keeps nothing and draws from the
network as before, until the old tab goes.

### Found on the way: a follower's join raced its own lock

A tab joining a worker holds a Web Lock of its own, which the worker asks
for to learn when the tab goes. The tab posted its `join` on the channel as
soon as it asked for its lock, and the two travel apart: the browser check
saw a follower that joined at its load have its join reach the leader's
worker before its lock request, so the worker got the lock at once, took
the tab for gone, and ignored its holds from then on (nothing that tab
showed changed by the stream until the next leader). A tab now joins only
once its lock is held (`app/shared.ts`).

The whole run also met a `500` once: a message sent through the API just
after the messenger posted its read marker (`deadlock detected`). A read
marker in a direct conversation takes the reader's member row and then the
other's; a message takes every member's row. Both now take the live members'
rows in one order first (`lock_members`, by profile; a read marker in a
group, which writes its own row alone, takes none), so the two wait for each
other rather than deadlock. This is the likeliest cause, not a proven one: a
test sends and reads together thirty times, and it passes without the fix
too (the timing is the browser's).

### The browser check

`E2E_ONLY=store` (`web/scripts/e2e-store.mjs`; in the whole run after
outbox's), as the other member, in tabs of the run's Chrome over a
browser-level connection:

- Back to an item, a profile, a group and a conversation makes no request,
  draws in the one view transition Back starts (a few ms here; in the
  emulated Linux Chrome of CI's runs a first Back can take a few hundred, and
  is then a plain swap, as the transitions' check allows past `READY_MS`);
- after a reload, a link to each draws it from the store (no API request;
  the conversation asks for no messages);
- a comment made elsewhere while the item was left, and a message the
  member sent from another device while the conversation was, come with
  Back from the stream, with no request for the page, its comments or the
  messages;
- offline, the four pages open from the store under the offline line, a
  comment and a message written offline in place, with no layout shift; a
  page never opened says it needs a connection; back online both are sent
  once;
- an item deleted elsewhere (a comment on it held in the outbox meanwhile)
  is no longer available in every tab showing it, the comment is void,
  drawn so, and never sent, and a tab opened offline finds nothing kept of
  it;
- acting as another profile of the account, nothing kept for the first is
  drawn offline;
- nothing refused or thrown in the tabs or their workers.

`MEASURE=1` prints only the numbers below, which is how those before 5.4
were taken (on 3dd0c33dc).

### What it measured

Headless Chrome 158 on the M1 Max, three `MEASURE=1` runs before (on
3dd0c33dc) and after, ranges (load/results.md has the tables):

| | Before | After |
|---|---|---|
| Back to an item / a group | no request, 7–9 / 4–11 ms | no request, 7–8 / 5–7 ms |
| Back to a profile | `/connections`, 22–25 ms | no request, 4–8 ms |
| Back to a conversation | `/messages`, 18–23 ms, 0.8 KB | no request, 10–13 ms |
| A link after a reload to an item / a profile / a group | `/layout/resolve` (and `/connections`), 31–77 ms | no API request, 17–27 ms |
| A link after a reload to a conversation | four API requests, 28–70 ms | three (no `/messages`), 23–36 ms |

### Budgets

Nothing in the first load or the takeover: their chunks have the same bytes
before and after (44,923, 51,195 and 51,575 B as sent in the last build,
against 44,911, 51,184 and 51,563 on 3dd0c33dc built here: 5 bytes left
under the takeover's 51,200; the difference is the gzip of the
hashed chunk names the entry carries). The pages' part is in the member's
chunk and those loaded with it (`app/views.ts`, `member/views-model.ts`),
`app/shared.ts` and `realtime.ts` (after sign-in), `app/transition.ts`
(`settled`) and the worker. The sync worker's chunk is 406.1 KB of 420
(402.6 in 5.3): script 5.9, wasm 391.1, glue 9.2. `sw.js` is 2.9 KB of 8.

### Known limits (5.4)

- **A kept page no page shows isn't checked until shown or at the next
  catch-up.** Views aren't pushed, and the worker's socket holds only what
  the tabs show: an item deleted (or an audience narrowed, a group gone
  private) while its kept page is shown nowhere stays in the store until a
  page shows it again (online it is drawn, then the stream's tombstone says
  "No longer available" a round trip later) or the next leader's catch-up
  checks every kept view. Offline it is drawn as kept. An item that a feed
  of any tab shows is the exception: its activity's tombstone has every tab
  ask for its page's tombstone at once. This is accepted (decided 2 Dec
  2026): offline pages sit under the offline line with the time of the
  save, and holding every kept view at each `hello`, or pushing views on
  change, costs the server more than the stale copy costs the viewer.
- **A shown page isn't pushed.** While shown, a page is as current as stage
  4 made it (its activities and thread live; an item of a kind no feed
  shows as an activity, a profile's or a group's header, as loaded); what
  changed comes with the next showing.
- **Each check is a page's resolve on the server**, once a showing (and at
  a `hello` or `sync` for every page shown, and at a catch-up for every
  kept one, sixty at most). Back to an item or a group asked for nothing
  before either; the server now resolves the page to say it is current.
- **Messages and connections are kept at no version** the first time: the
  first check sends them whole once (a few hundred bytes to a few KB).
- **Edits and reactions to older messages** (past the newest 30) aren't in
  the view; the messenger's hints and its reading pages bring them, as
  before.
- **Chrome only**, as before.

### For 5.5 (Tauri, then Swift and Kotlin)

- The native hosts get the same calls (`keep_view`, `view`, `about` on each
  write, the `void` state) through UniFFI; their screens read views from the
  store by the same names, and hold them through the core's own `request`,
  which lists every kept view.
- `una_sync_core::HELD` and `VIEWS` are the lists; a native client's
  generated types should be checked against them as the web's are
  (`test-sync.mjs`).
- Pushing views (watching a page's subject) would make a kept page current
  without showing it, at a page's resolve per holder per change; a
  per-type source (a profile's, a group's header, a thread's first page)
  would cost a few queries for all holders, as activities do. Which is a
  decision for then.

## Desktop (stage 5.5)

2 December 2026. [desktop.md](desktop.md) has all of it: how to build and
run the app, the decisions, the checks and what is left for Swift and
Kotlin. In short:

- **The app shows the server's own pages** (`desktop/`, Tauri 2, outside the
  cargo workspace): the bundle is the server's build, the session its cookie
  in the system web view's store, and this document's service worker opens
  it offline at launch, under 5.2's rules.
- **The store is the seam.** `sync/worker.ts` and `sync/pump.ts` await every
  call of their store; in a browser it is the wasm core, which answers at
  once, and in the app (`Start.native`) the app's native core
  (`crates/una-sync-host` over a SQLite file per account in the app's data
  directory, under FULL), whose calls the leader's page relays one at a time
  (`app/shared.ts`, `nativeRelay`). The worker, the hub, the sender and the
  catch-up are this document's, unchanged, in both.
- **Wiping** goes through the app there (`app/local.ts`): the sweep, the
  sign-out's removal and the offline page's check reach its stores.
- **Checked**: the host's calls (Rust), the app's commands through Tauri's
  IPC and access control (only the server's origin), the seam in Node
  (`scripts/test-desktop.mjs`, in `npm test`), a run of the real app
  (`desktop/drive.mjs`: sign-in, the stream, launching offline, a write sent
  once on reconnect, wiping), and this document's browser check.
