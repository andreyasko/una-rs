-- no-transaction
-- The last reply in a thread, however deep: what a list of threads shows of
-- each (`GET /threads`).
CREATE INDEX CONCURRENTLY IF NOT EXISTS thread_messages_latest
    ON thread_messages (root_id, posted_at DESC, id DESC) WHERE shown AND parent_id IS NOT NULL;
