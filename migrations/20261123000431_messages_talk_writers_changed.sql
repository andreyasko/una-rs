-- Who may write in a group's talk (`messages_context_writer`) follows the
-- group's post policy and its members' roles, and every member's
-- conversation says it (`viewer.can_send`). Connections holding the talk
-- look at it again when either changes, so an open conversation's composer
-- follows a policy or a role changed meanwhile.

CREATE FUNCTION messages_talk_policy_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_items(ARRAY(
        SELECT c.id FROM new_rows n JOIN old_rows o USING (id)
        JOIN conversations c ON c.group_id = n.id
        WHERE n.post_policy IS DISTINCT FROM o.post_policy));
    RETURN NULL;
END $$;

CREATE TRIGGER groups_talk_policy_changed AFTER UPDATE ON groups
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION messages_talk_policy_changed();

CREATE FUNCTION messages_talk_roles_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM una_notify_items(ARRAY(
        SELECT DISTINCT c.id FROM new_rows n JOIN old_rows o USING (group_id, profile_id)
        JOIN conversations c ON c.group_id = n.group_id
        WHERE n.role IS DISTINCT FROM o.role));
    RETURN NULL;
END $$;

CREATE TRIGGER group_members_talk_roles_changed AFTER UPDATE ON group_members
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION messages_talk_roles_changed();
