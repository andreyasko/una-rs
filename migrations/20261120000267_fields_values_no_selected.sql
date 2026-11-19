-- A profile field's value has no picks. Added `NOT VALID`, so the table
-- isn't read under the lock; the next file validates.
ALTER TABLE profile_field_values
    ADD CONSTRAINT profile_field_values_audience_selected_check CHECK (audience <> 'selected') NOT VALID;
