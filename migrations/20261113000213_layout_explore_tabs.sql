-- Explore, Updates and Trends, as UNA's (`sys_explore`, `sys_updates`,
-- `sys_trends`, with `sys_homepage_submenu` as their tabs): on Explore the
-- featured people, posts, groups and events in rows, as the showcases UNA's
-- app scripts set up there (`view: row`, a link to the module's home); the
-- public feed on Updates and the popular feed on Trends. People get a page
-- of their own, for their row's link, as UNA's persons home. A site that
-- changed its Explore page keeps it.

INSERT INTO menus (name) VALUES ('explore') ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (217, 'explore', 0, 'Explore', 'menu.explore', 'compass', '{"type": "route", "path": "/explore"}', NULL),
    (218, 'explore', 1, 'Updates', 'menu.updates', 'rss', '{"type": "route", "path": "/updates"}', NULL),
    (219, 'explore', 2, 'Trends', 'menu.trends', 'trending-up', '{"type": "route", "path": "/trends"}', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO pages (id, uri, layout, title_key, visible_to, submenu, design) VALUES
    (74, '/updates', 'single', 'page.updates', NULL, 'explore', '{"padding_hidden_on": ["phone"]}'),
    (75, '/trends', 'single', 'page.trends', NULL, 'explore', '{"padding_hidden_on": ["phone"]}'),
    (76, '/people', 'single', 'page.people', NULL, NULL, '{}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', 0, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (225, 74, '/updates', 'timeline.public', '{"limit": 20}', 'block.public_feed'),
    (226, 75, '/trends', 'timeline.hot', '{"limit": 20}', 'block.hot_feed'),
    (231, 76, '/people', 'identity.people', '{"limit": 24}', NULL)
) AS b (id, page_id, uri, kind, params, title_key)
-- Only onto the pages added above, not onto a site's own page with that id.
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

-- Explore as the starting site made it (the public feed beside groups) becomes UNA's.
UPDATE pages SET layout = 'single', submenu = 'explore'
WHERE id = 2 AND uri = '/explore' AND layout = 'sidebar_right' AND submenu IS NULL
    AND (SELECT array_agg(kind ORDER BY id) FROM page_blocks WHERE page_id = 2) = ARRAY['timeline.public', 'groups.list'];

DELETE FROM page_blocks
WHERE page_id = 2 AND id IN (4, 5)
    AND EXISTS (SELECT 1 FROM pages WHERE id = 2 AND uri = '/explore' AND submenu = 'explore' AND layout = 'single');

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key, design)
SELECT b.id, p.id, 'main', b.position, b.kind, b.params::jsonb, b.title_key,
    jsonb_build_object('view', 'row', 'more_path', b.more_path)
FROM (VALUES
    (227, 0, 'identity.people', '{"featured": true, "limit": 12}', 'block.featured_people', '/people'),
    (228, 1, 'posts.list', '{"sort": "featured", "limit": 12}', 'block.featured_posts', '/posts'),
    (229, 2, 'groups.list', '{"featured": true, "limit": 12}', 'block.featured_groups', '/groups'),
    (230, 3, 'events.list', '{"featured": true, "limit": 12}', 'block.featured_events', '/events')
) AS b (id, position, kind, params, title_key, more_path)
JOIN pages p ON p.id = 2 AND p.uri = '/explore' AND p.submenu = 'explore' AND p.layout = 'single'
WHERE NOT EXISTS (SELECT 1 FROM page_blocks WHERE page_id = 2)
ON CONFLICT DO NOTHING;
