-- no-transaction
-- `profile_field_values_field_text_profile` begins with the same columns
-- and has the same condition, so it answers everything this one did.
-- Dropped concurrently, so profile writes aren't held up while it goes.
DROP INDEX CONCURRENTLY IF EXISTS profile_field_values_field_text;
