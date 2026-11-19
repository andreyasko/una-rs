-- no-transaction
-- The items that pick a role, for taking a deleted role out of them
-- (`content_role_deleted`). Only items with picked roles are in it.
CREATE INDEX CONCURRENTLY IF NOT EXISTS content_selected_roles ON content USING gin (selected_roles)
    WHERE selected_roles <> '{}';
