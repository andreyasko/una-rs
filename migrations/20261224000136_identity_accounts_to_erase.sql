-- no-transaction
-- Deleted accounts whose erasure hasn't started, for `identity.erase_earlier`:
-- empty once it has been over the ones from before.
CREATE INDEX CONCURRENTLY IF NOT EXISTS accounts_to_erase
    ON accounts (id)
    WHERE status = 'deleted' AND erased_at IS NULL;
