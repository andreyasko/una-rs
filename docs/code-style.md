# Code style: keeping the code clean

How code in una-rs should read, beyond what `rustfmt` and clippy hold. The
architecture rules are in [AGENTS.md](../AGENTS.md); this file is about the
shape of a function, a handler, a test and a comment. Written 2 December
2026 from the Laravel Rust docs (laravel.com/rust/docs: routing,
validation, authorization, errors, testing, structure, configuration) and
from measuring this repository the same day.

## Already ours, keep it

- One error type with stable codes (`una_core::Error` into `ApiError`),
  internal details logged once at the boundary and never sent. Laravel Rust
  does the same with `#[status(409)]` on error types.
- Identity and state as arguments, never globals.
- Constants, not strings, for permissions, job kinds and settings.
- Operation names from a small set of verbs: `list` (76), `get` (48),
  `delete` (32), `update` (27), `create` (22), then named actions (`set`,
  `revoke`, `resolve`). Keep it: a new route uses one of these verbs, or
  names the action as Laravel's `index`/`show`/`store`/`update`/`destroy`
  do.
- Test names as sentences about behavior:
  `deleting_a_profile_with_its_content_erases_what_it_wrote`. Laravel's
  read the same (`only_the_author_may_update_a_post`).

## The rules

### A handler is a short list of steps

Take what was asked, check it, change it, answer. A handler that needs more
than about 40 lines is missing a service function or an input type.
Laravel Rust's handlers are usually three to six lines, because
validation, permission checks and loading the row happen before the body
runs.

Today: `create_post` (`modules/posts/src/api.rs`) is about 110 lines of
checks, a quota, a transaction and inserts, and 128 functions are over 100
lines, 81 of them outside the importer (`list_people` 406). Split by what
each part is for, not by line count.

### Inputs check themselves

A request body with rules implements `una_core::Validate`, and the
handler takes it as `una_kernel::http::Valid<T>`, which answers
`422 invalid_input` with every failed field before the handler runs.
`Validate::Checked` is what checking made: `posts`' `NewPost` becomes a
`CheckedPost` holding its sanitized text, so the handler never sanitizes
again. Rules that need the database, settings, the clock or the viewer (a
category that exists, a quota, a time in the future) stay in the handler
or its service. Laravel Rust: "Your handler only receives the struct once
the input passes every rule."

An impl gathers its failures with `una_core::validate::Checks`
(`fail_if`, `take` for a part that makes something, `finish`), so one
answer names every failed field, a nested poll's included
(`una_social::poll_errors`). The field names and codes are the ones the
handler used to send.

Some bodies keep their checks in the handler on purpose:

- **Their errors share one list with settings or registry checks.**
  Examples: profile fields, a push provider, custom fields and field
  lists (labels in the site's languages), agents and their providers
  (config), a member role's changes (its key decides what may be turned
  off). Moving half would split one 422 into two.
- **A gate must come first.** Sign-up, changing an email address,
  invite requests, OAuth authorization and elevation answer their gate
  (a closed site, a password confirmation, a rate limit) before
  anything about the body.
- **A PATCH checks the stored row merged with the change.** That needs
  the database.
- **The checks are shared with the importer or the WebSocket.** Pages,
  menus and the sync request.

A body on `Valid<T>` answers 422 before the handler's 403 or 404, as for
new posts, so a test of a denied path sends a valid body.

### Load what the viewer may see in one call

The pattern "load the item, check the viewer may see it, else 404" is one
helper or extractor per kind, not repeated lines. `kind::visible` is that
helper; a handler that reads an item starts with it, and one that edits
calls `require_edit`. No handler checks visibility in its own way.

### `?` converts errors

`?` already turns `sqlx::Error`, `anyhow::Error` and `una_core::Error` into
`ApiError`, and `sqlx::Error` into `una_core::Error`; `anyhow` keeps a pool
timeout as `overloaded` too. Write `.await?`, not
`.await.map_err(Error::from)?` (703 were taken out on 2 December). Keep
`map_err` only where it changes the error (a unique violation into
`Error::taken(e, "slug_taken")`).

### Many arguments mean a missing type

A function with more than seven arguments takes a struct named for what it
carries, as `kind::Requested` and `NewContent` do. Usually the struct is a
group of arguments that travel together, which the code had no name for:
- `kind::NewItem` is the item a spam and review check reads;
- groups' `StaffAction` is what staff did and to whom;
- layout's `Filling` is what every block of one page is filled for;
- the importer's `Lookup` is what it reads UNA's pages with.

The one `#[allow(clippy::too_many_arguments)]` left is sync-ffi's
`enqueue`. Swift and Kotlin call it with named arguments, and a record
would be built for that one call. Don't add another.

### Say durations in their unit

Laravel Rust writes `delay(10.minutes())`. We write a duration in the
largest whole unit std has: `Duration::from_hours(24)`, not
`from_secs(86_400)`; `from_mins(15)`, not `from_secs(900)`; `from_secs(2)`,
not `from_millis(2_000)`.

We use std's constructors rather than an extension trait like
`5.minutes()` because they are `const`, and a quarter of our durations
are consts (`const CODE_TTL: Duration = Duration::from_mins(10)`). That
keeps one way to write a duration everywhere. Days are
`from_hours(24 * n)` until `from_days` is stable.

Config keys keep plain numbers with the unit in their name (`_ms`,
`_seconds`), and their durations are made with the matching constructor.
`code_shape_holds` refuses a literal `from_secs` or `from_millis` that is
a whole number of a larger unit.

### Secrets by type

A password, token or key held in memory is a type that neither prints nor
serializes (Laravel Rust's `PasswordHash` doesn't implement `Serialize`, so
a model holding one compiles only when the field is skipped). Today the
only such type is `Secret` in `una-identity/src/external/config.rs`, which
hides itself from `Debug`; move it to `una-core`, without `Serialize`, and
use it for every secret instead of a bare `String` on something that
derives `Debug` or `Serialize`.

### Tests show their data

One behavior a test, named as a sentence. Data comes from `TestApp`
helpers (`member`, and the builders planned in D4), not from SQL written in
the test, so the test shows what it relies on. Assert the ids the API
returned, never fixed ones. The denied paths (guest, non-member, wrong
owner) are tests of their own.

Assert on answers with `Reply`'s assertions, which name the body when they
fail: `assert_problem(StatusCode::FORBIDDEN, "permission_denied")`,
`assert_ok()`, `assert_status`, `assert_page_len(n)` and `json::<T>()`.
Read what a request left for others by type rather than with SQL:
`app.published::<E>()` for events, `app.queued::<J>()` and `app.dead::<J>()`
for jobs, and `app.notified(profile, kind)` for notifications.

### Comments say why

A comment explains a reason the code can't show: a constraint, a race, a
choice against the obvious one. It never narrates what the next line does,
restates a name, or records history ("changed to…", "now uses…"); that is
for commits. Public items and config fields have `///` docs. Laravel Rust's
examples have almost no prose comments: the names and types carry it.

### Files hold one concern

A file is one resource's routes, one service or one type with its impls,
with `mod.rs` re-exporting what others use. A file past about 1,000 lines
is usually two concerns; split it when changing it, by concern.

## Held by a test

`code_shape_holds` in `bin/una/tests/guardrails.rs`
(`una_testkit::guardrails::code_shape_holds`) reads the source, leaving
out comments and `#[cfg(test)]` modules. It refuses `.map_err(Error::from)`
before `?` anywhere, and lists per file the functions over 100 lines and
the `too_many_arguments` allowances, with counts that must match: a new
one fails, and a file that loses one must lower its count, so both lists
only shrink. Each holds one entry, with its reason: `filtered_people`,
whose one checked query is longer than the limit, and the sync FFI's
`enqueue`, which Swift and Kotlin call with named arguments.
