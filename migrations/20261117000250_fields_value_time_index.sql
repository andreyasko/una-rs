-- no-transaction
-- A field's dates and times by value, with the profile, for lists of
-- people filtered by a range of them
-- (`where=joined:range:2026-01-01T00:00:00Z..`): up to a few thousand of
-- the values meeting the condition that the viewer may find (by the
-- audience included) are read from here alone, and when that is all of
-- them only their profiles are tested instead of walking everyone. Only
-- rows that hold one. Built concurrently, profile_field_values holding
-- rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profile_field_values_field_ts
    ON profile_field_values (field_id, ts, profile_id) INCLUDE (audience)
    WHERE ts IS NOT NULL;
