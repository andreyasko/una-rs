# Parity with UNA

How una-rs is checked against the PHP UNA it replaces.

- **Data:** `crates/una-importer/tests/import.rs` imports a real UNA
  database and checks that every row was imported or skipped for a stated
  reason, that importing again changes nothing, and that guests see exactly
  the posts UNA's guests could see. Point it at the UNA docker stack:

  ```bash
  UNA_IMPORT_SOURCE=mysql://una:una@localhost:3306/una cargo test -p una-importer
  ```

- **Behavior:** each milestone's tests cover UNA's rules for that module,
  including who may see and do what. Where una-rs deliberately differs,
  [EXPECTED_DIFFS.md](EXPECTED_DIFFS.md) says how and why.

- **Looks:** `parity/visual` screenshots the same pages on a stock UNA and
  on una-rs's NEO at phone and desktop sizes, as a guest or signed in, and
  writes a side-by-side report to `parity/visual/out/<guest|member>/index.html`.
  The pages, and what to click open (the Plus and account menus), are in
  `pages.json`. Run it after changing what people see:

  ```bash
  cd parity/visual && npm install && npx playwright install chromium
  node compare.mjs
  VISUAL_UNA_LOGIN=… VISUAL_UNA_PASSWORD=… VISUAL_RS_EMAIL=… VISUAL_RS_PASSWORD=… node compare.mjs --member
  ```

  `UNA_BASE` (default `http://localhost:8190`, the stock install) and
  `RS_BASE` (default `http://localhost:3010`, NEO on the local una-rs) pick
  the sites; `--only=posts,groups` some pages. Credentials come only from
  the environment.

Still to do: comparing what each viewer sees through `api.php` and
`/api/v1` for seeded scenarios. It needs the NEO adapter (M9), which maps
UNA's page responses onto the new API.
