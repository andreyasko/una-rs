# Modules outside the tree

A client project adds its own modules to una-rs without forking it. Its
repository is a site: a Cargo workspace with una-rs's crates as
dependencies, its own module crates, and a binary that lists una-rs's
standard modules and then its own. [examples/site](../examples/site) is
one, laid out as a client repository is, and the `site` job in
`.github/workflows/ci.yml` builds, lints and tests it on every change to
una-rs, so a change that would break a site fails there. It also writes a
new site with `una new site` and compiles that against the same checkout.

Two commands write one:

```bash
una new site my-site --with-module bookmarks
una make module job_board
```

The first makes the workspace, with its guardrails test, `.sqlx/` script,
agent skills and `AGENTS.md`. The second, run in the site, adds a module
crate with a migration, checked queries, a permission, a config section, a
part of a member's export and tests, and prints the lines that add it to the site.

To a module that exists, `una make migration`, `make job` and `make event`
add one file each and print what has it used. `una dev` runs the site,
builds it again as its files change (those of a local una-rs checkout too)
and restarts it.

For content of the site's own, `una make kind recipes recipe` writes a module
with a kind: items with a title and rich text, an audience, groups, comments,
reactions, moderation and spam checks, a card in feeds with the triggers that
keep it current, a part of a member's export, both catalogs and tests of the
refused paths. It prints the rest: the crates the workspace still lacks, the
registration, and the list's budget, items and export for the site's
guardrails. Run it with the site's own binary (`cargo run -p site -- make
kind recipes recipe`), which knows the names the site has and refuses them.
The web app has no page for the kind, so nothing links to an item until the
module's `KindSpec::path` names one. It is a start to change: a kind that
needs no code of its own can be a runtime type instead, made in Studio
without a build.

**These need 0.7 or later.** `v0.6.0` has the commands `serve`,
`worker`, `migrate`, `openapi` and `admin`, and no Cargo features on
`una-server`, `ModuleSet`, `una_kernel::http::Ext`, `Registrar::requires` or
`Registrar::profile_type`; `una-fields`, `una-types`, `una-export` and
`una-web` came after it too. `una new site` pins the tag of its own version;
to build against a checkout instead, give it `--una-path ../una-rs` (a
relative path is read from the new site's folder).

## The layout

```
Cargo.toml                 workspace: una-rs's crates, the site's modules
site/src/modules.rs        una_server::standard_modules() and then the site's
site/src/main.rs           una_server::main(Site::new(modules))
site/tests/guardrails.rs   una-rs's guardrails over what the site adds
modules/<name>/            one crate per module, with migrations/ and tests/
.sqlx/                     query data for the site's own checked queries
scripts/sqlx-prepare.sh    writes .sqlx/ from an empty database
```

The binary is a few lines:

```rust
pub fn all() -> Vec<Arc<dyn Module>> {
    let mut modules = una_server::standard_modules();
    modules.push(Arc::new(hello::HelloModule));
    modules
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    una_server::main(una_server::Site::new(site::modules())).await
}
```

It has every command `una` has but `seed` and `import`: `serve`, `worker`,
`migrate` (with `--status` and `--dry-run`), `openapi` and `admin` among
them. A site adds
commands of its own with `Site::with_commands` and a `clap` subcommand
implementing `una_server::Commands`. `seed` and `import` stay in una-rs's own binary:
they need the importer and write the standard modules' tables directly.

A site picks which of una-rs's feature modules it runs, in either of two ways:

- `ModuleSet::standard().without("events").with(...).build()?` leaves a
  module out of the list. It refuses to drop a core module, or one that
  another in the list depends on.
- `default-features = false` on `una-server`, with the features it wants
  (`groups`, `posts`, `discussions`, `timeline`, `invites`, `contact`,
  `files`, `albums`, `events`, `agents`, `messages`, `payments`, `threads`,
  `workspaces`),
  leaves the others out of the binary.

The tables of a module left out still exist: una-rs's migrations are one set,
and create triggers, indexes and pages on them. An admin can also turn a
feature module off while the site runs. On `v0.6.0` that is the only way: a
site there lists every standard module.

## Getting una-rs's crates

At 0.x a site depends on a tag of una-rs's git repository. Every una-rs
crate the site names uses the same source and tag:

```toml
[workspace.dependencies]
una-server = { git = "https://github.com/unacms/una-rs.git", tag = "v0.7.0" }
una-kernel = { git = "https://github.com/unacms/una-rs.git", tag = "v0.7.0" }
# ... una-core, una-identity, una-acl, una-testkit and whatever else it uses
```

The example uses `path = "../../crates/<crate>"` instead, into the checkout
it lives in; the rest of it is the same. A site that runs `cargo deny`
allows the git source in its `deny.toml` (`[sources] allow-git`).

Cargo checks out the whole repository for a git dependency, so una-rs's
migrations (`migrations/`, beside `crates/`) and query data (`.sqlx/` at its
root) are where its crates look for them. A registry would not carry
either inside a crate's package; moving to one means moving both into
`una-db` and each crate, and is left until the crates are published.

## Checked queries in a site's build

una-rs's crates compile their `sqlx::query!` macros from una-rs's `.sqlx/`
whatever database a site's build names. Each of those crates has a
`sqlx.toml`:

```toml
[common]
database-url-var = "SQLX_PLATFORM_DATABASE_URL"
```

so its macros read `SQLX_PLATFORM_DATABASE_URL`, never `DATABASE_URL`. A
site never sets it. With it unset, the macros always use the query data,
found at the workspace root of the checkout cargo made (sqlx looks in
`SQLX_OFFLINE_DIR`, then the crate's own `.sqlx/`, then its workspace
root's). Without this, a site's `DATABASE_URL`, set for its own queries and
tests, would have una-rs's macros describe their queries against the
site's database: one behind una-rs's migrations, or holding rows that plan a
query differently, fails to compile una-rs's crates. The CI job holds it:
it compiles una-rs's crates with `SQLX_OFFLINE=false` and `DATABASE_URL` at
a server that doesn't exist, which a crate reading `DATABASE_URL` would fail
on, and `checked_queries_ignore_a_sites_database_url` in `bin/una` fails
for a crate with checked queries and no such `sqlx.toml`.

The site's own crates read `DATABASE_URL` as usual:

- Builds use the site's `.sqlx/`: `SQLX_OFFLINE=true` in its `.env`, in CI
  and in its Dockerfile, so every build checks the same thing and needs no
  database.
- `scripts/sqlx-prepare.sh` rewrites `.sqlx/` after a checked query
  changes. It creates an empty database, applies una-rs's migrations (found
  beside the `una-db` crate, through `cargo metadata`) and then each
  module's, and runs `cargo sqlx prepare --workspace`. una-rs's crates
  compile from una-rs's data during it, so nothing of theirs lands in the
  site's `.sqlx/`: the example's holds exactly its own six queries.
  `--check` is what CI runs.

In this repository the same variable means a build here compiles from
`.sqlx/` too, even with `DATABASE_URL` in `.env`. `scripts/sqlx-prepare.sh`
sets `SQLX_PLATFORM_DATABASE_URL` to its empty database; set it in `.env`
to have the macros check new queries against a database while writing them.

## A module crate

A module is a crate with a type implementing `una_kernel::Module`, declared
the way modules in this repository are (AGENTS.md): routes with
`#[utoipa::path]`, an `operation_id` and a tag; permissions with
`Registrar::permission`; settings, jobs, events, cron and the rest in
`Module::register`. What a module outside the tree adds:

- **Problem codes.** Each `code` its errors carry is declared with
  `Registrar::problem_code`, and the site's document lists it in
  `ProblemCode`. A test request answered with an undeclared code fails, and
  `Guardrails::problem_codes_are_listed` reads the source for them.
- **Extensions it reads.** What it takes from another module, such as
  `una_acl::Acl`, is declared with `Registrar::requires::<T>()` and taken
  by a handler as `Ext(acl): Ext<Acl>` (`una_kernel::http::Ext`). A site
  whose modules don't register `T` refuses to start, naming the module and
  the type; so does one where two modules have the same method and path.
- **Configuration.** Its section of `una.toml` is a struct with
  `Serialize`, `Deserialize` and `Default`, declared with
  `Registrar::config::<T>("name")` and read with `Config::section`. The
  site's `una.example.toml` lists its keys beside a pointer to una-rs's.
- **Metrics.** `Registrar::metric`, each with its labels and description.
- **Types of profile.** A type's address (`/companies/{id}` and its
  sections) is declared with `Registrar::profile_type`, and its page is a
  layout page with the `identity.profile` block; the site lists its paths
  in `[web] member_routes`. The kind itself is still the platform's
  `profile_kind` enum ([web-member-profiles.md](web-member-profiles.md),
  "Types of profile and their addresses").
- **Messages.** The server refuses to start with a built-in catalog it
  couldn't show as meant, and names the key. Every message must read as
  one an admin could store: a `{` is doubled or opens `{name}` or a
  well-formed plural ("The message format" in
  [api-shared.md](api-shared.md)), so a catalog that has `{0}` or a lone
  `{` in a message stops the binary until it is written `{{`. A plural
  needs a branch for each form its catalog's language uses (`one` and
  `other` in English; `one`, `few`, `many` and `other` in Russian). As
  before, a catalog in another language has only keys and arguments the
  English one has.
- **Catalogs in other languages are offered, not served.** A language a
  module's catalog brings (`r.translations("de", …)`) is known to the
  site and listed in Studio → Languages as built in and off. The site
  serves it once an admin switches it on or makes it the default
  language; until then `GET /i18n/de` is 404 and accounts in German are
  worded in the site's default. 0.6.0 served every catalog's language
  at once, so a site upgrading from it with such a module switches the
  language on once ([upgrade.md](upgrade.md), "From 0.6: catalogs in
  other languages"). A module can't switch a language on for the site:
  which languages a site is in is the site's decision, stored in
  `i18n_languages`. Tests that need the language served insert its row
  (`INSERT INTO i18n_languages (locale, title) VALUES ('de',
  'Deutsch')`, then `app.sync()`).
- **Migrations.** `static MIGRATIONS: Migrator = sqlx::migrate!();` over
  the crate's `migrations/` directory, returned from `Module::migrations`.
  The crate also needs a `build.rs` that prints
  `cargo:rerun-if-changed=migrations`: on stable Rust the macro watches only
  the files that exist when it expands, so a new migration would be left out
  of the binary until some source file changed (`modules/hello/build.rs`).

### Migrations

`migrate`, `--status`, `--dry-run`, `serve --migrate` and the check every
server makes at startup read one migrator: una-rs's migrations and every
listed module's, in one version order, recorded in the one
`_sqlx_migrations` table.

- Name a file `<UTC time>_<module>_<what>.sql`, the time from
  `date -u +%Y%m%d%H%M%S`.
- Never in hour `00`. una-rs numbers its own files by day, hour `00` and a
  running number, so a module's file in that hour could collide with a
  later una-rs file; it is refused at startup.
- A version two sources share stops every command at startup, naming both.
  Once a file is applied anywhere, it is never renamed or edited.
- Create and alter only the module's own tables. A file that changed one of
  una-rs's could conflict with a later una-rs migration, which is applied
  whatever order the two were written in.
- The rules for locks and concurrent index builds are una-rs's
  ([upgrade.md](upgrade.md)): an index on a table that already holds rows
  in production goes in a `-- no-transaction` file of its own.
- A foreign key to a row that can be deleted needs an index leading on its
  column.

### Tests

`una_testkit` runs a module the way a server does. A test database needs
una-rs's migrations and the module's, composed as the server composes
them, in a static:

```rust
static MIGRATOR: LazyLock<Migrator> =
    LazyLock::new(|| una_testkit::migrator(&[Arc::new(HelloModule)]));

#[sqlx::test(migrator = "MIGRATOR")]
async fn members_greet(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(HelloModule)]).await;
    let ana = app.member("ana").await;
    // ...
}
```

`TestApp::new` adds the core modules (system, acl, mail, identity);
`TestApp::with_modules(&pool, site::modules(), ...)` runs the site's whole
list. Cover the denied paths: a guest, a member without the permission, the
wrong owner.

What a test starts from is made through the routes, as a member, and not
with SQL. `item_by` takes a module's own route:

```rust
let greeting = app.item_by(&ana, "/api/v1/hello/greetings").set("body", "Hi");
let greeting = greeting.create().await;
app.delete(&format!("/api/v1/hello/greetings/{greeting}"), &ana.auth).await;
```

`create` panics unless the route answers `201` with an `id`, saying what it
answered instead, and gives that id and the body. `create_many(3)` makes
three, and `attempt` gives whatever was answered, for the denied paths. The
platform's kinds have names of their own when their modules are in the app,
each valid as it starts: `app.post_by(&ana)`, `group_by`, `event_by`,
`comment_by(&bob, &post)`, and `app.join(&bob, &group)`. A setter says what
matters to the test, as
`app.post_by(&ana).title("Tides").in_group(&group).with_cover()` does. A
member's quotas hold, such as 10 groups a day.

What waits, expires or resets is tested by letting time pass, not by
back-dating rows:

```rust
app.travel(Duration::from_hours(2)).await;
app.kernel.run_pending().await.unwrap();
```

`TestApp::travel` moves the app's clock and the database's `now()` together,
so delayed jobs come due, quotas reset, and terms and sessions end; it queues
each cron entry that came due, once. Two travels add up, and there is no way
back. End transactions before the first one. Take a time to wait for from
`app.clock.database_now()`, since `app.clock.now()` stands weeks away from
the database's time until the first travel. For a module's own code to
follow, it says `now()` in SQL, not `CURRENT_DATE`, `CURRENT_TIMESTAMP` or
`LOCALTIMESTAMP`, and in Rust compares what the database stamped with
`state.clock().database_now()`, not `Utc::now()`. Column defaults follow
however they say it. A view, a `CHECK` constraint, a row policy, a trigger's
`WHEN` and a function whose body isn't in quotes keep the real time: Postgres
bound their `now()` when the migration made them.

What a module calls out to is stood in for by a server on this machine:

```rust
let shop = una_testkit::fake_http().await;
shop.stub(Method::GET, "/items/{id}", Answer::json(json!({ "price": 5 })));
// ... the module, set up with `shop.base()` as the shop's address, calls it ...
let asked = shop.assert_called(Method::GET, "/items/{id}");
assert_eq!(asked.header("authorization"), Some("Bearer key"));
```

`stub_each` answers with several in turn and `stub_with` with what a closure
makes of the request; `Answer::delay` and `Answer::dropped` are for what
happens when the other side is slow or gone. A request nothing was stubbed
for is answered `501` and fails the test when the server is dropped, so keep
it until the calls are made. `una_kernel::outbound` refuses this machine's
addresses here too: the module's own setting for private networks, off by
default, is what a test turns on.

## The guardrails

`una_testkit::guardrails` holds the checks this repository runs over its
own modules (`bin/una/tests/guardrails.rs`), for a site to run over what it
adds. `Guardrails::added(&site::modules(), &una_server::standard_modules())`
checks only the operations the site's modules add: una-rs's are checked in
una-rs, with the budgets and exceptions kept there.

| Check | What it holds |
|---|---|
| `list_routes_have_budgets` | every list route (answering `Page<T>`) has a query budget |
| `budgets_hold` | each page costs a fixed number of queries, with the caches on and off |
| `bare_arrays_are_short_lists` | a GET answering a bare array is a known short list |
| `documented_security_holds` | a guest gets `401` from exactly the routes documented as needing a session |
| `deprecations_give_notice` | a deprecated route carries its dates, six months apart |
| `problem_codes_are_listed` | every literal problem code in the source is in the document |
| `options_are_always_sent` | no `Option` field of a documented type skips serializing |
| `kept_cards_have_triggers` | every cacheable card source's table has the triggers that keep its cards current |
| `foreign_keys_are_indexed` | every foreign key has an index, una-rs's own exceptions allowed |
| `erasure_is_declared` | every column that refers to an account or a profile says what becomes of it when that is deleted: their rows stay, so no `ON DELETE` runs |
| `workspaces_are_declared` | every table says which workspace its rows are in, by the column that leads there, or why they are in none ([workspaces.md](workspaces.md)) |
| `export_is_declared` | every such column, and the table of every content kind, says which part of a member's export (`una_identity::export::ExportSource`) has its rows, or why none does |

[examples/site/site/tests/guardrails.rs](../examples/site/site/tests/guardrails.rs)
runs every one. The budgets count statements as sqlx logs them on the
test's own thread, so the test database's server needs no extension, and
what else runs on it changes no count.

## The site's document and clients

The site's API document is its own: una-rs's routes and the site's.
`cargo run -p site -- openapi --out openapi.json` writes it; generate client
types from that file (for TypeScript, `openapi-typescript openapi.json`).
una-rs's `una-rs-client` package, `api/breaking.mjs` and the Swift and
Kotlin builds read una-rs's `openapi.json` only, so a site with routes of
its own runs its client generation and breaking-change check itself. How a
site forks NEO and its client package is in
[neo/README.md](../neo/README.md#forks-of-una-rs-neo); the mirror it
describes doesn't exist yet.

## What una-rs promises a site at 0.x

- The supported crates are `una-core`, `una-db`, `una-kernel`, `una-api`,
  `una-acl`, `una-admin`, `una-identity`, `una-graph`, `una-content`,
  `una-social`, `una-media`, `una-notify`, `una-realtime`, `una-search`,
  `una-layout`, `una-mail`, `una-fields`, `una-types`, `una-export`,
  `una-web`, `una-testkit` and `una-server`. The feature
  modules (posts, groups, events and the rest) can be depended on, but
  their Rust API is not promised.
- Every crate shares one version, so a site pins a single tag.
- While the version is 0.x, a minor release may change the Rust API a site
  builds against. The HTTP API follows [api-versioning.md](api-versioning.md)
  and [api-changelog.md](api-changelog.md); a list of Rust API changes per
  release is proposed, not yet kept.
- A site upgrades by moving its tag, running `cargo update`,
  `scripts/sqlx-prepare.sh` and its tests, then `migrate` as for any
  una-rs release. `skills sync` then brings the site's agent skills
  (`.agents/skills/`) and una-rs's part of its `AGENTS.md` to that
  version, and `docs upgrade` prints what the release asks for.
