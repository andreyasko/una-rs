# The web app's controls

Every button, icon button, field and chip in `web/` is drawn by one set of
classes in `web/src/ui/controls.css`, from tokens in `web/src/styles/tokens.css`.
New UI uses them; `npm run check-build` fails a control that doesn't
(`web/scripts/controls.mjs`, "The guardrail" below).

## The set

| Class | What it is |
| --- | --- |
| `button` | Secondary, the default: the ink at 8% with no edge, 12% hovered, 16% pressed, as UNA's and NEO's (`--tint*`). |
| `button primary` | The accent: the one thing a form or a screen is for (Send, Post, Save). |
| `button ghost` | No fill or line until hovered: toolbars, rows, the bar, the social bar. |
| `bordered` | No fill and a 1px edge, a field's (`--control-border-soft`, 3:1 or more with more contrast), the tint hovered: quiet actions that sit in a row, where a filled control would be loud and a ghost one would vanish into the row's hover. On a `button` or a `button-group`, whose edge is drawn over its segments. A discussion row's votes and replies are `mini` bordered pills, 28 px (24 compact). |
| `button danger` | The danger colour, for what can't be undone. |
| `button link` | Words in the link colour, no box: an in-page action inside text or a list row (navigation stays a plain `<a href>`). |
| `button floating` | Orthogonal **floating surface** for overlay chrome above scrolling content or media (FABs, media overlays, sticky pills). Composes with `primary`, `danger`, `ghost`, `icon`, and sizes; never mix next to flat controls inside in-flow cards. |
| `floating-bar` | Shared floating glass capsule grouping sibling overlay controls so they share one continuous backdrop without mixed glass/non-glass neighbors. |
| `button-group` | Joined `.button` segments on one continuous resting surface (`--btn-group-bg`, accent, primary, or `floating`), short centered `1 px` hairline dividers (`16 px` small, `20 px` regular, `12 px` mini), square inner corners, and transparent disabled segments (`0.4` opacity on the label/glyph, no split box). |
| `mini` / `small` / `large` / `xlarge` | 28 / 36 / 52 / 60 px tall (44 px with none); `compact` (`@media (pointer: fine)`) is the same ladder 4 px down, 24 / 32 / 48 / 56 px (40 px with none). |
| `icon` | Round (a pill as wide as it is tall), an icon alone. Needs a name: `aria-label` (or words in a `visually-hidden` span). |
| `pill` | Fully rounded ends. The top bar's buttons (search, Sign in, the account) are pills without it (`.bar .button`), as UNA's and NEO's header. |
| `chip` | On a `<span>`, a static label: NEO's badge, 28 px (`--control-xs`), 8 px corners, 14 px 500 on `--surface-2`. With `button` (`button chip`), a filter or toggle: a 36 px pill (`--control-sm`) on the secondary fill (ink 8%, 12% hovered, 16% pressed). Square corners mark a label, a pill a filter. |
| `chip-x` | The remove button inside a chip. |
| `ui-input` | A field: `<input>`, `<select>`, `<textarea>`, and the editor's text. As UNA's and NEO's fields, 52 px tall by default (`--control-lg`, 48 compact) with a large button's corners (13 px, 12 compact) and white (`--field`; zinc-800 in dark) and an edge drawn with box-shadow, not a border (`--field-edge`), as the owner chose in unacms/UNA#6689 so iOS keeps smooth corners: a 1px ring all round in `--control-border-soft`, the control-border token (zinc-500 in both schemes; NEO's `--control-border`, UNA's gray-500) at 20% in both schemes (about 1.3:1), soft as UNA's and NEO's default (unacms/UNA#6692). With more contrast it is `--control-border-more`, 80% on a white field (3.3:1) and full on the dark one (3.1:1): when a person turns on Increase contrast (the Accessibility menu in the footer and the account menu, or Settings → Account, kept per browser as `data-contrast="more"`), or the device asks for it (`prefers-contrast: more`) and they haven't turned it off here (`data-contrast="less"`). Reduce motion, beside it, sets `data-motion="reduce"`, which stops what `prefers-reduced-motion` stops. The 80% is a colour of its own, as NEO's `--color-control-border-soft`: iOS draws a box-shadow that names such a colour but drops one that mixes colours itself. Focused, a full ring of `--focus` with a 3 px halo of it at 25%; invalid, a full ring in the danger colour. `/ui/inputs` shows the takes it replaced (`data-field-edge="bottom"`, `"ink"`, `"hairline"`). The 1px border stays transparent for forced-colours mode. A `<select>` draws Lucide's chevron in `--muted` (`--select-chevron`) where the system's arrow was, at the inline end, and the system's own in forced-colours mode. `mini` and `small` match those control heights, and a one-line field is exactly its size's height (`--field-size`), whatever holds it: an `<input>`, a `<select>` and the UI SDK fields (`size` on `TextControl`, `PasswordControl`, `ChoiceControl` and `DateControl`) of one size line up, and a grid or flex row can't stretch one past the others (`/ui/inputs`, "Field heights"). Its words are `--text` and its placeholder `--placeholder`: text is WCAG AA by default and AAA with more contrast (zinc-700, 10.4:1, and zinc-900, 17.7:1; in dark zinc-300 and zinc-50), meta text (`--muted`) 6:1 and 10.4:1, and a placeholder, which only shows an example, fainter (3.3:1 and 4.8:1; 3.1:1 and 4.6:1 in dark): over 3:1 by default and AA with more contrast. Each scheme's more-contrast colours are its `-more` tokens. A `small` field keeps 16 px text in standard density (15 px compact), so iOS Safari doesn't zoom on focus. |
| `wide` | Fills its row. |

Checkboxes and radios (`<input type="checkbox">`, `type="radio"`) need no
class: `controls.css` draws them the same in every browser, 20 px with a 2 px
`--control-border` edge (3:1, WCAG 1.4.11), 6 px corners or round, and the
accent with a white tick or dot when checked. A `role="switch"` checkbox with
`ui-switch` is left to the switch. Their label wraps them and is the touch
target. Forced colours get the system's own.

Sizes, with the icon each holds (any
`<svg>` in a `.button` is sized by it, whatever its `width` says), padding,
radius, and the optional `compact` override (`@media (pointer: fine)` only):

| Size | Standard height (touch hit) | Compact (`pointer: fine`) | Icon (Std / Cmp) | Padding (Std / Cmp) | Radius (Std / Cmp) | Text (Std / Cmp) |
| --- | --- | --- | --- | --- | --- | --- |
| `mini` | 28 px (`--control-xs`, `::after` → 44 px) | 24 px | 16 / 16 px | 10 / 8 px | 7 / 6 px | 12 / 12 px |
| `small` | 36 px (`--control-sm`, `::after` → 44 px) | 32 px | 20 / 20 px | 12 / 10 px | 9 / 8 px | 14 / 13 px |
| (regular) | 44 px (`--control-md`, native 44 px) | 40 px | 24 / 24 px | 16 / 14 px | 11 / 10 px | 16 / 15 px |
| `large` | 52 px (`--control-lg`) | 48 px | 28 / 28 px | 24 / 20 px | 13 / 12 px | 16 / 15 px |
| `xlarge` | 60 px (`--control-xl`) | 56 px | 32 / 32 px | 32 / 28 px | 15 / 14 px | 18 / 17 px |

One rule makes the table: heights are a `+8` ladder anchored at 44 (compact the same ladder 4 px down, on the 8 px grid), its corners are a quarter of its height, and its icon is its size's: 16 · 20 · 24 · 28 · 32, with a label or alone, the same in compact. Under 16 px an icon draws badly, so compact takes its room from padding and corners, not icons (a 16 px icon in a 24 px mini; a sidebar row's 24 px icon has 10 px around it at 44 and 8 at 40). An icon's line scales with it, as drawn on its 24 px grid (2 px at 24, 1.33 px at 16). A part nested in a control (a segmented control's plate, 4 px in) takes the control's corners less that gap, so the two are concentric. `/ui/sizing`'s spec check measures every part against the scale, beside UNA's and NEO's numbers: they share the heights up to large (UNA's compact regular and large are 36 and 44, its xlarge 64, compact 52), with 16 · 20 · 24 icons and 6 · 10 · 12 corners.

Avatars (`--avatar-*` in `tokens.css`), locked 1:1 with row controls and
stepping cleanly across UNA PHP and NEO:

| Token | Standard | Compact (`pointer: fine`) | Role |
| --- | --- | --- | --- |
| `--avatar-2xs` | 20 px | 16 px | Micro / inline / stacked |
| `--avatar-xs` | 28 px | 24 px | Topbar / tight row (`mini` button) |
| `--avatar-sm` | 36 px | 32 px | Comment / reply / menu (`small` button) |
| `--avatar-md` | 44 px | 40 px | Default: feed, list, card (`regular` button) |
| `--avatar-lg` | 64 px | 56 px | Card / mobile header / group / preview (geometric bridge `√(44×96)`) |
| `--avatar-xl` | 96 px | 80 px | Desktop profile / group header (UNA `.bx-def-ava-size`, NEO `2xl`) |
| `--avatar-2xl` | 160 px | 128 px | Profile hero / cover overlap (NEO `3xl`) |
| `--avatar-3xl` | 320 px | 256 px | Full display / cropper (NEO `4xl`) |
| `--avatar-rail` | 32 px | 28 px | The account at the sidebar's foot alone: larger than the rows' icons, inside its row |

Rules:

- **Shapes, as UNA's and NEO's.** A control is a rectangle with
  `--radius-control` corners (a quarter of its height: 11 px at 44 px); an `icon` button, a `pill` (the top bar's buttons), a `floating`
  control and a chip are pills. Nothing else rounds a control.
- **Two orthogonal axes (`variant` × `surface`).** Intent (`secondary`,
  `primary`, `ghost`, `danger`, `link`) never carries glass or elevation.
  Elevation lives in `surface` (`default` in-flow vs `floating` overlay
  chrome), applied at the container (`.floating-bar`, `.button-group.floating`)
  whenever sibling controls sit together so flat cards never mix glass and
  non-glass buttons. Each client renders `floating` in its own idiom:
  - **Web:** CSS translucent glass (`backdrop-filter: blur(var(--floating-blur)) saturate(180%)` + specular rim) as the zero-JS SSR baseline, with an opt-in lazy WebGL Liquid Glass enhancer hook (`web/src/ui/floating.ts`, e.g. `liquidglass.onemorethink.dev`) loaded strictly after first paint and never inside the 50 KB budget; automatically degrades to opaque `--floating-bg-more` under `prefers-reduced-transparency`, `data-contrast="more"`, `prefers-contrast: more`, and `forced-colors`.
  - **iOS (`UnaUI`):** native Liquid Glass on iOS 26+ (`.glassEffect`) falling back to `.ultraThinMaterial` on iOS 17–25 (`UnaControlSurface.floating`).
  - **Android (`unars-android`):** native Material 3 elevated floating pills and bars (`surfaceContainerHigh`, `UnaControlSurface.FLOATING`).
- **Buttons vs. links vs. button-links.** Keep navigation as real `<a href>`
  elements and style CTA links with `<a class="button [variant]">` (or the
  shared `buttonClass()` helper in `web/src/ui/floating.ts`) instead of
  duplicating a separate `ButtonLink` variant matrix. Reserve `.button.link`
  for non-navigating actions inside text (`Reply`, `Show more`, `Cancel`).
- **Colours, as UNA's and NEO's.** The accent is a step scale
  (`--accent-50` … `--accent-950`, UNA's blue: `#2563eb` at 600). The
  primary's fill is step 600 with white words in both schemes, hovered 700
  (`#1d4ed8`), pressed 800 (`#1e40af`); accent words (links, what is on) are
  700, 300 in dark. A site's `accent_color` (branding) replaces the steps
  (`app/site.ts`). Pressed is always one step past hovered (secondary and
  ghost: `--tint-pressed`) and, unless motion is reduced, 0.96 of the
  button's size for 150 ms (not a `link` button in a sentence). UNA's fade
  reads as disabled and NEO's 1.1 on touch grows a button under the finger.
- **Danger and attention.** `--danger` is the danger words' colour on a
  card; on its own tint (`--danger-soft`: a form's error, a destructive menu
  row hovered) words take `--danger-text` (red-700, red-300 in dark), since
  `--danger` is 4.0:1 there. What needs a look but isn't danger (an open
  decision, something switched off) is `--attention` on `--attention-soft`
  (amber-800, amber-300 in dark), never the danger red.
- **Tooltips and toasts, as UNA's.** A tooltip is white 12 px 500 on
  `#18181b` with 8 px corners in both schemes. A toast is a card on the
  popover's surface and shadow (20 px corners, 320 wide, bottom right; across
  the bottom above the tab bar on a phone; above the composer where a page
  ends in one, never over Send) whose kind is an icon as well as its words;
  an error stays until it is closed.
- **Blocks, as UNA's.** Cards and blocks are 60% white over the page
  (`--block`; zinc-800 at 60% in dark), shadow-only (`border: 0`) with 20 px
  corners (`--radius-card`, 16 compact) and UNA's shadow: a faint inner rim
  and a soft drop (`--shadow-card`). Menus, popovers and dialogs are opaque
  white (zinc-800 in dark) with shadow Stacks (`--shadow-2`, `--shadow-modal`),
  20 px (16 compact) corners for menus and popovers, 24 px (20 compact) for
  dialogs; menu rows are 44 px (40 compact) with 12 px (10 compact) corners
  and one highlight that slides after the pointer (below); dialog scrims use
  black/45% (light) / black/72% (dark) with a subtle 2 px backdrop blur;
  open popover triggers hold soft accent wash + accent ink.
- **The reference.** `/ui/reference` and the first table of each `/ui`
  section record UNA's, NEO's and una-rs's values side by side and the common
  default (`web/src/showcase/reference.ts`). Change a default there and here
  together.
- **One size per row.** Controls side by side are one size: the messenger's
  composer is attach, formatting and Send at 40 px beside a 40 px field; the
  editor's marks and a message's tools are `small`.
- **States from ARIA.** `aria-pressed`, `aria-selected` and
  `aria-current="page"` turn a control on (UNA's and NEO's selected colours,
  step 200 at 60% with step-700 words, and an `--accent` edge, so the state
  never rests on the tint alone);
  `aria-expanded="true"` or `data-open` keeps the hover while its popup is
  open; `disabled` or `aria-disabled="true"` is half opaque (aria-disabled for
  a button that keeps focus). No class says a control is on.
- **Focus** is the app's ring (`:focus-visible` in `app.css`: 2 px of
  `--focus`, 2 px out; step 600, 500 in dark); a field draws its own, the
  inset ring and a 3 px halo.
- **Dark mode** needs nothing: every colour is a token.
- **Icons** are Lucide's (ISC), inline SVG stroked with `currentColor`, never
  a letter or a glyph standing in for one (`×`, `B`, `Aa`).
- Checkboxes and radios are the browser's own, in `--accent`
  (`accent-color`), 18 px where a module sizes them.

Colour, margins, width and layout around a control stay with the module (the
social bar's buttons are muted until pressed; the bar's search button is as
wide as it has room for). Its border, corners, padding, height and type size
don't.

## An item's actions

The bar under an item, in a feed and on its page, and under a comment
(`web/src/social/actions.tsx`) draws every action one way:

- **A bordered pill** (`button bordered pill`), `small` on an item and `mini`
  on a comment, at rest in `--muted`. Two buttons that belong together (React
  and who reacted, the two votes) are a `button-group pill bordered`.
- **An icon and its count**, no words: the name is its `aria-label` and
  `title`. A count of none isn't drawn.
- **Order**: React, votes, comments (Reply on a comment), repost, and at the
  end Save and the menu.
- **React** (`social/react-button.tsx`): a press gives the site's first
  reaction or takes the viewer's back. The others are over the page
  (`ui/reaction-picker.tsx`), so the bar never moves: a mouse resting on the
  button for 500 ms opens them, and they close 300 ms after it leaves both; a
  finger or a pen held for 500 ms opens them; ArrowDown or ArrowUp opens them,
  or enters them if they are open, with focus on the one given, arrows move,
  Escape returns to the button; a screen reader on a touch screen has "Choose
  a reaction" beside it. What a finger or the keyboard opened, a mouse passing
  over doesn't close; what a mouse opened never takes focus or gives it. These
  are NEO's timings; UNA waits 800 ms and closes after 1000.
- **Where no reaction may be given** (reactions are off for the site, or the
  viewer's role has none), one's own can still be taken back, by its button;
  with none of one's own, the count stands alone with React's icon and opens
  who reacted. A count of none draws nothing. An open page follows the site's
  switch: what an item said of its viewer holds only while `/me` agrees
  (`denied`, `web/src/app/session.ts`), for reactions, votes and comments;
  what the page holds is asked again after `/me`, so what was answered
  while they were off comes back once they are on.
- **On** (a reaction or a vote given): the segment takes the soft fill and the
  pill's own edge the accent, all round (the danger colour for a vote down); a
  segment inside a group has no edge of its own.
- **While a write is on its way** the actions say `aria-busy` and look as they
  did: a press then shows at once and waits for its turn. `aria-disabled`, half
  opaque, is for what can't be pressed, with why in its `title`: votes, reposts
  and saves offline, and votes for one who may not react.
- `/ui/overlays` shows React and the votes, standard and compact.

## Tabs and segmented controls

Both are a row where one item is chosen, and they are not interchangeable.
Ask what the choice changes (UI SDK's
[Tabs](https://ui-sdk.dev/docs/solid/components/tabs) and
[Segmented Control](https://ui-sdk.dev/docs/solid/components/segmented-control)):

- **Tabs** switch between content that shares one place. Each tab has its own
  content: a panel (Studio's Settings and Revisions) or a page (a profile's
  Timeline, About and Followers). Screen readers hear tabs and a panel, or a
  navigation with the current page.
- **A segmented control** sets one value for the same content: a view
  (a feed's Cards or List), a filter (All or Mine), a setting. It is a radio group with a few options and one tab stop, and it
  can be part of a form. An order that belongs in the address (the
  discussions list's `?sort=`, which a link can share) is a row of `chip`
  links with `aria-current` instead.

| | Tabs, panels | Tabs, pages | Segmented control |
| --- | --- | --- | --- |
| Use | `Tabs` (`ui/tabs.tsx`, `@ui-sdk/solid/tabs`) | `<nav>` of `<a class="u-tab">`, the current one `aria-current="page"` | `Segmented` (`ui/segmented.tsx`) |
| Looks | `variant`: `capsule` (default) or `underline`; `size`: `sm`, `lg`; `chrome="text"`; `shape="rounded"` | `class="u-tabs" data-variant data-size data-chrome data-shape` | A track with a thumb that slides |
| Marks the choice | A soft accent capsule (`capsule`) that crossfades in place, or a line (`underline`) that slides to it | The same, with `data-vt-nav data-vt-indicator="none"` (capsules) or `"line"` | The thumb |

- **One look, two variants.** `.u-tabs` and `.u-tab` in `controls.css` draw
  every tab. Tab bars are `capsule` across the board: a page header's (a section an
  admin sets to `underline` in Studio keeps a line), a group's and a
  profile's sections, a card's panels, Studio's, search's kinds. A capsule's
  chosen fill crossfades from tab to tab in place over 200 ms, with no mark
  sliding to it (`/ui/tabs`'s "Crossfade, no slide"; `<Tabs slide>` brings
  the sliding chip back where a lab wants it). The
  chosen capsule is the accent's soft fill and its strong text, with no edge.
  A pressed toggle button or chip (Like, a filter) keeps its accent edge: the
  edge says it's on and can be turned off, which a chosen tab never is.
  `sm` is for tabs inside a card or a panel. A tab may have an icon before its
  label and a count after it (`.u-tab-count`).
- **One panel at a time.** The panel being left goes as the new one comes, with
  no way out of its own: UI SDK would keep it until every transition in it has
  ended, with the new one under it, which then jumps up (`ui.css`).
- **Pages use links, not UI SDK.** Tabs that are pages are on pages guests
  open first, so they stay plain links that the router follows, and the
  current one is `aria-current="page"`. UI SDK's route tabs would load its
  tabs on those pages and make the whole page a tab panel.
- **Only the mark moves.** When the choice changes, the tab chosen drops its
  grey at once and the sliding mark fills it: the mark is the chosen tab's
  only colour, never laid over a grey of its own. The mark is drawn between a
  tab's fill and its words. Without a slide, the chosen tab fades from its
  hover grey to the accent. The words
  change colour on the mark's clock: 300 ms, `cubic-bezier(0.2, 0, 0, 1)`,
  which eases in, so the first frames don't jump. Before this, each tab's fill
  faded while the mark slid under it, and a quick curve moved most of the way
  in two frames; the two read as a flicker. A press keeps the hover fill (no
  darker step) and shrinks the tab a little, as a button does. The capsule
  mark is solid, the soft accent laid on the surface, so it reads as the
  accent badge does, also while it slides over other tabs.
- **Hover is one step up.** A tab's hover adds one layer to what it has:
  a filled capsule goes from the resting fill (`--chip-rest`) to the hover
  fill (`--chip-hover`), and a tab of words alone goes from nothing to the
  resting fill, never straight to the hover fill. A press adds nothing more.
- **One highlight follows the pointer.** In every menu and tab bar (the
  sidebar, categories, a section's tabs, More, settings, Studio's menus) the
  hover fill is one for the whole list, as UNA's and NEO's: it fades in on
  the first row reached and slides to the next in 150 ms
  (`app/glider.ts`; the list's `::before`, `--glider-fill`). Rows that each
  faded a fill of their own were part lit three or four at once under a
  quick pointer, which read as flashing. It stays through the gap between
  two rows, leaves with the pointer, and never covers the chosen row. The
  slide is hover's alone: the choice still crossfades in place. It is one
  set of listeners for the whole app, so a list drawn again under the
  pointer (the app taking over the server's page, a list read anew) is lit
  at once, with no second fade. A new menu needs only a class it knows
  (`HOSTS`, `ROWS`); don't give its rows a hover fill of their own, except
  under `:root:not([data-glide])`, for the moment before the script runs.
  `scripts/e2e-hover.mjs` holds it, and every pull request that touches the app
  runs it (`E2E_ONLY=hover` alone): a change to how a press
  looks has taken the slide away twice.
- **Hover waits for the pointer to rest.** On buttons and chips the
  hover fill comes 50 ms after the pointer arrives and takes 100 ms; it
  leaves at once, in 100 ms, so a pointer crossing a control on its way
  elsewhere doesn't flash it. A press answers at once. The hit area past a
  small tab's, button's or chip's edges is for fingers: under a mouse
  (`not (any-pointer: coarse)`) a control hovers only over itself.
- **Vertical tabs.** `orientation="vertical"` stacks the tabs (Up and Down
  move between them). Underline tabs then have their line beside them on the
  inline-start side (`side-line`). `slide={false}` marks the chosen tab in
  place, with no sliding mark.
- **Capsules for a sidebar.** `chrome="text"` (`data-chrome="text"`) leaves
  the tabs not chosen as words alone; `shape="rounded"` gives them a
  control's corners rather than a pill's; `size="lg"` makes them as tall as a
  regular control (44 px, 24 px icons, 16 px words; compact 40, 24, 15), so a finger needs no
  taller hit area. The app's sidebar (`frame/nav.tsx`, the rail) is vertical
  capsule links with all three, under the sliding mark: a page's sections and
  the site's sections are one component, styled alike, but they are links in
  a `nav`, not `ui/tabs.tsx`'s tablist (which switches panels in place, and
  imports UI SDK). The site's mark heads the sidebar; at its foot search,
  notifications and the account open dialogs and menus, so they are buttons drawn as the same rows (`u-tab nav-item`, their
  menus opening upward), apart from the links under a line. The phone's
  drawer (`frame/drawer.tsx`) is the same rows. See
  [web-frame.md](web-frame.md), "The layout per screen".
- **The lab.** `/ui/tabs` has a tab lab for trying motions (spring, bounce,
  stretch, crossfade), unfilled capsules, rounded corners, the large size,
  hover fills on underline tabs, and vertical tabs; its Sidebar preset is the
  rail's look. Glide, the capsule's own motion, is the default; the lab's
  other motions and hovers are in `showcase.css`.
- **A segmented control never looks like capsule tabs.** It's one track with
  a thumb, never separate pills.
- `/ui/tabs` shows both variants in both sizes, as panels and as pages, a
  segmented control beside them, and every tab bar in the app against this
  rule with what it becomes. Search kinds, a profile's content kinds,
  conversation details and the reactions list still draw their own; Groups' All or Mine and the inbox's filters are segmented
  controls drawn as chips.

## A context's header

A person's, an organization's, a group's and an event's page have one header
(24 December 2026), the sections' own (docs/list-navigation.md, "One
header"), with who or what the page is about where a section has its icon and
title. A new kind of context (spaces) takes it as it is.

- **The line.** The picture is 64 px (`--avatar-lg`), round for a person and
  an organization, a rounded square for a group; an event has its day there.
  Without a picture it is the name's first letter. Beside it the name, the
  page's `h1`, and under that one line of facts parted by dots: who may see a
  group, how many are in it, the viewer's role; when and where an event is.
  At the end the actions, buttons first and the rest in the More menu.
- **No breadcrumb.** Who the page is about says where the reader is, and the
  sidebar says which section. Back is an arrow before the picture, on the
  same line in both sizes, below 1024 px and in an installed app only: a
  desktop's browser has its own beside every page (docs/list-navigation.md,
  "An item's way back").
- **A cover** only when one was uploaded, a band above the line. It scrolls
  away with the page; the line under it is what stays (`--head-cover`).
  Those who may change it have Change cover at its end corner (`Subject.onCover`,
  `profiles/cover-button.tsx`), a small capsule on a ground of its own
  (`.page-cover-act`), so that it reads the same over any picture; without a
  cover there is neither band nor button, and nothing moves when it comes.
- **The tabs** are capsules, links as in every section, with the header's
  line under them at full size and compact. After the page's own come the
  ones its people added (docs/list-navigation.md, "Tabs on a profile's
  page"), each with its list's icon, and a + for those who may add one: a
  profile's owner and a group's admins. An added tab's menu (right-click, a
  long press, or the menu key) edits, moves, copies its link and removes it.
  On a phone the row scrolls, and starts with the current tab in view.
- **Compact**, once scrolled: the picture is 28 px (`--avatar-xs`) beside the
  name, the facts go, and buttons and tabs are a size down. What is under it doesn't move (`member/head-stick.ts`).
  The line keeps the first action and the More menu; what it gives up for
  room (a phone gives up the second button too) is offered in the menu, so
  nothing is out of reach while scrolled. An invitation to a group is a box
  under the full header; compact, its Accept is in the line and its Decline
  in the menu. At full size the actions take a second line where one doesn't
  hold them.
- **The editor is the header's** (a profile's own): it closes when one of the
  page's tabs is followed.
- **How far a cover goes is kept with the page** (`Place.cover`,
  `web/src/member/scroll.ts`): Back to a page left partway past its cover
  finds the header as it was. Its place at the top is never animated when
  there is a cover: the header would measure itself on the way.
- **On a card** a group's cover, and an event's, fills a 16:9 room, as every
  kind's picture does, whatever shape it was uploaded in: what doesn't fit is
  cropped evenly, and a grid's cards line up. With no cover, or one still
  being processed or that couldn't be (`Group.cover_size` is `null`), a
  group's room has its own picture or its first letter in it. Cards stand
  three to a row, as posts and events do. A phone's rows have the group's
  picture, not its cover: 48 px is a face's room. Followed, the card's cover
  becomes the header's.
- **The code.** `Subject` (`web/src/blocks/subject.tsx`) is what a page gives
  `PageHeader`; `profiles/header.tsx`, `groups/header.tsx` and
  `member/item.tsx`'s `eventSubject` build it for members, and `plainSubject`
  until their code is in. Guests get the same from `templates/subject.html`
  (`crates/una-web/src/public/subject.rs`).
- `/ui/views` shows it.

### Placing a cover

A cover chosen for a profile, a group, a post, an event or a page (Studio) is
placed in a frame before it is uploaded, as UNA's cropper and NEO's do. The
frame is 16:9, the shape every card gives a cover, and always filled.

- **It is moved** by dragging it, with the arrow keys (Shift, five steps at
  once), or by a press on the part to have in the middle, which needs no
  drag; **and zoomed**, up to four times, with the wheel or a trackpad's
  pinch at the pointer, with two fingers, with the − and + buttons, or their
  keys.
- **Apply** draws what is in the frame and uploads that: 16:9, at most
  2,000 px wide and never larger than it was, upright whatever way the photo
  was taken, without its metadata. A JPEG stays one; a kind that can be
  see-through becomes WebP; where a browser can't write that (Safari), JPEG, or
  PNG when something in it is see-through. A moving GIF
  becomes a still, as una-rs's own copies of one are.
- **Cancel, Escape and the close icon** send nothing: the cover there was
  stays, and focus goes back to the button that chose the picture.
- A file the browser can't open as a picture goes up as it is, so that una-rs
  says what is wrong with it; so does an SVG, which una-rs doesn't take.
- A screen reader is told how far along the picture an arrow key took it.
- A page's header is a band, wider than 16:9 on most screens: it shows the
  middle of the frame.
- **The code.** `coverCrop()` (`web/src/compose/crop.tsx`) gives whoever
  uploads a cover `ask(file, opener)`, which answers the file to upload or
  `null`, and the dialog's place; the dialog (`crop-dialog.tsx`) is loaded
  when a picture is chosen, and the arithmetic (`crop-model.ts`) is checked by
  `web/scripts/test-crop.mjs`. `/ui/overlays` shows it.

## The guardrail

`web/scripts/controls.mjs`, run by `npm run check-build` and over fixtures by
`npm test` (`test-checks.mjs`), fails when, outside `src/ui/`:

1. a `<button>` (or an `<a>`/`<label>` with `button`) lacks `button`, an
   `<input>`, `<select>` or `<textarea>` lacks `ui-input`, or a wrapper's
   `triggerClass` lacks `button`;
2. an icon button has no name;
3. a stylesheet rule whose subject is a control (the elements, the
   primitives' classes, or any class the sources put on a control) sets
   `border*`, `border-radius`, `padding*`, `height`, `block-size`,
   `min-block-size`, `font` or `font-size`;
4. anywhere in `src/` (`src/ui/` too, outside `tokens.css` and the
   showcase), a rule whose subject is an `svg`, an `.icon` or a class naming
   an avatar sets `width`, `height`, `inline-size` or `block-size` (or their
   `min-`/`max-`) to a number rather than a token, or a rule sets
   `--tab-icon` to a number;
5. a source other than `frame/icon.tsx` and `frame/nav-icon.tsx` imports
   `icons.gen` or `icons-more.gen` to draw icons itself.

Exceptions are explicit: a JSX control in `ALLOW` in the script, with why (a
picture that opens a viewer, Studio's permission grid, the navigation's rows,
settings' list rows), and a CSS rule right after a comment starting
`control-exception:` that says why (a provider's long name wraps on the
sign-in page; the bar's search field folds into an icon button below
desktops; the page builder's radio hides behind its picture).
A size outside the ladder needs a comment starting `size-exception:` (a
chip's ×, 12 px).

## Sizes come from tokens

Every icon, avatar, row and popup width is a token from `tokens.css`, never
a number typed where it is used, so one change moves every place and compact
density follows by itself:

- **Icons** are `Icon` (`frame/icon.tsx`; the navigation alone takes it from
  `frame/nav-icon.tsx`, with its own icons), which has no size of its own: the
  slot that holds it sizes it. A button sizes its icon by the button's size
  (the table above); a menu row's slot (`.u-menu-row-icon`) and a tab beside
  their words take a regular control's (24 px) at 44 px (40 compact) and
  the small and mini icons (20, 16) at 36 and 28; a chip-framed row icon takes
  `--menu-chip-icon`. A page header's title line and icon box are its
  actions' height (36, 32 compact; scrolled, 28 and 24) with the glyph 8 px
  inside (28 and 24; 20 and 16). The ladder is 16 · 20 · 24 · 28 · 32
  in both densities; nothing draws an icon under 16 but a chip's ×. The account menu drew 18 px icons
  in standard density beside the sidebar's 20 because it passed `size={18}`
  to a copy of `Icon`; rules 4 and 5 above now refuse both.
- **Avatars** take `--avatar-*` (a menu's, a comment's: `--avatar-sm`).
- **Menus**: rows `--row-menu-height` (44, 40 compact), labels `--text-s`
  at 500, width `--menu-width` for the account menu (256, NEO's; other menus
  224, UNA's).
- **The proof.** `/ui/overlays` draws the app's own account menu
  (`frame/account-menu.tsx`, with the signed-in account and the server's
  account menu), standard and compact side by side, and measures each open
  menu against the tokens its parts take; an agent's snapshot and `act`
  drive the same menus over WebMCP. `E2E_ONLY=layout` fails when a part
  measures other than its token in either density. A new shared component
  (a menu, a popover, a row) gets the same: its own code in `/ui`, both
  densities, measured, as the sidebar's Create row and the menu beside it
  (`frame/create.tsx`) are.

## Scrollbars

What scrolls inside the page has one of two bars (29 December 2026); the page's own stays the browser's.

- **A rounded box draws its own** (`ui/scrollbar.tsx`), as UNA's popups and its Studio's blocks do: a 4 px track and
  thumb 2 px in from the box's edge, which run round its corners with it. The browser's bar is square there, cuts the
  corners off and takes room from the rows. Every popup, dialog, sheet and drawer of `src/ui/` has it, and so have the
  command palette's list and Studio's settings navigation. A new box takes `<ScrollBar />` as its last child, and
  that is all: it hides the browser's bar, needs no class and takes no room in the box, whatever its layout.
- It shows while the pointer or the focus is in the box or the box scrolls, and the whole time the palette is open; a
  box whose content fits has none. A mouse can drag it. The box scrolls by wheel, finger and keyboard as before, so
  it is hidden from screen readers. In a right-to-left page it is at the left.
- **Every other box** (the messenger's columns, tables, code) has the browser's thin bar in the same greys, from one
  rule in `app.css`; a strip that hides its bar still does.
- The greys are `--scroll-track` and `--scroll-thumb`, UNA's Studio's, with a stronger thumb for more contrast.
- `/ui/overlays` shows both, and `E2E_ONLY=layout` checks where the bar is, in both directions, that it goes to the end
  with what scrolls, and that a mouse drags it.

## Busy effects: the beam and the orb

Two primitives show that something is going on, previewed at `/ui/effects`.
Their look follows two MIT libraries by Jakub Antalik (libraries.dev),
`border-beam` and `thinking-orbs`; the code is ours, since theirs is React.

- **`Beam`** (`ui/beam.tsx`, `ui/effects.css`): a light travelling round a
  block's edge while it works on something that takes more than about three
  seconds. The block takes `ui-beam-host` and the beam goes last inside it,
  with `active` from the real state. Pure CSS: a 1 px ring, a glow 28 px in
  from the edge and a blurred bloom, lit by one soft light of the accent ramp,
  about two fifths of the border long, that walks it at one speed in four
  seconds (the block is a size container and each edge paints the light along
  itself, so it neither crawls along a wide block's middle nor reaches across
  a short one). It is never clipped by the block (popups stay whole), pauses off screen and, under
  Reduce motion, is a still accent ring. Used on the composer while a post
  waits for its uploads.
- **`Orb`** (`ui/orb.tsx`, geometry in `ui/orb-frames.ts`): a dotted sphere
  on a canvas, 16, 20 or 32 px, in the text colour, beside the words that
  name a status that lasts. `composing` (a waving strip) sits by "… is
  typing" in a thread, `working` (orbits threaded to their nearest dots) in a
  running agent run's chip. Hidden from screen readers (the
  words are the status), drawn only on screen with the tab visible, one still
  frame under Reduce motion. `scripts/test-effects.mjs` checks every frame
  stays finite and inside the canvas.

- **`Wait` and `Busy`** (`ui/wait.tsx`): the `working` orb as the app's
  loading indicator. `Wait` stands in for a page, a pane or a section while
  it loads (the block it always was, with its classes and `aria-busy`) and
  shows a 32 px orb in its middle only once a second has passed, so a quick
  load shows nothing. `Wait part` is for a section of a page already drawn
  (a settings card under its heading): a 20 px orb on a line kept for it.
  `Busy` goes round the words that say something is
  loading, "Loading…" on a "more" button or "Working…" in a line, with a
  16 px orb before them. What a first visit loads (`main.tsx`,
  `pages/home.tsx`, `pages/resolved.tsx`, `frame/studio-gate.tsx`) uses
  neither, for the budget: the wait for a route's own code stays a blank
  block.

Neither the beam nor the orb is for a wait under two seconds, a list where
every row would carry one, or decoration with no state behind it. A place that takes one reserves
its room (the thread's subtitle is 16 px high whether or not someone types),
so nothing moves when it shows.

## The audit (24 November 2026)

What the slices had built, before the set:

- **Seven button looks for one job.** `.button` (38 px, radius 10),
  `.button.small` (32), `.bar-button` (36, pill), `.social-button` (32, pill,
  muted), `.msg-tool` (30, radius 6, no border), `.ui-icon-button` (32,
  radius 6), `.link-button` (Studio), `.thread-toggle`, plus `.composer-open`
  (40, pill) and a `.button.icon` that profiles and search each sized
  themselves. `.button.danger` was defined three times (messages, social,
  Studio), one with the wrong text colour (`--on-accent`).
- **The messenger's composer** mixed three: attach a 30 px `.msg-tool`
  (square corners, 18 px icon), formatting a 32 px `.social-button` pill
  holding the letters "Aa", and Send a 38 px `.button` beside a 40.5 px field.
- **Icon sizes** ran 14, 16, 18 and 20 px in buttons of the same height: the
  editor's marks were letters (B, I, S, •, 1., ”) at 13 px and its link icon
  14 px in 32 px buttons, where a message's tools had 16 px and the inbox's 18.
  Close buttons were the `×` character in five places and an SVG in four.
- **Filters** were drawn three ways: search kinds (36 px pill, accent border),
  a profile's kinds (36 px pill, no border), groups' tabs (padding-sized
  pill), and the inbox's filters (28 px `.chip`).
- **Fields**: `.ui-input` was padding-sized (about 40.5 px), the composer's
  audience select overrode it to 32, and the editor's text drew its own
  border and corners.

The migration moved every one of them to the set. Left as they are: the main navigation's rows and settings'
list rows (lists of links, not buttons), Studio's permission grid, and the
section navigation under a profile (pills) and a group (underlined tabs),
which do one job two ways and want one design.

## Unified UNA/NEO scale & `compact` density (28 November 2026)

Aligned `web/` with UNA PHP Artificer (`template/css/tailwind.css`) and NEO
(`neo/packages/app/design/controls/neo-button/control-scale.ts`,
`neo/packages/app/settings/theme/{buttons,profiles}.js`):

1. **Standard across the board (default, touch-safe).** Regular controls and
   default avatars anchor at **44 px** (Apple HIG 44 pt), stepping by a pure
   ±8 px progression on controls (`28 / 36 / 44 / 52 / 60`) with `::after`
   touch hit-target expansion on `mini` (`+8 px` → 44 px) and `small`
   (`+4 px` → 44 px). Standard body and input text is **16 px**, preventing
   iOS Safari input auto-zoom. Avatars unify into one 8-step scale (`20 / 28 /
   36 / 44 / 64 / 96 / 160 / 320`, plugging the 44→96 gap at its geometric
   mean `64 px`, 100% native Tailwind v3/v4 classes).
2. **Optional `compact` density for fine pointers (`desktop` / mouse).**
   Stored in `localStorage` as `bx-density` (`'compact' | 'default'`, with legacy `una.density` fallback), applied before
   first paint as `data-density="compact"` on `<html>` (`index.html`), synced across tabs on `storage`, and
   toggled via the **Compact mode** switch in the Accessibility menu of the footer and the account menu (`src/frame/display-tools.tsx`) and Account
   Settings (`src/settings/account.tsx`). Scoped strictly inside
   `@media (pointer: fine)` in `tokens.css` so coarse touch devices never drop
   below 44 px tap targets:
   - **Controls and avatars:** the compact columns of the tables in "The set",
     above: every control 4 px down, the smallest at WCAG 2.2 AA's 24×24
     minimum, and the avatars of rows locked to them.
   - **Typography & spacing:** text at 15/16 of standard (`13 / 15 / 17 / 22 / 28 / 34 px`, a block's title `19 px`) over a `12 px` readable floor (for
     WCAG legibility and Cyrillic clarity), even compact spacing (`4 / 6 / 10 /
     12 / 16 / 24 / 36 px`), and tighter chrome (`--bar-height: 56px`,
     `--card-pad: 12px`, `--radius-card: 16px`, `--radius-popup: 16px`, `--radius-row: 10px`).

Documented visually with interactive specimens and sketch diagrams in the
non-production `/ui/sizing` section (`web/src/showcase/sections/sizing.tsx`).
