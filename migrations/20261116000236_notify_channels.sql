-- The channels a notification is for, as bits: 1 in the app, 2 email,
-- 4 push. The list and the unread count read only in-app rows; the others
-- are what email and push go out from. In a file of its own so that it
-- locks only `notifications`.
ALTER TABLE notifications ADD COLUMN channels smallint NOT NULL DEFAULT 1;
