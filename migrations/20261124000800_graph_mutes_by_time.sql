-- no-transaction
-- A profile's mutes, most recent first, for `GET /me/mutes`: the primary
-- key leads on the muter but holds no time. Built concurrently, mutes
-- holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS mutes_muter_time
    ON mutes (muter_id, created_at DESC, muted_id DESC);
