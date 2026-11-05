# Interface review: NEO and Studio

A review of NEO (web and native) and Studio against accessibility, colour,
typography and interface-polish rules, on 2026-11-06. Contrast figures are
WCAG 2 ratios measured from the token values on the surfaces they render on.
What was fixed is summarised under M11 in [rewrite-plan.md](rewrite-plan.md);
this file keeps what is still open.

## Open items

### NEO, native

| Item | Where | Next step |
|---|---|---|
| Expo UI button labels and the iOS sheets use fixed font sizes, so they don't follow Dynamic Type; Android pins the host height, which clips a scaled label | `design/controls/neo-button/neo-button-expoui.ios.tsx`, `.android.tsx`; `ui/molecules/dialogs/bottomsheet-native.ios.tsx`; `components/nav/tabs/more-sheet.ios.tsx` | Map size classes to text styles (`subheadline`, `callout`, `caption`, `title3`) and let the host grow with the font scale; give sheet titles the header trait |
| The modal title has a fixed `h-14 leading-14`, which clips large text | `design/controls/modal.tsx` | `min-h-14` with a unitless line height |
| The snackbar can't be dismissed without swiping | `ui/atoms/snackbar.tsx` | `accessibilityActions` with `escape`, handled by `onDismiss` |
| The JS tab bar (used when native tabs are off) has no tab names when labels are hidden, and its labels don't scale | `components/nav/tabs/native-tabs.js` | Set `tabBarAccessibilityLabel`; drop `tabBarAllowFontScaling: false` |
| A press scales touch buttons up to 1.1 for every style, not only glass | `settings/theme/buttons.js` (`default.press`) | 0.96 for JS styles; keep 1.1 for `glass` / `glassProminent` |
| `CircularProgress` defaults to light-only hex colours and has no progress role | `ui/atoms/circular-progress.tsx`, `components/elements/module-structure.js` | Theme colours; `accessibilityRole="progressbar"` with a value |
| Avatar outlines are 5% black / white; the rule is 10% | `design/styles/theme.css` (`shadow-avatar`) | Raise to 10% in both schemes |
| The native language menu announces its icon as "Lucide/languages" | the footer's language switcher (SwiftUI menu) | Hide the icon from accessibility or label it |
| A dev warning, "Cannot read property 'getAssetByID' of undefined", appears after a tab press and at launch | likely the native sound player loading its WAVs in the lazy dev bundle (`lib/sound`) | Reproduce on a clean checkout and fix or report |
| The una-rs iOS build has `UNA_RS_URL=http://127.0.0.1:8092` baked in, while the preview server runs on 8091 | `apps/expo` native build | Rebuild with the preview URL, or run una-rs on 8092 |

Not yet checked on a device: signed-in screens (the switch's off track, a
selected toggle's state), Reduce Motion (the tab switch and the switch), and
Android with TalkBack.

### NEO, web

| Item | Where | Next step |
|---|---|---|
| The global `:focus-visible` rule is unlayered, so `outline-*` utilities can't adjust it (stars draw a ring and the outline) | `design/styles/global.web.css` | Move it to `@layer base`, and first give the five `outline-none` inputs a `focus-visible:` replacement (date picker, AI agent composer, markdown editor, `item_hor` menu links, main) |
| Tooltip bounce keyframes and the NeoButton press scale ignore `prefers-reduced-motion` | `global.web.css` (`.animate-tooltip-in*`), `neo-button.tsx` (`PressTransition`) | Gate the keyframes; skip the scale under reduced motion |
| Raw `:hover` rules stick after a tap on touch screens | `global.web.css` (`.u-link-ghost:hover::after` and others) | Wrap them in `@media (hover: hover)` |
| `.u-link-hitarea-sm` adds 2px, though its comment promises 44px | `global.web.css` | `inset: -10px -4px`, checked for overlap in dense rows |
| The modal has no `aria-labelledby`, and an untitled modal has no Close button | `design/controls/modal.tsx` | Label the dialog by its title; a Close row only where the content draws none |
| "Skip to content" is not translated | `components/layout.web.js` | `t('Skip to content')` |
| `themeColor` is hand-copied, and dark doesn't match `--neutral-950` | `apps/next/app/[...path]/page.tsx` | Derive from the palette |
| Heading utilities use fixed px line heights | `design/styles/utilities.css` | Unitless values (about 1.1) |
| The web font example ships a `.ttf` | `design/fonts/fonts-web.web.ts` | `.woff2` |
| Muted text on `bg-muted` in dark measures 4.07:1 | `design/styles/palette-schemes.css` | Only if text is found on that pair: a lighter text step there |

### Studio

| Item | Where | Next step |
|---|---|---|
| Field placeholders measure 3.95:1 | `app/globals.css` (`.field::placeholder`) | A darker gray that stays distinct from entered text |
| "Saved." mounts together with its `role="status"`, so it may not be announced | `app/(studio)/menus/[name]/page.tsx`, `pages/[id]/page.tsx` | Keep an empty status region and set its text |
| Schema forms don't move focus to the first invalid field on submit | `components/schema-form.tsx` and the pages that submit them | Focus the first field with an error |
| The account menu stays open when focus leaves it | `components/top-bar.tsx` | Close on `focusout` outside the menu |
| The block-kind chip uses a raw `#323c46` | `components/add-block-dialog.tsx`, `pages/[id]/page.tsx` | A token for it |
| The login page keeps `!text-base` overrides that inputs no longer need | `app/login/page.tsx` | Remove them |
