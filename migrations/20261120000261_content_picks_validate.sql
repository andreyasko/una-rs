-- Checks the rows of `content` that were there before the previous file's
-- constraints. Validating takes a lock that reads and writes go through
-- (SHARE UPDATE EXCLUSIVE), so the table's one scan holds no one up. No
-- row could hold a pick before, so it finds nothing.
ALTER TABLE content VALIDATE CONSTRAINT content_selected_roles_check;
ALTER TABLE content VALIDATE CONSTRAINT content_selected_roles_pickable_check;
