-- no-transaction
-- The people a guest is listed (`GET /people`): active persons whose
-- profile is open to the public, newest first. Without it a guest's page
-- walks every profile that isn't public on its way to the next one that
-- is, a whole site's worth where most members keep their profile to
-- members or friends. Only those rows, in the list's keyset order, so a
-- page reads as many as it shows. Built concurrently, profiles holding
-- rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profiles_public_people
    ON profiles (id DESC)
    WHERE kind = 'person' AND status = 'active' AND visible_to = 'public';
