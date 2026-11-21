-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS conversations_event ON conversations (event_id) WHERE event_id IS NOT NULL;
