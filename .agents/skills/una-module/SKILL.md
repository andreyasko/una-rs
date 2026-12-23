---
name: una-module
description: Scaffold and author a custom una-rs module crate (migrations, checked SQL, config, permissions, OpenAPI routes, and guardrails). Use when creating a new site or adding a compiled Rust module to una-rs.
---

# Authoring a Custom `una-rs` Module

## 1. Scaffold First

From a una-rs checkout, start a site; inside a site, add a module:

```bash
cargo run -p una -- new site ./my-site --with-module notes
```

```bash
cargo run -p site -- make module bookmarks
```

In a site, `una <command>` in these skills is `cargo run -p site -- <command>`; in una-rs it is `cargo run -p una -- <command>`.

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
  - Each extension of another module that it reads: `r.requires::<una_acl::Acl>()` (section 4).
  - Pieces for registries other modules provide (a card source, moderation hooks, a sync source, a dashboard tile): `Registrar::install`, never an extension that returns a marker type. The registry is an extension too, so declare it.
  - Metrics: `Registrar::metric`, named `<module>_…`; gauges read on an interval are set in `Registrar::gauges`. A cache is a `una_kernel::IdCache` with a name, or counts with `una_kernel::cache::CacheMetrics`.
- Nothing is loaded by name at runtime. In una-rs a module is also listed in `una_server::standard_modules` (`crates/una-server/src/modules.rs`); a site lists its own in `site/src/modules.rs` and adds commands with `Site::with_commands`.
- `migrations(&self)` returns `Some(&MIGRATIONS)` (`static MIGRATIONS: Migrator = sqlx::migrate!();`) with a `build.rs` printing `cargo:rerun-if-changed=migrations`.

## 3. HTTP

- Use the `Json`, `Query` and `Path` extractors from `una_kernel::http`, so their rejections are problem documents too.
- A body with rules that need only the body implements `una_core::Validate` and is taken as `Valid<T>`, which answers `422 invalid_input` with every failed field before the handler runs. `Checked` carries what checking made, such as sanitized text. Rules that need the database, settings, the clock or the viewer stay in the handler or its service.
- Every route has `#[utoipa::path]`, an `operation_id` and a `tag`. One guests may call declares `security((), ("session" = []), ("bearer" = []))`; every other requires a session.
- Paths in the document are relative to its `servers` (`/api/v1`). `una_api::spec` adds security, problem responses, `Idempotency-Key`, `If-None-Match`/`ETag` and `Retry-After` to every route, so don't repeat them.
- Services return `una_core::Result` and handlers `ApiResult<T>`; `?` converts between them. Errors carry a stable `code` and no translated prose. A code of your own is declared with `Registrar::problem_code`; in una-rs it goes in `una_api::PROBLEM_CODES`. The document publishes both as `ProblemCode`.
- Mutations use POST, PUT, PATCH or DELETE, never GET. Every signed-in write honours `Idempotency-Key` already.
- Lists take `PageRequest` and return `Page<T>` (a keyset cursor, never an offset) and have a query budget.
- An `Option` field is always sent, as `null` when empty: no `skip_serializing_if`, except for empty lists and defaults. A `PATCH` field that can be cleared uses `#[serde(default, deserialize_with = "una_core::nullable")]`.
- A unique violation becomes a conflict with `Error::taken(e, "slug_taken")`. Email addresses are checked with `una_identity::validate_email`.
- No HTML in JSON, except sanitized rich text in fields named `*_html`.
- IDs are `una_core::Id`, sent as JSON strings and made with `state.new_id()?`. It can fail with `ids_unavailable` (503), so don't `unwrap` it outside tests.

### Changing a Route Clients Use

- Deprecate a route in its `#[utoipa::path]` with `extensions(("x-una-deprecation" = json!({ "deprecated": "<date>", "sunset": "<date>", "link": "<changelog entry>" })))`, never with Rust's `#[deprecated]`: `deprecated: true` and the `Deprecation`, `Sunset` and `Link` headers are made from it. The dates are at least six months apart. After the sunset, take the handler out of `routes!` and mount `una_kernel::http::gone` at its path for a release.
- In una-rs, a change that breaks a client of the last tagged release (a removed route, field, enum value or union member, a retyped field, a new required request field) needs a `- **Breaking` bullet in `docs/api-changelog.md` naming it in backticks after `Allows:`. `node api/breaking.mjs` fails otherwise and prints the bullet to add.

## 4. What It Takes from Other Modules

A module shares a service or a registry as an extension (`Registrar::extension`), found by its type. Declare each one of another module's that you read, so a set of modules that lacks it refuses to start instead of failing on the request that needs it:

```rust
fn register(&self, r: &mut Registrar<'_>) {
    r.requires::<una_acl::Acl>();
    // ...
}
```

- A handler takes it as an argument, `Ext(acl): Ext<una_acl::Acl>` (`una_kernel::http::Ext`). Services, jobs and `Registrar::install` have the state and use `state.ext::<T>()`.
- When the module that registers `T` isn't core, `depends_on` must lead to it, directly or through another module. Whichever it is, it must be listed earlier.
- What the module can do without is read with `state.try_ext::<T>()`, which answers an `Option`, and isn't declared.
- An extension of the module's own is read the same ways and isn't declared.
- An undeclared read is a fault startup can't see. In una-rs `bin/una/tests/wiring.rs` fails for one; in a site, look for each `Ext<` and `.ext::<` yourself.
- Startup also refuses two modules with the same method and path, or with one path whose parameters are named differently (`/notes/{id}` and `/notes/{slug}`).

## 5. The Rest

- Tables and queries: `una-migrations-and-sql`. Who may do what: `una-permissions`. Options and words: `una-configuration`. Work after the request: `una-jobs-and-workflows`. Changes other modules or clients react to: `una-sync-and-events`. Posts, listings and feed cards: `una-content-kind`.
- How the code reads (short handlers, inputs that check themselves, comments that say why) is in `una docs code-style`.
- Before shipping: `una routes` shows what is registered without a database, and `cargo test -p site --test guardrails` holds the budgets and the contract (`una-testing`).
