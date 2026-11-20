# UI SDK check: a combobox and a dialog in the Solid spike

Measured on 21 Nov 2026 for stage 0 of the web client track ([review.md](review.md),
"Web client track"). The question: can the Solid app take its accessible
components from Vercel's UI SDK (`@ui-sdk/solid` and `@ui-sdk/core`,
0.1.0-beta.13, Apache-2.0, peers `solid-js ^2` and `@solidjs/web ^2`) instead of
Ark UI, which [web-solid-evaluation.md](web-solid-evaluation.md) named?

**Decision: adopt UI SDK behind the app's own wrappers, loaded lazily.** Every
behaviour checked passed, in both reading directions and with reduced motion.
The size is the cost: UI SDK can't sit in the first load, so the wrappers load
with the routes or the interactions that need them. Ark UI stays the fallback
if a later beta breaks the wrappers' checks; it wasn't measured here.

## What was built

In [`spike/solid/web-router`](../spike/solid/web-router), the Solid 2 + Solid
Router spike:

- `src/ui/combobox.tsx`: `AsyncCombobox`, a people search over
  `GET /api/v1/search/profiles?q=`, built on UI SDK's `Combobox` and
  `useAsyncOptions` (debounce 150 ms, one character minimum, the request's
  `AbortSignal` passed to `fetch`, typeahead by typing: the server filters).
- `src/ui/dialog.tsx`: `Dialog` and `DialogButton`, a modal dialog opened by a
  button, with a title, a description and a close icon.
- `src/ui/radio.tsx`: `Choice`, a radio group, put in the dialog so a
  horizontal control could test arrow keys in right-to-left text.
- `src/ui/ui.css`: the wrappers' styles. UI SDK ships none; parts are styled by
  class and by its `data-*` states, with a `prefers-reduced-motion` rule.
- `src/ui-demo.tsx`: the `/ui` route, built only from the wrappers. Only the
  three files in `src/ui/` import `@ui-sdk/*`.

The versions are pinned exactly in `package.json` (`0.1.0-beta.13`, no caret).
Vite's dev server needs `optimizeDeps: { exclude: ['@ui-sdk/core'] }`, as
UI SDK's installation notes say; production builds don't.

## How it was tested

[`spike/solid/a11y.mjs`](../spike/solid/a11y.mjs) drives the production build
(`vite preview`) in headless Chrome 157 over the DevTools protocol, with no
dependencies. The keys and the mouse are trusted input events
(`Input.dispatchKeyEvent`, `Input.dispatchMouseEvent`), so Tab moves focus as
it does for a person. `/api/v1/search/profiles` is answered by the script from
fixtures (`Fetch.requestPaused`), 120 ms late, 900 ms for `slow` and a 500 for
`err`; the URL and the `Profile` shape are una-rs's. It runs every check in
four scenarios (combobox and dialog, each with `dir="ltr"` and `dir="rtl"` on
`<html>`), then twice for motion, with `prefers-reduced-motion` emulated as
`no-preference` and as `reduce`. The raw observations of the last run are in
[`spike/solid/a11y-results.json`](../spike/solid/a11y-results.json).

How to run it is in [`spike/solid/README.md`](../spike/solid/README.md). Chrome
needs `--disable-renderer-backgrounding --disable-background-timer-throttling
--disable-backgrounding-occluded-windows`: without them headless Chrome
sometimes stops a page's frames for over a second (a 1.5 s frame gap was
recorded) and checks that wait for a transition fail at random. With them, the
script passed all 79 checks in 7 consecutive runs.

## Results

79 checks, 79 passed. Where a check ran in both directions it's one row.

### Loading

| Check | Result | Observed |
|---|---|---|
| The feed (`/`) loads no UI SDK code | pass | only `index.js` |
| `/ui` loads the lazy chunk; the sheet chunk stays unloaded | pass | `index.js`, `index.css`, `ui-demo.js`, `ui-demo.css` |

### Combobox (ltr and rtl)

| Check | ltr | rtl | Observed |
|---|---|---|---|
| Input has `role=combobox`, `aria-autocomplete=list`, `aria-expanded=false`, named by its label (`aria-labelledby`) | pass | pass | name "Person" |
| The trigger button is out of the tab order (`tabindex=-1`) and named | pass | pass | `aria-label` "Show people" |
| Tab order: link, combobox, dialog opener, link | pass | pass | `a:before → combobox:Person → button:Invite… → a:after` |
| Shift+Tab walks it back | pass | pass | `button:Invite… → combobox:Person → a:before` |
| Typing opens the `listbox` named by `aria-controls`, with the loaded options | pass | pass | 5 options for "an", `aria-expanded=true` |
| A burst of typing makes one request | pass | pass | requests `["an"]` |
| The `status` region announces the count | pass | pass | "5 people" |
| The first match is highlighted through `aria-activedescendant`; focus stays in the input | pass | pass | `aria-activedescendant=ui-sdk-cl-0-option-p1`, option has `data-highlighted` |
| ArrowDown and ArrowUp move the highlight | pass | pass | Anna → Andrey → Anna |
| ArrowUp from the first option wraps to the last | pass | pass | Ivan Anokhin |
| Home and End move the caret, not the highlight (APG: they belong to the text field) | pass | pass | caret 0, then 2 of 2; highlight unchanged |
| ArrowLeft and ArrowRight move the caret, not the highlight | pass | pass | ltr: caret 1 then 2; rtl: 2 then 1 (the caret moves visually) |
| The popup follows the reading direction | – | pass | popup's `direction: rtl`, right edges aligned (944 px) |
| Enter chooses the highlighted option, closes, keeps focus in the input | pass | pass | input "Anna Petrova", page "Chosen: Anna Petrova" |
| Choosing makes no request | pass | pass | requests `[]` (see the wrapper's `onQueryChange` below) |
| A newer query aborts the older request; stale results never show | pass | pass | `slow` in flight, replaced by `jo`: signal aborted, only "Joanna Smith" shown |
| While loading, the listbox is `aria-busy` and the status says so | pass | pass | `aria-busy=true`, "Searching…" |
| Escape closes, keeps focus and brings back the chosen label | pass | pass | input back to "Anna Petrova" after typing "slow" |
| No match shows the empty message | pass | pass | "Nobody matches “qqq”." |
| A failed search says so in the status region | pass | pass | "Couldn't search." on a 500 |
| A press outside closes the list | pass | pass | `aria-expanded=false` |

### Dialog (ltr and rtl)

| Check | ltr | rtl | Observed |
|---|---|---|---|
| The opener has `aria-haspopup=dialog` | pass | pass | no `aria-expanded`, which the APG doesn't ask of a dialog opener |
| Enter on the opener opens it: `role=dialog`, `aria-modal=true`, labelled by its title, described by its description | pass | pass | in the top layer (`:modal`) |
| Focus moves to the first field | pass | pass | `input:Message` |
| The page behind is `inert` and doesn't scroll | pass | pass | `inert` on the page, `overflow: hidden` on `<html>` |
| Tab cycles inside and wraps; the radio group is one tab stop | pass | pass | `Message → Member → Cancel → Send → Close → Message` |
| Shift+Tab from the first wraps to the last | pass | pass | `Message → Close` |
| Focus can't be moved to the page behind (`focus()` from script) | pass | pass | stays on `Close` |
| Radio: the forward arrow checks the next radio, the other the previous | pass | pass | ltr ArrowRight, rtl ArrowLeft: Member → Moderator → Member |
| Radio: ArrowDown and ArrowUp keep their direction | pass | pass | Moderator → Member |
| Radio: Home and End | observed | observed | no effect (End → Member, Home → Member); the APG radio pattern defines neither |
| Escape closes, returns focus to the opener, the page is usable again | pass | pass | `inert` removed |
| Space on the opener opens it | pass | pass | |
| A press on the backdrop closes and returns focus to the opener | pass | pass | reason `outside-press` |
| A press inside keeps it open | pass | pass | |
| A Close button closes and returns focus to the opener | pass | pass | reason `close-press` |
| The close icon sits at the inline end | – | pass | left in rtl: the wrapper's CSS uses `inset-inline-end` |
| Open and close reasons reach the wrapper | pass | pass | `trigger-press`, `escape-key`, `outside-press`, `close-press` |

### Motion

| Check | Result | Observed |
|---|---|---|
| Control, full motion: the dialog transitions, and "settled" fires after them | pass | opacity, scale and translate running; settled 286 ms after open |
| Reduced motion: the dialog has no transition and settles at once | pass | no animations, `transition-duration: 0s`, settled 5 ms after open |
| Reduced motion: the combobox popup has no transition | pass | no animations, `0s` |

UI SDK follows the CSS: it waits for the transitions a part runs, and with
none (the wrapper's `prefers-reduced-motion` rule) it settles in the next
frame. Reduced motion is the wrapper's CSS's job, not UI SDK's.

## Sizes

Production builds (Vite 8, `es2022`), bytes after `gzip -9`, as the 39 KB of
[web-client-candidates.md](web-client-candidates.md) was measured.

| Build | First load (`index-*.js`) | Lazy UI chunk | Other |
|---|---|---|---|
| Before UI SDK | **38,922** | – | `studio` 1,637 |
| Combobox, dialog and radio, imported eagerly | **104,916** (+65,994) | – | sheet chunk 13,358 |
| Combobox alone, eager | 92,563 | – | |
| Dialog alone, eager | 74,143 | – | |
| Radio alone, eager | 60,688 | – | |
| Dialog and radio, eager | 80,135 | – | |
| **Combobox, dialog and radio on a lazy route (as committed)** | **45,120** (+6,198) | **60,670** JS + 937 CSS + 90 | sheet chunk 13,328, never loaded here |
| Combobox alone, lazy | 44,991 | 48,262 | |
| Dialog alone, lazy | 44,986 | 29,909 | |
| Radio alone, lazy | 44,602 | 16,889 | |

(The per-component rows are from a script that rebuilds with each wrapper
alone; Node's zlib at level 9, which lands within a few bytes of `gzip -9`.)

**The gate.** Imported eagerly, the components take the first load to 105 KB,
past the 50 KB gate, so they must load lazily. Lazily, the first load is
45.1 KB, under it, with 4.9 KB to spare.

What the numbers say:

- UI SDK's cost is mostly its shared core (`@ui-sdk/core`: popups,
  positioning, layers, list engine, forms): about 152 KB of the lazy chunk's 173 KB raw. The first component pays for it; a radio group alone is 17 KB
  gzipped, a dialog 30 KB, a combobox 48 KB, the three together 61 KB. Each
  further component should cost little, but that wasn't measured beyond these
  three.
- Loading lazily still adds 6.2 KB to the first load: parts of Solid's own
  runtime (`@solidjs/web`, store helpers in `@solidjs/signals`) that UI SDK
  uses and the app didn't, which the bundler puts in the entry chunk because
  the entry imports the same modules. It's paid once, however many lazy UI
  chunks there are.
- The sheet presentation (13.3 KB) is a separate dynamic import, loaded only
  when a combobox or dialog presents as a sheet (`presentation="sheet"` or
  `"auto"` on a small touch screen). The spike uses the default popover and
  dialog and never loaded it.
- The spike's service worker precaches every file the build writes, so a first
  visit also downloads the lazy UI chunks (about 75 KB) in the background.
  Stage 1's worker should precache only the first load and cache lazy chunks
  as they're used.
- `node_modules/@ui-sdk` is 12 MB on disk (core 7.6 MB, solid 4.3 MB), docs
  included.

## What the wrappers must provide

These are the rules for the app's `ui/` folder in stage 2.

- **One door.** Only `ui/` imports `@ui-sdk/*`. A check in the app's CI fails
  on an import elsewhere. Pages see the wrappers' props, never UI SDK's types,
  so a broken beta or a switch to Ark UI changes `ui/` and nothing else.
- **Lazy by default.** A wrapper is imported by the route that uses it, or on
  intent (pointer over or focus on the opener) for a dialog on a member page.
  Stage 1's guardrail on the first load's gzipped size keeps this honest.
- **Words from the catalog.** Every label, status, empty and error line, close
  label and announcement comes from the catalog. UI SDK's defaults are English
  ("3 results", "No results", "Loading", "France removed") and are heard when
  a combobox has no status part or a dialog has no `pendingAnnouncement`; the
  wrappers always pass them.
- **Search on typing only.** UI SDK reports choosing an option as a query
  change to the option's label. The first version of the wrapper sent that to
  the loader, which searched for "Anna Petrova" after every choice; the wrapper
  now searches only when `details.reason` is `input-change`. Requests take the
  `AbortSignal`, have a minimum length and a debounce.
- **Motion in CSS, with reduced motion.** Every animated part has a
  `prefers-reduced-motion: reduce` rule. Layout uses logical properties
  (`inset-inline-end`, `margin-inline-start`) so `dir="rtl"` works without
  code.
- **Forms that can't be dismissed by accident.** The `/me/confirm` dialog and
  dialogs with unsaved changes use `dismissible={false}` and ask in
  `onDismissAttempt`; `initialFocus` and `finalFocus` when the defaults (first
  field, the opener) are wrong.
- **Pinned and checked.** Exact versions. An upgrade runs the a11y script,
  which moves into the app's CI with the wrappers.

## Not verified

- Screen readers: nothing was listened to. The checks read the roles, names and
  `aria-*` a screen reader reads, not what VoiceOver, NVDA or TalkBack say.
- Browsers other than desktop Chrome 157 headless: no Safari, Firefox, mobile
  Safari or Android Chrome.
- Touch, the sheet presentation and its swipe dismissal, Android's back gesture.
- The real una-rs: the search was answered from fixtures, not by `una serve`.
- Server rendering and hydration of UI SDK parts (the spike renders on the
  client).
- Components other than the combobox, the dialog and the radio group: menu,
  tabs, toast, popover, tooltip, drawer and the rest are in the package and
  weren't built or measured.
- Ark UI: no size or behaviour was measured for it here, so "fallback" means
  the evaluation's choice, not a tested one.
- Stability: 0.1.0 had thirteen betas between 12 and 19 November 2026. The
  wrappers and the pins are the hedge.
