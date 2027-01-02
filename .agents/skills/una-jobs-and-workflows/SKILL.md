---
name: una-jobs-and-workflows
description: Write una-rs background jobs, cron entries and durable multi-step workflows that survive retries and redelivery. Use when work runs after a request, on a schedule, in batches, or waits for time, an event or an approval.
---

# Jobs, Cron and Workflows

`una` below is `cargo run -p site --` in a site and `cargo run -p una --` in una-rs. Reacting to another module's change starts with an event: see the `una-sync-and-events` skill.

## 1. A Job

`una make job <module> <name>` writes this file and says how to register and queue it.

```rust
#[derive(Serialize, Deserialize)]
pub struct SendReminder { pub note: Id }

impl Job for SendReminder {
    const KIND: &'static str = "notes.send_reminder";

    async fn run(self, state: AppState) -> anyhow::Result<()> { /* ... */ }
}
```

Declare it with `r.job::<SendReminder>()` in `Module::register`, and queue it inside the transaction whose change it acts on:

```rust
Enqueue::new(&SendReminder { note })?
    .run_at(when)
    .send(&mut tx, state.ids())
    .await?;
```

- **Delivery is at least once, so a job is idempotent.** Deduplicate with a unique key, a condition in the `UPDATE`, or a recorded delivery (as `mail_deliveries` does).
- Kinds and cron names start with `<module>.`; registration fails otherwise. A kind is stored in rows that outlive a deploy, so keep the old one registered until its jobs have run, and give new payload fields a `#[serde(default)]`.
- **A run can be stopped at any `await`**, as if its process had ended there: when it lost its lease, or at a shutdown it outlasted. Its open transaction rolls back, what it committed stays, and the job runs again. Keep changes that belong together in one transaction, and don't count on the end of `run` to clean up. Work given to `spawn_blocking` or `tokio::spawn` isn't stopped with it.
- **Long work that doesn't `await` goes to `tokio::task::spawn_blocking`**: hashing, image work, a blocking library. While a handler keeps its thread busy, the job's lease may not be renewed, and once it ends (`worker.lease_secs`, 300 seconds by default) another run takes the job beside it. This holds for a workflow's steps too.
- `unique_key(key)` makes a second enqueue a no-op while one is queued or running. `debounce(key, wait)` runs once the key has been quiet for `wait`, with the latest payload. `Enqueue::send_all` queues many in one statement. Never write to the `jobs` table yourself.
- `MAX_ATTEMPTS` is 10, with exponential backoff; then the job is dead and kept. Return an error only for what a retry could fix.
- `HEAVY = true` for a job that holds a lot of memory or CPU, such as a transcode: a worker runs only a few at once.
- Deleting or rewriting old rows goes through `una_kernel::jobs::in_batches`, never one long statement.
- A job reads from the primary already; don't call `reading_primary`.
- Ids are made with `state.new_id()?`. A process stamps ids only inside the milliseconds it has reserved for its node id; in the rare moment it has none left the call fails with `ids_unavailable`, and `?` lets the job retry. `Enqueue::send` and `publish` wait a moment first. Don't `unwrap` it.

## 2. Cron

`r.cron("notes.prune", "0 30 3 * * *", PruneNotes)`: six fields, seconds first, in UTC. One leader enqueues it, and the job is as idempotent as any other.

## 3. A Workflow

Use one when work has several steps that must not repeat, or waits for hours. Implement `una_kernel::workflow::Workflow`, declare it with `r.workflow::<W>()`, and start it in the caller's transaction with `StartWorkflow::new(&w)?.unique_key(..).send(&mut tx, &state)`, or alone with `workflow::start(&state, &w)`.

- `ctx.step("charge", |state| async move { .. })` runs once and stores its result; a replay answers the stored value. A crash between the work and the record runs it again, so a step's outside call still carries an idempotency key.
- `run` starts from the top on every turn. Anything outside a step (a clock, a random value, a query) can differ between turns: put it in a step. Keep step keys unique, and don't rename one while workflows are in flight.
- `ctx.sleep`, `ctx.wait_until`, `ctx.wait_for_event` and `ctx.wait_for_approval` release the worker. They pause by returning an error, so pass it on with `?` and never catch it.
- `workflow::signal_in` delivers an event, and `workflow::decide_approval_in` an approval, bound to the digest of what was shown.
- An error is retried like a job's. After the last attempt the workflow is `failed`, and its `unique_key` is free for another. Retrying its dead job (Studio, `una jobs retry`) brings it back: finished steps answer what they stored, and the one that failed runs again. `WorkflowError::fail(err)` ends the workflow for good, with no job to retry.
- Two turns of one workflow can overlap, as any job's runs can. The result recorded first for a step stands, and the other turn is given it; both have done the step's work.

## 4. Operating and Testing

- `una jobs --help` lists the commands for queued and dead jobs.
- In a test, `app.queued::<J>()` shows what is waiting, and `app.kernel.run_pending()` runs it, each job twice.
- Metrics a module records are declared with `Registrar::metric` and named `<module>_…`. In una-rs they are listed in `una_kernel::telemetry::METRICS` and `docs/operations.md` instead. No label carries an id or a raw path.
