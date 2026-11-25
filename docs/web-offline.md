# The web app offline: the sync core in a worker (stage 5)

Stage 5 of the web client track ([review.md](review.md), "Stage 5:
offline") gives the web app a local store fed by `POST /sync`. The store
is the Rust sync core ([stage5-spike.md](stage5-spike.md)) compiled to
WebAssembly, with SQLite on OPFS, in a dedicated worker. This document
says how it is built and checked, and what the first slices build on.
Stage 5.0, 26 November 2026, is the groundwork: the build, the budget, CI,
and the browser gate. Nothing in the app loads the worker yet; 5.1 does.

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
   which una-web serves as immutable, and `web/dist/.vite/sync-core.json`
   names them. una-web never serves a name starting with a dot. Without a
   build they're left in `target/sync-core/lean/pkg/`.

`--check` also runs the store's checks (`conformance::run`) in wasm under
node, with SQLite built as the variant's. `--pkg DIR` writes plain names
for the spike's harness; `crates/una-sync-wasm/build.sh` builds all four
variants that way.

With the build in `dist`, an embedded build (`--features embed-web`)
carries the chunk too, about 870 KB. The release images build the app
without it until 5.1 loads it.

## The budget

`npm run budget` reports the worker's chunk on a line of its own, with a
budget of its own: **420 KB** (`--sync-kb`), the wasm and its glue at the
larger of gzip 6 and brotli 4, as the server sends them. It is in none of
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
  WebAssembly, not `eval`. **For the user to decide** before 5.1: it is the
  one change to the app's security policy the store needs.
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
