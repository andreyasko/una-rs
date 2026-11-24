# Stage 5 spike: the sync core in Rust, or TanStack DB

Stage 5 (docs/review.md, "Stage 5: offline") gives the web app a local store
fed by `POST /sync`. It left one decision open: the Rust sync core in
WebAssembly, one implementation shared with Tauri and with Swift and Kotlin
through UniFFI, estimated at 150 to 400 KB gzipped with SQLite on OPFS; or
TanStack DB in TypeScript, with the sync logic written again for each native
app. This spike built the first and a prototype of the second, and measured
both in Chrome. Branch `stage5-sync-spike`, 25 November 2026.

**The answer: the Rust core.** It builds and runs in a browser worker, natively
and from Swift; it does the work off the UI thread, about ten times faster
than TanStack DB on the page; and with SQLite built without what it doesn't
use it is 394 KB gzipped, inside the estimate but at its top. The costs are a
download about 300 KB larger than TanStack DB's, a Rust build in the web
app's CI, and coordinating tabs, which the spike found it must do itself.

## What was built

- **`crates/una-sync-core`**, a workspace member that `bin/una` doesn't depend
  on. The core with no I/O and no clock: the host sends what
  `SyncCore::request` (or `hello`) makes, hands back what the server answered
  to `apply` (or `apply_frame`), sends the writes `next_write` gives it and
  says how each went with `settle`, and passes the time and each write's
  `Idempotency-Key`. It keeps:
  - the cursor; held entities with their versions (the 2,000 most recently
    kept, the server's `MAX_HOLDS`); lists in order with their heads (`home`);
    lists the viewer owns (`notification` on `notifications`); badges.
    Changes, tombstones, list entries, badges and the cursor are applied in
    one transaction, so the cursor kept never runs ahead of what is kept; a
    repeat at the same version changes nothing; `gap` starts a list over;
    `reset` clears lists and keeps the holds; another owner wipes the store.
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
    run it on `MemoryStore`, and read and write una-realtime's own
    `SyncRequest` and `SyncResponse` (the server refuses fields it doesn't
    know), so the wire can't drift without a failing test.
- **`crates/una-sync-core/hosts`**, a workspace of its own (below):
  - `sqlite`: the store in SQLite (rusqlite 0.43, SQLite 3.54.1), passing the
    same suite, a file kept across opens, and `examples/bench.rs`.
  - `wasm`: `SyncStore` for a Web Worker (wasm-bindgen), on OPFS through
    sqlite-wasm-vfs's `opfs-sahpool`. Methods take and answer JSON strings.
    `build.sh` builds three variants.
  - `ffi`: the same calls through UniFFI 0.32, over a SQLite file; the
    library a Tauri app links. `build.sh` builds it for macOS, the iOS
    simulator and Android arm64, writes the Swift and Kotlin bindings, and
    builds and runs `smoke.swift`, which calls the core from Swift.
- **`web/spike`**, outside the app: `tsconfig.json` includes only `src`,
  Vite builds from `index.html`, and `check-build.mjs` and `controls.mjs`
  walk `src`, so nothing here reaches a bundle or a budget.
  - `sync/`: the worker harness for the Rust core.
  - `tanstack/`: the same flow on TanStack DB 1.0.0-rc.1.5 and
    `@tanstack/offline-transactions` 1.2.1, with its own `package.json`.
  - `fixture.mjs` (the data), `measure.mjs`, `tabs.mjs`, and the static
    server and Chrome driver they share.

### Where it lives

The core is in the server's workspace, so `cargo test --workspace`, clippy and
`cargo deny` cover it and its wire test can use una-realtime. SQLite and the
bindings can't be:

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
`localhost:8309`. No COOP or COEP headers were set.

- **Data** (`node web/spike/fixture.mjs`). 1,000 activities shaped like
  `getActivity`'s answer, at 1.9 KB each: an author with an avatar, 40
  words as text and HTML, an image with a signed URL on every other item,
  counts, and the viewer's state. The page is 1.89 MB as the API would send
  it (`[{type, id, version, data}]`). The answer is 1.99 MB and has 1,000
  `changes` (950 activities changed, 50 tombstones) and 100 new `home`
  entries, with a cursor and the unread badge.
- **Flow.** Boot (worker, glue, wasm, open the store), keep the page, make
  the sync request (1,000 holds), apply the answer, read the first 50, then
  send 100 writes through the outbox with `fetch` stood in by 201 at once.
  The Rust worker fetches the data itself, as it would fetch `POST /sync`,
  so neither the data nor the answer crosses `postMessage`. The page then
  asks the worker for the first 50 and parses them. That round trip is
  timed from the page. TanStack DB runs on the page, where its live queries
  feed the UI.
- **Runs.** `RUNS=7 node web/spike/measure.mjs`. Each run is a fresh Chrome
  profile (empty cache, OPFS and IndexedDB): the page cold, then reloaded in
  the same profile ("reopen": boot, and the first page from what was kept).
  Assets are served cacheable, as built assets are. Medians.
- **Memory.** After `HeapProfiler.collectGarbage`, the page's and the
  worker's `Runtime.getHeapUsage` (the worker through
  `Target.setAutoAttach`), and the wasm linear memory the worker reports.
- **UI thread.** The page's long tasks (`PerformanceObserver`, `longtask`).
- **Sizes.** `crates/una-sync-core/hosts/wasm/build.sh` runs cargo,
  `wasm-bindgen --target web` and `wasm-opt -Oz`, with debug info and
  producers stripped. TanStack DB's sizes come from
  `web/spike/tanstack/build.mjs` (esbuild, minified, production). Gzip is
  `-9`; brotli is `-q 11`.
- **Native.** `cargo run --profile native -p una-sync-sqlite --example bench`
  runs on the same data, against a file in the temporary directory.

## Numbers

### Download

| What | raw | gzip | brotli |
|---|---:|---:|---:|
| Rust core + SQLite, lean: wasm | 829,865 | 386,912 | 325,364 |
| its JS glue | 37,656 | 7,347 | 6,348 |
| **lean, together** | 867,521 | **394,259** | 331,712 |
| Rust core + SQLite as sqlite-wasm-rs builds it: wasm + glue | 1,097,447 | 507,327 | 425,743 |
| Rust core alone (memory store): wasm + glue | 238,533 | 96,739 | 80,764 |
| TanStack DB flow, bundled (`@tanstack/db`, `offline-transactions`, the flow) | 308,308 | 90,721 | 79,049 |
| of which `@tanstack/db` as the flow imports it | 270,679 | 80,727 | 70,527 |
| `@tanstack/offline-transactions` bundled alone | 46,353 | 12,963 | 11,750 |

"Lean" builds SQLite without FTS5, R*Tree, sessions, the preupdate hook, the
debugging virtual tables, math and JSON functions, UTF-16, `EXPLAIN` and the
introspection pragmas (`SQLITE_WASM_RS_FLAGS` in `build.sh`). That takes
113 KB off the gzipped wasm and nothing the core uses. In the core alone,
before wasm-opt, `una_sync_core`'s own code is about 28 KB. The rest is
std's formatting and allocation, serde_json and js-sys, which any Rust code in
the same wasm would share.

### Time and memory in Chrome (medians of 7, ms unless noted)

| Step | Rust, lean SQLite (worker, OPFS) | Rust, full SQLite | Rust core, memory store | TanStack DB (page, IndexedDB) |
|---|---:|---:|---:|---:|
| Boot, cold: to ready, from the page | 164.5 | 177.9 | 44.1 | 105.9 |
| of which glue or bundle loaded | 10.7 | 12.2 | 12.0 | 34.1 |
| of which wasm instantiated, or IndexedDB opened | 25.8 | 27.4 | 14.4 | 66.9 |
| of which the store opened | 108.0 | 120.1 | 1.5 | 10.2 |
| Keep 1,000 activities | 50.5 | 51.8 | 23.1 | 443.6 |
| Make the sync request (1,000 holds, 80 KB) | 3.0 | 3.1 | 1.8 | 0.9 |
| **Apply the 1,000-change answer** | **39.3** | 40.2 | 14.4 | **344.6** |
| Read the first 50 in the store | 0.6 | 0.6 | 0.2 | 21.0 (live query) |
| The first 50 on the page (round trip, parsed) | 0.5 | 0.5 | 0.4 | 10.4 |
| 100 writes through the outbox | 259.6 | 282.0 | 76.6 | 63.7 |
| Reopen: boot | 24.3 | 24.3 | – | 46.1 |
| **Reopen: to the first page** | **24.9** | 24.9 | – | **68.5** |
| UI thread in long tasks, cold run | **0** | 0 | 0 | **504** (longest 295) |
| JS heap, page | 0.47 MB | 0.47 MB | 0.47 MB | 4.84 MB |
| JS heap, worker | 0.61 MB | 0.62 MB | 0.45 MB | – |
| wasm linear memory | 7.5 MB | 7.5 MB | 9.6 MB | – |

Every run of every store ended with 1,050 activities on `home` (1,000 kept,
50 gone, 100 added), and the same 1,050 after the reload.

### Native (one run, macOS, SQLite file)

| Step | ms |
|---|---:|
| Open | 4.5 |
| Keep 1,000 activities | 24.5 |
| Sync request | 5.9 |
| Apply the 1,000-change answer | 29.9 |
| First 50 | 0.5 |
| 100 writes through the outbox | 54.2 |
| Reopen to the first 50 | 1.2 |

The database file holds the 1,050 activities in 5.2 MB.

| Library (`profile.native`, opt-level 3) | Size | Stripped | Stripped, gzip |
|---|---:|---:|---:|
| macOS `libuna_sync_ffi.dylib` | 2,671,560 | 2,367,000 | 1,190,443 |
| Android arm64 `libuna_sync_ffi.so` (NDK 27.1, API 24) | 7,118,512 | 2,537,496 | 1,256,717 |
| iOS simulator `libuna_sync_ffi.a` | 64,735,312 (a static archive; an app links what it calls) | | |

The bindings are 38.8 KB of Swift with a 27.1 KB C header, and 72.7 KB of
Kotlin (JNA). The Swift program opened a store, kept a page, applied an
answer with a tombstone and a new entry, read `home` back, and sent a
reaction through the outbox: `applied:
{"changed":[],"gone":[{"type":"activity","id":"20"}],"lists":{"home":{"added":["40"],"gap":false}},...}`,
then `settled: {"state":"sent"}`.

## What worked

- **One core on every host.** The same crate passed its suite in memory and
  in SQLite, natively. It ran in a Chrome worker on OPFS, ran from Swift on
  macOS, and built for the iOS simulator and Android. The wire test reads and
  writes the server's own types.
- **OPFS needs no cross-origin isolation.** `opfs-sahpool` uses sync access
  handles in a dedicated worker, which plain pages may open. Section 3 of
  docs/sync-design.md says that SQLite over OPFS needs a cross-origin-isolated
  page. That is true of SQLite's older OPFS VFS, which uses
  `SharedArrayBuffer`, and not of this one. The spike served no COOP or COEP.
- **The UI thread stays free.** The worker took the whole flow with no long
  task on the page. TanStack DB blocked the page for 504 ms in the cold run:
  345 ms to apply an answer and 444 ms to keep a page, in tasks of up to
  295 ms. That is a stream round after a day offline, on a fast laptop.
- **Fast enough everywhere it matters.** Applying the answer takes 39 ms in
  the browser and 30 natively. The reopened page shows its first 50 from
  disk 25 ms after it starts.
- **The data stays as it came.** Entities are kept as the JSON the server
  sent (serde_json's `RawValue`), never parsed into maps, and lists are
  answered by joining stored strings.

## What didn't, and the risks

- **Size.** Lean is 394 KB gzipped, inside the 150 to 400 KB estimate but
  at its top. The full build is 507 KB. The worker loads after first paint
  and outside the app's first-load budget, but it is 300 KB more than
  TanStack DB, on every device that holds a store. Below that is a core
  without SQLite (97 KB) that keeps what it holds in memory and writes it to
  an OPFS file behind. The `Store` trait is synchronous, so IndexedDB can
  only stand behind it that way too.
- **Two tabs.** `opfs-sahpool`'s access handles are exclusive. A second tab's
  worker gets `NoModificationAllowedError` until the first tab leaves; then
  it opens the store with all 1,050 entries (`node web/spike/tabs.mjs`). The
  web app needs one owner per origin: a tab that takes a Web Lock runs the
  worker, and the others reach it over a `BroadcastChannel`, or through a
  `SharedWorker` where one may start a dedicated worker. TanStack's outbox
  elects a leader for the same reason. Its IndexedDB collections are shared
  across tabs already.
- **The first open.** Opening the store the first time takes 108 ms, while
  the pool makes its six files. A reopen is 24 ms from boot to the first
  page.
- **Outbox writes.** In the worker a write costs 2.6 ms: queue, send and
  settle are three transactions, each flushed. That is plenty at the pace
  people react. `PRAGMA synchronous = NORMAL` saves about a tenth. SQLite's
  documentation gives a rollback journal under it a very small chance of
  corruption on power loss (`opfs-sahpool` can't do WAL). The entities can be
  fetched again; the outbox can't.
- **Memory.** Wasm memory grows to about 7.5 MB in this flow (the 2 MB answer
  is copied in and parsed there) and is never given back. The page cache is
  set to 2 MiB rather than sqlite-wasm-rs's 16. TanStack DB holds every row
  as JS objects instead: 4.8 MB for 1,050 activities.
- **Only Chrome was measured.** Safari (16.4 and later) and Firefox (111 and
  later) have sync access handles, and `opfs-sahpool` is SQLite's own design
  for them, but neither was run.
- **The build.** Apple's `ar` writes no wasm symbol table, so the build
  needs `llvm-ar` from rustup's `llvm-tools`. `wasm-bindgen-cli` must match
  the crate's version. The web app's CI would need Rust, the wasm target and
  binaryen, which it doesn't have now.
- **Queries are by key and list.** The lean build has no JSON functions, so a
  query over fields ("my drafts") needs columns pulled out at keep time, or
  the full build.
- **TanStack DB.** Its offline-transactions package is mature: FIFO,
  idempotency keys, backoff and leader election, on IndexedDB. Its retry
  classification (401, our problem `code`s) is still ours to write, and so is
  everything about the stream: holds, tombstones, heads, `gap` and `reset`,
  here in about 60 lines of TypeScript with none of the core's edge cases
  (repeats, owned lists, holds released mid-round), and to be written again
  in Swift and Kotlin. Its model is in memory: an IndexedDB collection reads all its
  rows before it is ready. There is no Solid 2 binding:
  `@tanstack/solid-db` 1.0.0-rc.1.5 peers `solid-js ^1.9`, and the app is
  on 2.0.3.

## Recommendation

Take the Rust core. What decides it:

- **The stream's rules are written once.** Holds, tombstones, heads, gaps,
  resets and the outbox's states make the same code for the web, Tauri,
  Swift and Kotlin, and are checked against the server's own types.
- **It works where TanStack DB would cost the UI thread.** A day's changes
  apply in 40 ms in a worker, against 345 ms on the page.
- **It reopens offline at once,** reading 50 rows from SQLite rather than
  every row into memory.

What it costs:

- about 300 KB more download than TanStack DB, loaded after first paint;
- a Rust and wasm build in the web app's CI;
- tab coordination to write;
- a signals layer in Solid that `Applied` feeds. `member/store.ts` already
  works that way with `onChange` and `onFrame`.

TanStack DB is the better choice only if the web app alone mattered and its
UI thread could take the stream's rounds. Even then the Solid 2 binding
would have to be written.

## Stage 5's first slices

1. **The worker behind today's API.** `realtime.ts` keeps `hold`,
   `keepList`, `onChange` and `onFrame` for pages. Underneath, the worker
   owns the cursor, the holds and `hello`. One tab owns it, and the others
   talk to it (Web Locks with a `BroadcastChannel`).
2. **Kept lists.** `home` and notifications are read from the store at boot,
   so an offline start shows them with the cached shell, and the stream keeps
   them current. Sign-out and a 401 under a different owner wipe the store
   (`signOut`, then remove the pool's directory).
3. **The outbox in the core.** `send.ts` hands keyed writes to the worker's
   queue. A write under an ended session waits for sign-in, a refused write is
   shown with its `code`, and slots replace each other.
4. **Build and checks.** A wasm build step and a size budget for the worker's
   chunk, kept apart from the first-load budget. CI runs the hosts
   workspace's tests, clippy on wasm32, and deny with UniFFI's exceptions. The
   conformance suite runs on every store.
5. **Tauri** links `una-sync-ffi`'s crate natively behind commands. Swift and
   Kotlin follow with their apps.

## Open questions

1. Is about 394 KB gzipped, loaded after first paint, acceptable? Or should
   stage 5 try the core without SQLite (about 97 KB), with what it holds
   written to an OPFS file behind it?
2. Should the server move to sqlx 0.9.1, so that rusqlite 0.43 can share its
   lockfile and the SQLite store and hosts can join the workspace? Or should
   they stay a workspace of their own?
3. Should UniFFI's eight MPL-2.0 crates go into `deny.toml` as exceptions,
   as `cssparser` has?
4. For the outbox's file, `synchronous = NORMAL` or `FULL`?
5. Two tabs: should a leader tab's worker serve the others, or should a
   `SharedWorker` sit in front? The second needs checking in Safari.
