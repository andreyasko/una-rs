-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS friendships_a_newest ON friendships (a_id, created_at DESC, b_id DESC);
