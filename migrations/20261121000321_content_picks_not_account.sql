-- `account` is given by standing, as `member` is: every signed-in account
-- holds it, so it can't be picked (`role_not_selectable`). Added `NOT
-- VALID`, as the picks' other checks were, so this file locks `content`
-- only for a moment; the next one validates the rows already there. No
-- row can hold the role yet: it didn't exist.
ALTER TABLE content
    ADD CONSTRAINT content_selected_roles_not_account_check
        CHECK (NOT selected_roles && ARRAY['account']) NOT VALID;
