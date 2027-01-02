-- When staff decided a request, which is deleted some time after it
-- (`invites.prune`). NULL for one that waits, and for one decided before
-- this column, whose own time stands in for it.
ALTER TABLE invite_requests ADD COLUMN handled_at timestamptz;
