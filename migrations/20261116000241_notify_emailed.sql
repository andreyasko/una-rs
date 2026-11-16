-- How far each notification has gone out by email: its `actors` when the
-- last email with it was queued, null until then. It is due again when
-- more actors coalesce into it. `actors` only grows, whatever order events
-- arrive in, where `last_event` (an event id) doesn't move for an event
-- delivered late. The email job sets it in the transaction that queues the
-- email (`una_notify::email`). In a file of its own so that it locks only
-- `notifications`; a column without a default rewrites nothing.
ALTER TABLE notifications ADD COLUMN emailed_actors integer;
