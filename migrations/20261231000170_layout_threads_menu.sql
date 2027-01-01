-- Threads in the frame: the web app's list of the threads of all of a
-- member's groups (`/threads`, docs/web-member-threads.md) after Messages in
-- the site menu (`main`, the rail) and in the application menu (the phone
-- bar), for members, with Lucide's `spool`. Its count is the unread threads
-- (`navigation::count_of`). Only a menu still as it was seeded takes it: a
-- site that changed its menu keeps it as it is.

DO $$
BEGIN
    IF (SELECT array_agg(target->>'path' ORDER BY position, id) FROM menu_items WHERE menu = 'main')
        = ARRAY['/', '/feed', '/messages', '/people', '/posts', '/groups', '/discussions', '/photos', '/videos', '/files', '/albums', '/events', '/about']
    THEN
        UPDATE menu_items SET position = position + 1 WHERE menu = 'main' AND position >= 3;
        INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
            (462, 'main', 3, 'Threads', 'menu.threads', 'spool',
             '{"type": "route", "path": "/threads"}', '{member}')
        ON CONFLICT DO NOTHING;
    END IF;
    IF (SELECT array_agg(target->>'path' ORDER BY position, id) FROM menu_items WHERE menu = 'application')
        = ARRAY['/', '/feed', '/messages', '/about']
    THEN
        UPDATE menu_items SET position = position + 1 WHERE menu = 'application' AND position >= 3;
        INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
            (463, 'application', 3, 'Threads', 'menu.threads', 'spool',
             '{"type": "route", "path": "/threads"}', '{member}')
        ON CONFLICT DO NOTHING;
    END IF;
END $$;
