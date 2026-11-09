-- Account settings, as UNA's: pages for the account's email, password, signed-in
-- sessions and deletion, with the tabs between them (UNA's
-- `sys_account_settings_submenu`) as the pages' submenu.

-- The menu a page shows as tabs above its blocks, where it has one.
ALTER TABLE pages ADD COLUMN submenu text REFERENCES menus (name) ON DELETE SET NULL;

INSERT INTO menus (name) VALUES ('settings') ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (203, 'settings', 0, 'Email', 'menu.settings.email', 'mail', '{"type": "route", "path": "/settings"}', '{member}'),
    (204, 'settings', 1, 'Password', 'menu.settings.password', 'key-round', '{"type": "route", "path": "/settings/password"}', '{member}'),
    (205, 'settings', 2, 'Sessions', 'menu.settings.sessions', 'monitor-smartphone', '{"type": "route", "path": "/settings/sessions"}', '{member}'),
    (206, 'settings', 3, 'Delete', 'menu.settings.delete', 'trash-2', '{"type": "route", "path": "/settings/delete"}', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO pages (id, uri, layout, title_key, visible_to, submenu) VALUES
    (69, '/settings', 'single', 'page.settings', '{member}', 'settings'),
    (70, '/settings/password', 'single', 'page.settings', '{member}', 'settings'),
    (71, '/settings/sessions', 'single', 'page.settings', '{member}', 'settings'),
    (72, '/settings/delete', 'single', 'page.settings', '{member}', 'settings')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', 0, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (219, 69, '/settings', 'layout.form', '{"name": "identity.email"}', 'block.settings_email'),
    (220, 70, '/settings/password', 'layout.form', '{"name": "identity.password"}', 'block.settings_password'),
    (221, 71, '/settings/sessions', 'identity.sessions', '{}', 'block.settings_sessions'),
    (222, 72, '/settings/delete', 'layout.form', '{"name": "identity.delete_account"}', 'block.settings_delete')
) AS b (id, page_id, uri, kind, params, title_key)
-- Only onto the pages added above, not onto a site's own page with that id.
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

-- Settings in the account menu, as UNA's account menu has it.
INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (207, 'account', 18, 'Settings', 'menu.settings', 'settings', '{"type": "route", "path": "/settings"}', '{member}')
ON CONFLICT DO NOTHING;
