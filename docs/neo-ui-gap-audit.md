# NEO UI gap audit: keyboard, focus, ARIA, dismissal, typeahead, motion, RTL

Written on 21 Nov 2026 for stage 0 of the web client track ([review.md](private/review.md),
"Web client track"). It's a reference for NEO's owners: for each interactive
component in `neo/packages/app/ui` (atoms, molecules, primitives), what it does
and what it lacks in seven behaviours. Nothing here asks NEO to adopt UI SDK
or any other library, and nothing under `neo/` was changed to write it.

The yardstick is the behaviour the Solid app's UI SDK wrappers were checked
for in [web-ui-sdk.md](web-ui-sdk.md), which follows the WAI-ARIA Authoring
Practices (APG) patterns.

## Method and limits

- Read from the source at `99a0a0abd` (the files under `neo/packages/app/ui`;
  `neo/packages/app/design/controls/modal.tsx`, which every `Modal`-based
  dialog in `ui/` renders; `neo/packages/app/design/view.web.tsx`, the web
  `View` and `Pressable` every component imports; and react-native-web
  0.21.4's `Modal`, which `modal.tsx` wraps and which `DropdownPopup`, and
  through it the hover card and the search popup, renders directly,
  `dropdown-popup.tsx:4`, `:645`). The unsaved-changes confirm is a portal of
  its own. Line numbers are from that commit.
- Nothing was run. A behaviour a library gives (Radix Tabs, react-native-web's
  `Modal`, `@rn-primitives`, `react-native-calendars`,
  `react-resizable-panels`) is described from its source or its documented
  behaviour and marked so; whether NEO's composition keeps it wasn't checked in
  a browser. Behaviour that comes from NEO's own code, `design/view.web.tsx`
  included, is rated from that code and also wasn't checked in a browser.
- The web is the focus. Native (iOS, Android) gets its accessibility from React
  Native's roles and the platform; where a file is native-only it says so.

Legend: **yes** (present), **partial** (some of the pattern), **no** (absent),
**n/a** (doesn't apply), **unaffected** (centred or symmetric, so the
direction doesn't change it), **lib** (from a library, not checked here).

## Foundations every component sits on

**Presses on the web: `Pressable` from `app/design/view` (`design/view.web.tsx`).**
On the web the components here import `View` and `Pressable` from
`app/design/view`, not react-native-web's. That `Pressable` is NEO's own
`<div>` (`view.web.tsx:311-348`; an `<a>` when it has `href`, `:320-339`), and
`sanitizeWebProps` (`:119-209`) decides what it is to the browser:

- With `onPress` it gets `role="button"` unless a role is given, `tabIndex` 0
  (−1 when disabled), `aria-disabled` when disabled, and a keydown handler
  that calls `preventDefault` and then `onPress` on Enter or Space, unless
  the key came from an input, textarea, select or contenteditable element
  (`:194-207`). So every pressable is a Tab stop announced as a button; the
  keyboard and focus behaviour rated below for switches, checkboxes, accordion
  headers and buttons is this code's.
- Of the accessibility props only `accessibilityRole` (as `role`) and
  `accessibilityLabel` (as `aria-label`) are mapped (`:192-193`).
  `accessibilityState`, `accessibilityHint` and `accessibilityValue` are
  dropped (`:121-131`), so checked, selected, expanded, disabled-by-state and
  value reach the DOM only where a component also passes `aria-*` itself, as
  the switch, the checkbox and the accordion do. NEO's own comments say so
  (`molecules/emoji-picker/emoji-picker.tsx:129`,
  `molecules/objects/reactions.tsx:798`).
- Two consequences recur below. A backdrop or a wrapper with `onPress` is an
  unnamed `role=button` Tab stop. And because the Enter handler runs on a
  keydown bubbling from anything inside, a wrapper with `onPress` calls
  `preventDefault` on Enter pressed on a link inside it (`atoms/link.web.tsx`'s
  `<a>` has no keydown handler of its own), so the link isn't followed.
  `modal.tsx:440-441` avoids this for the dialog's content on purpose; the
  places that don't are named below.

**Dialogs: `Modal` (`design/controls/modal.tsx`) over react-native-web's `Modal`.**

- react-native-web's `Modal` (0.21.4) gives `role="dialog"` and
  `aria-modal="true"` (`ModalContent.js:42-44`), traps Tab with focus brackets
  and moves focus to the first focusable child (`ModalFocusTrap.js:62-110`),
  restores focus to the element focused before it opened
  (`ModalFocusTrap.js:111-120`), and closes on Escape **keyup**
  (`ModalContent.js:26-35`).
- NEO's `Modal` adds a topmost-wins Escape stack on keydown (`modal.tsx:40`,
  `modal.tsx:292-337`), closes on a backdrop press only when the press also
  began on the backdrop (`modal.tsx:259-282`), asks before discarding unsaved
  form changes (`modal.tsx:188-205`), locks scroll with `react-remove-scroll`
  (`modal.tsx:464`), and labels its Back and Close buttons (`modal.tsx:63`,
  `modal.tsx:68`).
- Lacks: an accessible name for the dialog. The title is a `Text` with
  `accessibilityRole='header'` (`modal.tsx:53-55`), not referenced by
  `aria-labelledby`, and no `aria-label` is passed, so screen readers announce
  an unnamed dialog. No `aria-describedby`. The page behind isn't made `inert`
  or `aria-hidden` by `Modal` (react-native-web's focus brackets keep Tab in,
  but a screen reader's virtual cursor can leave). The open animation is
  react-native-web's `fade` or `slide` keyframes (`modal.tsx:244`), with no
  reduced-motion check. The header's Back and Close sit at `left-4` and
  `right-4` (`modal.tsx:62`, `modal.tsx:67`), physical sides.

**Menus and popovers: `DropdownPopup` (`atoms/dropdown-popup.tsx`).** Detailed
below; the hover card and the search popup use it too. It renders
react-native-web's `Modal` itself, not NEO's.

**Reduced motion.** `app/lib/hooks/use-reduced-motion` reads the system setting
(`AccessibilityInfo.isReduceMotionEnabled`, `prefers-reduced-motion` on the
web). Used by `atoms/switcher.tsx:79`. A sibling hook,
`app/lib/hooks/use-reduce-motion`, is used by the animated icons
(`atoms/animated-icons/animated-lucide-icon.tsx:148`). Tailwind's
`motion-reduce:` is used in `atoms/dropdown-popup.tsx:29`,
`atoms/snackbar.web.tsx:151` and `atoms/unilist/index.web.tsx:296`;
`atoms/video-thumb.web.tsx:14` and `lib/hooks/use-pulse-once.web.ts:43` read
`prefers-reduced-motion` with `matchMedia`. `design/styles/global.web.css`
has reduced-motion rules for the nav pulse (819), the menu highlight (909)
and the animated Lucide icons (`.nai`, 1020-1028; their hover and focus
motion is also gated on `no-preference` at 987 and 999), and
`design/styles/global.css:589` stills the glass buttons. The tooltip keyframes
(`animate-tooltip-in`, `-out`, 679-690) have none, but the one component that
uses them never shows on the web (the callout tooltip, below).

**RTL.** Nothing in `ui/`, `design/` or `lib/` reads the direction: no
`I18nManager`, `isRTL`, `dir` or Radix `DirectionProvider`. Layout uses physical
sides (`left-*`, `right-*`, `left:` from measured `x`). Arrow-key handlers that
exist don't mirror: the stars (`atoms/stars.tsx:215`) and the reactions
popover (`molecules/objects/reactions.tsx:565`, ArrowRight +1, ArrowLeft −1).
The carousel lightbox and the gallery have Previous and Next buttons at
physical sides with no arrow keys. In a right-to-left locale the web app would lay
out and navigate as left-to-right, except where the browser mirrors flex rows
on its own from `dir`, which nothing sets.

## Summary

| Component | Keyboard | Focus | ARIA | Dismissal | Typeahead | Reduced motion | RTL |
|---|---|---|---|---|---|---|---|
| Modal-based dialogs (confirm, msg, form, popup, bottom sheet on web) | partial | yes (lib) | partial | yes | n/a | no | no |
| Unsaved-changes confirm | partial | partial | partial | yes | n/a | n/a | no |
| Native iOS sheet | n/a | lib | partial | yes | n/a | lib | lib |
| DropdownPopup / DropdownMenu (menus) | partial | yes | partial | yes | no | yes | no |
| Reactions popover (`molecules/objects/reactions.tsx`) | partial | yes | partial | yes | partial (emoji search) | n/a | no |
| HoverCard, ProfileHoverCard | no | no | partial | partial | n/a | partial | no |
| Tooltip (`atoms/tooltip.web.tsx`) | yes | yes | partial | yes | n/a | n/a | unaffected |
| Callout tooltip (`molecules/dialogs/tooltip.web.js`), dormant on the web | no | no | no | partial | n/a | no | no |
| Snackbar (toast) | partial | no | yes | yes | n/a | yes (web) | unaffected |
| Tabs, web (`molecules/tabs/tabs.web.tsx`, Radix) | lib | lib | lib | n/a | no | no | no |
| Tabs, native and primitives (`molecules/tabs/tabs.tsx`, `atoms/tabs.tsx`, `primitives/tabs.tsx`) | partial | partial | partial | n/a | no | no | no |
| Emoji picker tabs | partial | no | partial | n/a | yes (search) | n/a | no |
| Switcher (switch) | yes | yes | yes | n/a | n/a | yes | no |
| Checkbox | yes | yes | yes | n/a | n/a | n/a | yes (follows `dir`) |
| RadioButton, RadioList | partial | no | partial | n/a | no | n/a | no |
| CheckboxList | partial | lib | partial | n/a | yes (filter) | n/a | no |
| Accordion | yes | yes | partial | n/a | n/a | no | no |
| Dropdown (select) | yes (native `<select>`) | yes | partial | yes | yes (browser) | n/a | lib |
| DatePicker, Calendar | partial | partial | partial | yes (Modal) | no | no | no |
| Stars (rating) | yes | yes | yes | n/a | n/a | n/a | no |
| Search box with results popup | partial | partial | partial | yes | partial | yes (popup) | no |
| Carousel lightbox, slider, gallery | partial | lib | partial | yes (Modal) | n/a | no | no |
| Resizable panels (web) | lib | lib | lib | n/a | n/a | n/a | lib |

## Components

### Dialogs on `Modal`

Files: `molecules/dialogs/confirm.web.js`, `msg.web.js`, `form-modal.js`,
`popup-modal.js`, `link-or-modal.js`, `bottomsheet-content.web.js`, and every
`Modal` used by an atom (`atoms/dropdown.tsx:97`, `atoms/calendar.tsx:117`,
`atoms/date-picker.tsx:348`, `molecules/content/carousel.js:212`,
`molecules/sections/search.js:85`).

- Keyboard: Escape closes (foundations). Enter and Space activate buttons
  inside. No dialog-level shortcuts.
- Focus: trapped and restored by react-native-web (lib). No `initialFocus`
  choice: the first focusable element gets it, which in a titled `Modal` is
  the Back or Close button in the header, not the first field.
- ARIA: `role=dialog`, `aria-modal` (lib). No accessible name or description
  (foundations). `confirm.web.js` is a yes/no question but renders a `dialog`,
  not an `alertdialog`.
- Dismissal: Escape, Close, a backdrop press that began on the backdrop, links
  pressed inside (`modal.tsx:207-220`), Android back (`onRequestClose`). Guarded
  by the unsaved-changes confirm.
- Reduced motion: none (foundations). RTL: none.
- `bottomsheet-content.js` (native) uses `@gorhom/bottom-sheet`
  (`bottomsheet-content.js:7`) with a labelled Close (`:57`); its
  accessibility is the library's and the platform's (not checked).

### Unsaved-changes confirm (`molecules/dialogs/unsaved-form-confirm-host.js`)

- Keyboard: Escape keeps editing, swallowing both keydown and the keyup
  react-native-web's `Modal` would close on (`:75-91`). But the backdrops are
  `Pressable`s with `onPress` (`:126-129`, `:151-154`), so on the web each is
  an unnamed `role=button` Tab stop (see the foundations), and the
  `alertdialog` box is a `Pressable` with `onPress` too (`:130-135`,
  `:155-161`), so it is a Tab stop as well. A keyboard user can tab onto the
  full-screen backdrop and onto the box itself besides Keep editing and
  Discard. Read from the code, not checked in a browser.
- Focus: moves to the safe choice, "keep editing" (`:74`). No Tab trap of its
  own; inside a `Modal` it relies on that one's (`:173`), outside it has none.
  Focus isn't restored on close.
- ARIA: partial. `role="alertdialog"`, `aria-modal`, `aria-label` with the
  message (`:131-133`, `:156-158`), but the `alertdialog` sits inside the
  backdrop's unnamed `role=button`. `modal.tsx:440-441` avoids the same
  pattern for its content on purpose.
- Dismissal: Escape and an outside press keep editing (`:32`), the two buttons
  decide.
- Reduced motion: n/a, no transition to reduce. RTL: positioned from the
  anchor's measured box, physical sides.

### Native iOS sheet (`molecules/dialogs/bottomsheet-native.ios.tsx`)

SwiftUI sheet. The Close button is labelled (`:275`), decorative layers are
hidden from accessibility (`:239`), `onDismiss` reports a swipe-down (`:93`).
Focus, motion and direction come from iOS (lib).

### Menus and popovers: `DropdownPopup`, `DropdownMenu`, `DropdownGridItem`

Files: `atoms/dropdown-popup.tsx`, `atoms/dropdown-menu.tsx`,
`atoms/dropdown-grid-item.tsx`, `atoms/menu-highlight.web.ts`,
`atoms/safe-menu-trigger.web.tsx`.

- Structure on the web: react-native-web's `Modal` (`ModalBase`, `:645`),
  which adds its own unnamed `role="dialog"` and `aria-modal`
  (`ModalContent.js:42-44`), around NEO's named `role="dialog"` (`:661-663`).
  A menu is therefore a named dialog inside an unnamed one, and a screen reader
  may announce both.
- Keyboard: Escape closes (`dropdown-popup.tsx:324-336`). Tab and Shift+Tab
  wrap inside the open popup (`:388-412`). Lacks the menu pattern's arrow
  keys, Home and End: items are reached with Tab only.
- Focus: on open, the first focusable item (`:378-386`); on close, back to the
  trigger once the fade ends (`:338-356`). The rest of the page is made
  `inert` and `aria-hidden` while it's open (`:414-434`). With `openOnFocus`
  it opens when the trigger takes focus (`:552-553`).
- ARIA: the trigger has `aria-haspopup="true"` and `aria-expanded`
  (`:556`, `:602-603`, `:633-634`); the popup is `role="dialog"`,
  `aria-modal`, `aria-label` (`:661-663`), inside the library's unnamed
  dialog (above). A custom trigger is wrapped in a `Pressable` with
  `role="button"`, `aria-haspopup` and `aria-expanded` (`:625-639`), whatever
  the trigger is; the hover card and the search box below show what that does
  to a trigger that isn't a button. Lacks `role="menu"` and
  `menuitem` on the items (`dropdown-menu.tsx` sets none;
  `dropdown-grid-item.tsx:82` makes an item a `button`), so a menu is announced
  as a dialog of buttons and `aria-haspopup="true"` (menu) doesn't match the
  `dialog` it opens.
- Dismissal: Escape, a backdrop press (`:360-363`, `:689`, `:708`),
  `onRequestClose` on native (`:650`).
- Typeahead: none (APG menus jump to an item by its first letter).
- Reduced motion: yes, the grow is dropped and only the fade stays
  (`:26-31`, `motion-reduce:scale-100`); the highlight's slide has a
  reduced-motion rule (`global.web.css:909`).
- RTL: no. The popup is placed by `left` from the trigger's `x`
  (`:446-450`, `:505`), so it lines up with the trigger's left edge in either
  direction.

### HoverCard (`atoms/hover-card.tsx`), ProfileHoverCard (`molecules/profile/profile-hover-card.js`)

- Keyboard: none. On the web it opens on hover only, unless `triggerMode` is
  `click` or `both`: with no `triggerMode` (ProfileHoverCard passes none,
  `profile-hover-card.js:102`) `TriggerWrapper` renders a plain `View` with
  mouse handlers and no `onPress` (`hover-card.tsx:61-92`, the hover-only path
  at `:85-92`). It doesn't open on keyboard focus.
- A dead button. The trigger goes to `DropdownPopup` as `trigger`, which wraps
  it in a focusable `role=button` with `aria-haspopup` and `aria-expanded`
  (`dropdown-popup.tsx:625-639`). Enter or a click on it calls
  `onOpenChange(true)`, which the hover card ignores (it handles only `false`,
  `hover-card.tsx:234-240`). A keyboard user tabbing onto a profile name hears
  a collapsed popup button that does nothing. And by the code, that wrapper's
  Enter handler calls `preventDefault` on an Enter bubbling from the profile
  link inside it (`design/view.web.tsx:194-207`; see the foundations), so
  Enter doesn't follow the link either. Read from the code, not checked in a
  browser.
- Focus: it renders `DropdownPopup` with `hoverMode` (`:284-290`), and
  `hoverMode` drops the backdrop's press cue and the scroll lock
  (`dropdown-popup.tsx:688`, `:691`: no `RemoveScroll`), nothing else. Two
  things follow, read from the code and not checked in a browser:
  - On hover, the card takes keyboard focus from wherever it was, a text field
    included. The card opens through HoverCard's own `setOpen`
    (`hover-card.tsx:150-163`, called from the hover timer at `:187`), and
    `DropdownPopup`'s open effect focuses the first focusable element in the
    content whenever it is open (`dropdown-popup.tsx:378-386`), whatever
    `hoverMode` says. In ProfileHoverCard that is the profile name's `Link`
    (`profile-hover-card.js:37`; the avatar beside it has `showLinks={false}`).
    Someone typing a comment while the pointer passes over an author's name in
    the feed (`components/elements/feed-item-parts.js:567`, `:619`) loses the
    caret to the card.
  - Focus isn't given back when the card closes. The close effect returns focus
    to `restoreFocusRef` (`dropdown-popup.tsx:338-356`), which only
    `handleToggle(true)` sets (`:270`; the ref is created empty at `:152`), and
    the hover card never opens through `handleToggle`. The effect finds no node
    and returns, the card unmounts, and focus is left on `body`: the next keys
    go nowhere, and the caret's place in the text field is lost.
- ARIA: the popup's `dialog` (as above), and the trigger's misleading
  `aria-haspopup`. The APG has no hover-card pattern; the usual reading is a
  non-modal popup that doesn't take focus.
- Dismissal: leaving the trigger and the card, after a short protection window
  (`:150-175`); a backdrop press (`:233-240`); Escape through the popup.
- Reduced motion: the popup's (fade only). RTL: the popup's (no).

### Tooltip (`atoms/tooltip.web.tsx`, `atoms/tooltip.tsx`)

- Keyboard: shows on keyboard focus (`:focus-visible` only, not a click), hides
  on blur and on Escape (`tooltip.web.tsx:60-67`).
- Focus: stays on the trigger.
- ARIA: the bubble is `role="tooltip"` (`:122`). Lacks `aria-describedby` on
  the trigger pointing at it, so it isn't announced as the trigger's
  description.
- Dismissal: mouse leave, blur, Escape.
- Reduced motion: n/a, no animation in the file. RTL: unaffected: it sits
  above or below the trigger (`side` is `top` or `bottom`) and is centred on
  it (`tooltip.web.tsx:99`).
- The native file (`tooltip.tsx`) renders the children only.

### Callout tooltip (`molecules/dialogs/tooltip.web.js`, `tooltip.js`)

A controlled, timed bubble (default delay 3 s, `:27`), shown only through its
`open` prop. Its only user, the reactions popover
(`molecules/objects/reactions.tsx:805`, imported at `:58`), renders it as
`<Tooltip content={item.title}>` with no `open`, and the effect that shows it
returns early when `open` is undefined (`tooltip.web.js:85-86`). So on the web
it never shows: it is dormant, and the reactions get no hover text (their
`aria-label`, `:796`, still names them to screen readers). The gaps below
matter only if something starts passing `open`.

- Keyboard, focus, ARIA: none (no role, no `aria-*`, no Escape).
- Dismissal: by its `open` prop or `dismissDelay` (`:85-110`).
- Reduced motion: CSS keyframes `animate-tooltip-in`, `-in-bottom`, `-out`
  (`:205-208`, `global.web.css:679-690`) with no reduced-motion rule.
- RTL: `-translate-x-1/2` around a measured `x`, physical.
- The native file uses `@rn-primitives/tooltip` (`tooltip.js:3`); lib.

### Snackbar (`atoms/snackbar.web.tsx`, `atoms/snackbar.tsx`)

- Keyboard: Escape dismisses (`snackbar.web.tsx:78-90`), from anywhere in the
  page, while it's visible, including while a dialog is open, where the same
  Escape also closes the dialog. Its action is a press target.
- Focus: not moved, which suits a status message.
- ARIA: `role="status"`, `aria-live="polite"` (`:141-142`). Native announces the
  title with `AccessibilityInfo.announceForAccessibility` (`snackbar.tsx:86`).
- Dismissal: Escape, the action, a swipe on native (`snackbar.tsx:101-104`).
- Reduced motion: web `motion-reduce:transition-none` (`:151`). Native slides
  with Reanimated (`snackbar.tsx:41`); whether it honours the system setting
  wasn't checked.
- RTL: centred, so unaffected.

### Tabs on the web (`molecules/tabs/tabs.web.tsx`)

Radix Tabs (`:3`, `:575`).

- Keyboard, focus, ARIA: Radix's roving focus (arrow keys, Home, End),
  `tablist`, `tab`, `tabpanel`, `aria-selected`, `aria-controls` (lib). NEO
  focuses a trigger on mouse down without a focus ring (`:56-66`), drops
  `aria-controls` for tabs without a panel (`:68-69`), and keeps overflow tabs
  out of the tab order (`:514`).
- Typeahead: none (not in the APG tabs pattern).
- Reduced motion: the selection pill slides with an inline transition
  (`:259-264`) that no reduced-motion rule reaches.
- RTL: no. Radix reads the direction from a `dir` prop or a
  `DirectionProvider`, and `TabsPrimitive.Root` gets neither (`:575-580`), so
  ArrowLeft and ArrowRight don't mirror even under `dir="rtl"`.

### Tabs elsewhere (`molecules/tabs/tabs.tsx`, `atoms/tabs.tsx`, `primitives/tabs.tsx`)

`primitives/tabs.tsx` sets `tablist` with `aria-orientation` (`:72-73`), `tab`
with `aria-selected` (`:108-110`) and `tabpanel` with `aria-hidden` when
unselected (`:139-141`). Lacks arrow keys, Home and End and roving
`tabIndex`: every tab is its own Tab stop, activated by press. The native bar
(`molecules/tabs/tabs.tsx`) is touch-first; its pill animates without a
reduced-motion check (not checked in detail).

### Emoji picker (`molecules/emoji-picker/emoji-picker.tsx`)

A `searchbox` with a label (`:81-82`), group tabs with `tablist`, `tab`,
`aria-selected` and labels (`:90-98`). Lacks arrow keys between tabs and a
`tabpanel`; the emoji grid has no grid navigation. Search filters as you type
(`:37-62`). RTL: physical.

### Reactions popover (`molecules/objects/reactions.tsx`)

The panel that opens from a reaction button (hover, long press or the arrow
keys), inside react-native-web's `Modal` (`:683-711`).

- Keyboard: ArrowDown or ArrowUp on the button opens it (`:551-561`; Enter
  keeps the button's own action); inside, the arrow keys move between the
  reactions and wrap, except in the search field, where they move the caret
  (`:564-572`); Escape closes it however it was opened (`:594-604`). No Home
  or End.
- Focus: opened from the keyboard, focus goes to the reaction already given,
  or the first control, waiting for the lazily loaded picker (`:577-591`); on
  close it returns to the button, but only when it was opened from the
  keyboard (`:490-493`).
- ARIA: each reaction is a labelled button with `aria-pressed` for the chosen
  ones (`:795-799`). The panel has no role or name of its own; the dialog
  around it is react-native-web's unnamed one.
- Dismissal: Escape, a press outside, the pointer leaving after a delay
  (`:617`, `:637`).
- Typeahead: the emoji picker's search field filters (see the emoji picker).
- Reduced motion: n/a, no animation found. RTL: the panel is centred on the
  button (`:525-535`), so placement is unaffected, but the arrow keys aren't
  mirrored: ArrowRight is +1 and ArrowLeft −1 in either direction (`:565`).
- The hover text each reaction is meant to have, through the callout tooltip
  (`:805`), never shows on the web (see the callout tooltip).

### Switcher (`atoms/switcher.tsx`)

`role=switch`, label, `aria-checked`, `aria-disabled` (`:142-146`, passed as
`aria-*` as well as `accessibilityState`, which the web drops). Activation is
`app/design/view`'s `Pressable` (`design/view.web.tsx:194-207`): a Tab stop,
Enter and Space toggle. Honours reduced motion: the thumb jumps
instead of sliding (`:79`, `:101`). RTL: the thumb travels by `translateX`
(`:101-128`), so "on" is to the right in either direction.

### Checkbox (`atoms/checkbox.tsx`)

`role=checkbox`, `aria-checked` on the row (`:66-68`, `:82-84`); activation by
`app/design/view`'s `Pressable` (`design/view.web.tsx:194-207`): a Tab stop,
Enter and Space toggle. The compact variant has no label of its own
(`:63-76`): the caller must give one. RTL: with no icon the row is
`flex-row-reverse` over [title, mark] (`:86-95`; the theme adds no direction,
`settings/theme/inputs.js:157-158`), which puts the mark at the inline start.
`flex-direction` follows `dir`, so the mark would move to the right with
`dir="rtl"`: one of the few rows that would mirror once a direction is set.

### RadioButton and RadioList (`atoms/radiobutton.tsx`, `molecules/form-controls/radio-list.js`)

Each row is `role="radio"` with `aria-checked` (`radiobutton.tsx:41`), its
indicator hidden (`:52-53`). Lacks the radio group pattern: no `radiogroup`
around them in `radio-list.js`, no name for the group, every radio is its own
Tab stop, and no arrow keys move the selection. RTL: physical.

### CheckboxList (`molecules/form-controls/checkbox-list.js`)

Checkboxes as above, with an optional search that filters the rows as you
type (`:11-43`). Lacks a group name and an announcement of the filtered count.

### Accordion (`atoms/accordion.tsx`, `primitives/accordion.tsx`)

The header is a `button` with `aria-expanded` (`primitives/accordion.tsx:140-141`),
an `app/design/view` `Pressable`, so a Tab stop that Enter and Space toggle
(`design/view.web.tsx:194-207`).
Lacks `aria-controls` and a `region` labelled by the header. The chevron
rotates with `transition-transform duration-200` (`atoms/accordion.tsx:130`),
with no reduced-motion rule.

### Dropdown, as a select (`atoms/dropdown.tsx`)

On the web a native `<select>` through `@react-native-picker/picker` (`:2`,
`:73-90`): keyboard, typeahead, dismissal and direction are the browser's.
ARIA is partial: it gets `aria-label` only when the caller passes
`accessibilityLabel` (`:79-81`). The month and year selects in the date
picker's header pass none (`date-picker.tsx:201-216`), so they are unnamed
`<select>`s. On iOS a button opens a `Modal`
with a wheel picker (`:94-110`), whose dialog is unnamed (it's titled
"Title", `:97`).

### DatePicker and Calendar (`atoms/date-picker.tsx`, `atoms/calendar.tsx`)

- The field opens a titled `Modal` (`date-picker.tsx:348`), so focus, Escape
  and dismissal are the dialog's.
- Month navigation buttons are labelled (`date-picker.tsx:197`, `:218`;
  `calendar.tsx:50-54`). The month and year selects between them have no name
  (`:201-216`; see the dropdown). Time fields have labels and labelled step buttons
  (`date-picker.tsx:64-93`), but the field itself drops its focus outline
  (`:69`, `focus:outline-none focus-visible:outline-none`); whether the box
  around it shows focus wasn't checked.
- Lacks the date grid pattern. Each day is an `app/design/view` `Pressable`
  with `onPress` (`:160`), so on the web it is a `role=button` Tab stop
  (`design/view.web.tsx:194-197`; disabled days are `tabIndex` −1): one Tab
  stop per day. There is no `grid` or `gridcell`, no label beyond the day's
  number, no `aria-selected` or `aria-current` for the chosen day and today,
  and no arrow, Page Up/Down, Home or End navigation.
- `calendar.tsx` loads `react-native-calendars` (`:43`); its grid's keyboard
  and roles are the library's (not checked).
- RTL: weekday order and arrows are fixed (`calendar.tsx:128`).

### Stars, a rating (`atoms/stars.tsx`)

The closest to the APG radio group in `ui/`: each star `role=radio` with
`aria-checked` and a label (`:91-94`), one Tab stop (`:230`, `:242`), arrow
keys, Home and End move and commit (`:211-225`). Lacks mirroring: ArrowRight
always raises the value (`:215`), which in right-to-left text should lower it.

### Search box with a results popup (`molecules/sections/search.js`)

- Enter submits (`:173`). The results show in `DropdownPopup` with the input as
  its trigger (`:290-308`).
- The popup search box's input (`:294-308`) has only a placeholder: no
  `aria-label` and no role. (The labelled `role="textbox"` input at
  `:116-122` is `SearchPanel`'s, `:104`, a different component.) As
  `DropdownPopup`'s custom trigger it sits inside that component's
  `role="button"` `Pressable` with `aria-haspopup` and `aria-expanded`
  (`dropdown-popup.tsx:625-639`): a textbox nested in a focusable button, two
  Tab stops, the first an unnamed button. Read from the code, not checked in a
  browser.
- Lacks the combobox pattern: not `role=combobox` with `aria-expanded`,
  `aria-controls` and `aria-activedescendant`; there's no arrow navigation
  through results and no status announcing their count.
- Per the code, opening the popup applies `DropdownPopup`'s focus move and
  `inert` page (above), which would take focus from the input being typed
  in; not checked in a browser.

### Carousel lightbox, slider and gallery (`molecules/content/carousel.js`, `molecules/content/slider.js`, `molecules/content/gallery.js`)

The lightbox is a `Modal` (`carousel.js:212`) with labelled Close, Previous and
Next buttons (`:236`, `:305`, `:320`). Lacks ArrowLeft and ArrowRight for
previous and next, and mirroring of them and their icons in RTL. The slider's
scroll buttons are labelled (`slider.js:39`, `:55`). The gallery's Previous
and Next are labelled buttons at physical `left-2` and `right-2` with
`ArrowLeft` and `ArrowRight` icons (`gallery.js:98-103`), with no arrow keys
and no mirroring.

### Resizable panels (`molecules/page/resizable-panels.web.js`)

`react-resizable-panels` (`:1`). Its handle's role and keyboard resizing are
the library's (lib, not checked). NEO adds `role` and `aria-level` to panels
that ask for them (`:20-39`).

## What's missing most often

For NEO's owners to weigh; listed by how many components above share each.

1. **Direction.** No component reads `dir` or the locale's direction; layout
   and arrow keys are left-to-right everywhere, and Radix Tabs isn't given a
   direction.
2. **Names for dialogs.** `Modal` renders an unnamed `dialog`. The menu
   popup is named, but it sits inside react-native-web's unnamed `dialog`,
   and the reactions panel has only that unnamed one.
3. **The menu pattern.** Menus are modal dialogs of buttons reached with Tab:
   no `menu`/`menuitem` roles, no arrow keys, no first-letter typeahead.
4. **Reduced motion outside the menu, the switch and the snackbar.** `Modal`'s
   fade and slide, the tabs' pill and the accordion's chevron have no
   reduced-motion path. (The callout tooltip's keyframes have none either, but
   it never shows on the web.)
5. **Composite widgets without arrow keys.** Radios, the native and primitive
   tabs, the emoji tabs, the date grid, the lightbox and the gallery use one
   Tab stop per item or none at all.
6. **Combobox semantics for search.** Typing filters (search, checkbox list,
   emoji picker), but none exposes `combobox` with an active descendant or
   announces the count.
7. **Hover-only surfaces.** On the web the hover card opens on hover only;
   its trigger is a focusable popup button that does nothing, and by the code
   opening it on hover takes keyboard focus from wherever it was (a text field
   included) and doesn't give it back on close.
8. **Focusable wrappers.** `app/design/view`'s `Pressable` makes anything
   with `onPress` a `role=button` Tab stop that swallows Enter from inside:
   the unsaved confirm's backdrop and box, `DropdownPopup`'s wrapper around a
   custom trigger (the hover card, the search box). On the web it also drops
   `accessibilityState`, so state shows only where `aria-*` is passed too.
