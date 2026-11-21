-- Checks the rows of `content` that were there before the previous file's
-- constraint, under a lock reads and writes go through.
ALTER TABLE content VALIDATE CONSTRAINT content_selected_roles_not_account_check;
