-- no-transaction
-- The same for profiles deleted alone, their account going on.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profiles_to_erase
    ON profiles (id)
    WHERE status = 'deleted' AND erased_at IS NULL;
