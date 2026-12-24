---
name: una-web-controls
description: Only for a checkout with una-rs's web app in web/ (a generated site has none). Build and verify Solid 2 UI screens there following controls.css, the unified sizing grid, @ui-sdk/solid boundaries, view transitions, and pre-PR live visual verification.
---

# Building UI in `web/`

## 1. Controls, Sizing & CSP

- Draw every button, icon button, input, switch, and chip using `web/src/ui/controls.css` (`button` with `primary` / `ghost` / `danger` / `link`, `mini` / `small` / `large` / `xlarge`, `icon`; `chip`; `ui-input`). Raw `<button>` or `<input>` styling outside `web/src/ui/` fails `npm run check-build`.
- Zero inline `style=` attributes (enforced by CSP and `npm run check-build`).
- Follow the unified sizing tokens in `web/src/styles/tokens.css`:
  - Standard (default, touch-safe): controls `28 / 36 / 44 / 52 / 60 px` (`mini` / `small` / regular / `large` / `xlarge`; `mini` and `small` get a 44 px `::after` hit target), icons by size `16 / 20 / 24 / 28 / 32 px`, never under 16, corners a quarter of the height (`7 / 9 / 11 / 13 / 15 px`), avatars `20 / 28 / 36 / 44 / 64 / 96 / 160 / 320 px` as `--avatar-*` tokens, 16 px body and input text (less makes iOS Safari zoom into a field), spacing `4 / 8 / 12 / 16 / 24 / 32 / 48 px`.
  - Compact (`data-density="compact"`, only under `@media (pointer: fine)`): controls `24 / 32 / 40 / 48 / 56 px` (24 px is WCAG 2.2 AA's minimum) with the same icons and corners a quarter of the height (compact comes from height, padding and corners, never smaller icons), avatars `16 / 24 / 32 / 40 / 56 / 80 / 128 / 256 px`, text 15/16 of standard (small 13, body 15, large 17, then 22 / 28 / 34 px) with a 12 px floor, which Cyrillic needs, and spacing `4 / 6 / 10 / 12 / 16 / 24 / 36 px`.
- Keep first-load JS under the 50 KB budget (`npm run budget`): only `web/src/ui/` imports `@ui-sdk/*`, and guest SSR + first-load bundles carry zero `@ui-sdk/*` or Studio bytes.

## 2. UI SDK & WebMCP Tiers

Each kind of screen takes `@ui-sdk/solid` in its own way (`docs/web-ui-sdk.md`):

1. **Guest SSR and read-only feeds** stay 100% plain semantic HTML and `controls.css`.
2. **Interactive lazy routes** (Settings, Compose, Group/Profile editors, Studio) mount `@ui-sdk/solid` wrappers directly, so controls are live at once and no field is swapped while someone types. Mark sensitive writes with `data-agent-confirm`, and keep secret and OTP fields redacted. Studio registers an agent (`web/src/studio/studio.tsx`), so its controls answer `agent.snapshot()`, `agent.query()` and `agent.act()` where the browser has WebMCP; the other routes don't register one yet.
3. **Frame and feed popups** (account menu, the footer's display tools, card action menus) load on intent (hover, focus or a press; `OnIntent` in `web/src/frame/intent.tsx`); the menus of list rows and saved views load once the page is idle. Loading them at once when the browser has WebMCP is planned and not built.

## 3. Solid 2 Dev-Mode & Dialog Rules

- **Never read a reactive prop inside a `ref={el => ...}` callback.** Solid 2 dev mode throws `PRIMITIVE_IN_EFFECT_CALLBACK` when a lazy prop memo is created inside `runRefCallback`. Evaluate initial values in the component body via `const val = createMemo(() => props.value ?? ''); const initial = untrack(val);`.
- **Keep `<FormDialog>` / `<Prompt>` continuously mounted** with reactive `open={...}` rather than wrapping them inside `<Show>`.
- Use `noValidate` + inline `field-error` + `focusInvalid(ui)` on dialog forms so native validation tooltips never clip inside scrolling dialogs.
- Use shared Studio layout classes in `web/src/studio/studio.css`: `.row-between`, `.jobs-filters`, `.two-col`, `.audit-list`, `.audit-item`, `.type-section-title`, `.rev-digest`.

## 4. Translations & Verification

- Every key added to `crates/una-web/i18n/en.json` needs a matching natural Russian entry in `crates/una-web/i18n/ru.json` (with all 4 plural forms `one`, `few`, `many`, `other` when pluralized; verified by `cargo test -p una --test russian`).
- Before opening a PR, run:
  ```bash
  cd web && npm run typecheck && npm run build && npm run check-build && npm run budget && npm test
  cd web && E2E_ONLY=smoke scripts/e2e-server.sh
  ```
- Exercise every new button, dialog, validation path, Dark/Light theme, and 390 px mobile viewport against the live Vite dev server (`http://localhost:5173`) and confirm **0 console errors** and clean visual alignment before reporting.
