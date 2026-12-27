-- A deleted profile gives up its place at events from now on
-- (`events.forget_attendee`). Those deleted before kept theirs, so an event
-- could stay full of people who are gone. `going_count` follows the rows.
DELETE FROM event_attendees t
USING profiles p JOIN accounts a ON a.id = p.account_id
WHERE p.id = t.profile_id AND p.kind <> 'group'
  AND (p.status = 'deleted' OR a.status = 'deleted');
