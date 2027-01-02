-- Whoever joins or leaves a group, or is put out of it, has another list of
-- threads from then on: their own id, as for their marks.
CREATE TRIGGER group_members_items_inserted AFTER INSERT ON group_members
    REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
CREATE TRIGGER group_members_items_updated AFTER UPDATE ON group_members
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
CREATE TRIGGER group_members_items_deleted AFTER DELETE ON group_members
    REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION una_items_changed('profile_id');
