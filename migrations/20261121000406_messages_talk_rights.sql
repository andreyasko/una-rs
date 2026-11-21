-- What a group's or an event's talk lets a profile do, read where it is
-- asked, so a change to the group or the event counts at once, before the
-- messages module's subscribers have brought the talk's members in line.

-- Whether `profile` belongs to the conversation's group or event now: an
-- active member of a group that isn't deleted, or the organizer of an
-- event that isn't deleted or someone who answered it. True for a
-- conversation of neither, whose own members are all it has.
CREATE FUNCTION messages_context_member(conversation bigint, profile bigint) RETURNS boolean
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN c.group_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM group_members g JOIN profiles p ON p.id = g.group_id
            WHERE g.group_id = c.group_id AND g.profile_id = profile AND g.status = 'active'
              AND p.status = 'active')
        WHEN c.event_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM content e
            WHERE e.id = c.event_id AND e.state <> 'deleted'
              AND (e.author_id = profile
                   OR EXISTS (SELECT 1 FROM event_attendees a
                              WHERE a.event_id = e.id AND a.profile_id = profile)))
        ELSE true
    END
    FROM conversations c WHERE c.id = conversation
$$;

-- Whether `profile` may delete others' messages in the conversation: the
-- owner of a group conversation of its own; a group's owner, admins and
-- moderators in its talk; an event's organizer in its talk.
CREATE FUNCTION messages_moderator(conversation bigint, profile bigint) RETURNS boolean
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN c.group_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM group_members g
            WHERE g.group_id = c.group_id AND g.profile_id = profile AND g.status = 'active'
              AND g.role IN ('owner', 'admin', 'moderator'))
        WHEN c.event_id IS NOT NULL THEN EXISTS (
            SELECT 1 FROM content e WHERE e.id = c.event_id AND e.author_id = profile)
        ELSE c.kind = 'group' AND EXISTS (
            SELECT 1 FROM conversation_members o
            WHERE o.conversation_id = c.id AND o.profile_id = profile AND o.role = 'owner'
              AND o.left_at IS NULL)
    END
    FROM conversations c WHERE c.id = conversation
$$;

-- Whether `profile` may write in the conversation, as far as its group
-- says: in a group whose posts are its admins' (`post_policy = 'admins'`),
-- its owner and admins only, as for the group's own posts. True otherwise.
CREATE FUNCTION messages_context_writer(conversation bigint, profile bigint) RETURNS boolean
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT c.group_id IS NULL OR EXISTS (
        SELECT 1 FROM groups gr JOIN group_members g ON g.group_id = gr.id
        WHERE gr.id = c.group_id AND g.profile_id = profile AND g.status = 'active'
          AND (gr.post_policy = 'members' OR g.role IN ('owner', 'admin')))
    FROM conversations c WHERE c.id = conversation
$$;
