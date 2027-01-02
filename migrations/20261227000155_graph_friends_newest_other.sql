-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS friendships_b_newest ON friendships (b_id, created_at DESC, a_id DESC);
