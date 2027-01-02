-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS jobs_ready_kind ON jobs (kind, run_at, id) WHERE status = 'queued';
