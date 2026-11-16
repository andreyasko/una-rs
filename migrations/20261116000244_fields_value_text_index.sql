-- no-transaction
-- A field's values by what they say, for the checks that ask whether some
-- profile chose a list value: removing the value from its list, and
-- pointing a field at another list. Without it each reads all of the
-- field's values. Only short values: a list value is at most 64
-- characters, and a long text or rich text value would be over what a
-- btree entry may hold (about 2.7 kB); the queries repeat the condition.
-- Built concurrently, profile_field_values holding rows.
CREATE INDEX CONCURRENTLY IF NOT EXISTS profile_field_values_field_text
    ON profile_field_values (field_id, t) WHERE octet_length(t) <= 256;
