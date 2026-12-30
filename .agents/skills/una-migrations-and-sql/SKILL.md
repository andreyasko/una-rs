---
name: una-migrations-and-sql
description: Write una-rs migrations that are safe on a live database, and SQL checked at compile time with sqlx, then refresh .sqlx. Use when adding a table, column, index or query, or when a build says query data is missing.
---

# Migrations and Checked SQL

`una` below is `cargo run -p site --` in a site and `cargo run -p una --` in una-rs. The reasons are in `una docs upgrade`.

## 1. Where a Migration Goes

| | In a site's module | In una-rs |
|---|---|---|
| Directory | the crate's own `migrations/` | the shared `migrations/` |
| Name | `<UTC time>_<module>_<what>.sql`, from `date -u +%Y%m%d%H%M%S` | the day, `00`, then the next running number: `20261115000226_<module>_<what>.sql` |
| Hour `00` | never: it is the platform's | always |
| May alter | only that module's tables | any table |

- `una make migration <module> <what>` makes the file with the right directory and version, and `--index "<table> (<columns>)"` a complete concurrent index build. The file refuses to run until its change is written.
- Never edit or rename a file that has been applied anywhere. `una dev` applies a new file as soon as it's saved, so write it whole, or leave the generated refusal in until it is. Nothing creates or alters tables at runtime.
- A module outside una-rs embeds its directory with `sqlx::migrate!()`, returns it from `Module::migrations`, and has a `build.rs` printing `cargo:rerun-if-changed=migrations`; without that a new file is left out of the binary.
- All sources are applied in one version order and recorded in one `_sqlx_migrations` table. A version two sources share, or a module's in hour `00`, stops every command at startup, naming the module.
- una-rs's own files stay one set, since many of them change other modules' tables.
- Servers refuse to start with pending migrations. `una migrate --dry-run` prints what would run, and `una migrate --status` exits non-zero when anything is pending.

## 2. Safe on a Live Database

- A migration runs in a transaction and gives up on a lock after `database.migrate_lock_timeout_ms`, changing nothing. Keep what one file locks small.
- An index on a table that already holds rows in production is built alone, in a file whose first line is `-- no-transaction` and whose only statement is the build:

  ```sql
  -- no-transaction
  CREATE INDEX CONCURRENTLY IF NOT EXISTS notes_author_created ON notes (author_id, created_at);
  ```

- Every foreign key to a row that can be deleted has an index leading on its column (full, or `WHERE <column> IS NOT NULL`). Without one, deleting the row reads the whole referencing table.
- Caches learn of changes from triggers, not from code. A row that is cached needs its trigger in the same migration that adds the table.

## 3. Checked Queries

- Use `sqlx::query!`, `query_as!` or `query_scalar!`. SQL is built from strings only in the visibility predicate builder, and every value is bound there too. In una-rs the importer's MariaDB queries and `una seed` are the two exceptions, static strings with bound values.
- Lists use a keyset cursor (`PageRequest`, `Page::from_overfetch`), never `OFFSET`. Related rows load with one query per kind.
- Reads use `state.db().ro()`, writes `state.db().rw()`. In a write or a job `ro()` is already the primary, so don't call `reading_primary`.
- `LISTEN` uses `Db::listener_pool()`. Anything else that holds a session, such as a session advisory lock, uses `Db::direct()`: the shared pools may go through a pooler in transaction mode.
- After changing a query or a migration, run `scripts/sqlx-prepare.sh` and commit `.sqlx/`. It prepares against an empty database, as CI does, because a database with rows can plan a query differently and give other nullability. It needs `sqlx-cli` 0.9.

## 4. Which Database a Build Reads

una-rs's crates compile from una-rs's own `.sqlx/`, whatever `DATABASE_URL` says: each has a `sqlx.toml` naming `SQLX_PLATFORM_DATABASE_URL`. A site never sets that variable; its own crates read `DATABASE_URL` or, with `SQLX_OFFLINE=true`, its `.sqlx/`. A new una-rs crate with checked queries needs the same `sqlx.toml` (`checked_queries_ignore_a_sites_database_url` fails otherwise).
