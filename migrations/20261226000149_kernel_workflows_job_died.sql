-- Whether a workflow failed because its job died, not by its own doing. Only
-- such a one goes on when one of its dead jobs is retried.
ALTER TABLE workflows ADD COLUMN job_died boolean NOT NULL DEFAULT false;
