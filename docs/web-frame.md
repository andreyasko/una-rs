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
| `web/src/app/router.tsx` | The router, the app's own since stage 3's review, round 2 (in place of Solid Router, [web-public.md](web-public.md), "Budgets and measurements"): the address as a signal (`useLocation`), `navigate`, `useSearchParams`, links on this origin followed in the page (but the server's own paths: the API, the docs, health checks, robots.txt, the sitemaps, `/og/`, `.php`), a route's lazy component loaded on a link's hover, focus or touch, and `fromServer`, which loads from the server a path reached in the page that the layout doesn't know (UNA's old links, which una-rs redirects; [web-public.md](web-public.md), "Decisions made here"). |
| `web/src/app/api.ts` | The typed client: types from `neo/packages/una-rs-client/src/schema.ts` by path, type-only. CSRF, `Idempotency-Key`, retries, problems, the confirm hook. |
| `web/src/app/search.ts` | The search API and its minimum query length (2), which search fields share. |
| `web/src/frame/title.ts` | `useTitle`: each page's name in the tab, and focus to its heading after a navigation. |
| `web/src/app/session.ts` | `me()`, sign-in (with the authenticator step), sign-out, switching profiles. |
| `web/src/app/i18n.ts`, `message.ts` | The catalog from `GET /i18n/{locale}`, `t()`, plurals; `lang` and `dir` on `<html>`. |
| `web/src/app/problems.ts` | A problem in words, by `code`. |
| `web/src/app/realtime.ts`, `live.ts` | The WebSocket, `hello`, reconnects; what it learned. |
| `web/src/app/studio-access.ts` | `canOpenStudio(me)`: `/me` holds one of what the routes opening Studio's areas name (`studio-openers.gen.ts`, generated from `openapi.json` and `src/studio/areas.ts`): any `studio.*` permission, and member permissions such as `admin.assign_roles` that Accounts' routes accept. What each part of Studio shows is `web/src/studio/access.ts`'s ([web-studio.md](web-studio.md)). |
| `web/src/app/theme.ts`, `styles/tokens.css` | Light, dark or the system's; the tokens. |
| `web/src/frame/` | The bar, the account menu, display settings, the confirm dialog, the Studio gate. |
| `web/src/pages/` | Guest home, member home, sign-in, not-found, and the catch-all that lists a layout page's blocks. |
| `web/src/studio/` | Studio: the rail, Home, Configuration, Permissions, Roles, Accounts and the Audit log, each a lazy chunk, and placeholders for the other areas ([web-studio.md](web-studio.md)). |
| `web/src/ui/` | The wrappers: dialog (and `Prompt`), menu, tabs, combobox, toast, popover, and a keyboard grid (plain Solid; UI SDK has none). The only files that import `@ui-sdk/*`. |
| `crates/una-web/i18n/` | The app's own words, `web.*`, in English and Russian, served with every module's in the catalog. |
| `web/scripts/` | `check-build.mjs`, `budget.mjs`, `test-checks.mjs` (with `fixtures/`), `test-message.mjs`, `test-api.mjs`, `e2e.mjs`, `e2e-server.sh`. |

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
  only with `unauthenticated` or `invalid_token`: a wrong password in the
  dialog is a 401 too.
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
`--input-border` (4.0:1 on white, 3.5:1 on the dark surface; WCAG 1.4.11's
3:1, which `--line-strong` at 1.6:1 missed); text on `--danger` (the error
toast, the unread badge) is `--on-danger`, white in light (5.4:1) and near
black in dark (7.6:1; white was 2.5:1).

Every page names itself in the tab (`Settings · Site`, `useTitle` in
`frame/title.ts`), and after a navigation, not on the first load, focus
moves to the page's `h1`, so a screen reader reads the new page and the
next Tab starts there; a field the page focused itself keeps focus. The skip
link moves focus to `main` by hand: the router takes in-page links, so the
browser's own fragment focus never happened.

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
| First load JS (gate: 50) | **40.4** since stage 3's review, round 2: the app's own router (`src/app/router.tsx`) in place of Solid Router, which with what it used of Solid was 10.3 KB of the `solid` chunk (43.0 then, 32.7 now); the app's router adds 1.5 to the entry (6.4), the API client is 1.2. 49.1 at round 1 (the shell's branding is handed to `loadBranding` by the entry; 49.0 before) |
| Takeover JS (gate: 50) | **46.0** since round 2: what a page una-rs rendered waits for before the app replaces its HTML, the first load and the resolved page's chunk (the blocks, 4.3) and the message format (1.3) with what they import. 54.7 at round 1, against a budget of 55 that round raised; stage 3 reported 49.0 for this, which left out the awaited chunks (54.9 then) |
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
ten-entry list `scripts/studio-permissions.mjs` writes from `openapi.json`
and `src/studio/areas.ts` and `npm test` checks: any `studio.*` permission
(A3 lists the Studio roles' permissions in `/me`), and the member
permissions the same routes accept (`admin.assign_roles` opens Accounts,
Roles' list and the launcher; `social.moderate` the launcher), so staff a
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

Last run, 21 November (after the review fixes), Chrome 158 headless, macOS:
**74 of 74 passed**. Since stage 2b the admin is an owner (`una admin
grant-studio-role`, as A3 made Studio the Studio roles'), the checks below
run on the new Studio screens, and Studio's own scenarios are in
[web-studio.md](web-studio.md), "The browser check": **103 of 103** in all
(`web/e2e-results.json` has what each saw).

| Scenario | Check |
|---|---|
| guest | the guest home and a sign-in link; no `/me` request; no Studio or UI SDK chunk in the first load; `lang` and `dir` from the catalog; titles (the site's name, `Log in · UNA`, `Page not found · UNA`); the skip link is the first Tab, Enter focuses `main` and the next Tab lands inside it; the display popover by keyboard, focus in, Escape back to its button; `/studio` asks to sign in with `?next=/studio` and loads no Studio chunk; an unknown path is the not-found page; a wrong password shows `problem.invalid_credentials` |
| member | sign-in reaches the member home, which names you; script sees `una_csrf` but not the session cookie; the socket says hello and gets a `sync` frame, on the API's own origin; no Studio link; Enter on the account button loads the menu and opens it with focus on the first item; `aria-haspopup=menu`, `aria-expanded=true`; ArrowDown, End, Home; ArrowUp wraps; Escape closes and gives focus back; the profiles as radio items; choosing one switches the session; the home lists both; the home's switch button switches back with focus on the heading; ArrowDown and ArrowUp on the not-yet-loaded account button open the menu at the first and the last item; Sign out ends the session (no CSRF cookie) with a toast, announced through the polite live region; F6 into the toast region and back |
| studio-denied | a member without access is told so and loads no Studio code |
| two-tabs | another sign-in replaces the cookies under a signed-in page; its next write is refused `csrf_failed`, the page shows the new account and says why |
| me-unknown | `/me` answering 503 at boot (CDP's Fetch domain): `/studio` says who is signed in couldn't be checked, not that an admin has no access, and the bar offers Try again rather than Log in; Try again opens Studio |
| admin | sign-in with the authenticator code; Studio in the bar; Studio's chunk and its ten areas; a rail link moves focus to the new heading and names the page in the title; the people search: one character sends nothing and says what to type, `ada` lists people with a count, `aria-activedescendant` and ArrowDown with focus in the input, Enter chooses and closes, no match says so, Escape puts back the chosen name; a named tablist; ArrowRight, End, Home, ArrowLeft wrapping; Tab into the panel (focus inside the shown `tabpanel`); one panel; the admin write opens the confirm dialog (`aria-modal`, focus on the password); the bar and `main` inert and the dialog not, waited for (UI SDK sets `inert` a moment after the dialog shows); Tab stays inside and wraps; a press outside doesn't dismiss; Escape gives up with focus back on Save and the edit kept; nothing saved; a wrong password refused inside, in the catalog's words; confirmed, the write goes again and saves; the bar shows the new name |
| reflow | at 320 px wide, none of twelve pages (the homes, sign-in, not-found, Studio and its areas) scrolls sideways |
| rtl | Studio's rail at the right; ArrowLeft selects the next tab; the account menu lines up with its button's inline end |
| russian | Russian from the display popover; `0 непрочитанных` (Russian plural rules); it's the account's language now |
| dark | the system's dark gives the dark tokens; Light wins over the system; kept across a reload, set before paint by the hashed inline script |
| motion | full motion: the menu transitions; reduced: no transition, the duration tokens 0 |
| page | no CSP refusals on any page; no uncaught errors |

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
  header layout is in UNA. B is the default; A stays available.

## Decisions made here

- Stage 0 and stage 1 weren't on this slice's base: their branches
  (`web-stage0-ui-sdk`, `web-stage1-una-web`) are merged into
  `web-stage2a-frame`, review.md's one conflict resolved by keeping both
  lines.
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
- `canOpenStudio` falls back to `admin.manage` before the role's name, as A2
  moved checks to permissions.
- The catch-all route keeps stage 1's list of a layout page's blocks, and shows
  the not-found page when una-rs has no page there.
- The member home and the socket's code are lazy chunks, to keep the first
  load under 50 KB.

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
- The navigation pattern above (decided: B with the palette, filled from the
  site's menus).
