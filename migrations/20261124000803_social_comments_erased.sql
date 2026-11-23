-- A comment whose words were erased with its author's profile or account
-- (`delete_content`) while replies hang under it: kept as a placeholder
-- with no words, so the thread keeps its shape. A comment with no replies
-- is deleted instead.
ALTER TABLE comments ADD COLUMN erased_at timestamptz;

-- A placeholder's body is empty. The new check is checked for new rows at
-- once and for those already there by the next migration, which reads the
-- table without blocking writes.
ALTER TABLE comments DROP CONSTRAINT comments_body_check;
ALTER TABLE comments ADD CONSTRAINT comments_body_check
    CHECK (char_length(body) <= 10000 AND (char_length(body) >= 1 OR erased_at IS NOT NULL))
    NOT VALID;
