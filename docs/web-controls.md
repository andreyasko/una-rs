# The web app's controls

Every button, icon button, field and chip in `web/` is drawn by one set of
classes in `web/src/ui/controls.css`, from tokens in `web/src/styles/tokens.css`.
New UI uses them; `npm run check-build` fails a control that doesn't
(`web/scripts/controls.mjs`, "The guardrail" below).

## The set

| Class | What it is |
| --- | --- |
| `button` | Secondary: the surface, a line round it. The default. |
| `button primary` | The accent: the one thing a form or a screen is for (Send, Post, Save). |
| `button ghost` | No fill or line until hovered: toolbars, rows, the bar, the social bar. |
| `button danger` | The danger colour, for what can't be undone. |
| `button link` | Words in the link colour, no box: a button inside text or a list row. |
| `small` / `large` | 32 px / 48 px tall; 40 px with neither. |
| `icon` | Square, an icon alone. Needs a name: `aria-label` (or words in a `visually-hidden` span). |
| `chip` | A pill. On a `<span>`, a static label (22 px). With `button` (`button chip`), a filter or toggle, 32 px. |
| `chip-x` | The remove button inside a chip. |
| `ui-input` | A field: `<input>`, `<select>`, `<textarea>`, and the editor's text. `small` is 32 px. |
| `wide` | Fills its row. |

Sizes, with the icon each holds (any `<svg>` in a `.button` is sized by it,
whatever its `width` says) and its padding:

| Size | Height | Icon | Padding | Text |
| --- | --- | --- | --- | --- |
| `small` | 32 px (`--control-sm`) | 16 px (`--icon-sm`) | 12 px | 13 px |
| (md) | 40 px (`--control-md`) | 20 px (`--icon-md`) | 16 px | 15 px |
| `large` | 48 px (`--control-lg`) | 24 px (`--icon-lg`) | 20 px | 15 px |

Rules:

- **One shape.** A control is a rectangle with `--radius-control` corners
  (10 px); a chip is a pill. Nothing else rounds a control.
- **One size per row.** Controls side by side are one size: the messenger's
  composer is attach, formatting and Send at 40 px beside a 40 px field; the
  editor's marks and a message's tools are `small`.
- **States from ARIA.** `aria-pressed`, `aria-selected` and
  `aria-current="page"` turn a control on (the accent's soft fill);
  `aria-expanded="true"` or `data-open` keeps the hover while its popup is
  open; `disabled` or `aria-disabled="true"` is half opaque (aria-disabled for
  a button that keeps focus). No class says a control is on.
- **Focus** is the app's ring (`:focus-visible` in `app.css`: 2 px of
  `--focus`, 2 px out); a field draws it on its edge.
- **Dark mode** needs nothing: every colour is a token.
- **Icons** are Lucide's (ISC), inline SVG stroked with `currentColor`, never
  a letter or a glyph standing in for one (`×`, `B`, `Aa`).
- Checkboxes and radios are the browser's own, in `--accent`
  (`accent-color`), 18 px where a module sizes them.

Colour, margins, width and layout around a control stay with the module (the
social bar's buttons are muted until pressed; the bar's search button is as
wide as it has room for). Its border, corners, padding, height and type size
don't.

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
   `min-block-size`, `font` or `font-size`.

Exceptions are explicit: a JSX control in `ALLOW` in the script, with why (a
picture that opens a viewer, Studio's permission grid, the navigation's rows,
settings' list rows), and a CSS rule right after a comment starting
`control-exception:` that says why (a provider's long name wraps on the
sign-in page; the bar's search field folds into an icon button below
desktops; the page builder's radio hides behind its picture).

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
