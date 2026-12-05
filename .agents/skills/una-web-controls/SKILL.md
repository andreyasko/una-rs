---
name: una-web-controls
description: Build and verify Solid 2 UI screens in web/ following controls.css, the unified sizing grid, @ui-sdk/solid boundaries, view transitions, and pre-PR live visual verification.
---

# Building UI in `web/`

## 1. Controls, Sizing & CSP

- Draw every button, icon button, input, switch, and chip using `web/src/ui/controls.css` (`button` with `primary` / `ghost` / `danger` / `link`, `mini` / `small` / `large` / `xlarge`, `icon`; `chip`; `ui-input`). Raw `<button>` or `<input>` styling outside `web/src/ui/` fails `npm run check-build`.
- Zero inline `style=` attributes (enforced by CSP and `npm run check-build`).
- Follow the unified sizing tokens in `web/src/styles/tokens.css`:
  - Standard (touch-safe default): `28 / 36 / 44 / 52 / 60 px` controls (`mini` / `small` / regular / `large` / `xlarge`), `--avatar-*` tokens (`20–320 px`), 16 px inputs.
  - Compact (`data-density="compact"` under `@media (pointer: fine)`): `24 / 32 / 40 / 48 / 56 px` controls, 14 px body, 12 px minimum floor.
- Keep first-load JS under the 50 KB budget (`npm run budget`): only `web/src/ui/` imports `@ui-sdk/*`, and guest SSR + first-load bundles carry zero `@ui-sdk/*` or Studio bytes.

## 2. Solid 2 Dev-Mode & Dialog Rules

- **Never read a reactive prop inside a `ref={el => ...}` callback.** Solid 2 dev mode throws `PRIMITIVE_IN_EFFECT_CALLBACK` when a lazy prop memo is created inside `runRefCallback`. Evaluate initial values in the component body via `const val = createMemo(() => props.value ?? ''); const initial = untrack(val);`.
- **Keep `<FormDialog>` / `<Prompt>` continuously mounted** with reactive `open={...}` rather than wrapping them inside `<Show>`.
- Use `noValidate` + inline `field-error` + `focusInvalid(ui)` on dialog forms so native validation tooltips never clip inside scrolling dialogs.
- Use shared Studio layout classes in `web/src/studio/studio.css`: `.row-between`, `.jobs-filters`, `.two-col`, `.audit-list`, `.audit-item`, `.type-section-title`, `.rev-digest`.

## 3. Translations & Verification

- Every key added to `crates/una-web/i18n/en.json` needs a matching natural Russian entry in `crates/una-web/i18n/ru.json` (with all 4 plural forms `one`, `few`, `many`, `other` when pluralized; verified by `cargo test -p una --test russian`).
- Before opening a PR, run:
  ```bash
  cd web && npm run typecheck && npm run build && npm run check-build && npm run budget && npm test
  cd web && E2E_ONLY=smoke scripts/e2e-server.sh
  ```
- Exercise every new button, dialog, validation path, Dark/Light theme, and 390 px mobile viewport against the live Vite dev server (`http://localhost:5173`) and confirm **0 console errors** and clean visual alignment before reporting.
