-- Talks of groups and events, after review.
--
-- `left_by_self`: the member took themself out of the conversation
-- (leaving it, `DELETE /conversations/{id}`), rather than being taken out
-- because they left the group or the event. A talk's subscribers put back
-- only who was taken out; who left themself comes back by opening the talk
-- again, or after leaving the group or the event and joining it again. A
-- column with a constant default changes no row, so `conversation_members`
-- is locked only for a moment.
ALTER TABLE conversation_members ADD COLUMN left_by_self boolean NOT NULL DEFAULT false;

-- Whether `profile` may delete `author`'s message in the conversation, as
-- `messages_moderator` says, and in a group's talk only a message of
-- someone the group's roles put below them: the owner deletes anyone's, an
-- admin a moderator's or a member's, a moderator a member's, as the group
-- lets them ban or demote. One who is no longer an active member of the
-- group counts as a member. An author's own messages aren't asked here.
CREATE FUNCTION messages_may_delete(conversation bigint, profile bigint, author bigint) RETURNS boolean
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN c.group_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM group_members g
            WHERE g.group_id = c.group_id AND g.profile_id = profile AND g.status = 'active'
              AND g.role IN ('owner', 'admin', 'moderator')
              AND NOT EXISTS (SELECT 1 FROM group_members a
                              WHERE a.group_id = c.group_id AND a.profile_id = author
                                AND a.status = 'active' AND a.role <= g.role))
        ELSE messages_moderator(conversation, profile)
    END
    FROM conversations c WHERE c.id = conversation
$$;
