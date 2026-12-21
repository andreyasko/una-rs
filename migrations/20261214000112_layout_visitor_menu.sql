-- The visitors' menu, as UNA's `sys_site_visitor`: the menu guests see in
-- the header, which UNA installs with Home and About (and an automatic
-- More, which here is the client's own). The `navigation` settings group
-- names it as the guests' main menu (`guest_menu`); a site that already
-- has a menu of this name keeps it.

INSERT INTO menus (name) VALUES ('visitor') ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'visitor', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (330, 0, 'Home', 'menu.home', 'house', '{"type": "route", "path": "/"}'),
    (331, 1, 'About', 'menu.about', 'info', '{"type": "route", "path": "/about"}')
) AS v (id, position, label, label_key, icon, target)
WHERE NOT EXISTS (SELECT 1 FROM menu_items WHERE menu = 'visitor')
ON CONFLICT DO NOTHING;

-- The one layout for everyone (`layout`) became one per audience and screen
-- size. A site that chose the top bar keeps it on every screen, for members
-- and guests, without the phone bar, as its frame was; guests keep the
-- members' menu they saw. A site that kept the rail takes the new defaults.
UPDATE settings
SET value = (value - 'layout') || jsonb_build_object(
    'member', jsonb_build_object('desktop', 'horizontal', 'tablet', 'horizontal', 'phone', 'horizontal', 'phone_bar', false),
    'guest', jsonb_build_object('desktop', 'horizontal', 'tablet', 'horizontal', 'phone', 'horizontal', 'phone_bar', false),
    'guest_menu', COALESCE(value->>'rail_menu', 'main')
)
WHERE key = 'navigation' AND value->>'layout' = 'top';

UPDATE settings SET value = value - 'layout' WHERE key = 'navigation' AND value ? 'layout';
