-- The trace a job was queued in (a W3C `traceparent`), which its runs'
-- spans join. NULL outside a trace, and for cron's jobs.
ALTER TABLE jobs ADD COLUMN trace text;
