-- no-transaction
-- The people a profile hid from its People, most recent first, for `GET
-- /me/dismissed`: the primary key leads on the profile but holds no time.
-- Built concurrently, dismissed_profiles holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS dismissed_profiles_profile_time
    ON dismissed_profiles (profile_id, created_at DESC, dismissed_id DESC);
