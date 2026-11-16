-- no-transaction
-- `notifications_unread_group_by_app` took its place as the conflict target
-- of a delivery: the group and whether the row is shown in the app. While
-- the old index stays, an unread row the app shows and one it doesn't
-- can't both exist for a group. Dropped concurrently, so deliveries and
-- reads aren't held up while it goes.
DROP INDEX CONCURRENTLY IF EXISTS notifications_unread_group;
