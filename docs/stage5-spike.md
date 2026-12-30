# Stage 5 spike: the sync core in Rust, or TanStack DB

> **Status:** a record of the choice. The Rust core was chosen and built; [web-offline.md](web-offline.md) says how it is.

Stage 5 of the web client (offline) gives the web app a local store
fed by `POST /sync`. It left one decision open: the Rust sync core in
WebAssembly, one implementation shared with Tauri and with Swift and Kotlin
through UniFFI, estimated at 150 to 400 KB gzipped with SQLite on OPFS; or
TanStack DB in TypeScript, with the sync logic written again for each native
app. This spike built the first and a prototype of the second, and measured
both in Chrome. Branch `stage5-sync-spike`, 25 November 2026.

The user took the recommendation on 25 and 26 November 2026 and answered
the open questions (below). Stage 5.0, 26 November, moved the server to
sqlx 0.9.1 and the store and bindings into its workspace, set
`synchronous = FULL`, added the worker's build and budget
([web-offline.md](web-offline.md)), and ran the browser gate ("The browser
gate", below). Paths here are as they are after 5.0.

**The answer: the Rust core, for the one implementation more than for
speed.** The same crate ran in a browser worker on OPFS, natively, and from
Swift, and it built for iOS and Android. With SQLite built lean it is 393 KB
gzipped, inside the estimate but at its top. A build that only drops
sqlite-wasm-rs's extras is 417 KB, just over it.

In the browser it applies a day's changes twice as fast as TanStack DB fed
the way server data should be, and reopens to the first page in 24 ms
against 59. TanStack DB has to read every row into memory before it is
ready, and the core doesn't.

The costs:

- about 300 KB more download than TanStack DB;
- an outbox that is slower per write;
- a Rust build in the web app's CI;
- coordinating tabs, which the spike found it must do itself.

## What was built

- **`crates/una-sync-core`**, a workspace member that `bin/una` doesn't depend
  on. The core does no I/O and reads no clock: the host sends what
  `SyncCore::request` (or `hello`) makes, hands back what the server answered
  to `apply` (or `apply_frame`), sends the writes `next_write` gives it and
  says how each went with `settle`, and passes the time and each write's
  `Idempotency-Key`. It keeps:
  - the cursor; held entities with their versions (the 2,000 most recently
    kept, the server's `MAX_HOLDS`); lists in order with their heads (`home`);
    lists the viewer owns (`notification` on `notifications`); badges.
    Changes, tombstones, list entries, badges and the cursor are applied in
    one transaction, so the cursor kept never runs ahead of what is kept. A
    repeat at the same version changes nothing, `gap` starts a list over,
    `reset` clears lists and keeps the holds, and another owner wipes the
    store.
  - an outbox, sent in order, one at a time. Nothing answered, 5xx, 429 and
    409 `idempotency_in_progress` are tried again with the same key, after
    `Retry-After` or a wait that doubles from a second to five minutes;
    `online` cuts the wait. 401 waits for sign-in, and so do the writes after
    it. Any other refusal is kept with its status and `code` to show, and
    holds nothing up. A write to a slot (an item's reaction) replaces the one
    waiting there if that one was never sent; the replacement has its own
    key. A write left in flight when the host stopped goes again with its key.
    A week-old write is dropped. Sign-in and the `x-una-secret` routes
    (`send.ts`'s `UNKEYED`) are refused.
  - storage behind a `Store` trait, with `MemoryStore` here and a
    conformance suite (`conformance::run`) that every store runs. The tests
    run it on `MemoryStore`, and they read and write una-realtime's own
    `SyncRequest` and `SyncResponse` (the server refuses fields it doesn't
    know), so the wire can't drift without a failing test.
- **The hosts**, built in the spike as a workspace of its own under
  `crates/una-sync-core/hosts` and moved by 5.0 into the server's workspace
  (below):
  - `crates/una-sync-sqlite`: the store in SQLite (rusqlite 0.43, SQLite
    3.54.1). It passes the same suite natively and in wasm, keeps a file
    across opens, and has `examples/bench.rs`.
  - `crates/una-sync-wasm`: `SyncStore` for a Web Worker (wasm-bindgen), on
    OPFS through sqlite-wasm-vfs's `opfs-sahpool`. Its methods take and
    answer JSON strings. `build.sh` builds four variants with
    `scripts/build-sync-core.sh` and runs the suite in wasm (under node,
    through wasm-bindgen's test runner) on the two smaller SQLite builds.
  - `crates/una-sync-ffi`: the same calls through UniFFI 0.32, over a SQLite
    file; the library a Tauri app links. `build.sh` builds it for macOS,
    the iOS simulator and Android arm64, writes the Swift and Kotlin
    bindings, and builds and runs `smoke.swift`, which calls the core from
    Swift.
- **`web/spike`**, outside the app: `tsconfig.json` includes only `src`,
  Vite builds from `index.html`, and `check-build.mjs` and `controls.mjs`
  walk `src`, so nothing here reaches a bundle or a budget.
  - `sync/`: the worker harness for the Rust core.
  - `tanstack/`: the same flow on TanStack DB 1.0.0-rc.1.5 and
    `@tanstack/offline-transactions` 1.2.1, with its own `package.json`.
    Removed on 28 December 2026, the Rust core having been chosen;
    [the last commit that had it](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/web/spike/tanstack) keeps it.
  - `fixture.mjs` (the data), `measure.mjs`, `tabs.mjs`, and the static
    server and Chrome driver they share.

### Where it lives

Since 5.0 all four crates are in the server's workspace, with one lockfile
([web-offline.md](web-offline.md), "The crates"): the server is on sqlx
0.9.1, `deny.toml` allows UniFFI's eight crates and ignores
RUSTSEC-2026-0374 for the bindings generator alone, the two binding crates
deny `unsafe` rather than forbid it, and the size and native profiles are
the workspace's `wasm` and `ffi`. `cargo tree -p una` shows none of them.

In the spike the core alone was in the server's workspace, so
`cargo test --workspace`, clippy and `cargo deny` covered it and its wire
test could use una-realtime. SQLite and the bindings couldn't be, then:

- `cargo deny` fails on the rusqlite line that shares sqlx's lockfile.
  sqlx 0.9.0 locks libsqlite3-sys 0.37, and `links = "sqlite3"` allows one
  version per lockfile, so the workspace can only take rusqlite 0.39. That
  bundles SQLite 3.50.4 natively and 3.53.0 on wasm, and RUSTSEC-2026-0459
  (uninitialized page-cache memory, fixed in 3.54) fails the advisories
  check. With rusqlite 0.43 in the workspace, Cargo resolves the conflict by
  moving the server to sqlx 0.9.1, whose sqlx-sqlite accepts libsqlite3-sys
  0.40. That is a server dependency change, so the spike didn't make it.
- The bindings' macros write `unsafe`, which the workspace forbids.
- UniFFI is MPL-2.0. Under `deny.toml` it needs eight exceptions (`uniffi`,
  `uniffi_bindgen`, `uniffi_core`, `uniffi_internal_macros`,
  `uniffi_macros`, `uniffi_meta`, `uniffi_pipeline`, `uniffi_udl`), as
  `cssparser` has. `basic-toml`, which `uniffi_bindgen` pulls in through
  askama, is unmaintained (RUSTSEC-2026-0374). That affects only the
  bindings generator, not the library an app ships.
- The size profile (`opt-level = "z"`, fat LTO, one codegen unit,
  `panic = "abort"`) is for these crates alone.

## Method

An Apple M1 Max with 64 GB, macOS 27.2.1, Chrome 158.0.8127.89 headless
(`--headless=new`) driven over CDP on port 9309, pages served from
`localhost:8309`. No COOP or COEP headers were set. Nothing else was built
or run during the measured passes.

- **Data** (`node web/spike/fixture.mjs`). 1,000 activities shaped like
  `getActivity`'s answer, at 1.9 KB each: an author with an avatar, 40
  words as text and HTML, an image with a signed URL on every other item,
  counts, and the viewer's state. The page is 1.89 MB as the API would send
  it (`[{type, id, version, data}]`). The answer is 1.99 MB and has 1,000
  `changes` (950 activities changed, 50 tombstones) and 100 new `home`
  entries, with a cursor and the unread badge.
- **Flow.** Boot (worker, glue, wasm, open the store), keep the page, make
  the sync request (1,000 holds), apply the answer, read the first 50, then
  send 100 writes through the outbox, each to its own item, with `fetch`
  stood in by 201 at once.
  - The Rust worker fetches the data itself, as it would fetch `POST /sync`,
    so neither the data nor the answer crosses `postMessage`. The page then
    asks the worker for the first 50 and parses them. That round trip is
    timed from the page.
  - TanStack DB runs on the page, where its live queries feed the UI, in two
    ways:
    - **sync**: collections with their own sync (`begin`, `write`, `commit`),
      as a server's data is meant to arrive, and kept in IndexedDB by the
      prototype in one transaction a batch. This is the fair comparison.
    - **mutations**: `indexedDBCollectionOptions` collections written as a
      local transaction (`createTransaction`, `acceptMutations`). This is the
      first way built; it shows what the wrong path costs.
- **Runs.** `RUNS=7 node web/spike/measure.mjs`. Each run is a fresh Chrome
  profile (empty cache, OPFS and IndexedDB). The page loads cold, then
  reloads in the same profile ("reopen": boot, and the first page from what
  was kept). Assets are served cacheable, as built assets are. The tables
  give medians.
- **Memory.** After `HeapProfiler.collectGarbage`, the page's and the
  worker's `Runtime.getHeapUsage` (the worker through
  `Target.setAutoAttach`), and the wasm linear memory the worker reports.
- **UI thread.** The page's long tasks (`PerformanceObserver`, `longtask`,
  over 50 ms).
- **Sizes.** `crates/una-sync-wasm/build.sh` (since 5.0 through
  `scripts/build-sync-core.sh`) runs cargo,
  `wasm-bindgen --target web` and `wasm-opt -Oz`, with debug info and
  producers stripped. TanStack DB's sizes come from
  its `build.mjs` (esbuild, minified, production). Gzip is
  `-9`; brotli is `-q 11`.
- **Native.** `cargo run --profile ffi -p una-sync-sqlite --example bench`
  (the spike's `native` profile, now the workspace's `ffi`)
  runs on the same data, against a file in the temporary directory; the
  table gives the median of three runs.

## Numbers

### Download

| What | raw | gzip | brotli |
|---|---:|---:|---:|
| Rust core + SQLite, lean: wasm | 828,966 | 386,131 | 324,842 |
| its JS glue | 37,656 | 7,347 | 6,348 |
| **lean, together** | 866,622 | **393,478** | 331,190 |
| Rust core + SQLite, trim: wasm + glue | 914,824 | 416,560 | 350,183 |
| Rust core + SQLite as sqlite-wasm-rs builds it: wasm + glue | 1,096,548 | 506,798 | 425,387 |
| Rust core alone (memory store): wasm + glue | 238,572 | 96,558 | 80,598 |
| TanStack DB flow, bundled (`@tanstack/db`, `offline-transactions`, the flow) | 309,784 | 91,301 | 79,533 |
| of which `@tanstack/db` as the flow imports it | 270,679 | 80,727 | 70,527 |
| `@tanstack/offline-transactions` bundled alone | 46,353 | 12,963 | 11,750 |

- **Trim** turns off what sqlite-wasm-rs turns on: FTS5, R*Tree, sessions,
  the preupdate hook, the debugging virtual tables, math functions and the
  rest. It leaves SQLite at its own defaults and takes 90 KB off.
- **Lean** also takes SQLite's recommended omissions: JSON functions,
  UTF-16, `EXPLAIN`, the introspection pragmas, authorization and the rest
  (`build.sh`'s `LEAN`). That takes 113 KB off in all.

Both pass the store's suite in wasm. Trim is the safer build, since it only
undoes extras. Lean is the one under 400 KB.

In the core alone, before wasm-opt, `una_sync_core`'s own code is about
28 KB. The rest is std's formatting and allocation, serde_json and js-sys,
which any Rust code in the same wasm would share.

### Time and memory in Chrome (medians of 7, ms unless noted)

| Step | Rust, lean (worker, OPFS) | Rust, trim | Rust, full SQLite | Rust core, memory | TanStack DB, sync (page, IndexedDB) | TanStack DB, mutations |
|---|---:|---:|---:|---:|---:|---:|
| Boot, cold: to ready, from the page | 153.9 | 155.5 | 162.7 | 44.1 | 107.3 | 102.2 |
| of which glue or bundle loaded | 17.7 | 14.2 | 13.8 | 13.0 | 28.9 | 33.9 |
| of which wasm instantiated, or IndexedDB opened | 25.1 | 30.6 | 32.2 | 12.9 | 57.2 | 61.3 |
| of which the store opened | 93.0 | 93.5 | 96.7 | 1.3 | 7.6 | 8.8 |
| Keep 1,000 activities | 47.6 | 46.4 | 47.8 | 22.6 | 78.6 | 431.5 |
| Make the sync request (1,000 holds, 80 KB) | 3.0 | 2.9 | 3.2 | 1.8 | 1.0 | 0.9 |
| **Apply the 1,000-change answer** | **35.6** | 34.4 | 35.9 | 14.0 | **71.9** | 333.3 |
| Read the first 50 in the store | 0.6 | 0.6 | 0.6 | 0.2 | 21.0 (live query) | 20.6 |
| The first 50 on the page (round trip, parsed) | 0.5 | 0.5 | 0.5 | 0.3 | 9.9 | 10.0 |
| 100 writes through the outbox | 315.3 | 288.7 | 325.3 | 155.9 | 66.7 | 61.3 |
| Reopen: boot | 23.3 | 24.2 | 22.4 | – | 34.9 | 44.9 |
| **Reopen: to the first page** | **23.8** | 24.9 | 23.1 | – | **58.9** | 66.3 |
| UI thread in long tasks, cold run | 0 | 0 | 0 | 0 | 0 | 490 (longest 282) |
| JS heap, page | 0.47 MB | 0.47 MB | 0.47 MB | 0.47 MB | 4.43 MB | 4.84 MB |
| JS heap, worker | 0.61 MB | 0.61 MB | 0.62 MB | 0.45 MB | – | – |
| wasm linear memory | 7.5 MB | 7.5 MB | 7.5 MB | 9.6 MB | – | – |

Every run of every store ended with 1,050 activities on `home` (1,000 kept,
50 gone, 100 added) and the same 1,050 after the reload, and sent all 100
writes. The memory store copies itself for each transaction, which is why
its outbox is slow for a store with nothing on disk.

### Native (median of 3, macOS, SQLite file)

| Step | ms |
|---|---:|
| Open | 4.4 |
| Keep 1,000 activities | 23.2 |
| Sync request | 6.1 |
| Apply the 1,000-change answer | 30.5 |
| First 50 | 0.6 |
| 100 writes through the outbox | 71.3 |
| Reopen to the first 50 | 1.3 |

The database file holds the 1,050 activities in 5.2 MB.

| Library (`profile.native`, opt-level 3) | Size | Stripped | Stripped, gzip |
|---|---:|---:|---:|
| macOS `libuna_sync_ffi.dylib` | 2,672,088 | 2,367,000 | 1,190,443 |
| Android arm64 `libuna_sync_ffi.so` (NDK 27.1, API 24) | 7,119,400 | 2,537,496 | 1,256,717 |
| iOS simulator `libuna_sync_ffi.a` | 64,736,312 (a static archive; an app links what it calls) | | |

The bindings are 38.8 KB of Swift with a 27.1 KB C header, and 72.7 KB of
Kotlin (JNA). The Swift bindings were compiled and run. The Kotlin ones were
only generated, since no Kotlin compiler was at hand. The Swift program
opened a store, kept a page, applied an answer with a tombstone and a new
entry, read `home` back, and sent a reaction through the outbox. It printed
`applied:
{"changed":[],"gone":[{"type":"activity","id":"20"}],"lists":{"home":{"added":["40"],"gap":false}},...}`,
then `settled: {"state":"sent"}`.

## What worked

- **One core on every host.** The same crate passed its suite in memory and
  in SQLite, natively and in wasm. It ran in a Chrome worker on OPFS, ran
  from Swift on macOS, and built for the iOS simulator and Android. The wire
  test reads and writes the server's own types.
- **OPFS needs no cross-origin isolation.** `opfs-sahpool` uses sync access
  handles in a dedicated worker, which plain pages may open. Section 3 of
  docs/sync-design.md says that SQLite over OPFS needs a cross-origin-isolated
  page. That is true of SQLite's older OPFS VFS, which uses
  `SharedArrayBuffer`, and not of this one. The spike served no COOP or COEP.
- **The work is off the UI thread.** The worker took the whole flow and the
  page did nothing but ask. TanStack DB fed through its sync API stayed
  under the long-task line at this size, at 72 ms for the answer. Fed through
  its mutation API it blocked the page for 490 ms.
- **Reopening doesn't grow with the store.** The core reads the first 50
  rows from SQLite: 24 ms from boot to the first page. TanStack DB reads
  every row into memory before a collection is ready, so its 59 ms for 1,050
  rows grows with what the device keeps, and so does its 4.4 MB of page heap.
- **The data stays as it came.** Entities are kept as the JSON the server
  sent (serde_json's `RawValue`), never parsed into maps, and lists are
  answered by joining stored strings.

## What didn't, and the risks

- **Size.** Lean is 393 KB gzipped, inside the 150 to 400 KB estimate but
  at its top. Trim is 417 KB and the full build 507 KB. The worker loads
  after first paint and outside the app's first-load budget, but it is
  300 KB more than TanStack DB, on every device that holds a store. Below
  that is a core without SQLite (97 KB) that keeps what it holds in memory
  and writes it to an OPFS file behind. The `Store` trait is synchronous, so
  IndexedDB could only stand behind it that way too.
- **Two tabs.** `opfs-sahpool`'s access handles are exclusive. A second tab's
  worker gets `NoModificationAllowedError` until the first tab leaves; then
  it opens the store with all 1,050 entries (`node web/spike/tabs.mjs`). The
  web app needs one owner per origin: a tab that takes a Web Lock runs the
  worker, and the others reach it over a `BroadcastChannel`, or through a
  `SharedWorker` where one may start a dedicated worker. TanStack's outbox
  elects a leader for the same reason, and its collections share IndexedDB
  across tabs already. The user chose the leader tab, and 5.0's gate ran it
  in Chrome, WebKit and Firefox ("The browser gate").
- **The first open.** Opening the store the first time takes 93 ms, while
  the pool makes its six files. A reopen is 24 ms from boot to the first
  page.
- **Outbox writes.** In the worker a write costs about 3 ms, against 0.7 ms
  for TanStack's outbox. Queue, send and settle are three transactions, each
  flushed to OPFS. That is plenty at the pace people react, and it can drop
  to two: a write in flight needn't be kept as such, since a restart sends it
  again as waiting anyway. `journal_mode = PERSIST` (the journal kept, not
  deleted, at each commit) took a run from about 485 ms to 350.
  `synchronous = NORMAL` is set too. SQLite's documentation gives a rollback
  journal under it a very small chance of corruption on power loss, and
  `opfs-sahpool` can't do WAL. The entities can be fetched again; the outbox
  can't. That pragma was set together with the page cache, so its own share
  wasn't measured. 5.0 sets `FULL`, as the user decided, and measured it:
  100 writes take about 590 ms in Chrome (below, "Stage 5.0").
- **Memory.** Wasm memory grows to about 7.5 MB in this flow (the 2 MB answer
  is copied in and parsed there) and is never given back. The page cache is
  set to 2 MiB rather than sqlite-wasm-rs's 16.
- **Only Chrome was measured.** Safari and Firefox ship sync access handles,
  and `opfs-sahpool` is SQLite's own design for them, but neither browser was
  run. 5.0's gate ran WebKit too (below, "The browser gate").
- **The build.** Apple's `ar` writes no wasm symbol table, so the build
  needs `llvm-ar` from rustup's `llvm-tools`. `wasm-bindgen-cli` must match
  the crate's version. The web app's CI would need Rust, the wasm target and
  binaryen, which it doesn't have now. 5.0 adds them
  ([web-offline.md](web-offline.md), "What CI needs").
- **Queries are by key and list.** The lean build has no JSON functions, so a
  query over fields ("my drafts") needs columns pulled out at keep time, or
  the trim build.
- **TanStack DB.** Its offline-transactions package is mature: FIFO,
  idempotency keys, backoff and leader election, on IndexedDB. Its retry
  classification (401, our problem `code`s) is still ours to write. So is
  everything about the stream: holds, tombstones, heads, `gap` and `reset`.
  The prototype does that in about 60 lines with none of the core's edge
  cases (repeats, owned lists, holds released mid-round), and it would be
  written again in Swift and Kotlin. There is no Solid 2 binding:
  `@tanstack/solid-db` 1.0.0-rc.1.5 peers `solid-js ^1.9`, and the app is on
  2.0.3.

## Recommendation

Take the Rust core. What decides it:

- **The stream's rules are written once.** Holds, tombstones, heads, gaps,
  resets and the outbox's states make the same code for the web, Tauri,
  Swift and Kotlin, and are checked against the server's own types. These
  rules are the hard part, and the part three hand-written copies would get
  wrong in three ways.
- **It stays fast as the store grows.** Its reopen and its page heap don't
  depend on how much is kept. Its apply is twice TanStack DB's speed at
  1,000 changes, and it runs off the UI thread.

What it costs:

- 300 KB more download than TanStack DB (393 KB lean, 417 KB trim), loaded
  after first paint;
- a Rust and wasm build in the web app's CI;
- tab coordination to write;
- an outbox to make cheaper per write;
- a signals layer in Solid that `Applied` feeds. `member/store.ts` already
  works that way with `onChange` and `onFrame`.

TanStack DB is the better choice only if the web app alone mattered, since
it is smaller and already shares tabs. Even then its Solid 2 binding would
have to be written, and the stream's rules too.

## Stage 5's first slices

1. **The worker behind today's API.** `realtime.ts` keeps `hold`,
   `keepList`, `onChange` and `onFrame` for pages. Underneath, the worker
   owns the cursor, the holds and `hello`. One tab owns it, and the others
   talk to it (Web Locks with a `BroadcastChannel`). The worker's script
   needs `'wasm-unsafe-eval'` in its own response's `script-src`, which
   only the worker's script needs ("The browser gate"); the user decided
   for it (question 6). **Built in 5.1** ([web-offline.md](web-offline.md),
   "The worker").
2. **Kept lists.** `home` and notifications are read from the store at boot,
   so an offline start shows them with the cached shell, and the stream keeps
   them current. Sign-out, and another profile opening the store, wipe it
   (`signOut`, then remove the pool's directory). **Built in 5.2**, with the
   inbox and a service worker for the shell; read from the store only when
   the network doesn't answer ([web-offline.md](web-offline.md), "Opening
   offline").
3. **The outbox in the core.** `send.ts` hands keyed writes to the worker's
   queue. A write under an ended session waits for sign-in, a refused write is
   shown with its `code`, and slots replace each other. A write in flight is
   kept in memory, not in a transaction of its own.
4. **Build and checks.** A wasm build step and a size budget for the worker's
   chunk, kept apart from the first-load budget. CI runs the hosts
   workspace's tests (natively and in wasm), clippy on wasm32, and deny with
   UniFFI's exceptions. **Built in 5.0**, first of the five, since the others
   build on it ([web-offline.md](web-offline.md)); the hosts are workspace
   members now, so their native tests are the workspace's.
5. **Tauri** links `una-sync-ffi`'s crate natively behind commands. Swift and
   Kotlin follow with their apps.

## Stage 5.0: FULL, one workspace, the browser gate

26 November 2026, on the same Mac (macOS 27.2.1), with the lean build of
5.0: the store under `synchronous = FULL`, and `info()` added for the gate.

### Sizes

`crates/una-sync-wasm/build.sh` again, gzip -9 of wasm and glue together:
lean 394,727 bytes (the spike's 393,478), trim 417,768, as sqlite-wasm-rs
builds it 507,869, the core alone 97,004. The store's open now reads back
its settings, and `info()` is written by hand: serde_json's `json!` would
have brought `Value` in for 4.5 KB more. `npm run budget` measures the
lean chunk as the server sends it, the larger of gzip 6 and brotli 4:
387.0 KB of 1,024 bytes, against its budget of 420.

### FULL in Chrome and natively

`RUNS=7 node web/spike/measure.mjs lean`, Chrome 158 over CDP as before,
medians:

| Step | NORMAL (the spike) | FULL (5.0) |
|---|---:|---:|
| Boot, cold | 153.9 | 144.5 |
| of which the store opened | 93.0 | 91.6 |
| Keep 1,000 activities | 47.6 | 46.5 |
| Apply the 1,000-change answer | 35.6 | 35.2 |
| 100 writes through the outbox | 315.3 | 591.3 |
| Reopen: to the first page | 23.8 | 24.7 |
| UI thread in long tasks | 0 | 0 |

A transaction that writes a lot (keep, apply) costs the same: FULL adds a
flush or two to a commit, and these are one commit each. The outbox makes
three commits a write, so it pays three times a write: about 5.9 ms a write
against 3.2. Across the gate's runs in Chrome it ranged from 453 to 878 ms
a hundred. Slice 3's write in flight kept in memory takes one of the three
away.

Natively (`examples/bench.rs`, median of 3) nothing moved: 100 writes in
73.4 ms against 71.3, the answer applied in 29.5 ms. On macOS SQLite's
FULL calls `fsync`, which doesn't ask the drive to empty its cache;
`PRAGMA fullfsync` would, and the native hosts may want it (Tauri, Swift).

### The browser gate

`web/spike/gate.mjs` runs the lean build in each browser through
`web/spike/browsers.mjs` (Playwright in a persistent profile, since a
private session may refuse OPFS; Safari through safaridriver), seven fresh
profiles each, and checks:

- **OPFS:** an OPFS file opened with a sync access handle in the dedicated
  worker, written, flushed, read back (`worker.js`, `probe`);
- **SQLite:** the store opened in `opfs-sahpool`, and what it reports
  (`info()`): the SQLite version, `synchronous` and `journal_mode`; the
  flow ends with 1,050 on `home`, the same after the reload, and 100 writes
  sent;
- **one leader tab** (`sync/leader.html`): tab A takes a Web Lock and opens
  the store; tab B, in the same profile, waits on the lock and reads the
  first 50 through A over a `BroadcastChannel`; A's tab is closed, and B
  takes the lock and opens the store, trying again while A's worker may
  still hold the access handles;
- **the app's CSP:** every file served with the policy una-web sends
  (`script-src 'self'` and the page's inline scripts by hash; `serve.mjs`,
  `/csp-app/`), then with `'wasm-unsafe-eval'` added (`/csp-wasm/`);
- the same timings as `measure.mjs`, without the heaps, which only CDP
  reads. Only Chromium reports long tasks, so the others show n/a, and
  WebKit and Firefox give `performance.now()` to the millisecond, so a
  step under 1 ms reads 0 or 1.

**Where each ran.** Chrome and WebKit on the Mac. Playwright's Firefox (159,
and 157 tried too) exited at start in the agent's session on this Mac with
"Could not find profile folder", whatever profile it was given, even run by
hand; why wasn't found, and it may start from a person's own terminal
(`node web/spike/gate.mjs firefox`). So Firefox ran in Docker
(`node:24-slim`, arm64 Linux in Docker Desktop's VM), with Playwright's
Chromium 159 in the same container as its baseline. Safari wasn't run:
`safaridriver` is there (Safari 27.2) but remote automation is off, and the
gate doesn't turn it on (it needs an administrator). `safaridriver --enable`
once, or Safari's Settings, Developer, "Allow remote automation", then
`RUNS=7 node web/spike/gate.mjs safari`.

| Check | Chrome 158, macOS | WebKit 27.2 (Playwright), macOS | Chromium 159, Linux VM | Firefox 159, Linux VM | Safari 27.2 |
|---|---|---|---|---|---|
| OPFS sync access handle in a worker | yes | yes | yes | yes | not run |
| SQLite on OPFS (`opfs-sahpool`) | 3.54.1 | 3.54.1 | 3.54.1 | 3.54.1 | not run |
| `synchronous` read back | 2 (FULL) | 2 (FULL) | 2 (FULL) | 2 (FULL) | not run |
| `journal_mode` | persist | persist | persist | persist | not run |
| The flow: 1,050 kept, 1,050 reopened, 100 sent | yes | yes | yes | yes | not run |
| Web Locks: the second tab waits | yes | yes | yes | yes | not run |
| The first 50 through the leader (`BroadcastChannel`) | 1.3 ms | 2 ms | 6.3 ms | 4 ms | not run |
| The leader's tab closed: the follower holds the lock | 4 ms | 3 ms | 17 ms | 14 ms | not run |
| ... and has opened the store (tries) | 95 ms (1) | 47 ms (1) | 182 ms (1) | 195 ms (1) | not run |
| The app's CSP | wasm refused | wasm refused | wasm refused | wasm refused | not run |
| With `'wasm-unsafe-eval'` | runs | runs | runs | runs | not run |
| Only the worker's script with it, the page as the app's | runs | runs | not run | runs | not run |
| Only the page with it, the worker's script as the app's | wasm refused | wasm refused | not run | wasm refused | not run |
| **Gate** | **pass** | **pass** | **pass** | **pass, slow** | **not run** |

Medians of 7, ms. Chrome's first column is `measure.mjs` over CDP, as in
the spike; the second is the gate's Playwright driver. The two harnesses
start Chrome differently and the gate opens `clear.html` before the cold
page, so they aren't comparable; compare a column with its own harness:

| Step | Chrome 158 (CDP) | Chrome 158 (Playwright) | WebKit 27.2 | Chromium 159, Linux VM | Firefox 159, Linux VM |
|---|---:|---:|---:|---:|---:|
| Boot, cold | 144.5 | 71.3 | 45 | 105.1 | 196 |
| of which the store opened | 91.6 | 50.5 | 30 | 60.0 | 107 |
| Keep 1,000 activities | 46.5 | 46.4 | 62 | 112.3 | 137 |
| Make the sync request | 2.9 | 2.8 | 5 | 4.6 | 4 |
| **Apply the 1,000-change answer** | **35.2** | 35.0 | **29** | 45.7 | **271** |
| The first 50 on the page (round trip) | 0.5 | 0.5 | 1 | 0.7 | 9 |
| 100 writes through the outbox | 591.3 | 746.7 | 88 | 261.0 | 1,135 |
| Reopen: boot | 24.1 | 42.5 | 23 | 67.0 | 122 |
| **Reopen: to the first page** | **24.7** | 44.0 | **27** | 69.4 | **126** |
| UI thread in long tasks, cold | 0 | 0 | n/a | 0 | n/a |
| wasm linear memory | 7.1 MiB | 7.1 MiB | 7.1 MiB | 7.1 MiB | 7.1 MiB |

What it says:

- **Every browser that ran can host the store.** Sync access handles in a
  dedicated worker, SQLite on them under FULL, and the leader tab with its
  channel all work without cross-origin isolation, so no fallback is
  needed for them. Had one lacked sync access handles, the fallback would be
  the core with its memory store (97 KB) writing what it holds behind to
  IndexedDB or an async OPFS file, losing what came after the last write on
  a crash; or a VFS of sqlite-wasm-rs that keeps pages in memory and writes
  them to IndexedDB behind, with the same loss. Neither was measured.
- **The app's CSP refuses the worker's wasm**, in all four, and
  `'wasm-unsafe-eval'` lets it run. una-web sends the policy on every file,
  so the worker's script gets it too, and it is the worker script's own
  policy that counts: with `'wasm-unsafe-eval'` on the worker's script
  alone the wasm runs under the page's unchanged policy, and on the page
  alone it is refused (Chrome, WebKit and Firefox; `gate.mjs`'s CSP cases).
  So 5.1 needn't loosen the app's pages: una-web can add
  `'wasm-unsafe-eval'` to the policy of the worker's script alone. It
  allows compiling WebAssembly and nothing else (`eval` stays refused).
  Whether to, and where, is the user's call; it is the one change to the
  app's security policy stage 5 needs.
- **The handover is quick.** The follower had the lock within 17 ms of the
  leader's tab closing and opened the store on its first try every time.
  It should still try again on `NoModificationAllowedError`, as
  `leader.html` does.
- **WebKit is as quick as Chrome**, and its outbox is the cheapest of all
  (88 ms a hundred): its OPFS flush costs little. It stands in for Safari
  until Safari itself is run.
- **Firefox is the slow one.** In the same Linux VM as Chromium it applies
  the answer in 271 ms against 46, and sends 100 writes in 1,135 ms against
  261; a reopen to the first page takes 126 ms against 69. It is all in the
  worker, and the page kept nothing from doing its work, but it is
  Firefox's to look at in 5.1 on a Mac with a release Firefox, since
  Playwright's build didn't start here. Keeping 1,000 activities, also one
  transaction, costs it about the same as Chromium (137 ms against 112),
  so the gap is in what the apply does more of; where exactly, the gate
  doesn't show.

## Open questions

All five were answered by the user on 25 and 26 November 2026, and the two
5.0's gate left on 26 November (6 and 7, below).

1. Is about 393 KB gzipped (lean) or 417 KB (trim), loaded after first
   paint, acceptable? Or should stage 5 try the core without SQLite (about
   97 KB), with what it holds written to an OPFS file behind it?
   **Decided: lean, about 393 KB, loaded after first paint and for
   signed-in members only.** 5.0 builds it and holds it to a budget of its
   own, 420 KB as the server sends it ([web-offline.md](web-offline.md),
   "The budget").
2. Should the server move to sqlx 0.9.1, so that rusqlite 0.43 can share its
   lockfile and the SQLite store and hosts can join the workspace? Or should
   they stay a workspace of their own?
   **Decided: move to sqlx 0.9.1.** Done in 5.0; the hosts are workspace
   members and there is one lockfile.
3. Should UniFFI's eight MPL-2.0 crates go into `deny.toml` as exceptions,
   as `cssparser` has?
   **Decided: yes.** Done in 5.0, each with what it is for, and
   RUSTSEC-2026-0374 (`basic-toml`, the bindings generator's) ignored with
   its reason.
4. For the outbox's file, `synchronous = NORMAL` or `FULL`?
   **Decided: `FULL`.** Set in 5.0, and read back at open: a store that
   didn't take it is refused. 100 writes now take about 590 ms in Chrome
   ("Stage 5.0", below).
5. Two tabs: should a leader tab's worker serve the others, or should a
   `SharedWorker` sit in front? The second needs checking in Safari.
   **Decided: one leader tab, chosen with Web Locks, owns the database; the
   other tabs talk to it** (over a `BroadcastChannel`). The gate checked it
   in Chrome, WebKit and Firefox ("The browser gate", below).
6. The worker's wasm needs `'wasm-unsafe-eval'` in the `script-src` that
   applies to it. Should una-web send it, and where?
   **Decided (26 November 2026): on the sync worker script's own response
   only; pages keep their current CSP.** Built in 5.1
   (`crates/una-web/src/csp.rs`, [web-offline.md](web-offline.md), "The
   CSP"), with a test that pages don't get it and the worker's script does.
7. RUSTSEC-2026-0374 (`basic-toml`, unmaintained), reached only by UniFFI's
   bindings generator: keep the ignore in `deny.toml`?
   **Decided (26 November 2026): the ignore is accepted**, and its reason
   says so; it goes when `uniffi_bindgen` drops the crate.
