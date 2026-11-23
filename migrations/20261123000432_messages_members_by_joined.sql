-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS conversation_members_joined ON conversation_members (conversation_id, joined_at, profile_id) WHERE left_at IS NULL;
