-- no-transaction
-- A field's numbers by value, with the profile, for lists of people
-- filtered by a number or a range of them (`where=height:range:150..160`):
-- up to a few thousand of the values meeting the condition that the viewer
-- may find (by the audience included) are read from here alone, and when
-- that is all of them only their profiles are tested instead of walking
-- everyone. Only rows that hold one. Built concurrently,
-- profile_field_values holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profile_field_values_field_n
    ON profile_field_values (field_id, n, profile_id) INCLUDE (audience)
    WHERE n IS NOT NULL;
