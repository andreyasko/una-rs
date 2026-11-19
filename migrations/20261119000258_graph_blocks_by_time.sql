-- no-transaction
-- A profile's blocks, most recent first, for `GET /me/blocks`: the primary
-- key leads on the blocker but holds no time. Built concurrently, blocks
-- holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS blocks_blocker_time
    ON blocks (blocker_id, created_at DESC, blocked_id DESC);
