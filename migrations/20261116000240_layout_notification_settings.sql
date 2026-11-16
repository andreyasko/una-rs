-- Settings → Notifications, as UNA's notification settings: each kind of
-- notification and the channels it goes out on, grouped as UNA groups
-- them, with the profile's own switches. A tab between Sessions and
-- Delete on the account settings pages.

-- Delete moves one along, only where it's still the starting site's item.
UPDATE menu_items SET position = 4
WHERE id = 206 AND menu = 'settings' AND position = 3
    AND NOT EXISTS (SELECT 1 FROM menu_items WHERE id = 234);

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (234, 'settings', 3, 'Notifications', 'menu.settings.notifications', 'bell', '{"type": "route", "path": "/settings/notifications"}', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO pages (id, uri, layout, title_key, visible_to, submenu) VALUES
    (77, '/settings/notifications', 'single', 'page.settings', '{member}', 'settings')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 234, p.id, 'main', 0, 'notify.settings', '{}', 'block.settings_notifications'
-- Only onto the page added above, not onto a site's own page with that id.
FROM pages p WHERE p.id = 77 AND p.uri = '/settings/notifications'
ON CONFLICT DO NOTHING;
