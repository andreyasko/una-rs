# The desktop app (stage 5.5, first slice)

2 December 2026. A Tauri 2 app, in `desktop/`, that shows a una-rs server's
own web app (the Solid bundle of `web/`) with the sync core running natively:
una-sync-core over una-sync-sqlite on a real file in the app's data
directory, in place of the wasm core on OPFS. Everything stages 5.1 to 5.4
do works in it the same way, because it is the same code: the stream through
one worker, the store's lists, documents and views, the outbox (with "may not
have been sent" and void), opening offline, and wiping on sign-out and on an
account switch. The app adds a tray with the unread count, the dock's badge,
system notifications and `una-rs:` links. Swift and Kotlin are later slices
("For Swift and Kotlin", below).

## Trying it

Needs Rust (the repository's toolchain), Node 24 and, for the server,
Docker's Postgres as for the rest of una-rs. On macOS 14 or later (the web
view's data store per run needs 14; the app itself builds wherever Tauri 2
does, but only macOS has been run).

1. Build the web app and the sync core on this branch, as for the browser:

   ```bash
   export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH
   (cd web && npm ci && npm run build) && scripts/build-sync-core.sh
   ```

2. A server that serves that build. The desktop app is the server's pages,
   so the server must serve a `web/dist` built from this branch: an older
   build works in the app too (checked with main's), but its worker runs
   the wasm core on OPFS in WebKit, not the native one. Either:

   - your own una-rs (the one on `http://localhost:8093`), started again
     with `UNA_WEB__DIR=<this checkout>/web/dist` in its environment, which
     overrides `web.dir` in its configuration file. No other server change
     is needed: the app's pages are the server's own origin, so neither
     `http.cors_origins` nor anything else is added; or
   - a server of its own with seeded accounts (`seed<n>@example.test`,
     password `password`), a fresh database each time:

     ```bash
     cargo build -p una
     PSQL="docker exec -i una-rs-postgres-1 psql" PORT=8480 E2E_DB=una_desktop desktop/serve-e2e.sh
     ```

3. Run the app (a debug build: about 45 s the first time):

   ```bash
   cd desktop/src-tauri && cargo run -- --server http://localhost:8093
   ```

   Without `--server` (or `UNA_SERVER_URL`), the app asks for the address on
   a page of its own, starts again on it and remembers it; the tray's
   "Change server…" asks again. Quit a copy of the app that is running
   first: it is a single instance, and a second start hands over to it.

4. Sign in as on the web. To see that the native core runs: right-click,
   Inspect Element (debug builds have WebKit's inspector), and in the
   console `performance.getEntriesByName('una-sync-ready')[0].detail.info`
   says `native: true`, SQLite 3.54.1, `synchronous: 2`. The store is at
   `~/Library/Application Support/dev.unars.desktop/sync/http_localhost_8093/<account id>/una-sync.db`.

5. Things to try: send yourself a message from another browser (the tray's
   count rises; with the window in the back, a notification says so); close
   the window (it hides, the stream goes on; the tray or the dock brings it
   back); stop the server and quit and start the app again (the home, the
   inbox and pages you opened draw from the store under the offline line);
   write a message or a comment while the server is down, start it again,
   and see it sent once; sign out from the menu (the store's directory
   goes); `open 'una-rs://open/notifications'` (a bundled build only, see
   "Limits").

A bundled `una-rs.app` (unsigned) is `cargo tauri build` with Tauri's CLI 2
installed (`cargo install tauri-cli --version '^2' --locked`); no bundle was
built for this slice.

## Where it lives

`desktop/`, outside the server's cargo workspace (`exclude` in the root
`Cargo.toml`, and a `[workspace]` of its own), as `examples/site` is:

- `desktop/src-tauri/`: the app (Rust), with its own `Cargo.lock`;
- `desktop/ui/`: the app's one page of its own, where the server is chosen;
- `desktop/drive.mjs` and `desktop/serve-e2e.sh`: the automated run;
- `desktop/icons.py`: placeholder icons (a blue square with a ring).

So `cargo test --workspace`, clippy, `cargo deny` and CI never build Tauri
or need the system's web view libraries (WebKitGTK on Linux), and CI's time
is unchanged. The part that is shared, the store's calls by name over SQLite
files, is a workspace crate, `crates/una-sync-host`, which they do cover.
Nothing in CI builds or tests `desktop/` yet ("What is left").

## Reaching a server (decided here, to confirm)

**The window loads the server's own pages.** The bundle is the server's
(`web/dist`, served by una-web), not a copy in the app:

- **The session is the web session's cookie**, kept by the system's web
  view in its own persistent store (on macOS, WebKit's data for the app's
  bundle id), as a browser keeps it. una-rs accepts a web session only from
  its cookie and a native one only as a bearer token
  (`crates/una-identity/src/viewer.rs`), and the web app speaks the web
  session (`api.ts`'s CSRF header from `una_csrf`). A bearer token in the
  keychain would need the app to serve the bundle and send every request
  itself with the token; `api.ts` is in the first load, whose budget has
  four bytes left. Not in this slice.
- **Offline at launch works as in a browser.** The spike (`target/spike`,
  not kept) found Tauri's web view on macOS 27 runs the server's service
  worker, OPFS, Web Locks, `BroadcastChannel`, module workers and view
  transitions, and that a page the service worker controls opens with the
  server down. So the app needs no shell of its own: stage 5.2's service
  worker keeps the shell and the build's files, and the same rules apply
  (the kept pages, 30 days from the last save, the pointer tied to the
  session's cookie).
- **The server is configurable**: `--server <url>`, `UNA_SERVER_URL`, or
  the one chosen on the app's page (`server.json` in its configuration
  directory). Choosing another starts the app again with it (in place of
  any `--server` it was started with), so only that origin is ever granted
  the store. Account ids are a server's own, so each server's stores are in
  a directory of their own (`sync/<scheme>_<host>_<port>/`: no two servers
  share one, so one's sweep never removes another's).
- **Version skew can't happen**: the app is always the server's build. The
  app's own Rust part has its version, which nothing checks yet
  (`/system/discovery`'s `min_client` would be where).
- **No server change.** The pages are the server's origin, so no CORS
  origin, CSP source or route was added.

The alternative, the app serving the bundle and Rust forwarding `/api` with
a keychain token, is what UNA's own desktop app does (its
`src-tauri/src/api.rs`). It gives a session the web view
never sees, at the cost of a second way for the web app to reach its
server, the shell's first answers, and the socket from Rust. It is the
question below.

## What runs natively

**The seam is the store** (`web/src/sync/worker.ts`'s `Store`,
`sync/pump.ts`'s `OutboxStore`). The worker, the hub, the outbox's sender,
the catch-up and the socket are the same TypeScript in the browser and the
app; underneath, the store is the wasm core on OPFS, whose calls answer at
once, or the app's native core, whose calls answer later:

- The page that leads starts the worker with `native: true`
  (`app/shared.ts`, when `__TAURI_INTERNALS__` is there). The worker loads
  no wasm; each store call goes to its page (`call`), which hands it to the
  app, one at a time in the order made (`nativeRelay`), and back
  (`called`). A worker can't reach Tauri's IPC itself (it has no
  `__TAURI_INTERNALS__`, checked in the spike): the IPC is the page's. The
  server's CSP (`connect-src 'self'`) refuses Tauri's own `ipc:` scheme, so
  Tauri falls back to `postMessage` to the web view's handler, which a CSP
  doesn't govern (its `ipc-protocol.js`).
- **Every store call is awaited** in `worker.ts` and `pump.ts`. With the
  wasm store the value is there at once and the rest runs in a microtask,
  so nothing else runs in between and the browser's behaviour is as before
  (the browser check's sync, offline, outbox and store scenarios pass). With the native store, other work can
  run between a call and its answer. The core sends one write at a time
  whatever the page asks (`in_flight`), which is what keeps a write from
  going twice; the sender also asks again after each answer whether it may
  send (`idle()`), so it doesn't take a write it couldn't send (a test
  without that check still passes: it is the core's rule that holds); and
  the tabs hear the outbox before a tab hears its write is kept, as before.
- **The app answers** with `crates/una-sync-host`: the same calls by name as
  the wasm `SyncStore` (`CALLS`; a test reads the two TypeScript types and
  fails for a call missing), with the same JSON answers, over
  `<data>/sync/<server>/<account>/una-sync.db` under `synchronous = FULL`.
  `null` comes back as `undefined`, as wasm-bindgen answers `None`.
- **The commands** (`desktop/src-tauri/src/sync.rs`): `sync_open`,
  `sync_call`, `sync_close`, `sync_stores`, `sync_has`, `sync_remove`.
  Granted to the server's origin alone, in the main window, at start
  (`grant`); the app's own page isn't (a capability is a local page's too
  unless it says not, which the IPC test found), and no other origin's.
- **A page that loads anew** ends its worker without a word: the app closes
  what that web view had open as the load starts; opening an account's
  store again closes a handle a page that went left. Where a browser's next
  worker waits up to three seconds for the last one's OPFS handles, the app
  takes the store at once: a write the last worker had out goes back to
  waiting as the core opens the store, and is sent again with its key, which
  una-rs answers once.
- **Wiping** (`app/local.ts`): in the app, removing an account's store is
  removing its directory through `sync_remove` (refused while its worker
  has it open; the page tries again for five seconds, as for OPFS), the
  sweep at a worker's start lists and removes every other account's, and
  the offline page's check asks `sync_has`. OPFS is swept too, for a store
  a fallback worker left.
- **A server's build from before this stage** knows nothing of the app: its
  worker runs the wasm core on OPFS in WebKit, as in Safari. **A page of
  another origin** in the window (none should be: the window opens the
  server) would start its worker native, be refused, and keep a socket per
  tab, as a browser whose worker failed.

## Native features

- **Tray**: the icon (a template image on macOS), the unread count beside it
  and in its tooltip, and a menu: Open, Change server…, Quit. A click opens
  the window.
- **Dock badge**: the same count. Both are the stream's own badges
  (`notifications`, `messages`) as the store applies them; nothing asks the
  server.
- **Notifications**: when a count rises and the window isn't in front, one
  system notification says how many ("2 new notifications", "A new
  message"), never what they say: a notification's words are the web app's,
  from the server's catalog. The app's few words are English and Russian by
  the system's language (`src/words.rs`, with Russian plurals).
- **`una-rs:` links**: `una-rs://open/<path>` or `una-rs:/<path>` opens that
  page of the server in the window; a second start with a link hands it to
  the first (single instance). A path is always the server's: a link
  can't name another host.
- **Closing the window hides it**: the stream, the count and the
  notifications go on; Quit is the tray's or the app menu's.
- **Links that open a new window** go to the system's browser. Navigation in
  the window is as in a browser (a provider's sign-in page works), and only
  the server's origin can call the app.

Not in this slice: the updater and signing (both need keys and a release
channel), the keychain (see above), starting at login, the window's
remembered size, more windows, and notifications that open what they're
about (Tauri's desktop notifications report no click on macOS).

## Checks

| What | Where | Proves |
|---|---|---|
| The host's calls | `crates/una-sync-host` tests (9, in `cargo test --workspace`) | a frame kept and read back after reopening; another profile wipes; the outbox queues, sends one at a time, settles; a tombstone makes a write void; a store is removed only once closed; a page that went leaves nothing open; account ids can't leave the root; arguments are checked; every call the worker makes is answered |
| The commands through Tauri's IPC | `desktop/src-tauri` tests (9, `cargo test` there; mock runtime, the app's real access control) | the server's pages open, call, list and remove a store; other origins, the same host on another scheme or port, and the app's own page can't, though that page may ask which server it is; the server's pages can't call the app's other commands; server addresses, links, words, the badges' rises |
| The seam in TypeScript | `web/scripts/test-desktop.mjs` (5, in `npm test`) | the page relays calls one at a time in order whatever order the app answers in, and closes a store a worker left; the outbox's sender sends each write once and in order over a store that answers at once and one that answers late, with kicks racing; offline, nothing is tried and the tabs hear the outbox first; wiping and the offline check go through the app |
| The app itself | `desktop/drive.mjs` (19 checks, run by hand; 4 with `WEB_DIR` and `EXPECT=wasm`) | below |
| The browser | the whole browser check, `web/scripts/e2e-server.sh` | the web app in Chrome is as it was (see "The browser check's runs") |

**The automated run** drives the real app (a debug build) against a una
serve of its own, through a debug-only hook (`src/drive.rs`: with
`UNA_DESKTOP_DRIVE=1`, lines on standard input run in the page, which
reports back on standard output; a release build has none of it). macOS's
web view has no DevTools protocol to attach to, and tauri-driver has no
macOS backend. It keeps its data apart from the app's (a web view data
store and a sync directory of its own; the app reads its lines from a FIFO
of the run's, so the app started again after choosing a server goes on
reading them). In the app's own web view:

- with no server chosen, the app asks on its own page; choosing one starts
  it again on that server, and it is remembered (the later start is with no
  address given);
- signing in starts the worker on the native core (SQLite 3.54.1, FULL, no
  wasm), with the store a file in the account's directory;
- a message sent through the API comes to the page through the worker's
  socket and is kept in the native inbox, and the conversation's page is
  kept as a view;
- with the window hidden, as closing it leaves it, a message still comes
  through the stream and is kept natively, and the store goes on
  answering;
- quit, server stopped, app started again: the member's page opens from the
  service worker and the native store under the offline line, its worker
  on the native core, the inbox shows the conversation the stream brought,
  and the conversation's page opens from its kept view;
- a message written offline (through the channel's `write`, as `queue`
  hands it) goes into the native store's outbox, and once the server is
  back it is sent once and leaves the outbox;
- another account signing in removes the first's store; signing out from
  the account menu removes the last;
- against main's build of the web app (`WEB_DIR`, `EXPECT=wasm`): the
  worker runs the wasm core on OPFS in WebKit, as the app does against a
  server that hasn't this stage.

```bash
cargo build -p una && (cd web && npm run build) && scripts/build-sync-core.sh
(cd desktop/src-tauri && cargo build)
PSQL="docker exec -i una-rs-postgres-1 psql" PORT=8480 ADMIN_PORT=8481 E2E_DB=una_e2e_s55 node desktop/drive.mjs
```

Results: all 18 checks before the hidden window's passed in one run; that
check passed in two later runs, one of which then failed the inbox's text
(the row shows the conversation's newest message, the hidden one: the
check was wrong and is fixed). Those runs, and two more, were cut short when
another session's browser check took port 8480 while this one's server was
down, so no single run of all 19 has passed. Against main's build, 4 of 4.

### What is not proven

- **Composers in the app.** The offline write goes in through the channel
  as the page's `queue` hands it, not typed in a composer; the composers are
  the browser check's, on the same code.
- **"May not have been sent" and void in the app.** Both are the core's
  (and the host's tests reach void through the calls); no run in the app
  holds a write's answer or deletes what a write is about.
- **The tray, the badge and notifications on screen.** The counts' rises are
  unit-tested, and the driven run hides the window and sees a message come
  through the stream, kept natively, with the store still answering (the
  notification's code ran then, off the store's answer path); nobody looked
  at the menu bar or a notification. An unbundled debug build may show no
  notification at all (macOS wants a bundle).
- **The tray's menu**: "Change server…" (a remote page navigating the window
  to the app's own) and Quit never ran; the picker did, at the first start.
- **Restarting a bundled app** after choosing a server (Tauri's restart has
  a path of its own for `.app` bundles); the unbundled restart ran.
- **`una-rs:` links from the system.** The scheme is registered only by a
  bundled app (Info.plist); `cargo run` gets none. The link's mapping is
  unit-tested; no bundle was built here.
- **Windows and Linux**, and macOS before 27.
- **Two windows.** The app has one; the worker's leader election would work
  across web views of one data store, unchecked.
- **The handover, a crash of the page, the back-forward cache** in WebKit:
  the browser check's, in Chrome.

### The browser check's runs

The whole run on this branch's final build passed 816 checks, every
scenario through sync, offline, outbox, store and transitions included, and
then stopped in settings' last part, linking a provider whose address
differs (`settings-vouch-more` not there in time). Settings alone then
passed all 67. Another session on this Mac was running its own browser
check on the same ports (8480 to 8482) at the time, which is the likeliest
cause and not a proven one: a second whole run met that session's server
on 8480 at its start and couldn't run. No whole run passed from start to
end.

## Budgets

Nothing added to the first load or the takeover: the native seam is in
chunks members load after the first paint (`app/shared.ts` in the realtime
chunk, `app/local.ts`) and in the worker. The entry chunk is built from the
same modules; what moved is what it carries of other chunks: their hashed
names, the minified name of an export it reads from `local`'s chunk, and the
order of two preload indices (compared against main's build with the hashes
taken out). The takeover is 51,196 B as sent (51,195 on main; budget
51,200). The sync worker's chunk is 406.6 KB of 420 (406.1 on main): its
script 6.3 KB, the store's calls awaited and the relay.

## Limits

- **macOS only, so far**, and macOS 14 for the driven run's data store.
- **The session lives in the web view's store**, not the keychain: anyone
  who can read the user's files can read the cookie, as with a browser
  profile.
- **One store call at a time through the page**, each a round trip (well
  under a millisecond here): a page drawn from the store reads its kit in
  eleven calls. Fine at this size; a `kit` call in the host would make it
  one.
- **A server's build older than this branch** runs the wasm core in the app
  (WebKit has OPFS), not the native one.
- **Notifications say how many, not what.**
- **A link to another site in the same window** (not a new one) leaves the
  person there, with no address bar and no Back but the page's own.
- **The driven run's leftovers**: each run gives the web view a data store
  of its own (a random identifier, under the app's WebKit data), which
  nothing removes; its sync directory is removed. An unbundled build keeps
  its web view's data by its binary's name (`~/Library/WebKit/una-rs-desktop`;
  the binary isn't `una-desktop`, which UNA's own app's is), a bundled one
  by its identifier, `dev.unars.desktop`.

## What is left

- **The question below**: the app serving the bundle, with a keychain
  token (system-browser external sign-in via `open_in_browser` and
  `una-rs://auth/callback` deep links are in place).
- **CI**: macOS `Desktop` workflow (`.github/workflows/desktop.yml`) now runs
  `cargo fmt`, `clippy`, unit/IPC capability tests, `cargo deny`
  (`desktop/src-tauri/deny.toml`), and release build; the live driven run is
  left.
- **Native menu bar**: localized (EN/RU) App (`Change server…`, `Reload`,
  `Quit`), Edit (Undo/Redo/Cut/Copy/Paste/Select All) and Window menus are
  installed at startup (`src/menu.rs`).
- **The updater, signing and notarisation**, a real icon, starting at login.
- **Notifications with their words**: the web app's renderer, in the page,
  told by the app (an event) when to speak.
- **Links in place**: a `una-rs:` link navigates the window (a full load);
  the router could take it with its view transition.

## For Swift and Kotlin

What they can take from this slice:

- **The store**: `una-sync-ffi` already has the core's calls through UniFFI
  (`keep_view`, `view`, `about` on writes, `void`); `una-sync-host` is the
  same calls by name for a host that relays them (one directory per
  account, a store opened per screen's owner, closed when a page goes).
- **The worker's logic is TypeScript**: the socket, the hub's union of
  holds, the outbox's sender (who it sends as, the retries, a hold during a
  profile switch) and the catch-up. A native app without a web view needs
  them natively. The choice for then: write them once in Rust beside the
  core (`una-sync-host` grows a socket and a sender, and Swift and Kotlin
  get them through UniFFI; the web keeps its worker, or runs that Rust in
  wasm), or once per platform. The first is review.md's "A shared client
  core in Rust".
- **Sign-in**: a native app has a bearer session (`client: "native"`), kept
  in the keychain, and `GET /me` as the web app asks it.
