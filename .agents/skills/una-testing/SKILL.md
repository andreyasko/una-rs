---
name: una-testing
description: Test a una-rs module with una_testkit (TestApp, reply assertions, recorded events, jobs and notifications) and hold it to the guardrails and query budgets. Use when writing or fixing tests, or when a guardrail fails.
---

# Testing a Module

`una` below is `cargo run -p site --` in a site and `cargo run -p una --` in una-rs.

## 1. A Test

Tests run against Postgres (the compose file's, on port 55432) and read `DATABASE_URL` from `.env`. Each `#[sqlx::test]` gets a database of its own. In una-rs, use `#[sqlx::test(migrator = "una_db::MIGRATOR")]`. A module outside it composes its migrations with the platform's:

```rust
static MIGRATOR: LazyLock<Migrator> =
    LazyLock::new(|| una_testkit::migrator(&[Arc::new(NotesModule)]));

#[sqlx::test(migrator = "MIGRATOR")]
async fn guests_do_not_write_notes(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(NotesModule)]).await;
    app.post("/api/v1/notes/items", &Auth::None, json!({ "title": "Hi" }))
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "unauthenticated");
}
```

- `TestApp::new` adds the core modules. `TestApp::with_config` changes the configuration, and `TestApp::with_modules` runs exactly the list it is given, such as `site::modules()`. Each checks the list as a server does at startup, so a module's dependencies, and what it `requires`, come before it.
- `app.member("ana")` is a signed-in member. `grant` gives a role, `grant_studio` a Studio role, `confirm` the recent confirmation admin writes need, and `elevate` opens a sensitive permission.
- Name a test as a sentence about behavior, one behavior each. Assert the ids the API returned, never fixed ones. Get data through the API and `TestApp`'s helpers, not SQL.
- Every new behavior has its denied paths tested: a guest, a non-member or a member without the permission, and the wrong owner. A body taken as `Valid<T>` is checked before the 403 or 404, so send a valid one.

## 2. Assertions

- Answers: `assert_ok()`, `assert_status(..)`, `assert_problem(status, code)`, `assert_page_len(n)`, `next_cursor()` and `json::<T>()`. They print the body when they fail.
- What a request left behind, by type: `app.published::<E>()` for events, `app.queued::<J>()` and `app.dead::<J>()` for jobs, `app.notified(profile, kind)` for notifications, and `app.emails()`.

## 3. Tests Run Like Servers

- The caches are on with production lifetimes, and each request first waits for every committed change to reach them. A write that leaves a cache stale fails its own read-after-write test: fix the trigger, not the test. After changing the database with SQL, call `app.sync()`.
- `app.kernel.run_pending()` runs events and jobs until none are left; use it rather than sleeping. It delivers every job twice and fails if the second run fails, so count side effects (one email, one notification) to catch a duplicate.
- `app.clock` is a manual clock. It moves what reads `state.clock()`, not what SQL reads with `now()`.
- A process stamps ids from a node id nobody else holds; tests get theirs from `TestApp`, so don't build an id source by hand.

## 4. Guardrails

`una_testkit::guardrails` holds the performance and contract rules. A site runs them in `site/tests/guardrails.rs` (`cargo test -p site --test guardrails`), una-rs in `bin/una/tests/guardrails.rs`. Change the feature to pass one; never weaken it.

| It fails for | Do |
|---|---|
| A new list route | Add a `Budget` for it and seed at least 3 items for its page |
| A page of 3 that makes more queries than a page of 1 | Load related rows with one query per kind (`= ANY($1)`), never one per item |
| A GET that answers a bare array | Answer `Page<T>`, or list it as a short list with what bounds it (`SHORT_LISTS` in una-rs) |
| A foreign key without an index | Add an index leading on its column |
| A cacheable card without triggers | See the `una-content-kind` skill |
| A problem `code` the document doesn't list | `Registrar::problem_code`; in una-rs, `una_api::PROBLEM_CODES` |
| An extension read without `Registrar::requires` (`bin/una/tests/wiring.rs`, in una-rs) | Declare it, or read what the module can do without with `try_ext` |
| An `Option` field with `skip_serializing_if` | Send it as `null` |
| A route whose documented security isn't what it asks for | Fix its `security(...)` or its extractor |

- When a list gets cheaper, lower its budget.
- `una routes` prints every route without a database, which helps to find the operation id a budget needs.
- In una-rs, `code_shape_holds` also refuses `.map_err(Error::from)?`, a new function over 100 lines and a new `too_many_arguments`; shortening one means lowering its file's count.
