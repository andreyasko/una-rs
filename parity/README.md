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

Still to do: comparing what each viewer sees through `api.php` and
`/api/v1` for seeded scenarios. It needs the NEO adapter (M9), which maps
UNA's page responses onto the new API.
