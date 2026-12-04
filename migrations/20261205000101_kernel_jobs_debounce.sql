-- When `Enqueue::debounce` is called for a key whose job is currently
-- running, the running row records when the follow-up should run. On
-- completion the worker moves the row back to `queued` at that time instead
-- of deleting it, so runs never overlap and nothing written mid-run is lost.
ALTER TABLE jobs ADD COLUMN debounce_run_at timestamptz;
