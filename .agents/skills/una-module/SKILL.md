---
name: una-module
description: Scaffold and author a custom una-rs module crate (migrations, checked SQL, config, permissions, OpenAPI routes, and guardrails). Use when creating a new site or adding a compiled Rust module to una-rs.
---

# Authoring a Custom `una-rs` Module

## 1. Scaffold First

From an existing site workspace:

```bash
cargo run -p una -- new site ./my-site --with-module notes
# Or add another module inside an existing site workspace:
cargo run -p site -- make module bookmarks
```

For minimal binaries that omit unused built-in feature modules:

- Disable default Cargo features on `una-server` (`default-features = false, features = ["posts", "timeline"]`), or
- Compose at registration time with `una_server::ModuleSet::standard().without("events").with(Arc::new(NotesModule)).build()?`.

## 2. Required Module Structure

Every module implements `una_kernel::Module`:

- `manifest()` declares `name`, `version`, `core: false`, and `depends_on` (for example `&["acl", "identity"]`).
- `register(&self, r: &mut Registrar<'_>)` declares everything statically:
  - Config section: `r.config::<MyConfig>("my_module")` (must derive `Serialize, Deserialize, Default`, never `skip_serializing_if`).
  - Problem codes (for modules outside the core repo): `r.problem_code("my_limit_reached")`.
  - Permissions: `r.permission(PermissionSpec { key: "my_module.create", ... })` (always prefixed with `<module>.`).
  - Routes: `r.routes(api::routes())` using `utoipa_axum::OpenApiRouter`.
- `migrations(&self)` returns `Some(&MIGRATIONS)` (`static MIGRATIONS: Migrator = sqlx::migrate!();`) with a `build.rs` printing `cargo:rerun-if-changed=migrations`.

## 3. Migrations & Checked SQL

- Site module migrations use UTC `YYYYMMDDHHMMSS_<module>_<what>.sql` and **never** hour `00` (hour `00` is reserved for platform migrations).
- Index every foreign key column referencing a table whose rows can be deleted (`foreign_keys_to_deleted_rows_are_indexed`).
- Use `sqlx::query!` / `query_as!` / `query_scalar!`. Never build SQL dynamically except through the visibility predicate builder.
- Prepare offline query metadata against an empty database with `./scripts/sqlx-prepare.sh` and commit `.sqlx/`.

## 4. HTTP & Guardrail Checklist

- Use `Json`, `Query`, `Path`, `Valid` extractors from `una_kernel::http`.
- Every route has `#[utoipa::path]`, `operation_id`, and `tag`. Guest-accessible routes declare `security((), ("session" = []), ("bearer" = []))`.
- Lists accept `PageRequest` and return `Page<T>` (keyset cursor, never offset) and must have a query budget in `site/tests/guardrails.rs`.
- Never use `Option` with `skip_serializing_if`; always serialize empty `Option` fields as `null`.
- Run `cargo run -p site -- routes` to inspect registered routes without a database, and run `cargo test -p site --test guardrails` before shipping.
