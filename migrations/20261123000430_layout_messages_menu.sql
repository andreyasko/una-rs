-- Messages in the frame: the web app's messenger (`/messages`,
-- docs/web-member-messenger.md) after Home in the site menu (`main`, the
-- rail) and in the application menu (the phone bar), for members, with
-- Lucide's `message-circle`. Its count is the unread conversations
-- (`navigation::count_of`). Only a menu still as it was seeded takes it: a
-- site that changed its menu keeps it as it is.

DO $$
BEGIN
    IF (SELECT array_agg(target->>'path' ORDER BY position, id) FROM menu_items WHERE menu = 'main')
        = ARRAY['/', '/people', '/posts', '/groups', '/discussions', '/photos', '/videos', '/files', '/albums', '/events', '/about']
    THEN
        UPDATE menu_items SET position = position + 1 WHERE menu = 'main' AND position >= 1;
        INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
            (250, 'main', 1, 'Messages', 'menu.messages', 'message-circle',
             '{"type": "route", "path": "/messages"}', '{member}')
        ON CONFLICT DO NOTHING;
    END IF;
    IF (SELECT array_agg(target->>'path' ORDER BY position, id) FROM menu_items WHERE menu = 'application')
        = ARRAY['/', '/about']
    THEN
        UPDATE menu_items SET position = position + 1 WHERE menu = 'application' AND position >= 1;
        INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
            (251, 'application', 1, 'Messages', 'menu.messages', 'message-circle',
             '{"type": "route", "path": "/messages"}', '{member}')
        ON CONFLICT DO NOTHING;
    END IF;
END $$;
