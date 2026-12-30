-- A comment is a row of `comments` and a shared row of `content` with the
-- same id. Deleting the shared row takes the comment's along, but the
-- comments under a placeholder that goes, and those on an item deleted for
-- good, went by their own keys (`parent_id`, `target_id`), and left their
-- shared rows behind: an id, an author and times that nothing showed and no
-- erasure found, as erasing an author looks through `comments`.
--
-- Now the shared rows follow, whatever deletes the comments. In the order
-- of their ids, as counters are locked, so that neither waits for the other
-- in a circle. The rows that are gone already, when the shared row was what
-- was deleted, aren't found here, so this ends.
CREATE FUNCTION social_comments_deleted() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    ids bigint[];
BEGIN
    ids := ARRAY(
        SELECT c.id FROM content c JOIN old_rows o ON o.id = c.id
        ORDER BY c.id FOR UPDATE OF c);
    IF cardinality(ids) > 0 THEN
        DELETE FROM content WHERE id = ANY (ids);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER comments_content_deleted
    AFTER DELETE ON comments
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION social_comments_deleted();

-- The shared rows left behind before are deleted afterwards, a batch at a
-- time, by the job `social.sweep_comment_rows`: every row of `content` with
-- an id up to `until` and above `after` is still to be looked at. One row,
-- removed once it's done.
CREATE TABLE comment_rows_sweep (
    only_row boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    after    bigint NOT NULL DEFAULT 0,
    until    bigint NOT NULL
);

INSERT INTO comment_rows_sweep (until)
SELECT max(id) FROM content HAVING max(id) IS NOT NULL;
