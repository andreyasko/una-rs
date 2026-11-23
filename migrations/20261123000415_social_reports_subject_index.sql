-- no-transaction
-- One report of a subject by each reporter, whatever its type; it also
-- finds a subject's reports when its row goes (`reports_forget`). It takes
-- the place of the unique (target_id, reporter_id), dropped next.
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS reports_subject_reporter ON reports (subject_type, target_id, reporter_id);
