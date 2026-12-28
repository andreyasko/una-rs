# UI SDK check: a combobox and a dialog in the Solid spike

Measured on 21 Nov 2026 for stage 0 of the web client. The question: can the
Solid app take its accessible components from Vercel's UI SDK (`@ui-sdk/solid`
and `@ui-sdk/core`, 0.1.0-beta.13, Apache-2.0, peers `solid-js ^2` and
`@solidjs/web ^2`) instead of Ark UI, which
[web-solid-evaluation.md](history/web-solid-evaluation.md) named?

**Decision: adopt UI SDK behind the app's own wrappers, loaded lazily on a three-tier boundary** (see ["Adoption & WebMCP loading strategy"](#adoption--webmcp-loading-strategy-28-november-2026)). Every
behaviour checked passed, in both reading directions and with reduced motion.
The size is the cost: UI SDK can't sit in the first load, so guest SSR and
read-only feeds stay on plain semantic HTML while interactive routes and
popups load the wrappers lazily. Ark UI stays the fallback
if a later beta breaks the wrappers' checks; it wasn't measured here.

## What was built

The Solid 2 + Solid Router spike was removed from the repository on 28 December
2026, once the app had wrappers of its own in `web/src/ui/`; the links to
`spike/` on this page go to the last commit that had it. In
[`spike/solid/web-router`](https://github.com/andreyasko/una-rs/tree/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/web-router):

- `src/ui/combobox.tsx`: `AsyncCombobox`, a people search over
  `GET /api/v1/search/profiles?q=`, built on UI SDK's `Combobox` and
  `useAsyncOptions` (debounce 150 ms, one character minimum, the request's
  `AbortSignal` passed to `fetch`, typeahead by typing: the server filters).
  The text is a query: closing the list without a choice puts back the chosen
  label, and while the text is that label the list holds the chosen option
  alone. Emptying the text chooses nobody, and Escape then brings back the
  label and the value together. The trigger button keeps focus in the input
  however it is pressed.
- `src/ui/dialog.tsx`: `Dialog` and `DialogButton`, a modal dialog opened by a
  button, with a title, a description and a close icon. It reports why it
  opened or closed in its own words (`trigger`, `escape`, `outside`, `close`,
  `other`) and the `value` of the `DialogButton` that closed it.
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

[`spike/solid/a11y.mjs`](https://github.com/andreyasko/una-rs/blob/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/a11y.mjs) drives the production build
(`vite preview`) in headless Chrome over the DevTools protocol, with no
dependencies. The results below are from Chrome 158 (the first version of
this page ran on 157 with the same outcome). It finds parts by their ARIA
roles and by `data-ui` attributes the wrappers set (`combobox-input`,
`combobox-popup`, `dialog`, `dialog-opener` and so on), never by UI SDK's own
`data-slot` attributes or id formats, so it checks the wrappers' contract and
can run unchanged over wrappers built on Ark UI. The keys and the mouse are trusted input events
(`Input.dispatchKeyEvent`, `Input.dispatchMouseEvent`), so Tab moves focus as
it does for a person. `/api/v1/search/profiles` is answered by the script from
fixtures (`Fetch.requestPaused`), 120 ms late, 900 ms for `slow` and a 500 for
`err`; the URL and the `Profile` shape are una-rs's. It runs every check in
four scenarios (combobox and dialog, each with `dir="ltr"` and `dir="rtl"` on
`<html>`), then twice for motion, with `prefers-reduced-motion` emulated as
`no-preference` and as `reduce`. The raw observations of the last run are in
[`spike/solid/a11y-results.json`](https://github.com/andreyasko/una-rs/blob/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/a11y-results.json).

How to run it is in [`spike/solid/README.md`](https://github.com/andreyasko/una-rs/blob/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/README.md). Chrome
needs `--disable-renderer-backgrounding --disable-background-timer-throttling
--disable-backgrounding-occluded-windows`: without them headless Chrome
sometimes stops a page's frames for over a second (a 1.5 s frame gap was
recorded) and checks that wait for a transition fail at random. With them, the
script passed all 100 checks in 5 consecutive runs.

Each check asserts an expected result and can fail. Four rows only record
what happened where nothing is expected (the radio group's Home and End, and
whether a live region exists before the list opens); the script prints them
as `OBSERVED` and leaves them out of the count. To see that the new checks can
fail, they were run once against the wrappers with their fixes taken out (the
list after a choice, the silent status with no match, the mapped dialog
reasons): those six failed and the rest passed. The sixteen checks of the
trigger button and of clearing the text were run against the wrapper before it
handled them: fourteen failed, and the two for Tab after clearing passed (Tab
already left the input empty and nobody chosen).

A mouse press sent over the protocol has no pressure (`force` 0 by default),
and UI SDK takes a press with no pressure, a 1 by 1 pointer and no click count
for a screen reader's virtual click (`source: "virtual"` in its change
details). The script sends presses that way where it means a screen reader's,
and with `force: 0.5`, as a real mouse's pointerdown has, where it means a
mouse's; the trigger is checked both ways.

## Results

100 checks, 100 passed, and 4 observations. Where a check ran in both
directions it's one row.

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
| Live regions in the page before the list opens | observed | observed | none: the status and empty parts are inside the popup |
| Typing opens the `listbox` named by `aria-controls`, with the loaded options | pass | pass | 5 options for "an", `aria-expanded=true` |
| A burst of typing makes one request (keys 100 ms apart, under the 150 ms debounce) | pass | pass | requests `["an"]` |
| The status region (`role=status`, `aria-live=polite`) holds the count | pass | pass | "5 people" |
| The first match is highlighted through `aria-activedescendant`; focus stays in the input | pass | pass | `aria-activedescendant=ui-sdk-cl-0-option-p1`, option has `data-highlighted` |
| ArrowDown and ArrowUp move the highlight | pass | pass | Anna → Andrey → Anna |
| ArrowUp from the first option wraps to the last | pass | pass | Ivan Anokhin |
| Home and End move the caret, not the highlight (APG: they belong to the text field) | pass | pass | caret 0, then 2 of 2; highlight unchanged |
| ArrowLeft and ArrowRight move the caret, not the highlight | pass | pass | highlight unchanged; ltr: caret 2, ArrowLeft 1, ArrowRight 2; rtl: ArrowLeft stayed at 2, ArrowRight went to 1 |
| A popup narrower than the input sits at the input's inline start | pass | pass | popup forced to 260 px for the check; ltr: left edges at 336; rtl: right edges at 944 (popup 684–944, input 372–944) |
| Enter chooses the highlighted option, closes, keeps focus in the input | pass | pass | input "Anna Petrova", page "Chosen: Anna Petrova" |
| Choosing makes no request | pass | pass | requests `[]` (see the wrapper's `onQueryChange` below) |
| ArrowDown after a choice reopens the list with the chosen option alone, highlighted, and no request | pass | pass | options `["Anna Petrova"]`, highlighted "Anna Petrova" |
| A newer query aborts the older request while it runs; stale results never show | pass | pass | `slow` in flight, replaced by `jo`: the signal of `?q=slow` aborted before it finished, only "Joanna Smith" shown |
| While loading, the listbox is `aria-busy` and the status says so | pass | pass | `aria-busy=true`, "Searching…" |
| Escape closes, keeps focus and brings back the chosen label | pass | pass | input back to "Anna Petrova" after typing "slow" |
| No match shows the empty message | pass | pass | "Nobody matches “qqq”." (the empty part is a polite live region too) |
| With no match the status is empty, so one message is spoken | pass | pass | status "", empty message shown |
| A failed search says so in the status region, and the empty message stays empty | pass | pass | "Couldn't search." on a 500 |
| A press outside closes the list | pass | pass | `aria-expanded=false` |
| Tab with the list open closes it without choosing, moves on, and puts back the chosen label | pass | pass | typed "jo", Tab: input "Anna Petrova", focus on `button:Invite…` |
| A mouse press on the trigger after a choice: focus stays in the input, the list holds the chosen option, highlighted, and the label is selected | pass | pass | focus `combobox:Person`, options `["Anna Petrova"]`, selection 0–12 of 12, no request |
| Typing after that replaces the label | pass | pass | input "jo", options `["Joanna Smith"]` (from the options' cache: "jo" was searched before) |
| A virtual press (a screen reader's) on the trigger after a choice: the same | pass | pass | as with the mouse; before the fix focus went to the option (`option:Anna Petrova@anna`), `aria-activedescendant` was gone and typing gave "Anna Petrovajo" |
| Typing after that replaces the label | pass | pass | input "jo", options `["Joanna Smith"]` |
| Emptying the text chooses nobody; Escape then brings back the label and the value together | pass | pass | page "Nobody chosen", then Escape: input "Anna Petrova", page "Chosen: Anna Petrova", focus in the input. Before the fix the input read "Anna Petrova" and the page "Nobody chosen" |
| Emptying the text and pressing Tab leaves the input empty and nobody chosen | pass | pass | input "", page "Nobody chosen", focus on `button:Invite…` |
| A mouse press on the trigger with nothing typed or chosen: focus stays in the input, the list prompts for a name | pass | pass | `aria-expanded=true`, empty part "Type a name or handle.", status "" |
| A virtual press on the trigger with nothing typed or chosen: the same | pass | pass | as with the mouse; before the fix focus went to the popup's `role=presentation` element and the popup was empty, 18 px tall |

### Dialog (ltr and rtl)

| Check | ltr | rtl | Observed |
|---|---|---|---|
| The opener has `aria-haspopup=dialog` | pass | pass | no `aria-expanded`, which the APG doesn't ask of a dialog opener |
| Enter on the opener opens it: `role=dialog`, `aria-modal=true`, labelled by its title, described by its description | pass | pass | a `div` with `popover=manual`, in the top layer through the popover (`:popover-open`; `:modal` is false, so not a native modal `<dialog>`) |
| Focus moves to the first field | pass | pass | `input:Message` |
| The page behind is `inert` and doesn't scroll | pass | pass | UI SDK sets `inert` on the dialog's siblings, `overflow: hidden` on `<html>` |
| Tab cycles inside and wraps; the radio group is one tab stop | pass | pass | `Message → Member → Cancel → Send → Close → Message` |
| Shift+Tab from the first wraps to the last | pass | pass | `Message → Close` |
| Focus can't be moved to the page behind (`focus()` from script) | pass | pass | stays on `Close` |
| Radio: the forward arrow checks the next radio, the other the previous | pass | pass | ltr ArrowRight, rtl ArrowLeft: Member → Moderator → Member |
| Radio: ArrowDown and ArrowUp keep their direction | pass | pass | Moderator → Member |
| Radio: Home and End | observed | observed | no effect (End → Member, Home → Member); the APG radio pattern defines neither |
| Escape closes, returns focus to the opener, the page is usable again | pass | pass | `inert` removed |
| Space on the opener opens it | pass | pass | |
| A press on the backdrop closes and returns focus to the opener | pass | pass | |
| A press inside keeps it open | pass | pass | |
| A Close button closes and returns focus to the opener | pass | pass | |
| The close icon sits at the inline end | – | pass | left in rtl: the wrapper's CSS uses `inset-inline-end` |
| The page hears each open and close in the wrapper's words, with the closing button's value | pass | pass | `open(trigger) close(escape) open(trigger) close(outside) open(trigger) close(close:cancel)`, compared with that sequence exactly |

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

Production builds (Vite 8, `es2022`), bytes of `gzip -9 -c`, as the 39 KB of
[web-client-candidates.md](history/web-client-candidates.md) was measured.
[`spike/solid/sizes.mjs`](https://github.com/andreyasko/una-rs/blob/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/sizes.mjs) makes every row: it builds
each variant through Vite's API with the project's config, replacing
`src/main.tsx` (no `/ui` route, the route eager, or lazy as committed) and
`src/ui-demo.tsx` (a minimal page with only the named wrappers) in memory, and
gzips the output. Its last output is
[`spike/solid/sizes-results.json`](https://github.com/andreyasko/una-rs/blob/c69a8d426ccb3c439496405065438ceec27145b6/spike/solid/sizes-results.json); two runs
gave the same bytes. The first load is the entry chunk and the chunks it
imports statically (here only the entry).

| Build | First load | Lazy UI chunk | Other |
|---|---|---|---|
| Before UI SDK (no `/ui` route) | **38,922** | – | `studio` 1,637 |
| Combobox, dialog and radio (the committed page), imported eagerly | **105,674** (+66,752) | – | sheet chunk 13,367 |
| Combobox alone, eager | 93,281 | – | sheet 13,767 |
| Dialog alone, eager | 74,325 | – | sheet 13,394, announcer 476 |
| Radio alone, eager | 60,710 | – | |
| Dialog and radio, eager | 80,422 | – | sheet 13,394, announcer 476 |
| **Combobox, dialog and radio on a lazy route (as committed)** | **45,117** (+6,195) | **61,293** JS + 937 CSS | sheet 13,328, never loaded here; announcer 90 |
| Combobox alone, lazy | 45,120 | 49,022 | sheet 13,712 |
| Dialog alone, lazy | 45,114 | 30,081 | sheet 13,335, announcer 476 |
| Radio alone, lazy | 44,731 | 16,958 | |

The per-component rows use the minimal pages, not the committed one, so they
are a few hundred bytes from what the same wrapper costs on a real page. The
first version of this table came from a script that wasn't committed and was
70 to 400 bytes lower; the wrappers have also grown since (the combobox's
chosen-option list and quiet status, then its trigger and clearing fixes,
about 400 bytes; the dialog's reason map).

**The gate.** Imported eagerly, the components take the first load to 105 KB,
past the 50 KB gate, so they must load lazily. Lazily, the first load is
45.1 KB, under it, with 4.9 KB to spare.

What the numbers say:

- UI SDK's cost is mostly its shared core (`@ui-sdk/core`: popups,
  positioning, layers, list engine, forms), which makes up most of the lazy
  chunk's 175 KB raw. The first component pays for it; a radio group alone is
  17 KB gzipped, a dialog 30 KB, a combobox 49 KB, the three together 61 KB. Each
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
  on an import elsewhere. Pages see the wrappers' props and types, never
  UI SDK's: a reason is the wrapper's union (the dialog's `trigger`, `escape`,
  `outside`, `close`, `other`), not UI SDK's strings. Tests are on the same
  side of the door: they find parts by role and by the wrappers' `data-ui`
  attributes, never by UI SDK's `data-slot` or ids. So a broken beta or a
  switch to Ark UI changes `ui/` and nothing else, and the a11y script checks
  the new wrappers unchanged.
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
- **The text is a query, not a value.** Closing the list without a choice
  (Escape, Tab, a press outside) puts back the chosen label, or empties the
  input when nothing was chosen; UI SDK does this, and the wrapper keeps it.
  Emptying the text chooses nobody. Escape then undoes that edit: UI SDK
  selects the cleared value again and puts back its label, and the wrapper
  remembers the last chosen option so it reports that value too (it used to
  report nobody while the input showed the label). Tab or a press outside
  leaves the input empty and nobody chosen, so the text and the value always
  agree.
  Tab doesn't choose the highlighted option. Typed text is therefore lost on
  Tab, which is the intended behaviour for a picker; a field that keeps free
  text is a different wrapper (UI SDK's `autocomplete`).
- **The list matches the text.** While the text is the chosen label, the
  wrapper's list is the chosen option alone (`autoHighlight="always"`
  highlights it), so reopening with ArrowDown after a choice shows what the
  input says, not the last search's results, and makes no request. Before
  this, reopening listed the five results for "an" under "Andrey Ivanov", with
  Anna highlighted.
- **One message at a time.** With no match the empty part speaks and the
  status is empty (it used to say "0 people" beside "Nobody matches"); after a
  failed search only the status speaks. With too little typed to search, the
  empty part says what to type (a catalog line), so a list opened from the
  trigger with nothing typed isn't an empty box.
- **The trigger keeps focus in the input.** UI SDK moves focus into the list
  when the press looks like a screen reader's, which in an editable combobox
  leaves the input: onto an option (and typing then appends to the label), or,
  with nothing to list, onto the popup's `role=presentation` element. The
  wrapper cancels that open and opens the list itself, so focus stays in the
  input with `aria-activedescendant`, as the APG combobox pattern has it. On
  every trigger press with the chosen label (or nothing) in the input, the
  wrapper selects the text, so typing replaces it.
- **Motion in CSS, with reduced motion.** Every animated part has a
  `prefers-reduced-motion: reduce` rule. Layout uses logical properties
  (`inset-inline-end`, `margin-inline-start`) so `dir="rtl"` works without
  code.
- **Forms that can't be dismissed by accident.** The `/me/confirm` dialog and
  dialogs with unsaved changes use `dismissible={false}` and ask in
  `onDismissAttempt`; `initialFocus` and `finalFocus` when the defaults (first
  field, the opener) are wrong.
- **Pinned and checked.** Exact versions. An upgrade runs the a11y script,
  which moves into the app's CI with the wrappers, and `sizes.mjs`, whose
  rows compare byte for byte with the last run.

## In the app (stage 2a)

The rules above moved into `web/src/ui/` with the frame
([web-frame.md](web-frame.md)): the combobox and the dialog from here, and
menu, tabs, toast and popover new, with `data-ui` parts for tests and words
from the catalog. What the app added:

- **CSP.** UI SDK writes some CSS of its own as `<style>` elements, which
  una-rs's `style-src 'self'` blocks (the spike had no CSP). A
  `<meta property="csp-nonce">` with no nonce in `index.html` makes it use
  constructed style sheets, which no policy blocks (UI SDK's
  `styling-and-animation.md`, "Content Security Policy").
- **Lazy on intent, not per route.** Controls in the frame (the account
  menu, the footer's display tools) are plain look-alike buttons until pressed; a
  pointer over or focus starts the chunk loading, a press swaps in the real
  control already open. The confirm dialog loads with the first write that
  asks for it, toasts with the first toast.
- **The first load still pays.** With six wrappers lazy the first load
  carries about 12 KB of Solid's runtime that only UI SDK uses (6.2 KB with
  the spike's three), because those modules are the entry's too.
- **A prompt the app opens** (`Prompt`) refuses outside presses and asks the
  app on Escape and the close icon (`dismissible={false}`,
  `onDismissAttempt`); its `finalFocus` is what had focus when the request
  was made, since a busy button may have lost focus by the time una-rs asks.
  Busy buttons are `aria-disabled`, never `disabled`, for the same reason.
- The browser check (`web/scripts/e2e.mjs`) drives the menu, tabs and
  dialog by keyboard, in rtl and with reduced motion, against `una serve`.

## Adoption & WebMCP loading strategy (28 November 2026)

Evaluated side by side in the non-production `/ui` showcase (`web/src/showcase/`,
404 in `Environment::Production`). Plain semantic HTML stays unbeatable for
first-paint speed and read-only browsing, while `@ui-sdk/solid` wrappers bring
material gains in interactive polish (top-layer popups, focus/RTL handling,
uniform `data-*` states) and agent usability via WebMCP (`createAgent()`
`snapshot` / `query` / `act`, `data-agent-confirm`, `data-agent-hidden`, and
automatic `"[redacted]"` on OTP/secret inputs).

To satisfy **both** the budgets for the first load and the takeover (50 KB and
100 KB, held by `npm run budget`; 49.3 and 98.5 KB on 26 December 2026) **and**
full WebMCP availability without mid-typing DOM swaps, adoption follows three
tiers. Only Studio registers an agent so far (`createAgent` and
`registerTools` in `web/src/studio/studio.tsx`): what tier 2 says of agents on
the other routes and tier 3's preload are planned.

1. **Guest SSR & read-only feeds — plain semantic HTML + `controls.css`.**
   Zero `@ui-sdk/*` bytes in the entry chunk or guest SSR templates. Articles,
   links, cards, pagination, and static navigation stay semantic HTML; the
   `check-build` guardrail continues to block `@ui-sdk/*` from entering the
   first load.
2. **Interactive routes (Settings, Compose, Group/Profile editors, Studio) — mount `@ui-sdk/solid` wrappers directly.**
   These screens are already route-split lazy chunks outside both budgets.
   Mounting the wrappers in `web/src/ui/` directly avoids deferred
   re-hydration (which would break focus/caret/IME mid-typing and hide
   unmounted controls from `agent.snapshot()` on load). Forms, pickers,
   switches, segmented controls, and OTP fields are live for users at once,
   and for agents wherever the route registers one, with
   `details.source === "agent"` and `data-agent-confirm` on sensitive writes.
3. **Frame & feed-level interactive popups (account menu, theme popover, card action menus) — lazy-on-intent + idle / WebMCP preload (planned).**
   Keep the lightweight plain `<button class="button">` look-alikes on first
   paint and load on `pointerover` / `focus` / press for normal browsing.
   Planned, not built: an idle / WebMCP preload trigger (`requestIdleCallback`
   after `boot()` settles on signed-in interactive pages, or immediately when
   `navigator.modelContext` / `document.modelContext` is detected), so agents
   see the complete frame and menu control tree without delaying first paint.

All wrapper rules above ("One door", catalog strings, `data-ui` hooks,
reduced motion, pinned versions) apply unchanged to every new wrapper added
under `web/src/ui/` (`select`, `switch`, `otp-input`, `segmented`, `tooltip`,
`accordion`, `field-input`, `form-controls`, and `agent.ts`).

## Form fields (4 December 2026)

`web/src/ui/form-controls.tsx` draws a form's fields on UI SDK, each a
`Field` with its label, description and errors, so the field is one control
to an agent and states its rules where a person types:

- `TextControl` (`Input`): one line of a native type, with a placeholder
  that shows an example of what goes in (`form.<module>.<field>.placeholder`
  in the catalog, as the label's and help line's keys are found).
- `PasswordControl` (`PasswordInput`): a show toggle drawn with Lucide's
  eye, and the password's rules listed under it from the start, each
  checked as the password is typed. The rule is the site's: a form that
  sets a new password (`identity.register`, `identity.reset_password`,
  `identity.password`) carries `minLength` and `maxLength` on that property
  of its schema, from `min_password_length`. Marked `data-agent-secret`.
- `ChoiceControl` (`Select`): the app's popup and Lucide's chevron instead
  of the system's; where the field isn't required, its first item ("Not
  set") takes the choice back.
- `DateControl` (`DatePicker` with `Calendar`): typed in the reader's
  format or picked, Lucide's calendar on the trigger and chevrons on the
  month buttons, month and year selects for dates far away (a birthday).

Each submits under its `name` with the form (UI SDK writes the hidden
input), so a page reads the values with `FormData` as before. The server's
word on a field shows at once (`Field invalid`) and is dropped as soon as
the field is edited; the browser's own checks (required, too short, not an
email) show after a submit tries, in the catalog's words
(`FieldError match`), and then follow the value. A too-short password
never reaches the server, which counts every sign-up against its limit.

The sign-up pages draw these (`pages/form-fields.tsx`: sign-up and a
provider's sign-up), and so does `/reset-password`; `/ui/inputs` shows
them ("Form fields on UI SDK").

A select that acts as it changes (a language, a filter, an audience saved
at once) passes `value` and `onChange`: the control shows the caller's
value, so a pick the caller doesn't take stays unshown. A failed save puts
the old choice back by leaving the value as it was, and a navigation held
by Studio's unsaved-changes question leaves the select on the page it is
on, with nothing to reset after Stay. `ChoiceSelect` is the select alone,
for a field that draws its own label, help and errors and names them on
the trigger (`aria`), as Studio's settings form and the new-profile form
do. `inline` lays a field out as a settings row (label and select on one
line), and `hideLabel` keeps the label for screen readers only. A
`DateControl` with `onChange` hears of a whole date or an emptied field,
never a date half typed. Every option carries `data-value`, which the
browser checks pick by (`pick` in `scripts/e2e.mjs`).

These pages draw them:

- Settings: Account's language, Privacy's audience of each field, a new
  profile's choices.
- Studio: Configuration's group picker on a phone and every choice of a
  settings group (`schema-form.tsx`), a new member role's Copy from,
  Moderation's type, the audit log's filters (kind, about, and From and To
  as date fields), Languages' direction (adding and editing a language)
  and the words' language, module and state filters, Accounts' role and
  Studio role filters and the role a card gives (back on Choose once it is
  given), a new page's layout, a block's kind (grouped by module, as the
  `<optgroup>`s were), cell and view, the preview's platform, a menu
  item's action, what it leads to and its sign-in action, and an agent's
  provider and trigger and a provider's kind and effort.
- The profile editor (`profiles/edit.tsx`): a field of choices and each
  field's audience as selects (the editor draws their labels, help and
  refusals, `ChoiceSelect`), and a date field as a `DateControl`, which
  draws its own.
- The composer's audience (`compose/composer.tsx`), a small select
  (`size="small"`) beside the toolbar's buttons.

A choice may name its `group`: the select lists the choices of a group
under its heading, as an `<optgroup>`. A `small` or `mini` select's
popup is as wide as its longest choice, since its trigger is only as
wide as the choice it shows. A controlled `value` of `''` where no choice
has that value is nothing chosen, and the placeholder shows (a role
select back on Choose once the role is given).

Native selects and date inputs left, each with why (the native ones draw
the same Lucide chevron through `controls.css`, `--select-chevron`):

- Studio's Display popover's language (`frame/display.tsx`), a native
  select in a popover; the site's pages choose the language from a menu
  (`frame/display-tools.tsx`).
- The showcase's native select (`showcase/sections/inputs.tsx`) is the
  native control shown beside the wrappers, on purpose.
- `<input type="datetime-local">` (Studio accounts' suspension end, a
  profile field of date and time in `profiles/edit.tsx`): UI SDK has no
  date-and-time field yet, and a date picker alone would drop the time.

Each takes a `size` (`mini`, `small`, `large`) as `.ui-input` does, and
its button (a password's toggle, a date's calendar) is a step smaller, so
a row of fields of one size is one height in either density, native ones
included (`/ui/inputs`, "Field heights"; the sign-up check measures it).

## Not verified

- Screen readers: nothing was listened to. The checks read the roles, names and
  `aria-*` a screen reader reads, not what VoiceOver, NVDA or TalkBack say.
  The "virtual press" is a protocol click shaped the way UI SDK recognises a
  screen reader's; no screen reader pressed the trigger.
- A real mouse: the "mouse press" is a protocol click with pressure added, not
  a hardware mouse in a headed browser.
- Live region timing. The status and empty parts are polite live regions
  inside the popup, so neither exists before the list opens, and the first
  message lands in a region inserted at that moment, which screen readers
  often don't read. A status region that stays in the page outside the popup,
  or UI SDK's announcer, would avoid it; the wrapper hasn't been changed to
  either.
- Which way the caret moves in rtl: the check shows ArrowLeft and ArrowRight
  leave the highlight alone and move the caret, not that the movement is
  right for right-to-left text (ArrowLeft didn't move it at offset 2).
- The popup's own placement at its normal width: it is as wide as the input,
  so its alignment is checked with a narrower popup forced by the script.
- Browsers other than desktop Chrome 157 and 158 headless: no Safari, Firefox, mobile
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
