-- no-transaction
-- A field's dates by value, with the profile, for lists of people filtered
-- by a date, a range of them or an age (`where=birthday:age:30..35`): up
-- to a few thousand of the values meeting the condition that the viewer
-- may find (by the audience included) are read from here alone, and when
-- that is all of them only their profiles are tested instead of walking
-- everyone. Only rows that hold one. Built concurrently,
-- profile_field_values holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profile_field_values_field_d
    ON profile_field_values (field_id, d, profile_id) INCLUDE (audience)
    WHERE d IS NOT NULL;
