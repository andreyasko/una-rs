-- A deleted profile gives up its place at events from now on
-- (`events.forget_attendee`). Those deleted before kept theirs, so an event
-- could stay full of people who are gone. `going_count` follows the rows.
DELETE FROM event_attendees t
USING profiles p JOIN accounts a ON a.id = p.account_id
WHERE p.id = t.profile_id AND p.kind <> 'group'
  AND (p.status = 'deleted' OR a.status = 'deleted');

-- They leave the event's talk with their answer, as an answer taken back has
-- it, or they would keep a place there for good. An organizer stays in theirs.
-- The conversation before its members, the order the server locks them in.
UPDATE conversations c SET updated_at = now()
WHERE c.event_id IS NOT NULL AND EXISTS (
    SELECT 1 FROM conversation_members m
    JOIN profiles p ON p.id = m.profile_id JOIN accounts a ON a.id = p.account_id
    WHERE m.conversation_id = c.id AND m.left_at IS NULL AND p.kind <> 'group'
      AND (p.status = 'deleted' OR a.status = 'deleted')
      AND NOT coalesce(messages_context_member(c.id, m.profile_id), false));
UPDATE conversation_members m SET left_at = now(), left_by_self = false, role = 'member'
FROM conversations c, profiles p JOIN accounts a ON a.id = p.account_id
WHERE c.id = m.conversation_id AND c.event_id IS NOT NULL
  AND p.id = m.profile_id AND m.left_at IS NULL AND p.kind <> 'group'
  AND (p.status = 'deleted' OR a.status = 'deleted')
  AND NOT coalesce(messages_context_member(c.id, m.profile_id), false);
