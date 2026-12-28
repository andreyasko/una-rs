# Web client candidates: Solid 2 (Solid Router, TanStack Router), Leptos, Dioxus

> **Status:** history. Solid 2 was chosen, and the web app has a router of its own now (`web/src/app/router.tsx`); [web-frame.md](../web-frame.md) says how it is built.

Measured on 20 Nov 2026. This follows [web-solid-evaluation.md](web-solid-evaluation.md),
which tested Solid 2 with TanStack Router. All three candidates implement the
same spike:

- the member feed and post view, with client-side navigation
- a catch-all route on `layout/resolve`
- a Studio settings form built from the settings JSON Schema
- a reaction that works offline and is replayed with `Idempotency-Key`

Their code was removed from the repository on 28 December 2026; the links below
go to the last commit that had it.

All three are served on una-rs's origin and run against the same seeded
`una serve`.

| Candidate | Code |
|---|---|
| Solid 2 + TanStack Router 2.0.0-rc.11 | [`spike/solid/web`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/web) |
| Solid 2 + Solid Router 2.0.0 | [`spike/solid/web-router`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/web-router) |
| Leptos 0.8.23, server-rendered in axum and hydrated | [`spike/leptos`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/spike/leptos) |
| Dioxus 0.7.10: web (wasm, rendered in the client, public post from una-rs's HTML) and desktop | [`spike/dioxus`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/spike/dioxus) |

## Recommendation

**Solid 2 with Solid Router**, with public pages rendered by una-rs. It's the
fastest option where it counts for mobile: the first visit.

- It ships 39 KB of gzipped JS against Leptos's 287 KB.
- On the throttled mobile profile, a post is interactive in 0.55 s against
  1.8 s.
- On repeat visits all three are about 0.2 s, so the first visit decides it.

Leptos is better on two counts:

- every route arrives as finished HTML, so content shows at 0.34 s everywhere;
- each component is written once, in the server's language.

The first of these Solid can mostly match (see "Closing the gap"). The second
is the cost of choosing Solid. With most of the code written by Claude, plus a
guardrail test, that cost is a tax, not a blocker. A wasm first load seven
times larger is a cost every new visitor pays.

Dioxus is out for the web for the same reason as Leptos, and more so: it has the bytes of a wasm client (245 KB) without Leptos's server rendering (its fullstack mode needs the `dx` toolchain and wasn't built). It isn't needed for a desktop app either; see "Desktop".

TanStack Router is out: it's 21 KB larger, still a release candidate, and pulls
in Solid 1 peers. Solid Router 2.0.0 is stable, has none of that, and is what
the Solid team ships with.

## Measurements

The method is headless Chrome 157 over the DevTools protocol
(`spike/solid/measure.mjs`), on Lighthouse's mobile profile: 150 ms RTT,
1.6 Mbps down, 750 kbps up, 4× CPU, 412×823 at 2×. Guest visits; median of 3
runs; ms from navigation start. The servers were local, so the network profile
dominates.

The columns:

- "Assets in": the last JS or wasm response finished.
- "Interactive": the app has attached its handlers (Solid: routes rendered;
  Leptos: `hydrate_body` returned) and the content is on screen.

### First visit, cold cache

| Route | Candidate | First paint | Content | Assets in | Interactive |
|---|---|---|---|---|---|
| Post (public, HTML from the server) | Solid + TanStack | 356 | 348 | – | 665 |
| | **Solid + Solid Router** | 340 | 334 | 537 | **554** |
| | Leptos | 340 | 337 | 1797 | 1805 |
| | Dioxus | 356 | 348 | 1643 | 1651 |
| Feed | Solid + TanStack | 684 | 867 | – | 867 |
| | **Solid + Solid Router** | 556 | 733 | 533 | **733** |
| | Leptos | 352 | **343** | 1807 | 1818 |
| | Dioxus | 1656 | 1827 | 1636 | 1827 |
| Studio | Solid + TanStack | 856 | 1017 | – | 1017 |
| | **Solid + Solid Router** | 736 | 897 | 724 | **897** |
| | Leptos | 340 | **336** | 1804 | 1814 |
| | Dioxus | 1660 | 1825 | 1640 | 1825 |

The first spike's runs didn't record "Assets in" (–).

### Repeat visit, files in the HTTP cache

| Route | Solid + Solid Router: content / interactive | Leptos: content / interactive | Dioxus: content / interactive |
|---|---|---|---|
| Post | 185 / 189 | 191 / 205 | 185 / 202 |
| Feed | 365 / 365 | 195 / 213 | 388 / 388 |
| Studio | 379 / 379 | 188 / 201 | 379 / 379 |

### What's sent

Production builds, sizes in KB:

| | Raw | gzip -9 | brotli 11 |
|---|---|---|---|
| Solid + TanStack Router: first-load JS | 169.0 | 60.5 | – |
| **Solid + Solid Router: first-load JS** | 103.5 | **39.4** | – |
| Studio chunk (Solid, either router) | 3.9 | 1.6 | – |
| Solid 2 alone: render, signals, control flow | 38.7 | 15.7 | – |
| **Leptos: `app_bg.wasm`** (`opt-level="z"`, LTO, `wasm-opt -Oz`) | 712.2 | **278.9** | 217.5 |
| Leptos: `app.js` (wasm-bindgen glue) | 57.3 | 9.3 | 7.9 |
| Leptos floor: router, one resource, one signal (wasm + glue) | 401.9 | 154.7 | 127.3 |
| **Dioxus: `app_bg.wasm`** (same build settings) | 554.4 | **232.8** | 185.9 |
| Dioxus: `app.js` (wasm-bindgen glue and its interpreter) | 75.9 | 11.7 | 9.8 |
| Dioxus floor: router, one resource, one signal (wasm + glue) | 442.1 | 169.7 | 139.3 |

## What the numbers say

- **Leptos's cost is bytes, not CPU.** The worry about wasm startup on mobile
  is mostly about compile time, and that didn't show. Chrome compiles wasm
  while it downloads (`instantiateStreaming` with the Liftoff baseline
  compiler). Even at 4× CPU slowdown, hydration finished 8–14 ms after the
  last byte arrived, on every route. What's left is transfer: on the profile's
  1.6 Mbps link, every 100 KB costs about half a second, and 287 KB gzipped is
  about 1.45 s. Serving brotli, which the spike didn't do, would take about
  0.3 s off. A real low-end phone runs Liftoff slower than a throttled M-series
  CPU, but the overlap with download stays.
- **Leptos's floor is high, and wasm grows faster than JS.** The framework
  alone is 155 KB gzipped against Solid's 16 KB. The spike's own code then adds
  about 133 KB of wasm (serde types, the schema form's `serde_json`
  handling, gloo, web-sys bindings) for what is about 20 KB of JS in Solid.
  Generic Rust code is copied for each type it's used with
  (monomorphization), so the member app at NEO's parity would likely reach
  600 KB–1 MB gzipped. That's a projection, not a measurement. Leptos has
  wasm splitting (`#[lazy]`, `cargo leptos --split`), which is experimental
  in 0.8. It wasn't tried.
- **Leptos shows content sooner on routes the server renders.** It renders
  every route, the member's home feed and Studio included, with the request's
  session. So content is in the first response (0.34 s), not after the JS and
  an API round trip (Solid: 0.73–0.90 s). Until hydration, though, that
  content is inert for up to 1.8 s: a member taps "like" and nothing happens.
- **Solid Router vs TanStack Router:** 21 KB less JS, interactive 110–155 ms
  sooner, a stable release, and no invalid peer dependencies. Links are plain
  `<a href>`; the router intercepts their clicks. Paths are typed through
  `Router.paths`. It also has preload functions, `query` and actions, which
  cover what the spike used TanStack's loaders for.

## Closing the gap with Solid

Leptos's advantage on member routes is that their data arrives in the HTML.
una-rs can do the same for Solid without writing any templates. On the first
GET of a member route, the shell carries that route's first answer as embedded
JSON, the way the spike's post page already does:

- the resolved layout and `/me`
- the first page of the feed, or the Studio group

That response depends on the viewer, so it's sent `Cache-Control: private`.
The client starts from it, which removes the API round trip after the JS. Feed
and Studio content would then show when the JS has run, about 0.55 s cold,
instead of 0.73–0.90 s. This needs a server-side route table, which
`layout/resolve` already is, and the services called in-process. Public routes
keep their cacheable HTML from una-rs.

## Other differences that matter

| | Solid 2 + Solid Router | Leptos 0.8 |
|---|---|---|
| Public HTML | una-rs templates, then the client replaces them; each public block is written twice | the same components render on the server; real hydration; written once |
| Server cost per page | minijinja render; the shell is a static file | a Rust SSR render per request (likely comparable to minijinja; not measured under load) |
| CDN caching | public HTML is identical for everyone | the same, if public routes render as a guest (the spike's post route does, through `SsrMode::Async`) |
| CSP | `script-src 'self'`, nothing inline | inline hydration scripts and streamed resource chunks, so a per-request nonce (Leptos provides one) or `SsrMode::Async` with fixed hashes |
| Asset names | content-hashed by Vite, `immutable` | `/pkg/app.js` unhashed unless built with `cargo leptos` and `hash-files` |
| Code splitting | per route, by default (`lazy`) | experimental |
| Types shared with the server | through `openapi.json` and the generated client | directly: the same Rust structs (the spike re-declared a few for brevity) |
| Offline outbox and store | IndexedDB in JS; the sync core could be Rust/wasm, loaded after first paint | in-process Rust, the same code the native apps could use |
| Accessibility primitives | Ark UI (Zag, framework-agnostic), Kobalte 2 alpha | Thaw and leptos-shadcn-ui, young; most behaviours would be written by hand |
| Hydration pitfalls seen | none (the client replaces the markup) | a client-only resource inside `<Suspense>` held the server render at its fallback; fixed by reading it in an effect after hydration |

## Mixing them

Two mixes are possible, and neither is recommended:

- **Leptos islands** (`islands` mode in `HydrationScripts`): the server
  renders everything and only interactive islands ship wasm. It suits public
  pages, but the floor is still well above Solid's whole app, and it gives up
  client-side navigation for members (the islands router is limited).
- **Leptos on the server for public HTML, Solid in the browser:** this still
  writes every block twice, in Leptos and in Solid, so it gains nothing over
  minijinja.

## Dioxus

Dioxus 0.7.10 (0.8 is in alpha) ran the same app, written once in Rust
(`rsx!`, signals, `use_resource`, a typed `Routable` enum). It reaches the
browser through wasm and the desktop through the system webview.

- **On the web it has Leptos's costs without Leptos's server rendering.**
  - The wasm is 233 KB gzipped plus 12 KB of glue, with a 170 KB floor.
  - The spike rendered it in the client, as the Solid apps are. So a post is
    readable at 0.35 s from una-rs's HTML but interactive only at 1.65 s, and
    feed and Studio show nothing until 1.83 s.
  - Its fullstack mode (server rendering with hydration, server functions)
    depends on the `dx` CLI, which builds and wires the two halves together.
    It wasn't built. If built, it would land about where Leptos does.
- **Problems the spike hit:**
  - A wasm client needs `'wasm-unsafe-eval'` in `script-src`, which a JS
    client doesn't. The Leptos spike sent no CSP, so it never surfaced there.
  - Without `dioxus/document`, the router keeps its history in memory and the
    URL never changes.
  - Unhashed `/assets/app_bg.wasm`, served cache-first by the service worker,
    gave a stale build after a rebuild. `dx` hashes asset names; a
    hand-rolled build must too.
- **On the desktop the same code runs as a native Rust process.** Only the DOM
  lives in the webview; components, state and HTTP are native. So there's no
  wasm, no CORS (the spike calls una-rs with reqwest), and the sync core could
  be plain Rust.
  - Measured on this Mac with a release build and three cold starts: the feed
    was on screen 555–804 ms after the process started, including the request
    to a local `una serve`.
  - The binary is 6.8 MB, and the main process held about 105 MB resident.
    WebKit's content processes aren't counted.
  - Only guests were tested: the spike didn't sign in on the desktop.

## Desktop

UNA's desktop app (`UNA/neo/desktop`) is **Tauri 2 with React 19 and Vite**:
about 70,000 lines of TypeScript, plus about 9,200 lines of Rust in
`src-tauri` (tray, notifications, deep links, autostart, updater, single
instance, window state). It uses no Rust UI framework. Tauri doesn't choose a
UI: it shows whatever web frontend it's given in the system webview (WebKit on
macOS, WebView2 on Windows, WebKitGTK on Linux).

Dioxus desktop is built on the same two libraries as Tauri, wry for the webview
and tao for windows. So adopting it for desktop buys no rendering advantage.
What it changes is where the app's logic runs:

| | The Solid web app inside Tauri | Dioxus desktop |
|---|---|---|
| UI code | the same bundle as the web, served from Tauri's local assets | the same components as Dioxus web, which is the costly web client above |
| Logic | JS in the webview; Rust commands through `invoke` for native work | native Rust; the webview only draws |
| Sync core and outbox | the Rust core runs natively in the Tauri process (UniFFI not needed), called through commands; the web build uses the same core in wasm | native Rust directly |
| Native features (tray, updater, deep links, notifications) | Tauri plugins, which UNA's app already uses | Dioxus's desktop API, or wry and tao directly; fewer ready-made pieces, no updater |
| Startup | the webview loads a 39 KB local bundle; no network for the code | about 0.6 s to content here, the webview included |
| Mobile | Tauri 2 mobile, or the native SwiftUI/Kotlin apps on the shared core | Dioxus mobile (also a webview), younger than Tauri's |

**Recommendation: don't adopt Dioxus.** Ship desktop as the Solid app inside
Tauri:

- One UI codebase serves the browser, desktop and (if wanted) Tauri mobile.
- The performance-critical web client stays at 39 KB.
- The shared Rust sync core runs natively on desktop through Tauri commands,
  which is the one thing Dioxus desktop would have offered.
- UNA's existing `src-tauri` (9,200 lines of tray, notifications, deep links,
  updater and window state) carries over as it is. Only its frontend changes,
  from React to the Solid app, and from UNA's API v2 to una-rs.

Dioxus would pay off only for an app that is mostly native Rust with little
web UI. una-rs's clients are the opposite. Its Blitz renderer (Dioxus Native,
no webview) is the one route to a desktop UI outside the webview, and it's
experimental.

## Effort

The plan in [web-solid-evaluation.md](web-solid-evaluation.md) stands: about
5–7 months to retire NEO web and Studio. The router swap changes the effort
very little.

Leptos would remove about 2 weeks of public templates and their guardrail. It
would add:

- work to keep the wasm size down (splitting, keeping generics out of shared
  code), every release;
- accessible primitives written from scratch, with no Ark UI.

Roughly the same total, with more risk on the measure that matters most.

## Not verified

- The timings come from a throttled desktop Chrome, not a real low-end phone.
- Neither server was load-tested.
- The Leptos size projection for a full app is an estimate.
- Leptos's wasm splitting and islands mode weren't built.
- Studio was exercised only as a guest, for every candidate.
- Dioxus fullstack and Dioxus Native weren't built, and the desktop app ran only as a guest.
- UNA's Tauri app wasn't built, so there's no Tauri number to set beside Dioxus desktop's startup and memory.
