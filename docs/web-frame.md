# The web app's frame (stage 2a)

Built 21 November 2026 for stage 2 of the web client track ([review.md](review.md),
"Web client track", "One app, one session"). The frame is what every page of
the Solid app in `web/` sits in, and what Studio's screens will be built on:
the router, the API client, the session, translations, problems, the confirm
dialog, the realtime socket, design tokens, and the UI wrappers over UI SDK
([web-ui-sdk.md](web-ui-sdk.md)). Studio's own screens are not in it: `/studio`
is a skeleton that lists the admin areas.

## What's where

| Path | What |
|---|---|
| `web/src/main.tsx` | Boot: languages, branding, `/me` (only with a session cookie) and the last catalog, all at once; then the router. Routes are lazy but `/`. |
| `web/src/app/api.ts` | The typed client: types from `neo/packages/una-rs-client/src/schema.ts` by path, type-only. CSRF, `Idempotency-Key`, retries, problems, the confirm hook. |
| `web/src/app/session.ts` | `me()`, sign-in (with the authenticator step), sign-out, switching profiles. |
| `web/src/app/i18n.ts`, `message.ts` | The catalog from `GET /i18n/{locale}`, `t()`, plurals; `lang` and `dir` on `<html>`. |
| `web/src/app/problems.ts` | A problem in words, by `code`. |
| `web/src/app/realtime.ts`, `live.ts` | The WebSocket, `hello`, reconnects; what it learned. |
| `web/src/app/studio-access.ts` | `canOpenStudio(me)`, the one place that decides. |
| `web/src/app/theme.ts`, `styles/tokens.css` | Light, dark or the system's; the tokens. |
| `web/src/frame/` | The bar, the account menu, display settings, the confirm dialog, the Studio gate. |
| `web/src/pages/` | Guest home, member home, sign-in, not-found, and the catch-all that lists a layout page's blocks. |
| `web/src/studio/` | The Studio skeleton: the rail, placeholders, Settings (tabs, the site's name) and Accounts (people search). |
| `web/src/ui/` | The wrappers: dialog (and `Prompt`), menu, tabs, combobox, toast, popover. The only files that import `@ui-sdk/*`. |
| `crates/una-web/i18n/` | The app's own words, `web.*`, in English and Russian, served with every module's in the catalog. |
| `web/scripts/` | `check-build.mjs`, `budget.mjs`, `test-checks.mjs` (with `fixtures/`), `test-message.mjs`, `e2e.mjs`, `e2e-server.sh`. |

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
  same way.
- **Idempotency-Key** on every write but `/auth/…` (which una-rs doesn't
  record), made per intent. A write nothing answered, or answered `409
  idempotency_in_progress` or `503` with `Retry-After` up to ten seconds, is
  sent again with the same key, at most twice. Other `409`s also carry
  `Retry-After` on keyed writes; they aren't retried.
- **`/me/confirm`**: an admin write that answers `403 confirmation_required`
  opens the confirm dialog (password, and the authenticator code when the
  account has two-factor on). Confirmed, the write is sent again, **with a new
  key**: una-rs keeps the 403 under the first one (it stores every answer but
  5xx, 408, 409, 425, 429 and answers that set cookies), so the same key would
  replay the refusal. Given up, the write fails with a problem marked
  `dismissed`, which pages show as nothing. A 401 counts as the session ending
  only with `unauthenticated` or `invalid_token`: a wrong password in the
  dialog is a 401 too.
- **Problems** are worded by `code`: `problem.<code>` from the catalog where a
  module words it, else `web.problem.<code>` (the app's words for
  `network`, `two_factor_required`, `confirmation_required`, `origin_not_allowed`,
  `overloaded`, `timeout`, `idempotency_in_progress`), else
  `web.problem.unknown` naming the code. `title` and `detail` are never shown.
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

## The UI wrappers

`web/src/ui/` has the six the stage names, ported from the spike's rules
([web-ui-sdk.md](web-ui-sdk.md), "What the wrappers must provide"): pages see
the wrappers' props, reasons in the wrapper's words, `data-ui` attributes for
tests (never UI SDK's `data-slot`), every word from the catalog, motion in CSS.

| Wrapper | Used by | Notes |
|---|---|---|
| `dialog.tsx`: `Dialog`, `Prompt` | the confirm dialog | `Prompt` is opened by the app and can't be dismissed by accident: a press outside does nothing, Escape and the close icon ask the app. Focus goes back to what had it when the write was made, recorded before the request, since a button can be busy or gone by the time una-rs answers. |
| `menu.tsx` | the account menu | actions, links (the router takes them) and a radio group (the profile a session acts as). |
| `tabs.tsx` | Studio > Settings | automatic activation; arrows mirror in rtl. |
| `combobox.tsx` | Studio > Accounts | the spike's, as it passed its 100 checks. |
| `toast.tsx` | `notify()` anywhere | the region mounts with the first toast. |
| `popover.tsx` | display settings | theme and language. |

**Lazy.** Nothing of UI SDK is in the first load. The account menu and the
display popover are plain buttons that look the same until pressed
(`frame/intent.tsx`): a pointer over one or focus on it starts loading the
chunk, a press swaps in the real control open, with focus in it, and Escape
gives focus back to the real button. The confirm dialog loads when a write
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
| First load JS (gate: 50) | **49.3**: Solid and the router 43.0, the entry 5.2, the API client 1.1 |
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
Studio gate. The frame has 0.7 KB to spare.

Lazy chunks (gzip, Vite's report): the account menu 10.8 plus UI SDK's shared
14.1 and its popup layers, the confirm dialog 4.8, toasts 8.8, Studio 1.5,
Settings 6.7, Accounts 19.2 (the combobox).

## Studio's gate

`/studio` and everything under it is `frame/studio-gate.tsx`, itself a lazy
chunk. It loads Studio's chunk only when `canOpenStudio(me)` holds; a guest is
asked to sign in (and comes back), a member without access is told so, and
neither downloads Studio. `canOpenStudio` reads a `studio` field of `/me` if
there is one (A3), else any `studio.*` permission, else `admin.manage`, else
the admin role. una-rs checks every Studio route anyway.

`npm run check-build` fails when a module under `src/studio/` is in the first
load, read module by module from `dist/.vite/una-first-load.json` (written by
the una-manifest plugin), so a Studio module bundled into the entry is caught
as well as a chunk. `npm test` proves it: over fixtures, and over a real build
of the app whose entry gets `import './studio/studio'` (Vite's API, in memory),
which fails while the same build without the line passes. The same check fails
on UI SDK in the first load and on a file outside `src/ui/` importing
`@ui-sdk`.

## The browser check

`web/scripts/e2e.mjs`, run by `web/scripts/e2e-server.sh`: a fresh database,
`una migrate`, `una seed --people 40 --follows 3 --posts 1 --groups 3`, then
`una serve --with-worker` on 127.0.0.1:8160 with `[web] dir` = `web/dist`,
then headless Chrome over CDP on 8164 with trusted key and mouse events, as
the spike's `a11y.mjs`. The script makes its accounts through the API on
localhost: a member (given `member` and a verified email by `una admin
grant-role`, so it may make a second profile) and an admin (`grant-role
admin`, then two-factor through `/me/2fa/totp`, as una-rs asks of admins; the
script computes the codes). Passwords are random and never printed. It
switches Russian on for the site through the admin API.

Last run, 21 November, Chrome 158 headless, macOS: **52 of 52 passed**
(`web/e2e-results.json` has what each saw).

| Scenario | Check |
|---|---|
| guest | the guest home and a sign-in link; no `/me` request; no Studio or UI SDK chunk in the first load; `lang` and `dir` from the catalog; `/studio` asks to sign in with `?next=/studio` and loads no Studio chunk; an unknown path is the not-found page; a wrong password shows `problem.invalid_credentials` |
| member | sign-in reaches the member home, which names you; script sees `una_csrf` but not the session cookie; the socket says hello and gets a `sync` frame, on the API's own origin; no Studio link; Enter on the account button loads the menu and opens it with focus on the first item; `aria-haspopup=menu`, `aria-expanded=true`; ArrowDown, End, Home; ArrowUp wraps; Escape closes and gives focus back; the profiles as radio items; choosing one switches the session; the home lists both; Sign out ends the session (no CSRF cookie) with a toast |
| studio-denied | a member without access is told so and loads no Studio code |
| admin | sign-in with the authenticator code; Studio in the bar; Studio's chunk and its ten areas; a named tablist; ArrowRight, End, Home, ArrowLeft wrapping; Tab into the panel; one panel; the admin write opens the confirm dialog (`aria-modal`, the page behind inert, focus on the password); Tab stays inside and wraps; a press outside doesn't dismiss; Escape gives up with focus back on Save and the edit kept; nothing saved; a wrong password refused inside, in the catalog's words; confirmed, the write goes again and saves; the bar shows the new name |
| rtl | Studio's rail at the right; ArrowLeft selects the next tab; the account menu lines up with its button's inline end |
| russian | Russian from the display popover; `0 непрочитанных` (Russian plural rules); it's the account's language now |
| dark | the system's dark gives the dark tokens; Light wins over the system; kept across a reload, set before paint by the hashed inline script |
| motion | full motion: the menu transitions; reduced: no transition, the duration tokens 0 |
| page | no CSP refusals on any page; no uncaught errors |

Not verified: screen readers, Safari, Firefox, touch and the sheet
presentation, the socket's reconnects (nothing closed it during the run),
offline, two tabs, a session that expires while the app is open.

## The frame's layout and navigation

Screenshots in [`web/docs-shots/`](../web/docs-shots/) (1280 and 390 wide,
light and dark; one rtl), made by the same run with `--shots`.

- **One bar, two sections.** A sticky top bar, 56 px, translucent over the
  page: the site's mark and name, the sections (Home, and Studio for those who
  may open it) as quiet text links with the current one filled, then display
  settings and the account at the inline end. On phones the sections drop to a
  second row under the bar, scrollable sideways when there are more.
- **The account is a menu, not a page.** The avatar and name open the menu:
  the profiles to act as (when there's more than one), Home, Studio, Sign out.
  A dot beside the name is the socket (green live, amber reconnecting), and a
  badge the unread count, so the state of the session is in one place.
- **Studio is a section, not a second app.** Same bar, same session; inside it
  a rail of areas at the inline start, which becomes a row of chips on phones.
  A placeholder lists the admin routes the area will use, so the skeleton is
  also a map of the API.
- **Confirming is a dialog over the work.** The edit stays where it was; the
  dialog asks only for what the session needs and sends the write again.
- **Display settings in a popover**, not a settings page: theme and language
  apply at once, so there is nothing to save.

### The main navigation: options for you to pick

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

## Decisions made here

- Stage 0 and stage 1 weren't on this slice's base: their branches
  (`web-stage0-ui-sdk`, `web-stage1-una-web`) are merged into
  `web-stage2a-frame`, review.md's one conflict resolved by keeping both
  lines.
- The app's words live in the server's catalog (`web.*` in `una-web`), not in
  the bundle: they are overridable in Studio and translated with the rest.
- A write confirmed through `/me/confirm` is sent with a new key (above).
- Busy buttons are `aria-disabled`, not `disabled`, and guard their handler: a
  disabled button drops focus, and the confirm dialog couldn't give it back.
- Guests at `/studio` are asked to sign in; members without access are told
  they have none (`403` in the page, not a not-found): `/studio` exists on every
  UNA site, so hiding it hides nothing.
- `canOpenStudio` falls back to `admin.manage` before the role's name, as A2
  moved checks to permissions.
- The catch-all route keeps stage 1's list of a layout page's blocks, and shows
  the not-found page when una-rs has no page there.
- The member home and the socket's code are lazy chunks, to keep the first
  load under 50 KB.

## Open questions

- **The budget.** 49.3 of 50 KB, of which about 12 KB is Solid code that only the
  lazy UI SDK chunks use. The next feature in the first load needs either a
  larger budget (55 KB would hold stage 3's hydration), UI SDK's use of Solid's
  store moved out of the shared modules (upstream), or another frame change
  made lazy.
- **Some problem codes have no words in their modules' catalogs**
  (`two_factor_required`, `confirmation_required`, with `origin_not_allowed`,
  `overloaded`, `timeout`, `idempotency_in_progress`): the app words them as
  `web.problem.*` for now. Moving them to `problem.*` in `una-admin` and
  `una-api` would serve NEO and Studio too.
- **The confirmation's 403 is kept under its idempotency key.** Harmless
  here (the app sends a new key), but a client that retries with the same key
  after confirming would see the refusal again. Not storing
  `confirmation_required` (and `two_factor_required`) is a one-line change in
  `una_kernel::idempotency`; left for the server's owners.
- The navigation pattern above.
