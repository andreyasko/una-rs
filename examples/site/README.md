# Example site

A site built on una-rs the way a client project builds one: una-rs's
standard modules and one of its own, `hello`, a guestbook. It is its own
Cargo workspace with its own lockfile and query data, and una-rs's CI builds
and tests it on every change. `una new site` writes a repository with the same
layout. [docs/modules-outside-the-tree.md](../../docs/modules-outside-the-tree.md)
in una-rs explains each piece.

```
Cargo.toml              the workspace: una-rs's crates and the site's modules
site/src/modules.rs     una-rs's standard modules and then the site's own
site/src/main.rs        una_server::main over that list
site/tests/guardrails.rs  una-rs's guardrails over what the site adds
modules/hello/          a module: routes, a migration, a config section,
                        a permission, a problem code and its tests
.sqlx/                  query data for the site's own checked queries
scripts/sqlx-prepare.sh writes .sqlx/ from an empty database
una.example.toml        the site's own sections of una.toml
Dockerfile              the site's server image
```

## Running it

Postgres from una-rs's `docker-compose.yml` is enough:

```bash
cp .env.example .env
cargo test
cargo run -p site -- migrate
cargo run -p site -- serve
```

`site` has every command `una` has (`serve`, `worker`, `migrate`,
`openapi`, `admin`) over the site's modules. `una seed` and `una import`
need the importer and write the standard modules' tables directly, so they
belong to una-rs's own binary.

## In a repository of its own

Copy this directory, then point the una-rs crates in `Cargo.toml` at a tag
instead of this checkout. Each `path = "../../crates/<crate>"` becomes the
same git source and tag:

```toml
una-server = { git = "https://github.com/andreyasko/una-rs.git", tag = "v0.6.0" }
```

and `cargo update` writes the lockfile. Nothing else changes:
una-rs's crates compile from una-rs's own `.sqlx/` inside the checkout cargo
makes. Build the image from the repository's root with
`docker build --build-arg SITE=. .` (and `--ssh default` if the git source is
an `ssh://` one).

`v0.6.0` doesn't have everything this copy uses or names: the `new`, `make`,
`dev`, `routes`, `skills` and `docs` commands and `una_kernel::http::Ext` come
with the release after it.
[docs/modules-outside-the-tree.md](../../docs/modules-outside-the-tree.md)
lists what else.

## After changing things

| Changed | Run |
|---|---|
| A checked query in a site module | `scripts/sqlx-prepare.sh` (needs `sqlx-cli` 0.9), commit `.sqlx/` |
| A route or schema | `cargo run -p site -- openapi --out openapi.json`, then generate clients from it |
| A migration | a new file in the module's `migrations/`, named with `date -u +%Y%m%d%H%M%S`, never in hour 00 |
| una-rs's tag | `cargo update`, `scripts/sqlx-prepare.sh`, `cargo test`, `cargo run -p site -- skills sync` |

That last command writes una-rs's agent skills and its rules in `AGENTS.md`
for the version the site pins. This copy has none, since una-rs's own are
two directories up; a site made with `una new site` starts with them.
