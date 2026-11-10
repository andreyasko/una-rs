-- A profile that is being deleted: gone for everyone at once, while a job
-- removes what belongs to it a batch at a time.
ALTER TYPE profile_status ADD VALUE IF NOT EXISTS 'deleted';
