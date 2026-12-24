-- The trace an event was published in (a W3C `traceparent`), handed on to
-- its subscribers' jobs so their spans join it. NULL outside a trace.
ALTER TABLE outbox ADD COLUMN trace text;
