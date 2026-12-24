-- no-transaction
-- The invitation an account joined by, whose address goes with it.
CREATE INDEX CONCURRENTLY IF NOT EXISTS invites_joined_account
    ON invites (joined_account_id)
    WHERE joined_account_id IS NOT NULL;
