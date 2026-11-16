-- Servers keep each profile's field values in memory
-- (`fields.profile_values`). Whatever path changes them (a profile edit,
-- the importer, a deleted definition's values, SQL by hand) tells every
-- server which profiles' values to read again. A profile with no values is
-- kept as having none, so new rows count too.
CREATE TRIGGER profile_field_values_inserted AFTER INSERT ON profile_field_values
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('fields.profile_values', 'profile_id');
CREATE TRIGGER profile_field_values_updated AFTER UPDATE ON profile_field_values
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('fields.profile_values', 'profile_id');
CREATE TRIGGER profile_field_values_deleted AFTER DELETE ON profile_field_values
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_rows_changed('fields.profile_values', 'profile_id');
