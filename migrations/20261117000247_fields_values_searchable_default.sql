-- Search by field (`where` on lists of people and profile search) goes by
-- each field's definition as it is now: whether it is searchable, and the
-- audience its values have by it. `profile_field_values.searchable` said
-- whether a value could be found as things were when it was written, and
-- went stale when an admin changed the field, so nothing reads it any more
-- and writes leave it to this default. A later migration may drop it.
ALTER TABLE profile_field_values ALTER COLUMN searchable SET DEFAULT false;
COMMENT ON COLUMN profile_field_values.searchable IS
    'Unused: search asks the field''s definition. Left to its default; to be dropped.';
