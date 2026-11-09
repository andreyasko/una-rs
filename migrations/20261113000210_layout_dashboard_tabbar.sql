-- The member dashboard and the tab bar, as UNA's: `/dashboard` shows the
-- member's profile with the profile switcher, a count from each module
-- (friends, followers, posts, groups ...), settings and Sign out; the account
-- menu links it first; and the apps' tab bar is a menu of its own (UNA's
-- `sys_tabbar`): Home and Explore, About, Terms and Privacy for guests; Home,
-- Activity, Dashboard and the member's own profile for members.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (73, '/dashboard', 'single', 'page.dashboard', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 223, p.id, 'main', 0, 'identity.dashboard', '{}'::jsonb, NULL
FROM pages p
-- Only onto the page added above, not onto a site's own page with that id.
WHERE p.id = 73 AND p.uri = '/dashboard'
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (208, 'account', -1, 'Dashboard', 'menu.dashboard', 'circle-gauge', '{"type": "route", "path": "/dashboard"}', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO menus (name) VALUES ('tabbar') ON CONFLICT DO NOTHING;

-- `profile`: the member's own profile; clients know where it is.
INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (209, 'tabbar', 0, 'Home', 'menu.home', 'house', '{"type": "route", "path": "/"}', NULL),
    (210, 'tabbar', 1, 'Explore', 'menu.explore', 'compass', '{"type": "route", "path": "/explore"}', '{guest}'),
    (211, 'tabbar', 2, 'Activity', 'menu.activity', 'bell', '{"type": "route", "path": "/notifications"}', '{member}'),
    (212, 'tabbar', 3, 'About', 'menu.about', 'info', '{"type": "route", "path": "/about"}', '{guest}'),
    (213, 'tabbar', 4, 'Terms', 'menu.terms', 'handshake', '{"type": "route", "path": "/terms"}', '{guest}'),
    (214, 'tabbar', 5, 'Privacy', 'menu.privacy', 'shield-check', '{"type": "route", "path": "/privacy"}', '{guest}'),
    (215, 'tabbar', 6, 'Dashboard', 'menu.dashboard', 'circle-gauge', '{"type": "route", "path": "/dashboard"}', '{member}'),
    (216, 'tabbar', 7, 'Profile', 'menu.profile', 'user', '{"type": "action", "action": "profile"}', '{member}')
ON CONFLICT DO NOTHING;
