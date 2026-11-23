-- The type's check is validated first, reading `reports` under a lock that
-- lets writes go on. Then the unique (target_id, reporter_id) goes: a
-- reporter's one report of a subject is `reports_subject_reporter`'s (the
-- previous file), which has the type in it, since the same id in two types
-- is two subjects. Dropping it locks the table for a moment.
ALTER TABLE reports VALIDATE CONSTRAINT reports_subject_type_check;
ALTER TABLE reports DROP CONSTRAINT reports_target_id_reporter_id_key;
