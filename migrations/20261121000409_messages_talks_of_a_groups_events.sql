-- The talk of an event posted in a group counts nobody in once the group
-- is deleted: the group's deletion closes its events' talks with its own
-- (`messages.delete_talk` removes them a batch at a time), the group's
-- removal waits for them before it takes the events, and an event's
-- attendance changing in the meantime doesn't put anyone back. As
-- `20261121000406_messages_talk_rights.sql` had it otherwise. Replacing
-- the function locks no table.
CREATE OR REPLACE FUNCTION messages_context_member(conversation bigint, profile bigint) RETURNS boolean
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN c.group_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM group_members g JOIN profiles p ON p.id = g.group_id
            WHERE g.group_id = c.group_id AND g.profile_id = profile AND g.status = 'active'
              AND p.status = 'active')
        WHEN c.event_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM content e
            WHERE e.id = c.event_id AND e.state <> 'deleted'
              AND NOT EXISTS (SELECT 1 FROM profiles g
                              WHERE g.id = e.context_id AND g.status = 'deleted')
              AND (e.author_id = profile
                   OR EXISTS (SELECT 1 FROM event_attendees a
                              WHERE a.event_id = e.id AND a.profile_id = profile)))
        ELSE true
    END
    FROM conversations c WHERE c.id = conversation
$$;
