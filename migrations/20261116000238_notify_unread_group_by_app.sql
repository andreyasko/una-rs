-- no-transaction
-- Unread notifications coalesce by group only with ones that are shown in
-- the app the same way: a row the app doesn't show never merges into one it
-- shows (which would bump it to the top of the list), and a hidden row
-- never resurfaces with old actors when the app is switched back on.
-- Replaces `notifications_unread_group` (dropped by the next file).
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS notifications_unread_group_by_app ON notifications (recipient_id, group_key, (channels & 1)) WHERE read_at IS NULL;
