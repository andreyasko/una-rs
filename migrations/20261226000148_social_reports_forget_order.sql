-- The reports of a deleted subject go in the order of their ids. Resolving a
-- report takes the open ones of its subject in that order, and dismissing
-- takes nothing of the subject before them, so a deletion that took them as
-- it found them could hold one and wait for another while the moderator held
-- that and waited for the first.
CREATE OR REPLACE FUNCTION reports_forget() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ids bigint[];
BEGIN
    ids := ARRAY(
        SELECT r.id FROM reports r JOIN old_rows o ON o.id = r.target_id
        WHERE r.subject_type = ANY (TG_ARGV)
        ORDER BY r.id FOR UPDATE OF r);
    IF cardinality(ids) > 0 THEN
        DELETE FROM reports WHERE id = ANY (ids);
    END IF;
    RETURN NULL;
END $$;
