---
name: una-sync-and-events
description: Wire transactional outbox events, idempotent background jobs, realtime frames, and SyncSource streams in una-rs.
---

# Events, Background Jobs, and Client Sync

## 1. Transactional Outbox & Jobs

- Emit domain events with `una_kernel::publish` **inside the same database transaction** as the state change. `una make event <module> <name>` writes the event's type and says how to publish and subscribe to it.
- Subscribers run as retried background jobs with at-least-once delivery:
  - Prefix every job kind, event type, and cron entry with `<module>.`.
  - Deduplicate side effects with `Envelope::id`, a unique constraint, or a delivery table.
  - In tests `app.kernel.run_pending()` delivers every job twice and fails if the second run fails.
  - They react to a change; they never veto or rewrite it.
- Writing the job itself, cron and workflows: the `una-jobs-and-workflows` skill.

## 2. Realtime & Client Sync

- Never call `pg_notify` directly on realtime channels. Use `una_realtime::publish`, `una_realtime::publish_topic`, `una_realtime::broadcast`, or SQL `una_realtime_send` / `una_notify_items` so messages flow over Valkey when configured.
- Clients learn of changes from the stream: `POST /sync` and the WebSocket's `hello` answer what changed for a viewer (`una docs sync-design`, section 2).
- Anything clients keep, an entity or a list, carries a `version` in every answer that has it, and has a `SyncSource` that answers for it, tombstones included when the viewer loses access. Install the source with `Registrar::install` as timeline and notify do, having declared `r.requires::<una_realtime::SyncSources>()`, and declare its type and the type of its `data` with `Registrar::sync_type`, so the document's `Change` has a member for it.
- A trigger that sends the ids on `una_items` (`una_items_changed`) gets held copies pushed.
- Caches are invalidated by the database, never by hand: `una_kernel::IdCache`, the session cache and documents learn of changes from triggers that `pg_notify`, or from versions read in the same query, so SQL run outside the API is covered too. Fill a cache from the primary.
- Every notification kind is declared with `Registrar::notification` and the type of its `data` (`NoData` when it has none). `una_notify` refuses an undeclared kind or data that doesn't fit, and the document's `Notification` is the union of them, tagged by `kind`.
- Configuration and schema updates broadcast `una_admin::revisions::CONFIG_CHANGED_EVENT` (`config.changed`) so open clients refresh live.
- Always use `Db::listener_pool()` for `LISTEN` and `Db::direct()` for session advisory locks — never the shared pooled connections.
