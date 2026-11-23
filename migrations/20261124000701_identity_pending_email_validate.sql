-- Checks the accounts there before the previous file's check, under a lock
-- reads and writes go through. Every one has neither column.
ALTER TABLE accounts VALIDATE CONSTRAINT accounts_pending_email_check;
