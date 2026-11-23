-- Reports of anything people write that isn't a mark: an item or a comment
-- (`content`), a person or an organization (`profile`), a group, a message,
-- or a kind a module declares reportable (`una_social::reports`). A report
-- names its subject by type and `target_id`, the subject's id in its type's
-- table, which no longer references `content`.
--
-- In place of the foreign key's cascade, each table whose rows may be
-- reported takes their reports with the rows it deletes: `reports_forget`
-- with the types its rows are reported as. A module outside the repository
-- adds the trigger to its own table.
--
-- The type's check is validated in `20261123000416`, without holding the
-- table's lock for the scan.
ALTER TABLE reports ADD COLUMN subject_type text NOT NULL DEFAULT 'content';
ALTER TABLE reports ADD CONSTRAINT reports_subject_type_check
    CHECK (subject_type ~ '^[a-z][a-z0-9_]{0,31}$') NOT VALID;
ALTER TABLE reports DROP CONSTRAINT reports_target_id_fkey;

CREATE FUNCTION reports_forget() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM reports r USING old_rows o
    WHERE r.subject_type = ANY (TG_ARGV) AND r.target_id = o.id;
    RETURN NULL;
END $$;

CREATE TRIGGER reports_forget AFTER DELETE ON content
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION reports_forget('content');
CREATE TRIGGER reports_forget AFTER DELETE ON profiles
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION reports_forget('profile', 'group');
CREATE TRIGGER reports_forget AFTER DELETE ON messages
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION reports_forget('message');
