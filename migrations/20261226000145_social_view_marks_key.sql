-- The same key with the day first, on the index the migration before built,
-- so the nightly clean-up finds the old marks by it and a counted view still
-- writes one index. The columns are NOT NULL already, so the table isn't
-- read again, and a server of the build before keeps working: its insert's
-- ON CONFLICT names no key.
ALTER TABLE view_marks
    DROP CONSTRAINT view_marks_pkey,
    ADD CONSTRAINT view_marks_pkey PRIMARY KEY USING INDEX view_marks_by_day;
