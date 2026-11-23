-- The rows the previous migration found: each has a body, so each passes.
-- Validating takes a lock that lets reads and writes go on.
ALTER TABLE comments VALIDATE CONSTRAINT comments_body_check;
