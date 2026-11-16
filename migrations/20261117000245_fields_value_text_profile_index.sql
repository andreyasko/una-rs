-- no-transaction
-- A field's short values by what they say, with the profile, for lists of
-- people filtered by a list value or a line of text
-- (`where=country:eq:FR`): up to a few thousand of the values meeting the
-- condition that the viewer may find (by the audience included) are read
-- from here alone, and when that is all of them only their profiles are
-- tested instead of walking everyone. It also answers what
-- `profile_field_values_field_text` did (whether some profile chose a list
-- value), which the next migration drops. Only short values, as there: the
-- queries repeat the condition. Built concurrently, profile_field_values
-- holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profile_field_values_field_text_profile
    ON profile_field_values (field_id, t, profile_id) INCLUDE (audience)
    WHERE octet_length(t) <= 256;
