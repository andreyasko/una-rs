-- The application menu, as UNA's `sys_application`: the menu of the
-- Application page type's sidebar, which the web app's phone bar shows by
-- default (the `navigation` settings group). UNA installs it with Home,
-- About and an automatic More (`more-auto`), which collects what doesn't
-- fit: here Home leads to `/` and About to `/about`, with the icons UNA
-- gives them in Lucide's names, and More is the client's own, which holds
-- what the bar has no room for. A site that already has a menu of this
-- name keeps it.

INSERT INTO menus (name) VALUES ('application') ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to)
SELECT v.id, 'application', v.position, v.label, v.label_key, v.icon, v.target::jsonb, NULL
FROM (VALUES
    (240, 0, 'Home', 'menu.home', 'house', '{"type": "route", "path": "/"}'),
    (241, 1, 'About', 'menu.about', 'info', '{"type": "route", "path": "/about"}')
) AS v (id, position, label, label_key, icon, target)
WHERE NOT EXISTS (SELECT 1 FROM menu_items WHERE menu = 'application')
ON CONFLICT DO NOTHING;
