-- Pages for the forms clients render from `/forms/{name}`: signing in and
-- up, and writing and editing items. Like the starting site, Studio edits
-- them and nothing in code depends on these rows; a site that already has a
-- page at one of these paths keeps its own.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (11, '/login', 'single', 'page.sign_in', NULL),
    (12, '/register', 'single', 'page.sign_up', NULL),
    (13, '/posts/new', 'single', 'page.new_post', '{member}'),
    (14, '/posts/{id}/edit', 'single', 'page.edit_post', '{member}'),
    (15, '/discussions/new', 'single', 'page.new_discussion', '{member}'),
    (16, '/discussions/{id}/edit', 'single', 'page.edit_discussion', '{member}'),
    (17, '/groups/new', 'single', 'page.new_group', '{member}'),
    (18, '/profiles/{id}/edit', 'single', 'page.edit_profile', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', 0, 'layout.form', b.params::jsonb, NULL
FROM (VALUES
    (20, 11, '/login', '{"name": "identity.login"}'),
    (21, 12, '/register', '{"name": "identity.register"}'),
    (22, 13, '/posts/new', '{"name": "posts.new"}'),
    (23, 14, '/posts/{id}/edit', '{"name": "posts.edit"}'),
    (24, 15, '/discussions/new', '{"name": "discussions.new"}'),
    (25, 16, '/discussions/{id}/edit', '{"name": "discussions.edit"}'),
    (26, 17, '/groups/new', '{"name": "groups.new"}'),
    (27, 18, '/profiles/{id}/edit', '{"name": "identity.profile"}')
) AS b (id, page_id, uri, params)
-- Only onto the pages added above, not onto a site's own page with that id.
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (10, 'account', 4, 'Write a post', 'menu.new_post', 'square-pen', '{"type": "route", "path": "/posts/new"}', '{member}'),
    (11, 'account', 5, 'Start a discussion', 'menu.new_discussion', 'message-square-plus', '{"type": "route", "path": "/discussions/new"}', '{member}'),
    (12, 'account', 6, 'Create a group', 'menu.new_group', 'users-round', '{"type": "route", "path": "/groups/new"}', '{member}')
ON CONFLICT DO NOTHING;

-- Sign out last, after the new entries.
UPDATE menu_items SET position = 10 WHERE id = 7 AND menu = 'account' AND label_key = 'menu.sign_out';
