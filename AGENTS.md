# Notes for coding agents

una-rs is a Rust rewrite of the UNA PHP server. The PHP code lives in a separate checkout (`../UNA`) and is a reference for behavior only: port what it does, not how it does it. Read [docs/rewrite-plan.md](docs/rewrite-plan.md) before starting a milestone.

## Architecture rules

- **Modules are crates.** A module implements `una_kernel::Module` and is listed in `bin/una/src/modules.rs`. Routes, jobs, event subscribers, cron entries, settings and translations are all declared in `Module::register`. Nothing is loaded by name at runtime.
- **Identity is explicit.** Handlers and services take the viewer and state as arguments. Don't add globals or thread-locals.
- **SQL is static and checked.** Use `sqlx::query!` / `query_as!` / `query_scalar!`. Build SQL from strings only for the visibility predicate builder, and bind every value there too. The two exceptions are the importer's queries against UNA's MariaDB, whose schema isn't available to check against, and `una seed`'s statements, which use a session-local helper function; both use static strings with bound values. After changing a checked query, run `cargo sqlx prepare --workspace -- --all-targets` and commit `.sqlx/`.
- **Migrations are files.** Add them to `migrations/` as `YYYYMMDDHHMMSS_<module>_<what>.sql` and never edit one that has been applied anywhere. Nothing creates or alters tables at runtime. Servers refuse to start with pending migrations.
- **Side effects go through the outbox.** A change that other modules react to calls `una_kernel::publish` inside its own transaction. Subscribers run as retried jobs and must be idempotent; deduplicate with `Envelope::id`. Subscribers react to events; they don't veto or rewrite the change.
- **Jobs are idempotent.** Delivery is at least once. Prefix job kinds and event types with the module name, for example `posts.publish_scheduled`.
- **Settings are typed.** Implement `SettingsGroup` with defaults and `validate`. Read with `state.settings().get::<T>()`, which never touches the database.
- **Errors.** Services return `una_core::Result`. Handlers return `ApiResult<T>`, and errors render as RFC 9457 problem documents with a stable `code`. Internal error details are logged, never sent to clients. The server never sends translated prose: clients localize from `code`.
- **HTTP.**
  - Use the `Json`, `Query` and `Path` extractors from `una_kernel::http` so their rejections render as problems too.
  - Every route needs `#[utoipa::path]`, an `operation_id` and a tag.
  - Mutations use POST, PUT, PATCH or DELETE, never GET.
  - Lists take `PageRequest` and return `Page<T>`: a keyset cursor, never an offset.
- **Who's asking.** Take `una_identity::Viewer` (signed in) or `MaybeViewer` (guests too) as a handler argument. Check permissions with `state.ext::<una_acl::Acl>().check(&viewer.roles, PERMISSION)`, or `consume` when the permission has a quota. Declare permissions with `Registrar::permission`.
- **IDs** are `una_core::Id`: time-ordered, generated with `state.new_id()`, sent as JSON strings.
- **No HTML in JSON** except sanitized rich text in fields named `*_html`.

## Clients

`neo/` is a yarn workspace with NEO (web and native) and Studio (`neo/apps/studio`). It has its own notes in `neo/AGENTS.md`. After changing routes or schemas, regenerate `openapi.json` and then the client types with `yarn workspace una-rs-client generate` from `neo/`. Admin writes call `una_admin::require_admin_change`, which needs a recent `POST /me/confirm`; tests confirm with `TestApp::confirm`.

## Commands

The toolchain is installed via Homebrew's keg-only rustup. Put it on `PATH` first:

```bash
export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH
```

```bash
docker compose up -d --wait
```

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo run -p una -- openapi
```

Tests use `#[sqlx::test(migrator = "una_db::MIGRATOR")]` against the compose Postgres on port 55432. `DATABASE_URL` comes from `.env`, which is a copy of `.env.example`. Prefer `Kernel::run_pending()` over sleeping when a test needs background jobs to finish.

## Before committing

- `cargo fmt --all`, clippy with `-D warnings`, and `cargo test --workspace` all pass.
- `.sqlx/` and `openapi.json` are regenerated if queries or routes changed.
- New behavior has tests, including the denied paths (guest, non-member, wrong owner).
- Review the change for security issues (authorization on every write, no data in logs, input bounds) and for performance problems (no queries in loops, every list bounded and indexed).
