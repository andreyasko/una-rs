---
name: una-sync-and-events
description: Wire transactional outbox events, idempotent background jobs, realtime frames, and SyncSource streams in una-rs.
---

# Events, Background Jobs, and Client Sync

## 1. Transactional Outbox & Jobs

- Emit domain events with `una_kernel::publish` **inside the same database transaction** as the state change.
- Subscribers run as retried background jobs with at-least-once delivery:
  - Prefix every job kind, event type, and cron entry with `<module>.`.
  - Deduplicate side effects with `Envelope::id`, a unique constraint, or a delivery table.
  - `TestApp::run_pending` runs every job twice and fails on duplicate side effects or errors.
- Use `una_kernel::jobs::in_batches` for bulk deletes/rewrites, and set `Job::HEAVY` for memory- or CPU-intensive work.
- Use `Enqueue::debounce` instead of mutating the `jobs` table directly.

## 2. Realtime & Client Sync

- Never call `pg_notify` directly on realtime channels. Use `una_realtime::publish`, `una_realtime::publish_topic`, `una_realtime::broadcast`, or SQL `una_realtime_send` / `una_notify_items` so messages flow over Valkey when configured.
- Anything clients cache locally carries a `version` field and registers a `SyncSource` plus `Registrar::sync_type` in `Module::register` (including tombstones when a viewer loses access).
- Every notification kind must be declared with `Registrar::notification` (using `NoData` when payload-less) so the OpenAPI `Notification` union stays complete.
- Configuration and schema updates broadcast `una_admin::revisions::CONFIG_CHANGED_EVENT` (`config.changed`) so open clients refresh live.
- Always use `Db::listener_pool()` for `LISTEN` and `Db::direct()` for session advisory locks — never the shared pooled connections.
