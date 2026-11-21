-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS conversations_group ON conversations (group_id) WHERE group_id IS NOT NULL;
