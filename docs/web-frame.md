# The web app's frame (stage 2a)

Built 21 November 2026 for stage 2 of the web client track. The frame is what
every page of the Solid app in `web/` sits in, and what Studio's screens are
built on: the router, the API client, the session, translations, problems, the
confirm dialog, the realtime socket, design tokens, and the UI wrappers over UI
SDK ([web-ui-sdk.md](web-ui-sdk.md)). Studio's own screens are in
[web-studio.md](web-studio.md).

## What's where

| Path | What |
|---|---|
| `web/src/main.tsx` | Boot: languages, branding, `/me` (only with a session cookie), the navigation and the last catalog, all at once, each with a time limit and retries (`app/boot.ts`); then the router. Routes are lazy but `/`. |
| `web/src/app/boot.ts` | The boot's time limit (6 s an attempt), backoff (1 s doubling to 30 s, for as long as it takes; Retry and `online` ask at once), and the only prose in the bundle: the error screen's words in English and Russian. |
| `web/src/app/navigation.ts` | `GET /layout/navigation`: the layout per screen size, the main menu's, the phone bar's, the account's and the footer's menus for this viewer; asked again when who is signed in, or as whom, changes. Whether this browser folded the rail. `app/screen.ts`: which screen size the window is. |
| `web/src/app/router.tsx` | The router, the app's own since stage 3's review, round 2 (in place of Solid Router, [web-public.md](web-public.md), "Budgets and measurements"): the address as a signal (`useLocation`), `navigate`, `useSearchParams`, links on this origin followed in the page (but the server's own paths: the API, the docs, health checks, robots.txt, the sitemaps, `/og/`, `.php`), a route's lazy component loaded on a link's hover, focus or touch, and `fromServer`, which loads from the server a path reached in the page that the layout doesn't know (UNA's old links, which una-rs redirects; [web-public.md](web-public.md), "Decisions made here"). |
| `web/src/app/transition.ts` | View transitions ([web-transitions.md](web-transitions.md)): `swap`, which every navigation (through the router's `moves`) and in-page swap goes through, `arrive` for a draw that waits, `tag` for the parts that morph. A chunk of its own, asked for once the page is up. |
| `web/src/app/api.ts` | The typed client: types from `neo/packages/una-rs-client/src/schema.ts` by path, type-only. CSRF, `Idempotency-Key`, retries, problems, the confirm hook. |
| `web/src/app/search.ts` | The search API and its minimum query length (2), which search fields share. |
| `web/src/frame/title.ts` | `useTitle`: each page's name in the tab, and focus to its heading after a navigation. |
| `web/src/app/session.ts`, `auth.ts` | `me()`; sign-in (with the authenticator step, and through a provider: "Sign-in through providers" below), sign-out and switching profiles in `auth.ts`, which only the pages making them load. |
| `web/src/app/i18n.ts`, `message-simple.ts`, `message.ts` | The catalog from `GET /i18n/{locale}`, `t()`; `lang` and `dir` on `<html>`. Text and `{name}` render with `message-simple.ts` in the first load; plurals load `message.ts` the first time one shows. |
| `web/src/app/problems.ts` | A problem in words, by `code`. |
| `web/src/app/realtime.ts`, `live.ts` | The WebSocket, `hello`, reconnects; what it learned. |
| `web/src/app/studio-access.ts` | `canOpenStudio(me)`: `/me` holds one of what the routes opening Studio's areas name (`studio-openers.gen.ts`, generated from `openapi.json` and `src/studio/areas.ts`): any `studio.*` permission, and member permissions such as `admin.assign_roles` that Accounts' routes accept. What each part of Studio shows is `web/src/studio/access.ts`'s ([web-studio.md](web-studio.md)). |
| `web/src/app/theme.ts`, `styles/tokens.css` | Light, dark or the system's; the tokens. |
| `web/src/frame/` | The bar, the account menu, display settings, the confirm dialog, the Studio gate; the navigation (`nav.tsx`: the rail, the phone bar, the top layout's sections; `more.tsx`, `links.ts`, and `nav-icon.tsx` with the navigation's own icons, `icons.gen.ts`; `icon.tsx` brings the rest, `icons-more.gen.ts`, to everything else that draws one: both from Lucide by `scripts/icons.mjs`) and the palette (`palette.tsx`), lazy chunks. |
| `web/src/frame/columns.tsx`, `column-edge.tsx`, `splitter.ts` | The edges that resize a page's side columns, a lazy chunk ("The columns' edges", below), and the drag and highlight they share with the sidebar's edge (`rail-edge.tsx`). |
| `web/src/pages/` | Guest home, member home, sign-in, the page a sign-in provider sends the browser back to, account recovery, not-found, and the catch-all that lists a layout page's blocks. |
| `web/src/member/` | The member app since stage 4a ([web-member.md](web-member.md)): a layout page for someone signed in behind its gate (`app/gate.ts`), feeds, the item view, the media viewer, and the store the change stream keeps current. One lazy chunk. |
| `web/src/studio/` | Studio: its bar, its home and its areas, each a lazy chunk ([web-studio.md](web-studio.md)). `commands.ts`: its areas and settings for the palette, loaded by the palette only for those who may open Studio. |
| `web/src/ui/` | The wrappers: dialog (`Prompt`, `Sheet`), menu, tabs, combobox, command (the palette), toast, popover, and a keyboard grid (plain Solid; UI SDK has none). The only files that import `@ui-sdk/*`. |
| `crates/una-web/i18n/` | The app's own words, `web.*`, in English and Russian, served with every module's in the catalog. |
| `web/scripts/` | `check-build.mjs`, `budget.mjs`, `test-checks.mjs` (with `fixtures/`), `test-message.mjs`, `test-api.mjs`, `test-external.mjs`, `e2e.mjs`, `e2e-shards.mjs` (which scenarios run in which of CI's shards), `e2e-server.sh`, `icons.mjs`. |

## How it talks to una-rs

Followed from the server's code, not assumed:

- **The session** is the HttpOnly `una_session` cookie from `POST /auth/login`
  with `client: "web"`; the app never sees it. Its CSRF token is readable in the
  `una_csrf` cookie and as `csrf_token` in the sign-in answer and in `GET /me`;
  every unsafe request sends it as `X-CSRF-Token` (`403 csrf_failed` otherwise,
  `una-identity/src/viewer.rs`). A browser without `una_csrf` has no session,
  so a guest's visit makes no `/me` request and logs no 401.
- **Origin**: browsers add it to unsafe requests and una-rs refuses one it
  doesn't trust (`403 origin_not_allowed`). Everything is same-origin, so
  nothing in the app sets or needs it. The socket's handshake is checked the
  same way. `npm run dev` proxies `/api` to `una serve` and rewrites the dev
  page's own `Origin` (`http://localhost:5173`) to the one una-rs trusts,
  `UNA_HTTP__PUBLIC_URL` (the variable `una serve` reads; default
  `http://localhost:8080`), for requests and the socket; `UNA_API` is where
  it connects (default `http://127.0.0.1:8080`). Any other origin passes
  through and is refused as in production. Checked by hand against `una
  serve`: sign-in through the proxy answers `401 invalid_credentials` from
  the dev page's origin and `403 origin_not_allowed` from another; the
  socket `101` and `403`.
- **Idempotency-Key** on every write, made per intent, but two kinds
  (`UNKEYED` in `api.ts`): `/auth/…`, and the routes the document marks
  `x-una-secret` (since stage 2b: `/me/confirm`, `/me/password`,
  `/me/email`, `/me/delete`, `/me/2fa/…`, the agent providers' create and
  update, the webhook key, and a group's new invite link, whose answer is
  its token). una-rs records nothing of either
  (`una_kernel::idempotency`): before stage 2b it kept a SHA-256 of every
  keyed body for a day, which for `/me/confirm` was a fast, unsalted hash
  of the password beside the slow argon2 one; now it reads the routes'
  marks when it mounts them and records neither a fingerprint nor an
  answer for a marked route. So a key on one of them buys nothing, and the
  client keeps them unkeyed: an unkeyed write isn't sent again when nothing
  answered (a second `/auth/2fa/verify` would find its code spent, and say
  it was wrong, and a second provider create would make two), and the
  person sees `web.problem.network` and presses again. `npm test`
  (`scripts/studio-permissions.mjs`) fails when `UNKEYED` and the marks
  disagree. A keyed write nothing answered, or answered `409
  idempotency_in_progress` or `503` with `Retry-After` up to ten seconds,
  is sent again with the same key, at most twice. Other `409`s also carry
  `Retry-After` on keyed writes; they aren't retried.
- **`403 csrf_failed`** means the cookies changed under this tab (another
  tab signed out and in). The write fails, and the app asks `/me` again, so
  the page shows who this browser is signed in as now, with
  `problem.csrf_failed`'s words. The write isn't sent again with the new
  token: the token held in memory is the old session's, which keeps a tab
  from writing as someone it doesn't show.
- **`/me/confirm`**: an admin write that answers `403 confirmation_required`
  opens the confirm dialog (password, and the authenticator code when the
  account has two-factor on). Confirmed, the write is sent again **with the
  same key** (since stage 2b): una-rs no longer keeps a refusal that asks
  for a step first (`confirmation_required`, `two_factor_required`) under
  its key, so the key runs the write once confirmed and still answers once
  if that answer is lost. (Before, the 403 was kept and the app had to send
  a new key.) Writes refused while the dialog is open wait for its answer
  (one confirmation in flight, shared): one dialog, and each write sent
  again under its own key. Given up, they all fail with a problem
  marked `dismissed`, which pages show as nothing. The code field shows
  when `/me` says two-factor is on, or once una-rs answers `code_required`
  (two-factor turned on in another tab since `/me` was read). A 401 counts as the session ending
  only with `unauthenticated`: a wrong password in the dialog is a 401
  too, and since stage 4k so is `invalid_token` (a mailed link's, or a
  bearer token's, which the app never sends). Since stage 4k the dialog
  isn't only the admin's and not only a password: it offers whatever the
  account confirms with ([web-member-settings.md](web-member-settings.md),
  "4k as built").
- **Problems** are worded by `code`: `problem.<code>` from the catalog,
  worded by the crate that sends the code (since stage 2b also
  `two_factor_required`, `confirmation_required` and `last_admin` in
  `una-admin`, and `origin_not_allowed`, `overloaded`, `timeout`,
  `idempotency_in_progress` and the stack's other codes in `una-api`, so
  NEO and the Next Studio get the same words), else `web.problem.<code>`
  for what only the app meets (`network`), else `web.problem.unknown`
  naming the code. A field's error is `problem.<code>` too
  (`out_of_range`…), else `web.problem.field`. `title` and `detail` are
  never shown.
- **Translations** are `GET /i18n/{locale}`, which una-rs already had: every
  module's messages with the site's overrides. The app's own words are
  `web.*`, added to it by `una_web::WebModule` (`crates/una-web/i18n/en.json`
  and `ru.json`), so they are overridable in Studio like any other. A member's
  language is `account.locale`; a guest's is the one picked here, else the
  browser's first the site serves, else the default. Plurals render with
  `src/app/message.ts`, the rendering half of `una-rs-client`'s `message.ts`,
  copied (Docker builds don't see `neo/`) and run over the server's 138 shared
  cases by `npm test`.
- **The realtime socket** opens when a session acts as a profile, says
  `{"type": "hello", "protocol": 1, "cursor": …}` and keeps the cursor and
  `badges` of each `sync` frame. Closed, it waits 1 s doubling to 30 s with
  jitter (reset after ten seconds connected); `4401` asks `/me` first, `4403`
  reconnects at once with no cursor, `4400` stops, `1013` waits 30 s. Going
  online or back to the tab reconnects at once, or asks for a round.

## Design tokens

`styles/tokens.css`: colours, type, space, radii, shadows and motion as CSS
variables; nothing else names a colour. Dark comes from the system unless the
person chose, and the choice is `data-theme` on `<html>`, set before the first
paint by an inline script in `index.html` that una-rs's CSP allows by its hash
(the first use of the stage 1 mechanism). Every rule uses logical properties,
so `dir="rtl"` mirrors the layout with no other rules. Durations are tokens,
which `prefers-reduced-motion: reduce` sets to 0, and the wrappers' CSS removes
their transitions outright too (UI SDK waits for a part's transitions).

Contrast, checked by computation: focus rings are `--accent` (4.8:1 on the
light background, 7.6:1 dark; a focus indicator needs 3:1); a field's edge is
`--field-edge`, a ring of `--control-border`, 80% on a white field (3.3:1)
and full on the dark one (3.1:1); WCAG 1.4.11's 3:1, which `--line-strong` at
1.6:1 missed); text on `--danger` (the error
toast, the unread badge) is `--on-danger`, white in light (5.4:1) and near
black in dark (7.6:1; white was 2.5:1).

Every page names itself in the tab (`Settings · Site`, `useTitle` in
`frame/title.ts`), and after a navigation, not on the first load, focus
moves to the page's `h1`, so a screen reader reads the new page and the
next Tab starts there; a field the page focused itself keeps focus. The skip
link moves focus to `main` by hand: the router takes in-page links, so the
browser's own fragment focus never happened.

## The controls

Buttons, icon buttons, fields and chips are one set of classes in
`src/ui/controls.css` (first-load CSS), sized and shaped from tokens
(`--control-*`, `--icon-*`, `--radius-control`); `npm run check-build` fails a
control drawn any other way. The set, its rules and the audit it came from
are in [web-controls.md](web-controls.md).

## The UI wrappers

`web/src/ui/` has the six the stage names, ported from the spike's rules
([web-ui-sdk.md](web-ui-sdk.md), "What the wrappers must provide"): pages see
the wrappers' props, reasons in the wrapper's words, `data-ui` attributes for
tests (never UI SDK's `data-slot`), every word from the catalog, motion in CSS.

| Wrapper | Used by | Notes |
|---|---|---|
| `dialog.tsx`: `Prompt` | the confirm dialog | opened by the app and can't be dismissed by accident: a press outside does nothing, Escape and the close icon ask the app. Focus goes back to what had it when the write was made, recorded before the request, since a button can be busy or gone by the time una-rs answers. The spike's `Dialog`, opened by its own button, had no user and no test here; it comes back with its first user. |
| `menu.tsx` | the account menu | actions, links (the router takes them) and a radio group (the profile a session acts as). |
| `tabs.tsx` | Studio > Settings | automatic activation; arrows mirror in rtl. |
| `combobox.tsx` | Studio > Accounts | the spike's (its 100 checks), and here: two characters before a search, arrows with `aria-activedescendant`, Enter, no match, Escape. |
| `toast.tsx` | `notify()` anywhere | the region mounts with the first toast; announced through UI SDK's polite and assertive live regions; F6 in and back. |
| `popover.tsx` | display settings | theme and language; focus in on open, back to the button on Escape. |
| `dialog.tsx`: `Sheet` | the phone bar's More | UI SDK's dialog presented as a sheet: from the bottom, over the home indicator's inset; Escape, a press outside, the close icon or a swipe close it, focus back to More. |
| `dialog.tsx`: `Drawer` | the navigation on phones, where it is vertical | UI SDK's dialog from the inline-start edge, over the notch's inset; Escape, a press outside or the close icon close it, focus back to the menu button; a press on an item follows it and closes the drawer. |
| `command.tsx` | the ⌘K palette | UI SDK's command in a dialog: the field is a combobox over a listbox (`aria-activedescendant`), a polite status line, an empty line; local commands filtered and ranked by words (each word in the label, best at a word's start), found ones kept as the server ranked them; each opening starts empty; focus back to what had it. |

**Lazy.** Nothing of UI SDK is in the first load. The account menu and the
display popover are plain buttons that look the same until pressed
(`frame/intent.tsx`): a pointer over one or focus on it starts loading the
chunk, a press swaps in the real control open, with focus in it, and Escape
gives focus back to the real button. ArrowDown and ArrowUp on the account
button open it too, at the first item or the last, before the chunk has
loaded as after. Its name carries the unread count (`Account: Mira, 3
unread notifications`): an `aria-label` replaces the button's content, so a
badge inside it would never be heard. The confirm dialog loads when a write
first asks for it, the toast region with the first toast.

**CSP.** UI SDK writes its own CSS (hidden closed parts, popover resets) as
`<style>` elements, which `style-src 'self'` blocks. Its docs: a
`<meta property="csp-nonce">` with no nonce makes it use constructed style
sheets instead, which no policy blocks. `index.html` has the tag; the browser
check counts CSP refusals on every page it visits (none).

## Sizes

`npm run budget`, as the server sends it (the larger of gzip 6 and brotli 4):

| | KB |
|---|---|
| First view JS (gate: 56.5 since 26 December 2026) | **55.3** on 26 December 2026 (57.9 before), with first load 49.3 (gate 50) and takeover 98.5 (gate 100; 97.7 before): the navigation's chunk brings the 22 icons the frame and the seeded menus draw (`icons.gen.ts`, with the renderer 1.9), and the other 62 (`icons-more.gen.ts`, 3.4) come with what draws them (`icon.tsx`). They were one chunk of 4.5, so a page that draws both downloads 0.8 more in all, compressed apart. |
| First view JS (gate: 58 from 21 to 26 December 2026) | **57.0** on 21 December 2026, when the owner raised the gate from 57 to 58: it had sat 0.02 KB under, and saved views' lazy chunks importing more of Solid lengthened the minified names the entry and the navigation import by, with no new code in the first view. |
| First load JS with sign-in through providers (gate: 50) | **42.0** on 22 November 2026 (41.9 before), first view 48.5 (gate 57), takeover 47.6 (gate 50): the entry gained two lazy routes. The pages themselves are lazy chunks (gzip, Vite's report): `sign-in` 1.3, `auth` 2.4 (the requests and `app/external.ts`), `external` 4.0 (the callback page with the sign-up form), `recover` 1.2, and what they share, `sign-in-parts` 1.2 with 0.4 of CSS. |
| First load JS, stages 2c and 3 together (gate: 50) | **41.8** on 22 November 2026, with first view 48.3 (gate 57) and takeover 47.5 (gate 50): stage 2c's navigation and boot on stage 3's own router. The rows below are each branch's own figures before they were merged. |
| First load JS (gate: 50) | **49.9** since round 3 of stage 2c's review (the deploy told apart from being offline and its reload in the first load, about 0.4, paid for by moving the socket's start and stop into `app/realtime.ts`, the palette's and the confirm dialog's wiring into their own chunks (`PaletteHost`, `ConfirmHost`), and the account menu's and display popover's loading onto `pressed`; `app/notify.ts` and `app/chunks.ts` now share the Solid chunk); 49.9 since round 2 of it (chunks that failed asked for again, `app/chunks.ts`, 0.3); **49.6** after round 1 of it (the entry 5.0, Solid and the router with the API client's reads, the catalog, the boot's retries and the first-load message renderer 44.6, one chunk, `vite.config.ts`); 49.9 when stage 2c was built. Stage 2b's 49.9 was Solid 43.0, the entry 5.7, the API client 1.2. |
| First view JS (gate: 57) | **56.4** since round 2 of the review (55.9 after round 1): the first load and what the frame asks for at once on every page with words, the navigation (`nav` 5.3 with its icons and the palette's shortcut, `links` 0.9, `studio-access` 0.2). `npm run budget` counts it since stage 2c's review (`AT_BOOT` in `scripts/budget.mjs`); before, the 49.9 left out the 5.6 KB every first visit downloaded at once. |
| First load JS (gate: 50) | **40.4** since stage 3's review, round 2: the app's own router (`src/app/router.tsx`) in place of Solid Router, which with what it used of Solid was 10.3 KB of the `solid` chunk (43.0 then, 32.7 now); the app's router adds 1.5 to the entry (6.4), the API client is 1.2. 49.1 at round 1 (the shell's branding is handed to `loadBranding` by the entry; 49.0 before) |
| Takeover JS (gate: 100 since 2 December 2026) | **50.2** on 2 December 2026, when the owner raised the gate from 50 to 100: it sat 10 bytes under 50, and choosing every guest page's `<h1>` the way the server does took 0.25 KB more. **46.0** since round 2: what a page una-rs rendered waits for before the app replaces its HTML, the first load and the resolved page's chunk (the blocks, 4.3) and the message format (1.3) with what they import. 54.7 at round 1, against a budget of 55 that round raised; stage 3 reported 49.0 for this, which left out the awaited chunks (54.9 then) |
| First load JS before stage 3's review | **49.0** at stage 3 ([web-public.md](web-public.md)): the message format (`src/app/message.ts`) is a chunk of its own, asked for as `i18n.ts` loads, beside the site's languages and the catalog the app waits for anyway, which paid for the page data reader (`src/app/embedded.ts`) and the takeover's preload; Solid and the router 43.0, the entry 4.8, the API client 1.2. 49.9 at stage 2b (the API client's longer `UNKEYED`; 49.8 at 2a; 49.3 before 2a's review fixes) |
| First load CSS (not counted) | 2.7 |
| The same app with the wrappers stubbed out | 36.7 (gzip 6 only, before the `solid` chunk; measured once with Vite's API) |
| Stage 1 | 26.8 |

So about 12 KB of the first load is there for UI SDK, though none of its code loads:
Solid's runtime (`@solidjs/signals`' store, `@solidjs/web`) is a handful of
modules the entry needs, and the bundler keeps in them everything any chunk
uses from them, lazy ones included. Stage 0 measured 6.2 KB of this with three
components; six components use more of Solid. Left to itself the bundler also
cut Solid into four first-load chunks, each compressed alone; one `solid` chunk
(`codeSplitting` in `vite.config.ts`) saves 2.9 KB on the wire. The member home
and the socket's code are lazy chunks, which guests never load, and so is the
Studio gate. On 26 December 2026 the first load has 0.7 KB to spare, and the
first view 1.2 KB.

Stage 2c paid for what it put in the first load (the boot's time limits and
retries, the fallback words, the navigation's loader and room, the search
field and ⌘K) by moving out what the first load didn't need: the whole
message renderer (1.8 KB; plurals load it, `message-simple.ts` renders the
rest and is checked against it over the shared cases), sign-in and the
profile switch (`auth.ts`), and one chunk fewer (the API client, the
catalog and the boot share Solid's chunk, which saves each chunk's own
compression overhead). The rail and the bar are a lazy chunk the frame asks
for at once (`nav`, 5.3 KB with its 49 icons and the palette's shortcut,
and 1.0 KB of CSS), counted in the first view; the palette another (9.0 KB,
with UI SDK's command, 68 KB with the UI SDK chunks it shares, loaded only
when it is opened), Studio's palette commands a third (0.5 KB), loaded only
for those who may open Studio. The review round paid for what it added to
the first load (the boot's growing limits, Try again dropping an attempt,
the fallback's language, the bar after the page) by moving writes out of it
(`app/send.ts`: `send`, its retries and the confirmation, 0.6 KB; a guest's
first page only reads) and the palette's shortcut into the navigation's
chunk.

Studio gate. The frame has 9.6 KB to spare since stage 3's review, round 2
(1.0 KB at stage 3, 0.1 KB before), and a rendered page's takeover 4.0.

Lazy chunks (gzip, Vite's report): the account menu 10.8 plus UI SDK's shared
14.1 and its popup layers, the confirm dialog 4.8, toasts 8.8, Studio 1.5,
Settings 6.7, Accounts 19.2 (the combobox).

## Pages una-rs renders (stage 3)

A page the server rendered for guests comes with its data (`una-page`), and a
signed-in browser's shell with `GET /me` and the page as they see it
(`una-first`); `src/app/embedded.ts` hands each out once, for the path it was
made for, so the first view asks for neither. The app replaces the server's
markup with its own components (`src/blocks/`), which render the same trees as
the server's templates: no hydration. [web-public.md](web-public.md) has the
whole of it: the block kinds, caching, purging, SEO and the snapshot guardrail.

## Studio's gate

`/studio` and everything under it is `frame/studio-gate.tsx`, itself a lazy
chunk. It loads Studio's chunk only when `canOpenStudio(me)` holds; a guest is
asked to sign in (and comes back), a member without access is told so, and
neither downloads Studio. `canOpenStudio` is "holds one of what the routes
opening Studio's areas name", read from `src/app/studio-openers.gen.ts`, a
short list `scripts/studio-permissions.mjs` writes from `openapi.json`
and `src/studio/areas.ts` and `npm test` checks: any `studio.*` permission
(A3 lists the Studio roles' permissions in `/me`), and the member
permissions the same routes accept (`admin.assign_roles` opens Accounts,
Roles' list and the launcher; `social.moderate` the launcher; each kind's
`manage_categories` Categories), so staff a
site gave those through a member role reach what una-rs would answer for
them, as they do in the Next Studio. Inside Studio each area shows to those
holding what its routes name ([web-studio.md](web-studio.md)). una-rs
checks every Studio route anyway.

`npm run check-build` reads the chunk graph the una-manifest plugin writes
(`dist/.vite/una-chunks.json`: each chunk's static and lazy imports and its
source modules). It fails when a module under `src/studio/` is in the first
load, and when one is in any chunk the entry reaches, statically or lazily,
other than through the gate's lazy import of `src/studio/studio.tsx`: a lazy
member page that imports a Studio module would otherwise pass, while the
bundler moved the module into a chunk every member downloads. `npm test`
proves both: over fixtures (a Studio module in the entry, in a lazy member
chunk, and a lazy member chunk importing Studio's), and over real builds of
the app (Vite's API, in memory) whose entry gets `import './studio/studio'`,
or whose member home gets Studio's area list, which fail while the app as it
is passes. The same check fails on UI SDK in the first load, on a file outside
`src/ui/` importing `@ui-sdk`, and on an inline `<style>` or `style=` in
`index.html`, which `style-src 'self'` blocks and una-web.json can't allow
(it carries script hashes only). `npm test` also runs `test-api.mjs`, the API
client against a fake server: two writes refused at once open one
confirmation and are both sent again, each under the key it was refused
under, secrets go unkeyed and unrepeated, a keyed write is repeated with
its key, and
`csrf_failed` asks `/me` again; the first two fail without their fixes.

## Nothing moves once drawn

What a page draws first is what it ends with, at the same size: a part
whose code or data comes later is either drawn closed, at its final size,
by the page itself (its code asked for on intent), or waited for before the
page is drawn; what arrives on its own later (a count from the socket)
reserves its room or sits where it moves nothing. The member app's pages
follow it by `prepare` in `web/src/member/page.tsx`, and the browser check
holds every member page under 0.02 of layout shift, first load and repeat
visit ([web-member.md](web-member.md), "What the page draws first"). A plural
is empty until the message renderer has come (`app/i18n.ts`), so a page that
shows counts waits for it.

## Standing

A signed-in account whose standing limits what it may do always sees why
and what to do about it. `GET /me` says the standing as codes,
`standing: {state, actions, email, until}`, always sent: `state` is
`unconfirmed` (the email isn't confirmed yet), `pending` (the profile
waits for a moderator) or `suspended`, and `null` in good standing; the
state is the derived role `Standing::roles` gives (`crates/una-acl`), not a
permission of its own. `actions` are what the account can do about it
(`resend_verification`, `change_email` for `unconfirmed`), `email` the
address the link went to, and `until` the end of a suspension, which una-rs
doesn't record yet (always `null`). A write refused for the standing
answers `403` with the standing's own code, `email_unverified`,
`profile_pending` or `account_suspended`, never a bare
`permission_denied`. Reads aren't refused for it: a list answers `200`
with what the viewer may see, which can be nothing.

The frame says it in one notice above `main` (`frame/standing.tsx`), drawn
with the first paint at its final size, as the shell carries `/me`:

- **Unconfirmed**: "Confirm your email" with the address, Resend (then a
  minute's countdown, kept for the browser's session; once the server's
  three an hour are spent, the minutes left from `Retry-After`) and Change
  address (the Email pane of Settings).
- **Pending** and **suspended**: what it means, and nothing to press.
- It can't be dismissed. Collapse folds it to its title for the browser's
  session; another standing comes unfolded.
- A write refused with a standing code asks `/me` again, unfolds the
  notice and moves focus to it, as `confirmation_required` opens the
  confirm dialog.

The page says it where it matters: a feed of the viewer's own (home, For
you, Popular, Everyone) that is empty for a limited viewer says why
(`web.standing.feed.*`), and a member's own empty home leads to people to
follow instead. Only the composer says why it is off before it is
pressed; other writes are refused by the server and reveal the notice. The composer's line stays, `aria-disabled`, saying why
under it (`web.standing.compose.*`); pressed, it reveals the notice.

It follows the stream: a change to the account's roles or standing (the
address confirmed in another tab or on a phone, a suspension, an approval)
reaches every socket of that account as a `me` frame, `getMe`'s answer
without the CSRF token ([sync-design.md](sync-design.md), section 4). The
notice leaves or comes as a view transition (`same`, the notice named
`vt-standing`; [web-transitions.md](web-transitions.md), "The standing
notice"), with no reload.

## The browser check

`web/scripts/e2e.mjs`, run by `web/scripts/e2e-server.sh`: a fresh database,
`una migrate`, `una seed --people 40 --follows 3 --posts 1 --groups 3`, then
`una serve --with-worker` on 127.0.0.1:8160 with `[web] dir` = `web/dist`,
then headless Chrome over CDP on 8164 with trusted key and mouse events, as
the spike's `a11y.mjs`. The port must be free (a Chrome already there isn't
the run's, and the run stops rather than drive it); at the end Chrome is
asked to close (`Browser.close`) and killed after three seconds, and killed
too if the run throws. The script makes its accounts through the API on
localhost: a member (given `member` and a verified email by `una admin
grant-role`, so it may make a second profile) and an admin (`grant-role
admin`, then two-factor through `/me/2fa/totp`, as una-rs asks of admins; the
script computes the codes), and a third member for the two-tabs case.
Passwords are random and never printed. It switches Russian on for the site
through the admin API.

CI runs it on every pull request that touches the app or the server, and on
`main`, in the shards of `web/scripts/e2e-shards.mjs` side by side, each with a
server and a database of its own (`E2E_SHARD=store scripts/e2e-server.sh` runs
one). A scenario starts from any session or none, and is in exactly one shard:
`node web/scripts/e2e-shards.mjs --check` fails otherwise.

Last run, 23 November (stage 4a, the member app: [web-member.md](web-member.md),
"Budgets and checks"), Chrome headless, macOS: **369 of 369**, 89 of them the
`gate`, `feeds` and `item` scenarios of `scripts/e2e-member.mjs`, which run
before the provider scenario with the run's own members (no accounts of its
own: registrations are limited by the hour). The member home is now the
layout's home with the feed, so the member scenario's checks of "who you
are" read it beside the feed; the new-build scenario's route whose chunk is
gone is met as a guest, since a member's pages are one chunk every page of
theirs has loaded. With `--shots` the run signs the owner in three more
times at its end, eleven in all, and una-rs takes ten sign-ins for one
email from one address in a quarter of an hour (fixed windows): such a run
passes only when it crosses a window's edge, so the count is taken without
`--shots` and the pictures from a run of their own (`E2E_ONLY=member` for
the member app's).
Before that, 22 November (sign-in through providers), Chrome headless,
macOS: **282 of 282**, 34 of them the `providers` scenario below, which
sets the other scenarios' paused-request handlers aside while it answers
its own (three of them are never removed, and one letting a request go on
beat the answers stood in here) and signs the owner back in afterwards.
Before that, 22 November (stage 2c's review, round 3), Chrome 158 headless,
macOS: **175 of 175**, with the stylesheet-gone and new-build scenarios
below. Before that, round 2: **163 of 163**, with the chunk-failure
scenario below. Before that,
22 November (round 1): **155 of 155**, the new checks below for what the
review found.
Before that, 21 November (stage 2c): **142 of 142** with the navigation,
palette and stalled-boot scenarios below; the
run now gives the member, editor and staff `premium` with `--verify-email`
to confirm their email, as `member` follows from a confirmed email since A4
and can't be given (the run failed at its setup on this base before).
Before that, 21 November (after the review fixes), Chrome 158 headless, macOS:
**74 of 74 passed**. Since stage 2b the admin is an owner (`una admin
grant-studio-role`, as A3 made Studio the Studio roles'), the checks below
run on the new Studio screens, and Studio's own scenarios are in
[web-studio.md](web-studio.md), "The browser check": **103 of 103** in all
(`web/e2e-results.json` has what each saw).

| Scenario | Check |
|---|---|
| guest | the guest home and a sign-in link; no `/me` request; no Studio or UI SDK chunk in the first load; `lang` and `dir` from the catalog; titles (`Welcome to UNA` on the home page, `Sign in · UNA`, `Page not found · UNA`); the skip link is the first Tab, Enter focuses `main` and the next Tab lands inside it; `/studio` asks to sign in with `?next=/studio` and loads no Studio chunk; an unknown path is the not-found page; a wrong password shows `problem.invalid_credentials`; the footer's theme menu by keyboard opens above its button, Dark sets the theme and closes it, focus back on the button |
| member | sign-in reaches the member home, which names you; script sees `una_csrf` but not the session cookie; the socket says hello and gets a `sync` frame, on the API's own origin; no Studio link; Enter on the account button loads the menu and opens it with focus on the first item; `aria-haspopup=menu`, `aria-expanded=true`; ArrowDown, End, Home; ArrowUp wraps; Escape closes and gives focus back; the profiles as radio items; choosing one switches the session; the home lists both; the home's switch button switches back with focus on the heading; ArrowDown and ArrowUp on the not-yet-loaded account button open the menu at the first and the last item; Sign out ends the session (no CSRF cookie) with a toast, announced through the polite live region; F6 into the toast region and back |
| studio-denied | a member without access is told so and loads no Studio code |
| two-tabs | another sign-in replaces the cookies under a signed-in page; its next write is refused `csrf_failed`, the page shows the new account and says why |
| me-unknown | `/me` answering 503 at boot (CDP's Fetch domain): `/studio` says who is signed in couldn't be checked, not that an admin has no access, and the bar offers Try again rather than Sign in; Try again opens Studio |
| admin | sign-in with the authenticator code; Studio in the bar; Studio's chunk and its ten areas; a rail link moves focus to the new heading and names the page in the title; the people search: one character sends nothing and says what to type, `ada` lists people with a count, `aria-activedescendant` and ArrowDown with focus in the input, Enter chooses and closes, no match says so, Escape puts back the chosen name; a named tablist; ArrowRight, End, Home, ArrowLeft wrapping; Tab into the panel (focus inside the shown `tabpanel`); one panel; the admin write opens the confirm dialog (`aria-modal`, focus on the password); the bar and `main` inert and the dialog not, waited for (UI SDK sets `inert` a moment after the dialog shows); Tab stays inside and wraps; a press outside doesn't dismiss; Escape gives up with focus back on Save and the edit kept; nothing saved; a wrong password refused inside, in the catalog's words; confirmed, the write goes again and saves; the bar shows the new name |
| reflow | at 320 px wide, none of twelve pages (the homes, sign-in, not-found, Studio and its areas) scrolls sideways |
| rtl | Studio's rail at the right; ArrowLeft selects the next tab; the account menu lines up with its button's inline end |
| russian | Russian from the account menu's language; `0 непрочитанных` (Russian plural rules); it's the account's language now |
| dark | the system's dark gives the dark tokens; Light wins over the system; kept across a reload, set before paint by the hashed inline script |
| motion | full motion: the menu transitions; reduced: no transition, the duration tokens 0 |
| navigation | 1280: the rail is the site's `main` menu in its order with icons, the current item `aria-current=page`, no phone bar, no UI SDK in its chunk; folding it gives the page the room, says so on its edge, is kept by the browser and holds across a reload before the rail's chunk comes. Since 17 December: a press on the sidebar's edge folds and unfolds it; a drag sets its width, at most 360 px, kept by the browser and holding across a reload before the rail's chunk comes; dragged under 200 px it stops at 200, well under it folds. 390: the bar at the bottom, 56 px or less, four items and More, no rail; a guest's bar leaves out Activity (`visible_to` member); the bar's padding keeps the safe-area inset; More by keyboard opens a sheet at the bottom edge with the bar's About and the rail's other items, Escape gives focus back to More; a press in More follows and closes it, More marked as holding the page. A member's bar has Activity with the unread notification another member's follow made, in the badge and in words, and the API says the count is the stream's `notifications` badge; the account menu is the site's account menu with Notifications' count and Sign out last. horizontal on every screen without the phone bar puts the main menu's items in the top bar, with no sidebar and no phone bar, and at 1280 and 768 on `/people` the page doesn't scroll sideways and the site's name and the account button stay on screen. Since 14 December: a guest's navigation is the visitors' menu (Home, About) in the top bar with no sidebar and no phone bar; given the members' layout, at 1280 the sidebar replaces the top bar from the window's top, with the site at its head and search, display and sign-in at its foot; at 390 the menu button opens the drawer with the main menu as phones show it, focus inside, Escape gives focus back to the button, and an item followed closes it. Since the review: ⌘ or Ctrl alone and ⌘C or Ctrl+C load no palette code; at 768 the rail is icons alone with no edge to fold it; the bar's padding rule names `env(safe-area-inset-bottom)` and the viewport has `viewport-fit=cover`; the bar comes after `main` in the document; More says in words that the page shown is inside it, and with `bar_items` 1 the count inside it |
| columns | 16 px between two columns whatever frames their blocks have; a drag on the edge between them sets the side column's width from 200 px to a share of the page, kept by the browser and held across a reload before the edge's chunk comes; the arrow keys, Home and End; Enter or a double click resets it; an edge each side where there are three, none where the columns stack |
| palette | Ctrl+K opens a dialog whose focused field is a named combobox over a listbox; "seed" finds people and groups with one search after typing pauses; the polite status counts them; ArrowDown highlights with focus kept in the field; Enter goes to the person and closes; the bar's search field opens it too, a member sees no Studio and loads none of its code; Escape gives focus back to the search field; the owner finds Roles by name, highlighted first, Enter opens it; and a setting ("Shortest password") by Configuration's words; since the review: ⌘K (Ctrl+K off a Mac) then typing at once, with the palette's code slowed, opens the field with what was typed; `aria-keyshortcuts` names this platform's shortcut alone; one emoji is too short to search (the prompt, no request, no failure); an owner's Studio count is asked once |
| chunk-failure | since round 2: the navigation's chunk failing once at boot is asked again and the rail comes; the palette's chunk and its UI SDK stylesheet failing at the first ⌘K leave it closed and a toast in the catalog's words; the next ⌘K opens it with that stylesheet applied, and the search field does too; none of it an uncaught error; ⌘K with the Russian layout's л on `KeyK` opens it, л on `KeyL` doesn't. Since round 3 the second ⌘K waits for the toast (the failed attempt has settled), and nothing says a new version is out, as the server still has the page's entry script. Since round 4: the navigation's chunk and its stylesheet answered 503 (CDP's Fetch domain, as a server being deployed) through five attempts, `online` cutting each wait short, both come once the server has them, and the rail has the stylesheet's rules |
| stylesheet-gone | since round 3: a stylesheet una serve answers 404 for (one added to the page, as a deploy that removed it) doesn't keep other chunks from coming: an owner's write that needs confirming opens the confirm dialog; at 390 More opens, the palette opens, and a tab bar link to a page whose chunk hadn't loaded shows it; since round 4 the stylesheet is asked for again once and, a HEAD for it answered 404, not before the chunks after |
| new-build | since round 3, a deploy as CDP's Fetch domain answers it (404 for the page's entry script asked with HEAD, the palette's and the resolved page's chunks): ⌘K leaves the palette closed and shows the note that a new version is out, an alert in the catalog's words with Reload, and no toast about the connection; a rail link then loads its page from the server; on a fresh page a rail link whose chunk is gone moves the address to it (the app's own router does at once; a reload then loads that page), shows the route's fallback under the note and asks for the chunk once, not every 30 s; Reload loads the page again; no uncaught error |
| stalled-boot | the catalog's requests held unanswered (CDP Fetch, cache off): after the time limit the frame shows the error screen in the bundle's words, English for `en-US` and Russian for `ru-RU`, never a blank page; let through, Try again shows the app; since the review: index.html's outline within 1.5 s; the Offline screen with the page's `lang` its words', an alert and not busy; Try again asks anew at once; the shortcut pressed while offline opens nothing later; once answered, focus is on `main` |
| providers | "Sign-in through providers" above, against a provider standing in. `e2e-server.sh` configures the provider `e2e` (OpenID Connect, `sign_in.allow_private_networks`) at `http://127.0.0.1:PORT+2`, and `e2e.mjs` serves it there in its own process: a discovery document, an ES256 key, an authorization endpoint that approves at once as whoever the check says is at the provider (or refuses), a token endpoint that holds the code to its PKCE challenge, and userinfo. So the start, the redirect, the callback, the token's checks and the accounts are una-rs's own. The button under the password form, by the provider's name, nothing loaded from elsewhere; no provider offered (discovery's answer stood in) is the password form alone, child for child; Enter on the button signs a new person up and lands on `?next=`, with one start and one callback posted, neither keyed, and nothing left in `sessionStorage`; the callback held (CDP Fetch): the working page's words in a status region; a returning person signed in, a `?next=` on another origin leading home; an account with two-factor asked its code, the field focused and the address without the provider's code, the step shown again after a reload, the code finishing on `?next=`; a provider that gave no name or email: the sign-up form, its heading focused, the email required with the form's help line, the agreement with its two links, shown again after a reload with no second callback; a taken username refused in the catalog's words with what was typed kept; the form making the account; an email an account with a password has: `external_link_required`'s words under its own heading, the ways into the account, nobody signed in, nothing kept, focus on the heading; a refusal at the provider said with no callback posted, and Try again starting a second sign-in that keeps `?next=`; the provider's token endpoint failing: `provider_unavailable`'s words, the callback posted once; the callback's request dropped (CDP Fetch): Try again posts the same callback, one start and two callbacks; `external_state_invalid` (the answer stood in): its words and the provider's button; a callback address the tab didn't start: no callback posted; an unknown provider's address; at 390 px, left to right and right to left, the sign-in page and an outcome inside the card; with passwords off (`una admin password-sign-in off`): no form, the provider's button and the recovery link; the recovery page sends the mail and says the same whoever asks; a recovery link posts nothing until pressed, a bad token is said, a second factor (the answer stood in) asks its code; and the provider still signs in. Stood in through CDP, not the server's own: no provider offered, `external_state_invalid`, the dropped callback, and a recovery that asks the second factor (the mail's token isn't the check's to read). |
| page | no CSP refusals on any page; no uncaught errors |

Since stage 4b (23 November, [web-member-notifications.md](web-member-notifications.md))
the bar has a bell for members on screens wider than 640 px, which carries
the unread count (the account button repeats it only on phones) and opens
a quick view whose code its press loads; the tab's title leads with the
count, `(3) Home · Site`; `app/realtime.ts` hands the socket's frames to
whoever asks (`onFrame`); and the run has a `notifications` scenario,
described there.

Not verified: screen readers, Safari, Firefox, touch and the sheet
presentation, the socket's reconnects (nothing closed it during the run),
offline, a session that expires while the app is open, an unread badge (the
seeded accounts have no notifications; the label is read from the source).
Two writes refused `confirmation_required` at once are covered by
`test-api.mjs`, not in the browser: the app has one admin form.

The rtl run sets `dir="rtl"` on English text (there is no rtl locale to
load), so `studio-1280-rtl.png` shows the layout mirrored with bidi
artefacts real rtl text wouldn't have, such as a sentence's period at its
start: the screenshot is for the layout, not the text.

## The frame's layout and navigation

Screenshots in [`web/docs-shots/`](https://github.com/unacms/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/web/docs-shots) (1280 and 390 wide,
light and dark; one rtl), made by the same run with `--shots` and removed from
the repository since: the link goes to the last commit that had them. Stage 2c adds
the navigation's: `rail-1280-*`, `palette-1280-*`, `bar-390-*`,
`more-390-*` and `palette-390-*`, light and dark, and
`stalled-boot-1280-light` (the Russian error screen); the others now show
the rail and the phone bar.

- **One bar, two sections** (stage 2a; since 2c the `top` layout, and the
  rail below is the default). A sticky top bar, 64 px (56 compact), translucent over the
  page: the site's mark and name, the sections (Home, and Studio for those who
  may open it) as capsule tabs (UNA's guest menu: Small, Capsule) under a
  sliding mark, then search and the account at the inline end, small capsules
  too (36 px, 32 compact), as UNA's guest header. The sections stay in the bar while they fit
  beside the rest and take a row of their own under it once they don't
  (`frame/fit.ts` measures the parts, at any width). Phones hide them: the
  palette's button shows Lucide's text-search there and the palette is the
  menu, its Go to holding the sections beside search and the actions, as UNA's
  and NEO's menu button.
- **The account is a menu, not a page.** The avatar and name open the menu:
  the profiles to act as (when there's more than one), Home, Studio, Sign out.
  A dot beside the name is the socket (green live, amber reconnecting), and a
  badge the unread count, so the state of the session is in one place.
- **Studio is a section, not a second app.** The same build and the same
  session. Under `/studio` a bar of its own takes the place of the site's top
  bar and rail ([web-studio.md](web-studio.md)).
- **Confirming is a dialog over the work.** The edit stays where it was; the
  dialog asks only for what the session needs and sends the write again.
- **Display settings in menus**, not a settings page: the language, the theme
  and the accessibility choices apply at once, so there is nothing to save.
  Since 15 December they are the footer's and the account menu's, as UNA's
  and NEO's (below, "The footer").

### The root page

`/` is a page per audience, as Vercel's and Expo's root (17 December): guests
get the landing at `/home`, members the page Studio names for them (Studio,
Structure, Navigation, "Page at /": the dashboard by default, or the feed, or
the landing). una-rs resolves `/` to that page (`navigation`'s `guest_home`
and `member_home`), and every page is the same at its own address, so a
member can open `/home` too, and anyone may link to `/dashboard` or `/feed`.
The dashboard lets in everyone signed in (since 29 December; members alone
before, so an account whose email wasn't confirmed yet landed on the guests'
page). Someone signed in whom a site's own choice of members' page doesn't let
in still gets the guests' page at `/`, not a 404.

- **The landing is a page like any other**, built in the Pages builder, not
  a Designer snippet as UNA's splash is: an Intro block (`layout.intro`: the
  picture of shapes NEO's splash has, the title and the slogan, in the
  viewer's language) beside the sign-in form block (`layout.form` of
  `identity.login`), on a wide page whose sidebar falls below the intro on
  phones. A member sees a Dashboard button under the intro, where a guest
  has the form, which is shown to guests only.
- **The sign-in form posts**: una-rs renders it with `method="post"`, so a
  submit before the app has taken the page over never puts the password in a
  URL. The app signs in from the block, asks for the authenticator code when
  the account has two-factor on (its code step loads then), and goes to `/`.
- **The splash is a stage before the home page**, off on the web by default
  and on in the apps; where it is on it is answered at `/` only, with the
  sign-in form behind it, as before.
- **Members' `/` is their home in the member app**: whichever page it is,
  it has the account beside it (`pages/member-home.tsx`) and is named Home.
  The dashboard's tiles (`member/dashboard.tsx`) lead to each count's page.
- **The browser check** (`E2E_ONLY=landing`) signs in on the landing's form,
  opens `/home` as a member, and checks the dashboard default; the rest of
  the run gives members the feed at `/`, which its scenarios were written
  for (`scripts/e2e-server.sh`).

### The main navigation

The app's sections will grow with stage 4 (feed, notifications, messages,
groups, profiles, search) and Studio's areas with stage 2. Three patterns:

**A. Top bar with sections, and a rail inside Studio (built now).**
Desktop: sections in the bar; Studio's areas in a rail. Phones: sections on a
second row.
- For: the least chrome; content gets the full width; Studio's rail is the
  pattern admin tools use; one bar to learn.
- Against: past five or six sections the bar fills and the phone row scrolls,
  hiding sections; notifications and messages want counts the text links don't
  show well; reaching the bar on a tall phone is a stretch.

**B. Left rail on desktop, bottom tab bar on phones (NEO's and most social
apps').**
Desktop: a rail of icons and labels for the sections, the bar keeps search
and the account. Phones: four or five tabs at the bottom, the rest in the
account menu. Studio keeps its own rail beside the app's, or replaces it.
- For: every section one press away with a count on it; thumbs reach the
  bottom bar; what members of NEO already know.
- Against: two rails in Studio, or a rail that changes meaning there; the
  bottom bar takes 56 px of every phone screen and needs a choice of the four
  that matter; icons need labels to be clear.

**C. Top bar plus a command palette (⌘K), with a compact rail.**
The bar holds the site, a search-and-go field and the account; ⌘K (or the
field) opens UI SDK's `command` over everything: sections, Studio's areas and
settings by name, people and groups by search, actions ("new post", "switch
profile"). A narrow icon rail or the phone's bottom bar carries the three or
four daily sections.
- For: scales to Studio's 58 screens and the long tail of modules without a
  deeper menu; keyboard first, which admins want; one place to find a setting
  ("where is the email from-address?") instead of knowing UNA's tree.
- Against: a palette is invisible to people who don't know it's there, so it
  can't be the only way; one more lazy chunk; search across content needs the
  search API to answer fast.

**Recommendation: B for members, with C's palette added for everyone, and
Studio's areas in the palette and in Studio's own rail.** Members get the
bottom bar on phones and a rail on desktop, with counts; admins get ⌘K to jump
anywhere, which is what makes 58 Studio screens navigable without UNA's
launcher. A stays as long as there are only two sections, which is now.

**Decided 21 November: B, with the ⌘K palette.** What fills it follows UNA's
settings rather than code:

- The rail and the phone bar show the site's menus, which Studio's
  Navigation edits. Each item keeps its `visible_to` roles, `platforms` and
  `hidden_on` screens, as items of UNA's `sys_site` and `sys_application`
  menus keep their levels and "Hidden on".
- Which menu fills which slot is a setting, as UNA's `sys_api_menu_top` picks
  the menu NEO shows on top. By default the rail shows `main` (UNA's
  `sys_site`), the phone bar the first four items of `application` (UNA's
  `sys_application`) with the rest under "More", and the account menu
  `account` (UNA's member toolbar). A site with no `application` menu gets
  the first items of `main`.
- Counts on items (notifications, messages) come from the item's target, not
  from a list in the app.
- The layout itself becomes an appearance setting later, as Designer's
  header layout is in UNA. B is the default; A stays available. (Done 14
  December, per audience and screen size: "The layout per screen" below.)

#### The layout per screen (14 December)

UNA splits its navigators by audience: Designer gives visitors one page type
and members another (`sys_pt_default_visitor`, `sys_pt_default_member`).
Standard is the header with the site menu (`sys_site`, or the visitors'
`sys_site_visitor`); Application is Artificer's sidebar
(`pt_application.html`): the logo and the search at its head, the menu
(`sys_site_panel`), the account at its foot, a drawer below 1280 px. una-rs
keeps the split and makes it per screen size, since a sidebar that suits a
desktop is often wrong for a phone:

- **The settings.** `member` and `guest` in the `navigation` group each say,
  for desktops (1024 px and wider), tablets (641 to 1023 px) and phones,
  whether the navigation is **vertical** or **horizontal**, and whether
  phones have the bar at the bottom (`phone_bar`). Studio > Settings >
  Navigation draws them as a grid: a row per screen size, a column per
  audience, a segmented control in each cell (`studio/nav-arrangement.tsx`).
  `GET /layout/navigation` answers the viewer's `arrangement`, and `layout`
  (their desktop's, `rail` or `top`) for clients with one choice.
- **Vertical** on a desktop or a tablet is the sidebar, and there is no top
  bar: the site's mark at its head, then the menu, and at its foot what was
  in the bar: search, the Create row under it (since 23 December; at the
  head before), notifications and the account, or sign-in for guests. The
  account's face is 32 px (28 compact, `--avatar-rail`), centred where the
  rows' icons are. The tools are rows like the menu's, their words
  hidden where the sidebar is icons alone (folded, tablets). Create and
  the notifications open beside the sidebar, their top at their row's or as
  near as the window leaves room for, and a chevron at the row's end says so
  (`side="end"` of `ui/menu.tsx` and `ui/popover.tsx`, `ui/beside.ts`; since
  29 December, upward before); the row keeps its quiet fill while its popup
  is open. The account, the last row, opens upward. Its edge (`frame/rail-edge.tsx`, since 17 December) is a
  window splitter and the one way to fold the sidebar (its foot had a row
  for it until 23 December): a press folds it to its icons or unfolds it; a
  drag sets its width from 200 to 360 px (256 by
  default, shadcn/ui's 16rem), and a drag well under 200 folds it; the
  arrow keys move it 16 px, Home and End go to the ends, Enter folds. This
  browser keeps the width (`una.rail.width`), which `index.html`'s first
  script sets before the first paint, as it does the fold. Hovered, a 2 px
  accent line lies over the edge, brightest at the pointer and fading out
  160 px above and below it. Not under 1024 px or in Studio, where the
  sidebar is icons alone. Under a finger (a large tablet) it is 16 px wide
  rather than 8, as nothing else unfolds the sidebar. A page's
  columns have such edges too ("The columns' edges", below); the drag and the
  highlight are shared (`frame/splitter.ts`, `frame/splitter.css`). The Create
  row (`frame/create.tsx`; a primary button until 29 December) is a row like
  the others, its plus alone where they are icons alone, and opens a menu of
  the viewer's `Navigation.add` (UNA's Plus menu: post, group, discussion,
  update, photo, video, file, album, event), whose code its press loads
  (`frame/create-menu.tsx`). It comes in the edge's chunk, as the
  navigation's own chunk is in the first view's budget and had no room for
  it; the frame keeps its 44 px under Search until it lands. Guests and a site that empties the menu get none, and the room
  goes. Its items are links, followed as any link is
  ([web-transitions.md](web-transitions.md)). Not in the
  horizontal arrangement yet, where a member reaches the same pages from
  each list's header. **Vertical on a phone** is a drawer: the top bar keeps
  the tools and gains a menu button that opens the main menu from the start
  edge (`frame/drawer.tsx`, UI SDK's dialog behind `ui/dialog.tsx`'s
  `Drawer`, loaded with the first press), with the same menu as a Create
  section after it.
- **Horizontal** is the top bar with the menu as its sections (the stage 2a
  bar), on phones as a row under it.
- **The phone bar** is its own setting, whichever way the navigation runs:
  it is for switching between a few sections quickly, and the drawer or
  the sections are for everything.
- **The first frame.** The app chooses by the window's width
  (`app/screen.ts`, the same breakpoints as UNA's "Hidden on"). A guest page
  rendered by una-rs carries the guests' arrangement on its shell
  (`data-nav-desktop`, `-tablet`, `-phone`, `data-phone-bar`), and app.css
  lays out each screen size as the app will, the bar stepping aside where
  the sidebar holds the site; the app's own skeleton (index.html) is the
  members' default.
- **Defaults.** Members keep what they had: a sidebar on desktops and
  tablets, a drawer and the phone bar on phones. Guests get UNA's visitor
  navigation: the `visitor` menu (Home, About, Contact, seeded as UNA installs
  `sys_site_visitor`) in the top bar, no phone bar. A site that had chosen
  `layout: top` gets horizontal for both audiences, its main menu for
  guests too (`migrations/*_layout_visitor_menu.sql`).

**A member's reload.** Content pages answer a signed-in browser with the
cached guest page first, then the app asks for the member's view. That page
carries the guests' layout, so on its own a member would see the guests'
top bar flash where their sidebar is about to be. The frame remembers a
member's layout in `localStorage` (`una.nav`: desktop, tablet, phone, phone
bar), and `index.html`'s first script copies it onto `<html>` while the
`una_csrf` cookie says a session is there. The skeleton rules in `app.css`
read `<html>`'s layout before the page's, and `frame.html` always draws the
empty sidebar placeholder so either layout has its room.

**Why the sidebar is links, not the Tabs component.** The sidebar uses the
tabs' look (`.u-tabs` vertical capsules, the chosen row crossfading,
[web-controls.md](web-controls.md)), not `ui/tabs.tsx`: that is a WAI-ARIA
tablist, whose tabs switch panels in place with the arrow keys and one tab
stop, while site navigation is links to pages, each its own tab stop, in a
`nav` landmark. Its tools open dialogs and menus, so they are buttons beside
the links, drawn as the same rows. And `tabs.tsx` imports UI SDK, which the
frame's first load must not.

#### The columns' edges (23 December)

Between a page's main column and one beside it, a viewer drags the edge to
give that column the width they like (`frame/column-edge.tsx`). The width is
kept by the browser, one for the column at the start of a page and one for
the column at its end (`una.column.start`, `una.column.end`), for every page
with a column there, so columns stay where they are from page to page.

- **Widths.** 200 to 480 px; a column nobody dragged keeps its layout's own
  (300 px; 260 and 280 where there are three). `app.css` draws the tracks
  from `--column-start` and `--column-end`, and holds a width kept on a wide
  window to 38% of the page (28% each where there are three), so the main
  column always has the most room. `index.html`'s first script sets both
  before the first paint, and nothing moves when the edge comes.
- **The edge** is a window splitter, as the sidebar's: 8 px in the middle of
  the gap, a 2 px accent line on hover, the arrow keys by 16 px, Home and
  End to its ends. A double click or Enter gives the column its layout's
  width back. It doesn't fold.
- **Where it isn't.** One column, columns one under another (960 px and
  less), beside the desktop app's detail pane, and under a finger. Its code
  is a chunk of its own, asked for when the browser is idle, only where a
  mouse can hold it (`frame/columns.tsx`).
- **No view transition**: the column follows the pointer as it moves, and a
  key's step is a jump of 16 px, as the sidebar's.

`scripts/e2e-columns.mjs` holds it, on every pull request
(`E2E_ONLY=columns` alone), with the 16 px between columns whatever frames
their blocks have. The messenger's list and the settings' keep their fixed
widths; Threads has edges of its own, drawn by the same component
([web-member-threads.md](web-member-threads.md), "The columns").

#### The footer (15 December)

The display tools live in the footer and the account menu, as UNA's and
NEO's (since 15 December; the top bar's and the sidebar's Display button
is gone, and Studio, which has no footer, keeps its popover). After the
copyright line come the language (while the site serves two or more), the
theme (Light, Dark and System, each with its icon and the chosen one marked;
the button shows the one in use), and the accessibility switches (Increase
contrast, Reduce motion and Compact mode, as UNA's `getAccessibilityMenu`),
each a menu that opens above its button (`frame/display-tools.tsx`). An
accessibility switch shows what applies now, the viewer's choice or the
device's setting until they make one, and turning it keeps the opposite and
leaves the menu open, so Off wins over a device that asks for more contrast or
less motion; one nobody has turned follows the device as it changes, and a
choice made in another tab applies at once (`app/access.ts`, `index.html`'s
inline script). The account menu's foot holds the same three
as submenus, as UNA's account popup repeats its footer, so a member
reaches them on a feed, where the footer is out of the way; a guest there
has the palette's theme commands. A member whose navigation runs
vertically (the sidebar, or the drawer on phones) has no footer at all:
the account menu's foot holds all of the footer's links and the tools, so
the page ends with its content; the top layout keeps the quiet line. They are the site's tools, not items of
the footer menu: a site can't move or remove them yet, as Studio can
UNA's.

UNA draws one footer from `sys_footer` under every page: About, Terms and
Privacy, the copyright line, then its tools (the language while there are
two or more, the template, the colour scheme, accessibility) and the UNA
logo last (`BxBaseMenuFooter`, `template/menu_footer.html`). Guests and
members get the same items; members also find a compact copy in the
account popup. NEO's web layout draws the same menu (`MenuFooter`) on
every page, feeds included, and its native apps leave it out.

Here the footer is the menu `footer_menu` names, answered with the rest of
the navigation (`footer`), and each audience has its own amount of it
(`footer_style`): guests the full footer, the site's mark and name over
the links, the copyright line and Powered by UNA, as a visitor meets the
site; members a quiet line, as they come every day and the account menu
repeats the links (it reads the same menu); either can be off. una-rs renders the guests' footer in its HTML
(`templates/frame.html`) with the app's markup, and a change to a menu
purges the site at the CDN. Its content has the edges of a website's header
(`header_width` contained) and of a wide page: all three are `--site-width`.

The app is a column the window's height, the top bar, the page and the
footer, as UNA's `.bx-main` (a column of `min-height: 100vh` whose content
grows) and NEO's page (a `flex-1` spacer before `PageFooter`): on a page
shorter than the window the footer sits at the window's bottom, whatever
the bar or a notice above the page takes; on a longer one it comes after
the page. The sidebar fills the room beside the page, at most the window,
and asks for none itself, so a notice above it pushes nothing past the
bottom. On the page the app boots with, the footer waits until the page
has stopped growing (400 ms with no change, 4 s at most), so blocks that
come late never push a footer in view down; a page una-rs rendered is
whole and shows it at once. A page that
loads more as it is scrolled can't have a footer under it that runs away:
the main feed marks its More while there is more (`data-endless`), as do
the notifications, and the footer steps aside until the list ends; the
messenger fills the window and marks itself `data-footer="off"`. Studio
has none. `/ui/frame` shows the three, with the language a second
language brings.

Alternatives: the links in the sidebar's foot for members, as X does
beside an endless feed (kept for later: the account menu already has
them); a footer per page in the layout (UNA's page type without header
and footer), for a page that wants none on its own.

#### Built 21 November (stage 2c)

**What fills it.** `GET /layout/navigation` answers, for the viewer and
the platform, the layout and three menus, each as `GET
/layout/menus/{name}` answers it (`visible_to`, `platforms` and the
switches applied; `hidden_on` is the client's, by screen). Menus are kept
in memory with pages (`LayoutCache`), reloaded on the `layout` change the
menu tables' triggers send, so neither route reads the database. Which
menus is the settings group `navigation` (Studio: `studio.structure`,
Navigation's part, as well as Configuration):

| Setting | Default | What | UNA |
|---|---|---|---|
| `rail_menu` | `main` | the members' main menu: the sidebar, or the top bar's sections where the navigation is horizontal | the site menu, `sys_site` |
| `guest_menu` | `visitor` | the guests' main menu, in the same places | the visitors' header menu, `sys_site_visitor` (Home, About, Contact) |
| `bar_menu` | `application` | the phone bar; when missing, or with no item a phone shows the viewer (one not hidden on phones that leads to a page, another site or an action that opens one), the rail's menu (`bar.name` says which); the client falls back the same way when nothing it can open is left | the application menu, `sys_application`, the Application page type's sidebar |
| `account_menu` | `account` | the menu under the avatar | the member toolbar, `sys_toolbar_member`, and its account popup |
| `bar_items` | 4 | items in the phone bar before More (1 to 5) | `more-auto`, which collects what doesn't fit |
| `member`, `guest` | members: vertical on every screen with the phone bar; guests: horizontal, no phone bar | each audience's layout per screen size: `desktop`, `tablet`, `phone` (`vertical` or `horizontal`) and `phone_bar` (see "The layout per screen" below) | the page type Designer sets for visitors and for members (`sys_pt_default_visitor`, `sys_pt_default_member`: Standard with the header menu, or Application with the sidebar) |
| `footer_menu` | `footer` | the menu under every page (see "The footer" below) | the footer menu, `sys_footer` |
| `member_footer`, `guest_footer` | members `compact`, guests `full` | how much of the footer each audience sees: `full`, `compact` or `none` | the footer's width per audience and page type (`sys_footer_width_*`), and the page type without header and footer |

A menu name the group is given anew must be a menu that exists (`422
unknown_menu` under `errors`), as UNA's `sys_api_menu_top` is a choice of
the menus there are: a typo would empty the rail for everyone. A name kept
from before isn't checked, so a menu deleted since leaves its slot empty
(the bar the rail's items) and the rest of the group still changes. The
check is `una_admin::SettingsChecks`, which a module installs for its own
group when `validate` can't see what it needs (here the menus' table).
Alternative: Studio offering the menus as choices (an enum in the group's
schema can't be, as menus are the site's; a dynamic choice list would be a
new schema extension).

The new `application` menu is seeded as UNA installs `sys_application`:
Home (`/`, Lucide `house`) and About (`/about`, `info`; UNA's
`home` and `info-circle`). UNA's third item, `more-auto`, is the client's
More, which holds what the bar has no room for. A site that has a menu of
that name keeps it.

Messages (`/messages`, `message-square`, members only) comes after Home in
`main` and in `application` since stage 4h
(`migrations/*_layout_messages_menu.sql`, [web-member-messenger.md](web-member-messenger.md)),
in each menu still as it was seeded: a member's rail is Home, Messages,
People and the rest, their phone bar Home, Messages and About; a guest's
are as before. Threads (`/threads`, `message-circle`) follows Messages in both
(`migrations/*_layout_threads_menu.sql`). Their bubbles are told apart by their
shape: the square one is the messenger's, and the round one and its variants
are Threads'. In a conversation on a phone the bar gives way to the
composer (the messenger's own stylesheet, `body:has([data-ui="thread"])`).

**Counts come from the target.** Every menu link has `count`, null for
most: `/notifications` reads the sync stream's `badges.notifications`
(una-notify), `/messages` and `/messenger` (and what is under them) its
`badges.messages` (the messages module, when enabled), and the `studio` action the sum of `GET
/admin/studio/notices`' `moderation`, `invite_requests` and
`failed_jobs`, asked only for those who may open Studio: when the
navigation shows for an account, again when the window comes to the front
(after 15 s) and each minute while the tab is shown; another account
signing in starts with none, and a refusal (a Studio role whose two-factor
isn't on) is remembered for that account, not asked again. The badges come
with the realtime socket the frame already opens; no count costs a request
of its own per item. The count shows in a badge and is said in words
(`web.nav.count`, "3 new"); More carries a dot when an item inside it has
one, and says the sum in words, and when the page shown is inside it says
so too (`web.nav.more_current`; `aria-current` doesn't belong on a button
that opens a dialog). Not done: Studio's notices as a sync badge, which
would bring them with the stream as notifications come.

**The web app's layout.**
- *Rail (desktop).* The rail menu's items, icon and label, the current
  one `aria-current="page"`, Studio last for those who may open it (as the
  stage 2a bar had it). A button folds it to icons (`una.rail` in this
  browser; the frame reads it in the first load and keeps the column's
  width, so nothing moves when the rail's chunk arrives). Tablets (below
  1024 px) get the icons alone, with no fold button. Right to left, the
  rail is at the right and the fold's arrow points at it.
- *Phone bar (below 641 px).* The bar menu's first `bar_items` items and
  More, 56 px over `env(safe-area-inset-bottom)`, which iOS reports since
  index.html's viewport has `viewport-fit=cover` (the page and the bar
  keep out of a landscape notch by the side insets too); toasts sit above
  it. In the document it comes after the page, as it is drawn last, so Tab
  reaches it after the page's content.
  More is a sheet with the bar menu's other items, then the rail's items
  the bar hasn't, then Studio; a press follows and closes it, Escape gives
  focus back to More, and More is marked when the page shown is in it.
- *Account menu.* The profiles to act as, then the account menu with each
  item's count, Studio for those who may open it when the menu has no
  item for it (the seeded item is `visible_to` `admin`, and A3 gives
  Studio to Studio roles), and Sign out last.
- *`top`.* The rail menu's items as the bar's sections, a row of their own
  under the bar below 1024 px; past what fits they scroll inside the bar,
  so the page never scrolls sideways and the site's name and the bar's
  buttons stay; no rail, no phone bar. Stage 2a had Home and Studio there;
  the seeded `main` has eleven. Alternative: UNA's `more-auto`, a More
  menu for what doesn't fit, which needs measuring the items.
- *Changes.* The navigation is asked again when who is signed in changes,
  when Studio saves the `navigation` group in this tab, and when a tab
  comes back to the front a minute or more after it last asked (one
  request the server answers from memory). Not done: a version of it in
  the sync stream (a `SyncSource`), which would bring a change to open
  tabs at once.
- *Studio.* Inside `/studio` the app's rail stays, folded to icons, with
  Studio marked, and Studio's own rail of areas sits beside it (on phones
  the app's bar stays and Studio's areas are its row of chips). Decided
  for: the app's sections stay one press away and keep their meaning; the
  rail never changes what it lists; it costs 64 px. The alternative,
  Studio's areas replacing the app's rail inside Studio, saves those 64 px
  but makes one rail mean two things and leaves no way back but the brand
  and the palette.

**The ⌘K palette.** ⌘K on a Mac, Ctrl+K elsewhere, anywhere (again to
close), or the search field in the bar, which is a button that looks like
one ("Search", with the shortcut, written left to right in any
direction), so the palette is never the only way and never hidden. A Mac's
Ctrl+K is left to its text fields ("delete to the end of the line"). Not
before the words have come (the Offline screen), and not over another
dialog. A lazy chunk (UI SDK's command in a dialog, `ui/command.tsx`),
loaded by the K itself or by pointing at or focusing the search field,
never by ⌘ or Ctrl alone or ⌘C: it is 68 KB with the UI SDK chunks it
needs. What is typed between the K and the field taking focus is kept and
put in the field (`frame/shortcut.ts`). The K is its letter, or its key's
place (`KeyK`) on a layout whose letter there isn't Latin: with the
Russian layout on, Chrome and Firefox off a Mac report `л` for Ctrl+K. The
field's row shows the focus.
Its sections:
- *Go to*: the rail's, the bar's and the account menu's items, as the
  viewer has them.
- *People* and *Groups*: `GET /search/profiles` and `GET /groups?q=` (new:
  `q` on `listGroups`, name or handle start, secret groups never), once
  two characters are typed (counted as una-rs counts them, so one emoji is
  one) and typing has paused 250 ms; a newer search
  cancels the one before; the status says "Searching…", how many matched,
  or that the search failed.
- *Studio*: for those who may open it, the areas they may open (Studio's
  area list and `permissions.gen.ts`, through `src/studio/commands.ts`,
  which check-build allows only as the palette's lazy import) and every
  setting their parts open by the words Configuration shows
  (`settings.<group>`, `form.<group>.<field>`, its help as keywords);
  choosing a setting opens its group and focuses the field.
- *Actions*: write a post, act as another profile, light, dark or the
  device's theme.
- *Search* (stage 4j, [web-member-search.md](web-member-search.md)): once
  people and groups have come for the words, "All results for “…”", last,
  so Arrow Up from the field reaches it: the search page with the words.
  The palette jumps; the page answers.

Keyboard and screen readers: the field is a combobox over a listbox, the
highlight moves with arrows while focus stays in the field
(`aria-activedescendant`), Enter runs, Escape clears and then closes, focus
goes back to what had it (or to the new page's heading after a
navigation), the status line is polite.

**Alternatives, for the user to pick.**
- *Phone bar default.* UNA's `sys_application` has Home and About only, so
  a site as installed shows Home, About and More on phones. NEO's tab bar
  is the `tabbar` menu (UNA's `sys_tabbar`: Home, Activity, Dashboard,
  Profile for members). Setting `bar_menu` to `tabbar` gives members the
  bar NEO has; seeding `application` with Activity and Messages would make
  it the default. Kept as UNA installs it, as the brief asked.
- *Studio in the rail.* Last in the rail, as the 2a bar had it (chosen), or
  only in the account menu and the palette, as UNA's account menu has it.
- *The rail on tablets.* Icons alone (chosen), or the phone bar, as NEO
  does below `md`.

### Row actions (slice M1, 23 November 2026)

The user's rule: "Follow button in each list item should be driven by
action menus in studio navigation builder: a menu that can be adapted, so
could be nothing in it, could be follow, could be follow + dismiss, etc."

**UNA.** A unit's snippet menu (`bx_persons_snippet_meta`) holds its
buttons beside the meta: `befriend`, `subscribe`, `ignore-befriend`,
`ignore-subscribe`, with toggles (`obj-friends`, `obj-subscriptions`).
Each item decides in PHP whether it shows, by the viewer's relation to the
unit and by the list the unit is in (`recom_friends` and the like, in the
item's visibility column). Studio's Navigation edits the menu like any
other.

**Design: actions declared by modules, menus composed in Studio, rows
answered by the server.** Three parts, kept apart:

- *Actions* (`una_identity::row_actions`). A module installs a
  `RowActionSource` (`Registrar::install`, as dashboard tiles are): its
  actions (`RowActionSpec`: a name, the subject it acts on, `profile` or
  `group`, the lists it shows in, its states) and a `load` that reads, for
  a page of rows, what decides them in **one query** (`= ANY($1)`),
  answering a `RowFacts` that decides each action on each row. Built in:
  `graph.follow` (follow, following), `graph.friend` (add, requested,
  accept, friends), both read from one query of the viewer's ties;
  `identity.dismiss` (dismiss; People only; reads nothing); `groups.join`
  (join, ask, requested, accept; read from one query of the viewer's
  memberships and the groups' policies).
- *Menus*. A menu has a `kind`: `links` (the navigation, as before) or
  `actions`, with a `subject`. Lists use declared row menus (`RowMenuSpec`):
  `profile_row` (People, a profile's followers, following and friends, a
  group's active members, search results) and `group_row` (the groups
  list). Their names are the menus table's (`[a-z0-9_]`, so not
  `profile.row`). An action menu's items are `row_action` targets, each an
  action declared for its subject, once, without sub-items, with their
  `visible_to` roles and `enabled`. They start as Follow and Join; empty, the
  rows offer nothing. The layout module, which keeps every menu in memory,
  hands the action menus' items to the registry each time it reads them
  (`cache::reload`, on every node from the `layout` change).
- *Rows*. Each list asks `RowActions::resolve` for its page: per row, the
  actions offered to this viewer, in the menu's order, as `RowAction`
  (`action`, `state`, `label_key` = `row_action.<action>.<state>`,
  `named_key` with `{name}`, `icon`, `pressed` for toggles). Guests and
  sessions acting as no profile get none and cost nothing; an action whose
  module is off, of another subject, outside its lists, or whose roles the
  viewer has none of, isn't offered; one's own account's profiles and
  profiles across a block get no graph actions; a member of a group gets
  no Join.

**Weighed.**

| | For | Against |
|---|---|---|
| **A. Rows carry their actions** (built) | The client draws what it is told: who may do what and the words are the server's; no request of its own; NEO and native get it from the same answers | One query a page more for each module whose actions the menu holds |
| B. Rows carry the viewer's ties (`following`, `member`), clients decide | No action names in the API | Every client re-derives the rules (own profile, blocks, policies), and a new action needs a new field and a client release |
| C. A separate `POST /layout/row-actions {menu, ids}` | Lists unchanged | A second round trip a page; buttons arrive after the rows; the layout's resolved first page has none |

**The web app** (`web/src/rows/`): `RowActions` draws a row's actions,
two at most as buttons on the row; with three or more, the first is a
button and the rest are in the row's menu ("More actions for …", the APG
menu button, loaded on intent). A press shows its outcome at once
(`logic.ts`, `step`: the write through `app/send.ts`, the state guessed,
the state the answer settles), and a refusal puts back what was shown with
a toast. A button whose state changes is the same button (rows are drawn
by action name), so focus stays; one that leaves the row (joined) hands
focus to the row's name; Dismiss waits for the answer, then the row leaves
the list, focus goes to the next row's name and a toast says so. Ending a
friendship from a row asks first, as the header does. An action the app
doesn't know isn't drawn. The rows of People, search, a profile's
connections, a group's members and the groups list use it; the lists keep
their row objects across pages, so a row keeps its state when more come.
It is a lazy chunk shared by those lists (`actions-*.js`, 2.4 KB gzip, its
CSS 0.2 KB), in none of the first load, the takeover or the first view.

**Studio**: the navigation builder lists row menus first with a "Row
actions" chip and their count of actions; a row menu's editor says which
rows it is for (`row_menu.<name>`), and Add an action adds one the menu
lacks, focus on its choice, which lists the declared actions by their
catalog names with their help (`row_action.<name>`, `.help`); each item has
Shown and who sees it; items move up and down as links do (not sideways);
Save is `putMenu`, audited (`layout.menu_saved`) and confirmed as every
admin change. `GET /admin/layout/row-actions` (`studio.structure`) is the
catalog.

**Dismiss** (`POST`/`DELETE /profiles/{id}/dismiss`, table
`dismissed_profiles`, keyed by the pair, indexed on the dismissed side):
People leaves out whom the acting profile dismissed, in its own query,
while `profile_row` holds Dismiss; take it out of the menu and they are
back. Search and the connections lists don't offer it.

**Checks.** `cargo test -p una-layout --test row_actions` (4 tests: what
each list's rows offer guests, members, owners, across a block and in each
group standing; Studio composing the menus, the refusals, the audit, roles
on items, an emptied or deleted menu; Dismiss and its undoing; a page of 3
costing what a page of 1 does, the ties one query), the graph's and the
groups' unit tests of their decisions, and the guardrails' budgets.
`web/scripts/test-rows.mjs` (14 tests: what each press sends, shows and
settles, the buttons and the menu, that every state the server declares is
one the app performs and is worded in English and Russian with a name that
holds the words shown, and the sources' rules). The browser check: 13
checks (Studio's row menu editor and Dismiss in the owner's Studio
scenario, Follow on People's and Following's rows in the profiles', Ask
and withdraw on a group's card in the groups'), 564 of 564 on 24 November
2026, no account or sign-in added.

**Budgets.** Signed-in pages: `listPeople` 2 warm and 3 cold (1 and 2
for a guest), `listGroups` 3 and 4, `listGroupMembers` 4 and 6,
`listFollowers`, `listFollowing`, `listFriends` 3 and 5 (4 and 6 for a
profile that isn't public); each one query more than before, the ties or
the memberships, however many rows.

**Not done, and open.**

- No Message action: a row menu item that links rather than writes isn't
  modelled yet. When it is, it leads to `/messages/new?to=…` (the
  messenger's address, 4h), and needs per-row
  `can_contact`, which depends on the profile's `contactable_by` and the
  ties: the graph's query could answer it.
- Dismissed people can be brought back only one by one through the API;
  no list of them, and no Undo in the toast (the toast has no action).
- A group member's row has the row actions and, for moderators, the
  moderation menu: with three or more row actions there are two menus on a
  row.
- Rows aren't in the change stream: a follow made in another tab shows
  when the list is asked for again.
- One menu per subject: a site can't give the featured people block
  different actions from People (a block parameter naming the menu would).

### Content's row actions (slice M2, 21 December 2026)

The user's ask: a right-click on a discussion's row is its full manage
menu, guarded by permissions and composed in Studio's navigation builder
like the other menus. The author or an admin edits, deletes, pins, locks
and resolves; everyone who may favorites, marks read, subscribes.

**Design.** A third subject, `content`, and a menu for it,
`discussion_row`, used by the discussions list (`RowMenuSpec` now names
the lists that use a menu, and Studio offers and `putMenu` accepts only
actions of its subject that show in one of them). Actions every kind
shares are una-social's: `social.edit`, `social.delete`,
`social.favorite` (favorite, favorited), `social.report`; a
discussion's own are the discussions module's, in the discussions list
only: `discussions.subscribe` (subscribe, subscribed),
`discussions.mark_read`, `discussions.resolve` (resolve, resolved),
`discussions.pin` (pin, pinned), `discussions.lock` (lock, locked).
A migration seeds the menu with all nine, shown to everyone: who may do
what is each row's, decided by the rules the routes check (a group's
moderator pins and locks in that group without any site role, so a role
filter would hide it from them), and a site narrows the items by role in
Studio as with any menu.

**No query for them.** A list of content already reads what decides them
(`kind::load`: what the viewer may do and has done; the item's flags; the
viewer's subscription and read position), so content's actions are
declared (`RowActions::declare`) rather than installed with a source;
the list asks `RowActions::offered` which items the menu offers this
viewer (roles, enabled modules, subject, list: memory only) and decides
each row with its own `RowFacts` (`RowActions::decide`). The decision is
in `hydrate`, so a discussion's page and the change stream carry the same
`actions` as its row. `discussion_row_actions_cost_no_query` holds it.

**Fixed with it.** `can_edit` was true for the author of a locked
discussion, whose `PATCH` answers `discussion_locked`; it is false now
unless they hold `discussions.moderate`.

**Client.** The row's context menu (`ContentRowsMenu`) is Copy link,
then the row's `actions` in the menu's order, Delete last and apart.
Writes are `rows/logic.ts` steps (favorite and subscribe are `PUT`s);
Edit opens the edit page, and Delete and Report ask first in the bar's
dialogs. After a write the row is read again (`GET /discussions/{id}`),
so its badges and its menu say where it stands, and a deleted row leaves
the list.

**Not done, and open.**

- Other kinds: done in slice M3, below.
- NEO Studio: done in slice M3, below (`neo/apps/studio/lib/row-menus.ts`).
- "Remind me", which needs a reminder to be sent at a time.

Closed is Locked (decided 21 December 2026): a discussion's status is
open, resolved or locked, and "close" is Lock, with no status of its
own, no migration and no second menu item.
- No mark as unread: the read position moves forward only.
- Edit is offered by `can_edit`, which every kind answers as the author or
  edit-any. `PATCH` also refuses an author who can no longer post in the
  item's group (left, banned, or no longer an admin where only admins
  post), so such an author sees Edit and the save is refused. Answering it
  needs the viewer's memberships of a page's groups, one more query for
  every kind's lists.
- A row's new state after a write from its menu is kept in the pages read
  after the list's first, not in the first page Back draws from this tab's
  copy: back on the list, a pinned row on its first page shows as it was
  until the list is read again. A deleted row stays gone (the bus's
  `deleted`, as every list hears it).

### Every kind's row actions (slice M3, 21 December 2026)

The user's ask: the discussions' manage menu on the other kinds too.

**Server.** One menu per kind, so a site narrows each on its own in
Studio: `post_row` (`/posts`, `/me/posts`), `media_row` (photos, videos,
files and an album's items, which mix photos and videos), `album_row`,
`event_row`, and `feed_row` for the feed's cards. A migration seeds each
with edit, favorite, feature, report and delete, `event_row` with
`events.rsvp` first. Two actions are new: `social.feature` (feature,
featured: `PUT`/`DELETE /content/{id}/featured`, for whoever holds
`social.feature`) and `events.rsvp` (attend, attending: `PUT` with going,
`DELETE` to take it back; offered while the event is published, not over
and has places, taking it back always). Every kind's answer carries
`actions` as discussions do, decided from what its page already read; the
feed's are in `Item.actions`, never in the cached document.

**Client.** The discussions' menu is now every content list's
(`rows/content-menu.tsx`, `ContentRowsMenu`), loaded before a member's page
that lists items is drawn, else once the page is idle
(`lists/row-menu.tsx`): the lists of posts, photos, videos, files, albums,
an album's items and events. Its entries are `rows/entries.tsx`'s, which
the item's bar (`social/actions.tsx`) shares: a card's menu, and an item's
on its page, is what una-rs offers there, so Report is gone where the
viewer may not report or a site took it out. The bar holds the actions
every kind shares (`social.*`); a kind's own are its page's controls.
Favorite is left out of the bar's menu where the bar has its own Save
button, so the two never disagree.
A comment's menu is still Edit, Delete and Report by its `viewer`.

The same menu drives an item's page: an action a site takes out of
`post_row` is gone from a post's page too, which Studio says beside each
row menu (`row_menu.<name>`). There is no fallback to the old entries: una-rs
leaves an empty `actions` out, so absent and emptied can't be told apart.
An account acting as no profile is offered what needs none (Delete,
Feature, Pin, Lock), not what does (Edit, Favorite, Report, Going,
Subscribe, Mark read, Resolve). An item opened by id only for reading
(`content.view_unpublished`, report access, an elevation) offers nothing
that takes part in it (`una_social::rows::for_reading`), since those routes
would refuse it; taking one back (favorited, going, subscribed) stays. A press of Feature from a feed card's menu reads the
activity anew and tells the store (`tell`), so a card drawn again says the
same.

**Not done, and open.**

- A feed card's menu changes no more than its words after a write (no
  card shows a featured mark), so it has no transition
  ([web-transitions.md](web-transitions.md), "A row's menu").
- Approve and reject, and removing an item from an album (no route yet).

## The boot's resilience

A first load once stayed blank: `GET /i18n/<locale>` never answered during
a deploy, and the boot had no time limit. Now (`app/boot.ts`):
- index.html holds the frame's outline without words (the bar with the
  site's mark, the rail's room, an empty busy `main`), which the first-load
  CSS draws before any script runs or any answer comes; the app replaces
  it. So the page is never blank, not even for the first attempt's 6 s.
  Alternative: drawing the frame after a grace of about 1.5 s, which would
  show the Offline screen to a site that is only slow.
- Every boot request (the languages, the catalog, the branding, `/me`, the
  navigation; the app makes no `/system/discovery` request) has 6 s for
  its first attempt, twice that for each next up to a minute (the limit
  covers the answer's body too, so a link too slow for the catalog in 6 s
  still gets it), and is asked again after 1 s, 2 s, 4 s … up to 30 s, for
  as long as it takes; `/me`'s background tries stop after six, and the
  frame asks again on each navigation as before.
- The app shows as soon as the words and the navigation are in, or as soon
  as one of them failed once. Without a catalog the frame is the site's
  mark and an error screen in the bundle's own words, English or Russian
  by the browser's languages (what it sends as `Accept-Language`), with
  the page's `lang` set to match, announced as an alert (not a busy
  region, which screen readers may hold back): "The site isn't answering.
  This page keeps trying." and Try again, which drops the attempt under
  way and asks at once (so does the browser coming back online). When the
  catalog comes the frame shows the page, with no reload, and focus, which
  was on Try again, goes to the page.
- `/me` waits for one attempt: when it fails, the words come in the
  guest's language, the bar offers Try again, and a later answer switches
  to the member's language.
- Tested in the browser check with CDP's Fetch domain holding the
  catalog's requests unanswered (and the cache off), in English and in
  Russian: the outline within 1.5 s, the Offline screen in the right
  language as an alert, Try again asking anew at once, then letting them
  through. Chosen over a delaying proxy, which
  would stand between Chrome and una serve for every request and change
  the origins una-rs checks, and over a debug-only stall in una serve,
  which puts test code in the server: holding the one request is the
  browser's own view of a hung deploy, and the check already used the
  Fetch domain for `/me` answering 503.
- Chunks that don't come (`app/chunks.ts`, since round 2 of stage 2c's
  review): a long-lived tab meets them after a deploy removed the hashed
  files it names, or after a moment offline. Solid's `lazy` keeps a
  rejected import for the tab's life, and Vite's preloader marks a
  stylesheet it failed to load as seen and never asks again, so the
  palette never opened again after one failure, and a chunk that came on
  a second try would have shown without its styles. Now every stylesheet
  that failed is asked for again first (a copy beside it, which replaces
  it once loaded), and then the chunk. What the frame shows by itself (the
  navigation, toasts, the routes' and Studio's pages, the socket's code)
  is asked for with the boot's backoff until it comes, the frame's room
  for it standing meanwhile; what a press opens (the palette, More, the
  confirm dialog, the account menu and the display popover) makes one
  attempt per press: on failure it stays closed (the confirm dialog
  answers "not confirmed", so the write isn't sent) and the next press
  asks again. Every rejection is caught, so none is an uncaught error, and
  Vite's `vite:preloadError` is left to reject the import.
- Since round 3, asking a stylesheet again is best effort: `mend` settles
  whether the copies load or not, and within an attempt's time (6 s), and
  the chunk is asked for after it either way, as a chunk without one shared
  stylesheet is better than no chunk. Round 2 waited for every copy and
  gave up on the chunk when one failed, so a stylesheet gone for good
  (serve.rs's lasting 404 for a hashed name the build doesn't have) kept
  every later chunk from loading in that tab, the confirm dialog among
  them, which then answered "not confirmed" to every write that needs it.
  A stylesheet is given up when the server says it is gone, and not asked
  for at all once the page is known stale: after a copy fails, `mend`
  asks for the file with HEAD, and a 404 (serve.rs's for a hashed name the
  build lacks) drops it, its dead link left in place so that Vite, which
  skips a stylesheet the document has a link for, goes on to the chunk
  without it. Any other failure (offline, a 502 or 503 during a deploy, a
  timeout) is asked again before the next chunk, however many there were.
  Round 3 gave every stylesheet three tries whatever the cause, so ten
  seconds of 503s at boot, or four presses offline, left the navigation
  or the dialogs without their styles for the life of the tab, as nothing
  else asks for a stylesheet again (round 4). The same round found `mend`
  taking its own failed copies for broken stylesheets (their mark is an
  empty string, which the test read as no mark): each was copied in turn,
  off the page, where a link never settles, so after one failed copy
  every `mend` waited its whole 6 s, and a chunk the server had again came
  without the stylesheet that had just been asked for. Not done: asking again by
  itself for a stylesheet whose copy failed just as its chunk came, which
  waits for the next chunk to be loaded. Also not done: asking only for
  the stylesheets the chunk being loaded lists, which would need Vite's
  dependency list for each import at run time; the stylesheets that failed
  are few, and asking for them is cheap.
- A deploy, told apart from being offline (since round 3). After a chunk
  fails, `newBuild` asks the server for this page's own entry script with
  HEAD: a 404 means the build this page came from is gone (serve.rs never
  answers the shell for `/assets/`, and Vite's names change with content,
  so the entry's name changes whenever any chunk's does). Offline or any
  other answer, it is a network failure. A new build turns `stale()` on for
  the page's life, and then:
  - the frame shows a note at the foot of the page, an alert, saying a new
    version of the site is out (`web.update.title`) with a Reload button
    (`web.update.reload`), above the phone bar and the toasts' corner;
  - a press whose code didn't come says nothing more (no
    `web.problem.network` toast, which would have told the person to check
    a connection that is fine); offline, the toast stays;
  - a route or Studio area whose chunk failed stops asking for it after
    the first failure (it was asked every 30 s for the tab's life) and
    keeps its fallback under the note;
  - a link is followed by the browser rather than the router (a click
    listener in the navigation's chunk stops the router's handler), so the
    next page loads from the server, in the new build, without a Reload.
  The note is in the first load, as the chunks after a deploy may be gone,
  the toast region's among them, and its words are the catalog's, which is
  in memory. Alternatives: a Reload action on the toast (a toast leaves in
  8 s, and an action that must be reached in time fails WCAG 2.2.1; the
  toast's chunk may be gone too); reloading by itself as soon as a new
  build is seen (the usual answer to Vite's `vite:preloadError`, but it
  loses a draft or a scroll without asking; a link following through the
  browser is the one reload that happens unasked, and only where the
  person asked to leave the page); comparing the shell's `ETag` (a second
  request for the whole shell, and the page doesn't know its own). Round
  2 rejected offering a reload for every failure, which would have lost
  what the page holds for a moment offline; telling the two apart keeps
  that and gives the deploy its way out. A link pressed before the page
  knew it was stale stays where it was under the note: Solid's router
  changes the address only once the page's chunk has come, so Reload
  loads the page that was shown, and the link, pressed again, then loads
  from the server. Tested in the browser check (stylesheet-gone,
  new-build).

## Sign-in through providers

The server's side is [sign-in-providers.md](sign-in-providers.md), slice O3.
The web app's:

| Path | What |
|---|---|
| `web/src/app/external.ts` | The decisions, with no DOM and no imports, so `scripts/test-external.mjs` runs it as it is: where `?next=` may lead (`safeNext`), what the tab keeps of a sign-in it started, what the page a provider sends the browser back to does with its address (`arrival`), what may be done after a refusal (`remedy`), and the sign-up form's body. |
| `web/src/app/auth.ts` | The requests: `ways` (`sign_in` of `GET /system/discovery`), `startExternal`, `finishExternal`, `completeSignup`, `verifyExternal`, `register`, `forgot`, `resetPassword`, `verifyEmail`, `resendVerification`, `recover`. |
| `web/src/pages/sign-in.tsx` | The password form and, under it, a button per provider offered. |
| `web/src/pages/external.tsx` | `/auth/callback/{provider}`: where the provider sends the browser back. |
| `web/src/pages/recover.tsx` | `/recover-account`: the way back in by mail where passwords are off. |
| `web/src/pages/sign-up.tsx` | `/sign-up`: a new account with a password, and the providers under it; for a workspace's invitation where codes are mailed, `entry.tsx`. |
| `web/src/pages/entry.tsx` | A workspace's invitation (`/sign-up?invite=ws_…`): who asks, into what, and the way in by a mailed code, or one press for somebody signed in. |
| `web/src/pages/email-code.tsx` | Signing in by a mailed code: the address, the code, a new account's name, the second factor. The invitation's page and the sign-in page show it. |
| `web/src/pages/account-mail.tsx` | `/forgot-password`, `/reset-password` and `/verify-email`: the reset mail asked for, and the pages a mailed link opens. |
| `web/src/pages/form-fields.tsx` | A sign-up's fields as `GET /forms/{name}` hints them, and the agreement under them: the sign-up page's and the provider sign-up's. |
| `web/src/pages/sign-in-parts.tsx`, `sign-in.css` | What these pages share: the providers' buttons, the second step's code, an outcome's heading, a problem in a live region. |

All of it is lazy: the first load gained the two routes' lazy imports and
nothing else (0.1 KB).

**The sign-in page** asks discovery what the site signs people in with
and shows its form once that answered, or failed (then the password form
alone, as before there were providers). A site with no provider offered
has exactly the page it had. With providers, each is a button under the
form, after a line that says "or", worded "Continue with {name}" by the
name the site gave it; there are no logos, since `img-src` allows only
this origin and a provider's mark is its own to license. Where passwords
are off (`password: false`) the page has no form: the providers' buttons,
and a link to `/recover-account`.

A press posts `startExternal` with `client: web`, this origin as
`return_to` (so the provider sends the browser back to the origin the
person is on) and `?invite=` when the address has one; keeps the answer's
`flow` secret in `sessionStorage` with the provider, its name, the
`state` read from the provider's address, and `?next=`; and leaves for
the provider's page, which must be an http(s) address. `?next=` is held
to a path on this site when it is kept and again when it is read back.
`safeNext`, which a password sign-in uses too, now reads the path as a
browser does: before, it refused `//host` and `/\host` by their first
characters, and a tab or a line break between the slashes, which browsers
drop from an address, got `/<tab>/host` past it to another site.

**The callback page** (`/auth/callback/{id}`) reads the address once:

| The address and what the tab kept | What the page does |
|---|---|
| `code` and the `state` this tab started with | Says it is finishing the sign-in (a status region) and posts `completeExternalSignIn` with the tab's secret. |
| `error` from the provider | "Sign-in cancelled", without asking the API, with the provider's button to try again and the way back to sign-in. |
| A step asked for earlier (the code, the form), after a reload | Shows the step again. The callback isn't posted twice: its code left the address when it was answered. |
| Anything else (another tab's sign-in, an old address, no secret kept) | Posts nothing. `problem.external_state_invalid` with the provider's button, or `problem.provider_unknown` when discovery doesn't offer that provider. |

and then shows what the API answered:

| Answer | The page |
|---|---|
| `signed_in` | On to `?next=`, replacing the callback in the history. |
| `two_factor_required` | The authenticator code, the field focused; `verifyTwoFactor` finishes. |
| `signup_required` | "Finish signing up": the form `identity.external_signup` as `GET /forms/…` describes it (the name, suggested by the provider; a username; the email only when the provider gave none, with the form's help line that it will be confirmed; the site's own sign-up fields by their widgets), and under it the form's notice, the agreement a password sign-up shows, its links opening in a new tab so what was typed stays. It posts `completeExternalSignup`; a refusal is said in the form, field by field where the API names fields, and an expired token (`signup_token_invalid`) starts over. |
| `external_link_required` | "This email already has an account", the catalog's words for the code, and the ways into that account: Sign in with a password (where passwords are on) and Get a link by email. Nothing here mentions linking from settings yet (O4): once it exists, signing in to that account with `?next=` set to the settings page is the path this page already offers. |
| `network`, `rate_limited`, a `503` that isn't the provider's | "Couldn't sign you in" with Try again, which posts the same code and state again: no second sign-in is started. If the first did reach the server the answer is `external_state_invalid`, and the next row applies. |
| `external_state_invalid`, `external_token_invalid`, `provider_unavailable`, anything unexpected | The catalog's words for the code, and "Try again with {name}", which starts a new sign-in from this page and keeps `?next=`. The callback spends the state whatever it answers, so there is nothing to send again. |
| `provider_disabled`, `provider_unknown`, `external_signup_off`, `registration_closed`, `account_suspended`, `invite_required` | The words, and only the way back to sign-in: starting again would end the same way. |
| `confirmed` (a confirmation's callback) | In a window the confirm dialog opened: "Confirmed", the dialog's tab told over `una.external`, and the window closes. In the tab: on to `?next=` (the page the dialog was on) with "Confirmed for ten minutes. Make your change again." (stage 4k). |
| `linked` (a link from Sign-in and security) | On to `?next=`, which says it was made and focuses its row; a refusal is said there too (stage 4k). |

Focus moves to each outcome's heading, the message is a `role="alert"`
paragraph, and the code leaves the address (and the history entry) as soon
as the callback is answered. `send` no longer repeats a `503
provider_unavailable` after its `Retry-After`: it is the handler's own
answer, the callback's state is spent by then, and the repeat turned the
provider's failure into `external_state_invalid`.

**The recovery page** (`/recover-account`). Without a token it asks the
account's email and posts `forgotPassword`, then says a message is on its
way if an account uses the address: the same whoever asks, and "a message
that says how to get back in", since the mail may name a provider instead
of holding a link. With `?token=` (the mail's link) it says what
recovering does and waits for a press, so a mail scanner that opens the
link recovers nothing; the press posts `resetPassword` with the token and
no password, and the page goes home signed in, asks the second factor, or
says the refusal (`invalid_token`, `sign_in_with_provider`).

**The sign-up page** (`/sign-up`, 4 December 2026). The form
`identity.register` as `GET /forms/…` describes it, drawn by the same
fields as the provider sign-up's (`pages/form-fields.tsx`): the account
name, a username, the email, a new password (`autocomplete="new-password"`)
and the site's own sign-up fields, with the form's words ("Account name",
"Create a password") and the agreement under it. It posts `register` with
`client: web`, the language the page is read in, `?invite=` when the
address has one, and the password as typed (`registerBody` in
`app/external.ts`). una-rs signs the new member in here: the page goes on
to `?next=` with a toast that a link to confirm the address went to it. The
fields are UI SDK's (`ui/form-controls.tsx`, [web-ui-sdk.md](web-ui-sdk.md),
"Form fields"): each has an example in it, the password lists the site's
rule under it and checks it as it is typed, so a short one is refused before
it is sent, and the Birthday is the app's date picker. A
refusal is said under the field it names until that field is edited, and
focus goes to the first such field; a taken email is said above the button. Under the form are the
providers, as on sign-in (a press passes `?invite=` on), and "Already have
an account? Sign in". Where discovery says the site takes no new accounts
the page says so, and where passwords are off it has only the providers.
The splash's and the sign-in page's links lead here, and so does a menu
item whose action is `sign_up` (it led to the layout's `/register`, which
the app doesn't draw). `/register` and `/login` themselves, which an
invitation's email and other clients name, are answered with a `301` here and
to `/sign-in`, their query kept (`serve.rs`, `web_path`). A member of a site
that runs NEO web (`neo_url`) goes there with them, as with any page the app
doesn't answer.

**The pages a mail leads to** (4 December 2026). `/forgot-password` asks
the account's email, posts `forgotPassword` and says what the recovery
page says, the same whoever asks. `/reset-password?token=` asks a new
password and posts `resetPassword`; every session of the account ends,
so the page says so and leads to sign-in. `/verify-email?token=` waits for
a press, as the recovery page does, then posts `verifyEmail`; it signs
nobody in, and a member signed in here sees their account confirmed. A
link that isn't good, or has no token, says `invalid_token`: the reset
leads to `/forgot-password` for a new link, and a member's spent
confirmation offers to send a new one (`/auth/email/resend`).

These four are the app's own pages, as sign-in is: `gate::OWN` names them
(no member is sent to the other client from them), and una-web answers
guests the shell there (`APP_PATHS`) though the layout has pages at
`/forgot-password`, `/reset-password` and `/verify-email` (a `layout.form`
block each, which the web app doesn't draw; NEO does).

### Decisions

- The sign-in form waits for discovery rather than showing the password
  form and taking it away where passwords are off. What discovery said is
  kept for the tab, so the next visit shows at once.
- The tab keeps one sign-in (`una.external` in `sessionStorage`). A
  second started in the same tab replaces the first, whose callback then
  posts nothing.
- A sign-up through a provider sends the language the person is reading
  the site in as `locale`, before the provider's.
- Rich text in the sign-up form is a plain text box whose value is sent
  escaped; media, context and poll fields aren't shown (none is a
  sign-up field today).

### Not done

- ~~Confirming through a provider or by mail~~ and ~~linking a provider
  from settings (O4), and a settings page at all~~: done in stage 4k, 24
  November 2026 ([web-member-settings.md](web-member-settings.md), "4k as
  built"). The confirm dialog offers what the account confirms with: the
  password, its linked providers in a window of its own (the callback page
  there asks the dialog's tab for the flow over the `una.external`
  channel, says Confirmed, tells it and closes) or in this tab, and the
  mail's code and link (`/confirm`, which tells the waiting tab over
  `una.confirm`). The callback page takes `confirmed` in a window and in
  the tab, and `linked`, back to Sign-in and security.
- ~~`/forgot-password`, `/reset-password` and `/sign-up` are still the
  catch-all's list of blocks~~: pages of the app's own since 4 December
  2026, with `/verify-email` ("The sign-up page" and "The pages a mail
  leads to" above).
- `/recover-account` isn't told whether passwords are on: on such a site
  its mail is a reset link, which leads to the page above.
- A site's own sign-up fields are drawn from the form's hints: the seeded
  site's Birthday (a date) shows in the form, and the browser check picks
  it and reads it in what is sent (a site that asks the Gender at sign-up
  gets the app's select, as settings' forms are checked with); the other
  widgets' values are checked by `test-external.mjs` only, and no required
  site field was tried against the server.
- A provider's `?error=` is always said as "cancelled": the page doesn't
  tell `access_denied` from the provider's own failures.

## Decisions made here

- The app's words live in the server's catalog (`web.*` in `una-web`), not in
  the bundle: they are overridable in Studio and translated with the rest.
- A write confirmed through `/me/confirm` is sent with a new key (above).
  Since stage 2b, with the same key: una-rs stopped keeping the refusal.
- Busy buttons are `aria-disabled`, not `disabled`, and guard their handler: a
  disabled button drops focus, and the confirm dialog couldn't give it back.
  The home's switch button too; after a switch the pressed button is gone
  (it becomes the Active chip), so focus goes to the heading that names who
  you are now.
- Writes carrying a password or a one-time code get no Idempotency-Key and
  are never repeated by the client (above). Stage 2b kept this once una-rs
  records nothing of them (`x-una-secret`): a key would buy nothing, and a
  repeat isn't safe without one.
- `me()` undefined after boot means `/me` failed for another reason than a
  401: the bar offers Try again, `/` and `/studio` say who is signed in isn't
  known, and each navigation asks `/me` again. Before, the app showed a
  guest's bar over a live session and told admins they had no access.
- Page titles and focus on navigation in one hook (`useTitle`), which every
  page calls with its heading; not on the first load, which the browser
  announces itself.
- Guests at `/studio` are asked to sign in; members without access are told
  they have none (`403` in the page, not a not-found): `/studio` exists on every
  UNA site, so hiding it hides nothing.
- The catch-all route keeps stage 1's list of a layout page's blocks, and shows
  the not-found page when una-rs has no page there.
- The member home and the socket's code are lazy chunks, to keep the first
  load under 50 KB.
- Stage 2c: the navigation is a lazy chunk asked for at once, with its
  room (the rail's column, the bar's height, a folded rail) in the
  first-load CSS; the layout comes with the boot's requests, so the frame
  draws the right one from the first paint. Plurals load the whole message
  renderer when first shown (`t` is reactive to it); everything else
  renders with `message-simple.ts`. The layout is a navigation setting
  (Navigation's part of Studio, `studio.structure`, which now also opens
  settings groups that name it), not an appearance one. Counts are
  declared by target in `una-layout` (`navigation::count_of`), not by the
  modules: three targets carry one, and a registry would cost a kernel
  change for them. Groups are found with a `q` on `listGroups` rather than
  a new search route. Studio's commands reach the palette through a second
  lazy gate (`src/studio/commands.ts`), which check-build allows only from
  the palette's chunk, and `npm test` proves a member page importing it
  fails.

## Open questions

- **The budget.** 40.4 of 50 KB for the first load, and 46.0 of 50 for the
  takeover of a page una-rs rendered, since stage 3's review, round 2, which
  replaced Solid Router with the app's own (`src/app/router.tsx`, 8.7 KB
  less on the wire); of the first load about 12 KB is still Solid code that only the
  lazy UI SDK chunks use. What the router doesn't do that Solid Router did:
  nested routes, route data preloading, `useBeforeLeave`, its own scroll
  restoration (the browser's restores back and forward) and `<A>`; the app
  used none of them. Going back to Solid Router costs the 8.7 KB again, which
  the takeover can't pay under 50 without the alternatives in
  [web-public.md](web-public.md), "Open questions".
- ~~Some problem codes have no words in their modules' catalogs~~,
  ~~the confirmation's 403 is kept under its idempotency key~~, ~~una-rs
  keeps a fast hash of keyed bodies that carry secrets~~: done in stage 2b
  (above, and [web-studio.md](web-studio.md), "The server, for this batch").
- ~~The navigation pattern~~: built in stage 2c, B with the palette, filled
  from the site's menus. Left for the user: the phone bar's default menu
  (UNA's `application` as installed, or NEO's `tabbar`), Studio's place in
  the rail, the rail on tablets ("The main navigation", alternatives).
- NEO web reads menus by UNA's object names (`neo/packages/app/lib/una-rs/index.ts`,
  `MENUS`) and leaves `menu_top` empty: it doesn't ask for `application`
  and shows nothing new. To follow the settings it would map
  `sys_application` to the `bar_menu` and `menu_top` from
  `GET /layout/navigation`, and read `count` to badge its items; this
  slice may not change `neo/`. The generated client needs regenerating
  for `getNavigation`, `MenuLink.count` and `listGroups`' `q` (the web app
  writes the navigation's types out until then, `app/navigation.ts`); the
  NEO workflow's `check-generated` fails until it is, so whoever may change
  `neo/` runs `yarn workspace una-rs-client generate` from `neo/` with
  this slice's merge. NEO's renderer itself needs nothing: it has no
  `sys_application` in `MENUS`, so it never asks for the new menu, and the
  extra `count` field is ignored.
- The budget: 49.9 of 50 KB, and 56.4 of 57 for the first view. The next
  first-load feature needs a larger budget or another part made lazy (the
  guest home's 0.7 KB, the title hook's 0.4 KB).
- `listGroups`' `q` lists matches largest first, as the list is paged by
  size: a small group named exactly what was typed can come after large
  ones that merely contain it, and the palette asks for five. Ranking an
  exact name or handle first (as una-search ranks people) needs a page
  order of its own for searches; the same holds for the people search's
  two-character `ILIKE`, which no trigram index serves.
