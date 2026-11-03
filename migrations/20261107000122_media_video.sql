-- Videos are transcoded in the worker; their length is known afterwards.
ALTER TABLE media ADD COLUMN duration_ms integer CHECK (duration_ms >= 0);
