# NEO UI gap audit: keyboard, focus, ARIA, dismissal, typeahead, motion, RTL

Written on 21 Nov 2026 for stage 0 of the web client track ([review.md](review.md),
"Web client track"). It's a reference for NEO's owners: for each interactive
component in `neo/packages/app/ui` (atoms, molecules, primitives), what it does
and what it lacks in seven behaviours. Nothing here asks NEO to adopt UI SDK
or any other library, and nothing under `neo/` was changed to write it.

The yardstick is the behaviour the Solid app's UI SDK wrappers were checked
for in [web-ui-sdk.md](web-ui-sdk.md), which follows the WAI-ARIA Authoring
Practices (APG) patterns.

## Method and limits

- Read from the source at `99a0a0abd` (the files under `neo/packages/app/ui`,
  plus `neo/packages/app/design/controls/modal.tsx`, which every dialog in `ui/`
  renders, and react-native-web 0.21.4's `Modal`, which that one wraps). Line
  numbers are from that commit.
- Nothing was run. A behaviour a library gives (Radix Tabs, react-native-web's
  `Modal` and `Pressable`, `@rn-primitives`, `react-native-calendars`,
  `react-resizable-panels`) is described from its source or its documented
  behaviour and marked so; whether NEO's composition keeps it wasn't checked in
  a browser.
- The web is the focus. Native (iOS, Android) gets its accessibility from React
  Native's roles and the platform; where a file is native-only it says so.

Legend: **yes** (present), **partial** (some of the pattern), **no** (absent),
**n/a** (doesn't apply), **lib** (from a library, not checked here).

## Foundations every component sits on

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
below; the hover card and the search popup use it too.

**Reduced motion.** `app/lib/hooks/use-reduced-motion` reads the system setting
(`AccessibilityInfo.isReduceMotionEnabled`, `prefers-reduced-motion` on the
web). Used by `atoms/switcher.tsx:79`. Tailwind's `motion-reduce:` is used in
`atoms/dropdown-popup.tsx:30`, `atoms/snackbar.web.tsx:151` and
`atoms/unilist/index.web.tsx:296`. `design/styles/global.web.css` has
reduced-motion rules for the nav pulse (819), the menu highlight (909) and
menu items (1020); the tooltip keyframes (`animate-tooltip-in`, `-out`, 679-690)
have none.

**RTL.** Nothing in `ui/`, `design/` or `lib/` reads the direction: no
`I18nManager`, `isRTL`, `dir` or Radix `DirectionProvider`. Layout uses physical
sides (`left-*`, `right-*`, `left:` from measured `x`). Arrow-key handlers that
exist (stars) don't mirror. In a right-to-left locale the web app would lay
out and navigate as left-to-right, except where the browser mirrors flex rows
on its own from `dir`, which nothing sets.

## Summary

| Component | Keyboard | Focus | ARIA | Dismissal | Typeahead | Reduced motion | RTL |
|---|---|---|---|---|---|---|---|
| Modal-based dialogs (confirm, msg, form, popup, bottom sheet on web) | partial | yes (lib) | partial | yes | n/a | no | no |
| Unsaved-changes confirm | yes | partial | yes | yes | n/a | no | no |
| Native iOS sheet | n/a | lib | partial | yes | n/a | lib | lib |
| DropdownPopup / DropdownMenu (menus) | partial | yes | partial | yes | no | yes | no |
| HoverCard, ProfileHoverCard | no | partial | partial | partial | n/a | partial | no |
| Tooltip (`atoms/tooltip.web.tsx`) | yes | yes | partial | yes | n/a | no | no |
| Callout tooltip (`molecules/dialogs/tooltip.web.js`) | no | no | no | partial | n/a | no | no |
| Snackbar (toast) | partial | no | yes | yes | n/a | yes (web) | no |
| Tabs, web (`molecules/tabs/tabs.web.tsx`, Radix) | lib | lib | lib | n/a | no | no | no |
| Tabs, native and primitives (`molecules/tabs/tabs.tsx`, `atoms/tabs.tsx`, `primitives/tabs.tsx`) | partial | partial | partial | n/a | no | no | no |
| Emoji picker tabs | partial | no | partial | n/a | yes (search) | n/a | no |
| Switcher (switch) | lib | lib | yes | n/a | n/a | yes | no |
| Checkbox | lib | lib | yes | n/a | n/a | n/a | no |
| RadioButton, RadioList | partial | no | partial | n/a | no | n/a | no |
| CheckboxList | partial | lib | partial | n/a | yes (filter) | n/a | no |
| Accordion | lib | lib | partial | n/a | n/a | no | no |
| Dropdown (select) | yes (native `<select>`) | yes | yes | yes | yes (browser) | n/a | lib |
| DatePicker, Calendar | partial | partial | partial | yes (Modal) | no | no | no |
| Stars (rating) | yes | yes | yes | n/a | n/a | n/a | no |
| Search box with results popup | partial | partial | partial | yes | partial | yes (popup) | no |
| Carousel lightbox, slider | partial | lib | partial | yes (Modal) | n/a | no | no |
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
  react-native-web's `Modal` would close on (`:75-91`).
- Focus: moves to the safe choice, "keep editing" (`:74`). No Tab trap of its
  own; inside a `Modal` it relies on that one's (`:173`), outside it has none.
  Focus isn't restored on close.
- ARIA: `role="alertdialog"`, `aria-modal`, `aria-label` with the message
  (`:131-133`, `:156-158`).
- Dismissal: Escape and an outside press keep editing (`:32`), the two buttons
  decide.
- Reduced motion: no transition to reduce. RTL: positioned from the anchor's
  measured box, physical sides.

### Native iOS sheet (`molecules/dialogs/bottomsheet-native.ios.tsx`)

SwiftUI sheet. The Close button is labelled (`:275`), decorative layers are
hidden from accessibility (`:239`), `onDismiss` reports a swipe-down (`:93`).
Focus, motion and direction come from iOS (lib).

### Menus and popovers: `DropdownPopup`, `DropdownMenu`, `DropdownGridItem`

Files: `atoms/dropdown-popup.tsx`, `atoms/dropdown-menu.tsx`,
`atoms/dropdown-grid-item.tsx`, `atoms/menu-highlight.web.ts`,
`atoms/safe-menu-trigger.web.tsx`.

- Keyboard: Escape closes (`dropdown-popup.tsx:324-336`). Tab and Shift+Tab
  wrap inside the open popup (`:388-412`). Lacks the menu pattern's arrow
  keys, Home and End: items are reached with Tab only.
- Focus: on open, the first focusable item (`:378-386`); on close, back to the
  trigger once the fade ends (`:338-356`). The rest of the page is made
  `inert` and `aria-hidden` while it's open (`:414-434`). With `openOnFocus`
  it opens when the trigger takes focus (`:552-553`).
- ARIA: the trigger has `aria-haspopup="true"` and `aria-expanded`
  (`:556`, `:602-603`, `:633-634`); the popup is `role="dialog"`,
  `aria-modal`, `aria-label` (`:661-663`). Lacks `role="menu"` and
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

- Keyboard: none. It opens on mouse enter and leave (`hover-card.tsx:78`,
  `:88`, `:112`) or a press of the trigger (`:242-244`, `:265`), not on keyboard focus.
- Focus: it renders `DropdownPopup` with `hoverMode` (`:284-294`), and
  `hoverMode` only changes the backdrop (`dropdown-popup.tsx:688-691`). Per the
  code, opening it therefore takes the popup's focus and `inert` behaviour
  above, which for a card shown on hover would move focus away from where the
  pointer is; this wasn't checked in a browser.
- ARIA: the popup's `dialog` (as above). The APG has no hover-card pattern; the
  usual reading is a non-modal popup that doesn't take focus.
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
- Reduced motion: no animation in the file. RTL: placed by measured position
  and `side`, physical.
- The native file (`tooltip.tsx`) renders the children only.

### Callout tooltip (`molecules/dialogs/tooltip.web.js`, `tooltip.js`)

A controlled, timed bubble (default delay 3 s, `:27`), used by
`molecules/objects/reactions.tsx:58`.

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

### Switcher (`atoms/switcher.tsx`)

`role=switch`, label, `aria-checked`, `aria-disabled` (`:142-146`). Activation
is react-native-web's `Pressable` (lib). Honours reduced motion: the thumb jumps
instead of sliding (`:79`, `:101`). RTL: the thumb travels by `translateX`
(`:101-128`), so "on" is to the right in either direction.

### Checkbox (`atoms/checkbox.tsx`)

`role=checkbox`, `aria-checked` on the row (`:66-68`, `:82-84`); activation by
`Pressable` (lib). The compact variant has no label of its own (`:63-76`):
the caller must give one. RTL: `flex-row-reverse` puts the mark at the end in
left-to-right only (`:86`).

### RadioButton and RadioList (`atoms/radiobutton.tsx`, `molecules/form-controls/radio-list.js`)

Each row is `role="radio"` with `aria-checked` (`radiobutton.tsx:41`), its
indicator hidden (`:52-53`). Lacks the radio group pattern: no `radiogroup`
around them in `radio-list.js`, no name for the group, every radio is its own
Tab stop, and no arrow keys move the selection. RTL: physical.

### CheckboxList (`molecules/form-controls/checkbox-list.js`)

Checkboxes as above, with an optional search that filters the rows as you
type (`:11-43`). Lacks a group name and an announcement of the filtered count.

### Accordion (`atoms/accordion.tsx`, `primitives/accordion.tsx`)

The header is a `button` with `aria-expanded` (`primitives/accordion.tsx:140-141`).
Lacks `aria-controls` and a `region` labelled by the header. The chevron
rotates with `transition-transform duration-200` (`atoms/accordion.tsx:130`),
with no reduced-motion rule.

### Dropdown, as a select (`atoms/dropdown.tsx`)

On the web a native `<select>` through `@react-native-picker/picker` (`:2`,
`:73-90`), labelled with `aria-label` (`:79-80`): keyboard, typeahead,
dismissal and direction are the browser's. On iOS a button opens a `Modal`
with a wheel picker (`:94-110`), whose dialog is unnamed (it's titled
"Title", `:97`).

### DatePicker and Calendar (`atoms/date-picker.tsx`, `atoms/calendar.tsx`)

- The field opens a titled `Modal` (`date-picker.tsx:348`), so focus, Escape
  and dismissal are the dialog's.
- Month navigation buttons are labelled (`date-picker.tsx:197`, `:218`;
  `calendar.tsx:50-54`). Time fields have labels and labelled step buttons
  (`date-picker.tsx:64-93`), but the field itself drops its focus outline
  (`:69`, `focus:outline-none focus-visible:outline-none`); whether the box
  around it shows focus wasn't checked.
- Lacks the date grid pattern: days are bare `Pressable`s in nested views
  (`:150-166`, the press target at `:160`) with no `grid`, `gridcell` or `button` role, no label beyond the
  day's number, no `aria-selected` or `aria-current` for the chosen day and
  today, and no arrow, Page Up/Down, Home or End navigation.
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
  its trigger (`:290-299`).
- Lacks the combobox pattern: the input has `role="textbox"` and a label
  (`:121-122`), not `role=combobox` with `aria-expanded`, `aria-controls` and
  `aria-activedescendant`; there's no arrow navigation through results and no
  status announcing their count.
- Per the code, opening the popup applies `DropdownPopup`'s focus move and
  `inert` page (above), which would take focus from the input being typed
  in; not checked in a browser.

### Carousel lightbox and slider (`molecules/content/carousel.js`, `molecules/content/slider.js`)

The lightbox is a `Modal` (`carousel.js:212`) with labelled Close, Previous and
Next buttons (`:236`, `:305`, `:320`). Lacks ArrowLeft and ArrowRight for
previous and next, and mirroring of them and their icons in RTL. The slider's
scroll buttons are labelled (`slider.js:39`, `:55`).

### Resizable panels (`molecules/page/resizable-panels.web.js`)

`react-resizable-panels` (`:1`). Its handle's role and keyboard resizing are
the library's (lib, not checked). NEO adds `role` and `aria-level` to panels
that ask for them (`:20-39`).

## What's missing most often

For NEO's owners to weigh; listed by how many components above share each.

1. **Direction.** No component reads `dir` or the locale's direction; layout
   and arrow keys are left-to-right everywhere, and Radix Tabs isn't given a
   direction.
2. **Names for dialogs.** `Modal` renders an unnamed `dialog`; the menu
   popup is named, the rest aren't.
3. **The menu pattern.** Menus are modal dialogs of buttons reached with Tab:
   no `menu`/`menuitem` roles, no arrow keys, no first-letter typeahead.
4. **Reduced motion outside the menu, the switch and the snackbar.** `Modal`'s
   fade and slide, the tabs' pill, the accordion's chevron and the callout's
   keyframes have no reduced-motion path.
5. **Composite widgets without arrow keys.** Radios, the native and primitive
   tabs, the emoji tabs, the date grid and the lightbox use one Tab stop per
   item or none at all.
6. **Combobox semantics for search.** Typing filters (search, checkbox list,
   emoji picker), but none exposes `combobox` with an active descendant or
   announces the count.
7. **Hover-only surfaces.** The hover card opens on hover or press only, and
   reaches for modal focus behaviour when it does.
