# Solid 2 as una-rs's bundled web UI: evaluation

> **Status:** history. The web app was built on Solid 2, with a router of its own and UI SDK: [web-frame.md](../web-frame.md) and [web-ui-sdk.md](../web-ui-sdk.md) say how it is.

Measured on 20 Nov 2026 with a spike in [`spike/solid/`](https://github.com/andreyasko/una-rs/blob/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/README.md)
(removed since; the link goes to the last commit that had it).
It's one Solid 2 app holding the member app and a Studio section. una-rs serves
it on its own origin, renders a public post as HTML, and the client then takes
over. Nothing in NEO, Studio or una-rs's crates was changed.

> **Update:** [web-client-candidates.md](web-client-candidates.md) compares this with Solid Router and Leptos. Solid 2 with **Solid Router** replaces TanStack Router: 39 KB instead of 60 KB, and stable.
>
> **UI library:** UI SDK (`@ui-sdk/solid`) behind thin wrappers took Ark UI's place; Ark UI is the fallback.

**Recommendation: go, in stages.** The approach works. On a throttled mobile
profile, una-rs's HTML shows a public post at 0.35 s and the first app load
costs 60 KB of gzipped JS. The offline outbox, replayed with `Idempotency-Key`,
worked on the first real run. The costs are real but bounded:

- TanStack Router for Solid 2 is still a release candidate.
- Solid's hydration can't adopt markup that una-rs renders, so the client
  replaces it.
- About 39 block kinds would each be written twice.

Effort is under "Effort and plan".

## What the spike does

| Scope item | State | Where |
|---|---|---|
| App shell served by axum | Works: one `index.html` for every path, `no-cache` with an `ETag`; hashed assets `immutable` | `server/src/main.rs` |
| Public post rendered by una-rs, taken over by Solid | Works: minijinja renders the card, the `Activity` is embedded as JSON, and the client starts from it with no request | `server/templates/post.html`, `web/src/main.tsx` |
| Member feed and post view, client-side navigation | Works: guests get `/feeds/public`, members `/feeds/home`. Opening a post is a router navigation (one document load for the session) | `web/src/pages.tsx` |
| Catch-all route driven by `layout/resolve` | Works: any path the client doesn't know is asked of `GET /layout/resolve` and its blocks are listed | `Resolved` in `web/src/pages.tsx` |
| One Studio screen on the schema-form JSON Schema | Settings groups from `GET /admin/settings`, saved with `PUT`. Lazy-loaded, so members never download it. Built and type-checked; not clicked through as an administrator (see "Not verified") | `web/src/studio.tsx` |
| Reaction that works offline and syncs later | Works: verified in headless Chrome (below) | `web/src/outbox.ts`, `web/src/sw.js` |

Types come from the same `openapi.json` as NEO's client
(`neo/packages/una-rs-client/src/schema.ts`, imported by path). The calls use
plain `fetch` rather than `openapi-fetch`. That's a choice, not a constraint:
`openapi-fetch` has no React dependency.

The spike's server stands in front of `una serve` and forwards `/api` to it, so
una-rs's crates stay untouched. In the real thing these routes sit in una-rs's
own router and nothing is forwarded.

## Measurements

The method is headless Chrome 157 over the DevTools protocol
(`spike/solid/measure.mjs`), on Lighthouse's mobile profile: 150 ms RTT,
1.6 Mbps down, 750 kbps up, 4× CPU slowdown, 412×823 at 2×. Every run starts
cold: browser cache, cookies and origin storage are cleared and the service
worker is bypassed. The numbers are the median of 3 runs, in ms from navigation
start. The servers were local debug builds (`una serve` built before the latest
commit, against a small seeded database), so server time is close to zero and
the network profile dominates.

| First load (guest) | First contentful paint | Content shown | Interactive | Bytes over the wire |
|---|---|---|---|---|
| Public post, HTML from una-rs | **356** | **348** | 665 | 62.9 KB |
| Feed, shell plus one API call | 684 | 867 | 867 | 64.9 KB |
| Studio, shell plus lazy chunk plus API (guest gets 401) | 856 | 1017 | 1017 | 64.6 KB |

"Interactive" is the later of two moments: the router has loaded the route and
the app's content is on screen. The runs were tight: post 348–396, feed
680–688, Studio 848–868.

**Bundle sizes**, gzip -9 of the production build (Vite 8, `es2022`):

| Chunk | Raw | Gzipped | Loaded by |
|---|---|---|---|
| `index-*.js`: Solid 2, `@solidjs/web`, TanStack Router RC, member pages, outbox | 169.0 KB | **59.8 KB** | every first load |
| `studio-*.js`: settings and schema form | 3.9 KB | 1.6 KB | Studio routes only |
| `index-*.css` | 1.5 KB | 0.7 KB | every first load |
| `sw.js` | 2.0 KB | – | once, then from cache |
| Baseline: Solid 2 alone (render, signals, `For`/`Show`/`Loading`, async memo) | 38.7 KB | 15.7 KB | – |

So about **44 KB of the 60 KB is TanStack Router plus the app**. The router is
most of that, because the app's own code is small. The member app's whole first
load is 60 KB of JS. A route added later costs only its own chunk.

NEO's bundle wasn't built on this branch, so there's no measured NEO number to
compare against. The una-bench figures in the brief measure server time, not
bytes. The win that matters is that no JavaScript runs on the server: a public
page is a template render inside una-rs, next to an API answer that already
takes about 30 ms at load.

**Offline**, verified by `node measure.mjs offline` against the running spike:

```text
login 200
sw ready true
controlled by sw true
client-side navigation to /posts/1779323274665119944 full loads 1 -> 1
offline: before true 2 after false 1 | offline · 1 to send
reloaded offline: offline · 1 to send | pressed=false
unvisited path offline: Not found (not_found)
back online: online
server says null reactions=1
```

Offline, the reaction toggled at once and was queued. A reload while offline
answered with the shell from the service worker, and it still showed the queued
write and its effect. On reconnect the write was sent with the key it was given
when made, and the server's state matched. An earlier run did the opposite
toggle (`server says "like" reactions=2`).

## What una-rs needs to change

1. **A web router beside `/api/v1`.** For example, a `una-web` crate that
   `una_server::main` mounts:
   - `GET /assets/{*}` from a directory or embedded with `include_dir!`, with
     `Cache-Control: public, max-age=31536000, immutable`.
   - `GET /sw.js` and `/app-shell` with `no-cache`.
   - A fallback that answers the shell, with an `ETag` of its hash.
   - The public routes rendered from templates.

   `Module::register` only adds documented `/api/v1` routes today
   (`Registrar::routes`, `OpenApiRouter`). Modules need a way to register
   undocumented page routes, or the web crate owns the route table and asks
   `layout` for the page.
2. **Server-rendered public routes** that call services directly, not HTTP.
   They render as a guest, so the HTML is the same for everyone: never read the
   cookie, and send `Vary` only on `Accept-Encoding`. A route that isn't
   public, or that the guest can't see, answers the shell. The client asks
   again with the viewer's session.
3. **Cache headers on public HTML**, as the spike sends:
   `public, max-age=0, s-maxage=60, stale-while-revalidate=600`, with an
   `ETag` made from the activity's `version` digest and the shell's hash, so a
   deploy changes every page's tag.
4. **Purging by tag.** The spike sends `Cache-Tag: content:<id>,profile:<author>`.
   una-rs then needs a subscriber that turns `content_docs` version changes and
   profile changes into CDN purge calls (Cloudflare, Fastly or Bunny), deduped
   by `Envelope::id` like every subscriber. The triggers that version
   `content_docs` already cover every write path, so the signal exists. What's
   missing is the outbound purge job and its configuration. Without a CDN,
   `s-maxage` does nothing and `ETag` still saves the bytes.
5. **CSP.** Same-origin, external module scripts plus data in
   `<script type="application/json">` need neither a nonce nor a hash:
   `script-src 'self'` is enough. The JSON is escaped (`<` becomes `<`)
   so it can't close its element. Inline styles inside a post's `body_html`
   would need `style-src 'unsafe-inline'`; sanitized rich text doesn't carry
   them today.
6. **Configuration:** `[web] dir` (or embedded), the CDN purge settings, and
   `http.app_url` becomes `public_url`. `cors_origins` and the `/api` rewrite
   go away, and so does `trusted_proxy_hops` for NEO's own hop. Rate limits
   then see the real client address, which the bench notes flag as a problem
   with NEO in front.
7. **One cost the API doesn't show today.** The first paint for members (the
   shell plus `/me`, then the feed) is two round trips after the JS. An inline
   `/me` and first feed page in the shell, rendered per viewer and so
   `private`, would remove one. The spike didn't do this.

## How much of Studio moves over

Studio is 58 `.tsx` files, 7,933 lines, on Next.js, with React `useState` and
`useEffect`. Its own imports are local: `@/components/ui`, `@/lib/api`,
`use-load`, `confirm`, `lucide-static`. The only framework pieces are
`next/navigation` and `next/link` (27 imports). Nothing in it is
server-rendered, so it moves over as a rewrite of each component's state, not
as a redesign.

- **What ports unchanged:** the API calls, the JSON Schema resolution
  (`resolve` moved almost line for line), the markup and the CSS.
- **What changes:** hooks become signals and stores, `useEffect` loading
  becomes async memos under `<Loading>`, and the links and router become
  TanStack Router.
- **Size:** the spike's settings form is about 130 lines against
  `schema-form.tsx`'s 300. It covers enum, boolean, number and string fields,
  with a JSON fallback for the rest; arrays and nested objects are left out.

Estimate: 70–80% of Studio's lines carry over with mechanical edits. The
largest screens need real rework: `languages/[locale]` (996 lines), page and
menu editors with drag-and-drop, and the agent chat.

## Writing each public block twice

Solid's `hydrate` adopts only markup made by Solid's own `renderToString`,
which marks nodes with hydration keys. una-rs's templates don't make those
markers, so the client **replaces** the server's DOM. The spike clears `#app`
and renders from the embedded data. That works, but it has two costs:

- **The two renders must match, or the page jumps.** The spike shows the first
  mismatch: the server writes the ISO time and the client writes the local
  time. Each such difference is a reflow at takeover, and possibly a layout
  shift.
- **Interactivity waits for the JS.** The post was readable at 0.35 s and
  usable at 0.67 s. The reaction button is rendered `disabled` until then.

There are 39 block kinds (`neo/packages/una-rs-client/src/blocks.ts`). Only the
public ones need a template: post, discussion, profile header, group header,
feed, media, landing text, menus. That's about 12–15. Each template is small
(the post card is one line of HTML), but every change to a card is then made
twice. A guardrail test can hold the two equal: render each template and its
Solid component from the same fixture, normalized, and fail when the trees
differ, the way the guardrails hold the query budgets.

This is acceptable for that set of public blocks if:

- the templates stay deliberately plain (no menus or live state; the client
  adds those after takeover), and
- the snapshot test exists from the first template.

Two alternatives:

- **Islands.** Leave una-rs's HTML in place and mount small Solid roots only
  for interactive parts (reaction, comment box). This avoids the jump but
  means two ways to build a page.
- **Rendering public pages with Solid at build time for each route shape.**
  This isn't possible for live content without JS on the server.

## Where offline breaks

Each of these was seen or follows directly from the spike:

- **Cached pages after a deploy.** A cached page's HTML names the hashed assets
  of the build it came from. After a deploy the new worker drops those assets,
  and an offline reload of the cached page showed the bare server markup with
  no app. This happened in the spike before the fix. The fix: offline
  navigations answer with the current shell, which reads the page's data from
  the API cache. A kept page is the fallback only when there's no shell.
- **Paths never visited.** `layout/resolve` for a path that was never asked
  isn't cached, so the client shows "not found". Fix: precache the resolved
  layout for the app's known route shapes, and resolve by pattern (`/posts/$id`)
  rather than by concrete path.
- **The API cache isn't a store.** The spike keeps the last answer per URL,
  which is enough to reread pages. It doesn't merge changes, apply tombstones,
  or answer a list it hasn't seen. That needs the local store fed by
  `POST /sync` (next section).
- **Conflicts.** The outbox keeps only the last unsent write per target, so
  liking and unliking offline sends one request. It drops a write the server
  refuses with a 4xx (for example, the post was deleted or the viewer was
  blocked), and logs that, with no UI. A real client must show it.
- **Sign-in and session expiry.** A write queued under an expired session gets
  a 401 on replay and is dropped. The outbox should hold it until the member
  signs in again. CSRF is read when the write is sent, so a new session's token
  is used.
- **Ordering.** Writes go one at a time, in order, stopping at the first
  network error or 5xx/429 and retrying later with the same key. That's
  correct but slow for a long queue.
- **Privacy.** The worker caches signed-in API answers on the device: home
  feed, notifications. Sign-out must clear the `api-v1` cache and IndexedDB.
  The spike doesn't.
- **Background Sync** isn't in Safari, so replay happens only when the app is
  open (`online` event, startup).

## The local store: TanStack DB or a Rust core in WebAssembly

- **TanStack DB:** `@tanstack/solid-db` 1.0.0-rc.1.5 peers `solid-js ^1.9`.
  **It doesn't support Solid 2 today.** `@tanstack/db` (the core, also an RC)
  can be used from Solid 2 with a hand-written binding (a `createProjection`
  over a live query). It brings collections, optimistic mutations and a sync
  adapter interface that maps well onto `POST /sync`'s
  `{cursor, holds, changes, tombstones}`. Its weakness here is that the sync
  logic would be written in TypeScript once and again in Swift and Kotlin.
- **A Rust sync core in WebAssembly:** the cursor and holds protocol, applying
  changes and tombstones, the outbox with idempotency keys, and the store
  itself (SQLite through OPFS on the web, native SQLite elsewhere), compiled
  for the web with `wasm-bindgen` and for iOS and Android with UniFFI. One
  implementation of the hard part, tested once, with types shared with the
  server's `Change` union. Costs:
  - a WASM module of roughly 150–400 KB gzipped once SQLite is in it (an
    estimate, not measured here)
  - OPFS sync access handles only in a worker
  - a JS facade per framework

Recommendation: **the Rust core.** Its contract is `POST /sync`, which una-rs
owns, and it also serves Tauri, SwiftUI and Kotlin. Solid sees it as signals: a
store per collection, updated from the worker's change events. Load it after
first paint, so it never sits in the 60 KB first load. Start with what the
spike proved, the outbox and a per-URL cache, and move lists onto the store one
at a time.

## Risks

- **Solid 2 maturity.** 2.0.3 has been stable for 4 days. The API is new: async
  memos, `<Loading>`, `<Errored>`, draft setters on stores, and `For` items
  passed as values or accessors depending on `keyed`. Two things bit the spike:
  - `<Errored>` hands its fallback an accessor, not the error.
  - The DOM runtime moved to `@solidjs/web`.

  Expect patch churn for months.
- **Ecosystem.** These are behind Solid 2 today:
  - **TanStack Router:** Solid 2 support is in **2.0.0-rc.11**; 1.x is
    Solid 1 only. The RC pulls in `@solid-devtools/*` and `@solidjs/meta` that
    still declare `solid-js ^1`, so npm reports invalid peers. None of it
    reached the production bundle, but it's unvetted.
  - **Vite plugin:** `@solidjs/vite-plugin` 3 (Vite 8/9) replaces
    `vite-plugin-solid`, which is Solid 1 only.
  - **TanStack DB:** Solid 1 only.
  - **Kobalte**, the main accessible primitives library: 0.13 is Solid 1,
    2.0 is alpha.
  - **Ark UI** 5.40 declares `solid-js >=1.6`, untested on 2.

  No in-house library is needed for routing or data, but plan to pin versions
  and expect to patch.
- **ui-sdk and accessibility.** NEO's components come from React Native and
  React (`neo/packages/app/ui`). None of them can be used from Solid. The
  accessibility behaviours NEO gets from its libraries would have to come from
  Kobalte 2 (alpha), Ark UI (Zag state machines, framework-agnostic, the
  better bet), or be written:
  - focus trapping in dialogs and sheets
  - roving tab index in menus and tabs
  - combobox
  - toasts with `aria-live`
  - reduced motion

  This is the largest unknown in the estimate. Spike a dialog, a menu and a
  combobox on Ark UI before committing.
- **Two web clients for a while.** NEO web keeps serving until the Solid app
  reaches parity. NEO native (Expo) stays as it is, so the shared
  `neo/packages/app` UI code isn't shared with web any more. That's a real loss
  of reuse.
- **Template drift**, covered by the snapshot guardrail above.

## Effort and plan

Rough sizes for one engineer who knows the codebase, not counting the native
apps:

| Work | Effort |
|---|---|
| `una-web` crate: assets, shell, public routes from templates, cache headers, CSP, config, tests | 1–2 weeks |
| CDN purge subscriber (one provider) and docs | 3–5 days |
| App frame: router, session, i18n from the catalog, realtime socket, error and problem handling, design tokens | 2 weeks |
| Accessible primitives on Ark UI (dialog, menu, tabs, combobox, toast, popover) | 2–3 weeks |
| Member app at NEO web's parity: feeds, items of every kind, composer, comments, profiles, groups, messenger, notifications, search, settings | 8–12 weeks |
| Public templates for about 12–15 block kinds, plus the snapshot guardrail | 2 weeks |
| Studio (58 screens' worth, 70–80% mechanical) | 4–6 weeks |
| Offline: outbox hardening, then the Rust sync core with OPFS SQLite in a worker | 3–4 weeks, then the core ongoing |
| **Total** | **about 5–7 months** to retire NEO web and the Studio app |

Order:

1. Ship the `una-web` crate serving the **public pages and Studio** first.
   Studio is client-only and admin-only, so it carries the least
   accessibility and SEO risk, and it removes one of three deployments.
2. Then public pages from templates. This takes guest traffic, the load that
   saturated NEO in una-bench, off Node.
3. Then the member app, behind a flag, route by route. The router's catch-all
   on `layout/resolve` lets an unported route fall back to a link into NEO
   until it's done.

## Not verified

- Studio wasn't exercised as an administrator. The seeded spike database has
  no admin, and saving needs a recent `POST /me/confirm`, which the spike
  doesn't do. As a guest the screen answers the API's 401, which is the
  tested denied path. The form builds and type-checks against the real
  schemas.
- The timings are from local servers with throttling, not a 2-core box under
  load, and from one machine on battery.
- The WebAssembly core's size is an estimate. Nothing was built.
