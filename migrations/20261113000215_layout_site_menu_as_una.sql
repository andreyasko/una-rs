-- The main menu as UNA's site menu (`sys_site`): each module's home in the
-- order UNA installs them (people, posts, groups, discussions, photos,
-- videos, files, albums, events) and About last. Explore isn't in it: it is
-- a tab of the tab bar, with Updates and Trends (UNA's
-- `sys_homepage_submenu`). A site that changed its menu keeps it.

DO $$
BEGIN
    IF (SELECT array_agg(target->>'path' ORDER BY position, id) FROM menu_items WHERE menu = 'main')
        = ARRAY['/', '/explore', '/posts', '/discussions', '/groups', '/photos', '/videos', '/files', '/albums', '/events']
    THEN
        DELETE FROM menu_items WHERE menu = 'main' AND id = 2 AND target->>'path' = '/explore';
        INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
            (220, 'main', 1, 'People', 'menu.people', 'user', '{"type": "route", "path": "/people"}', NULL),
            (221, 'main', 10, 'About', 'menu.about', 'info', '{"type": "route", "path": "/about"}', NULL)
        ON CONFLICT DO NOTHING;
        UPDATE menu_items SET position = CASE target->>'path'
                WHEN '/' THEN 0 WHEN '/people' THEN 1 WHEN '/posts' THEN 2 WHEN '/groups' THEN 3
                WHEN '/discussions' THEN 4 WHEN '/photos' THEN 5 WHEN '/videos' THEN 6 WHEN '/files' THEN 7
                WHEN '/albums' THEN 8 WHEN '/events' THEN 9 WHEN '/about' THEN 10 END
        WHERE menu = 'main';
    END IF;
END $$;
