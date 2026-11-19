-- Checks the values that were there before the previous file, under a
-- lock reads and writes go through. None can say `selected`.
ALTER TABLE profile_field_values VALIDATE CONSTRAINT profile_field_values_audience_selected_check;
