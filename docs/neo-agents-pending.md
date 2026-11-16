# Pending changes to neo/AGENTS.md

`neo/AGENTS.md` still describes NEO in UNA. Another session has
uncommitted changes to it, so these edits wait until that work lands.
Apply them, then delete this file.

- **Line 3, the banner:** "**This is una-rs NEO**: the copy of NEO in the
  una-rs repository (`neo/`), imported from UNA's `neo/` with its history and
  reshaped for una-rs's API since (milestone M11 in una-rs's
  `docs/rewrite-plan.md`). Studio, the admin app, is `apps/studio`. Never push
  to unacms/UNA or unacms/neo; nothing from una-rs goes there. Changes from
  NEO in UNA are taken as patches limited to `neo/` (last UNA commit taken:
  `<UNA commit>`); `git subtree pull` no longer applies."
- **Line 7:** "Paths are relative to the NEO root: `neo/` in una-rs, or the
  repository root in the mirror and its forks."
- **The table at lines 11-16**, columns "una-rs NEO | Client fork":
  repository `neo/` in una-rs | a fork of the mirror (address not decided);
  how to tell: the folder above holds `Cargo.toml`, `crates/` and
  `openapi.json` | `apps/` and `packages/` at the root; what you change:
  anything under `neo/` | only `customization/`; where it lands: a PR to
  una-rs | the fork's branches. Line 18: "make it in una-rs, then sync it
  into the fork".
- **Lines 20-25, retitled "una-rs NEO workflow":** one change can alter a
  route, regenerate `packages/una-rs-client` and update the NEO and Studio
  code that calls it; the mirror is a one-way `git subtree split
  --prefix=neo` push, never committed to; run `node
  scripts/check-standalone.mjs` after changing relative paths, Dockerfiles,
  install scripts or the client's document default; `yarn typecheck` and
  `yarn lint` add no new errors; CI is una-rs's `.github/workflows/neo.yml`
  (tests and client checks block; build, translations and image are
  advisory), and the "NEO lint and typecheck" job named there doesn't exist
  in una-rs.
- **Line 42, fork rule 4:** sync from the mirror's `main`; forks of
  unacms/neo fork the mirror once and copy their `customization/` over; use
  the workspace client and don't regenerate it; check it against a server
  with `UNA_RS_OPENAPI=https://<server>/api/v1/openapi.json yarn workspace
  una-rs-client check-generated`.
- **Line 79:** add `test.js` and `check-standalone.mjs` to the `scripts/`
  list.
- **Line 87:** "`yarn.lock` is committed (NEO in UNA leaves it out); CI and
  `deploy/railway.Dockerfile` install with `--frozen-lockfile`. Commit the
  lockfile `yarn` writes with any range change."
- **Lines 292 and 297:** "compared with una-rs `main`" in place of
  `master`, and "una-rs NEO:" in place of "Upstream:".
