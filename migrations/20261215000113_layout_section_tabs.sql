-- Every built-in module's section gets the navigation Discussions has: a
-- submenu of tabs under the header, each tab a page of its own showing the
-- module's list another way. Only views the lists already take: posts by
-- views and featured, media and albums by views and last edit, events past
-- or to come, people and groups featured. A section a site already gave a
-- submenu keeps it.

INSERT INTO menus (name) VALUES
    ('posts'), ('photos'), ('videos'), ('files'), ('albums'), ('events'), ('people'), ('groups')
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to, emphasis) VALUES
    (340, 'posts', 0, 'All', 'menu.posts.all', NULL, '{"type": "route", "path": "/posts"}', NULL, 'default'),
    (341, 'posts', 1, 'Popular', 'menu.posts.popular', NULL, '{"type": "route", "path": "/posts/popular"}', NULL, 'default'),
    (342, 'posts', 2, 'Featured', 'menu.posts.featured', NULL, '{"type": "route", "path": "/posts/featured"}', NULL, 'default'),
    (343, 'photos', 0, 'All', 'menu.photos.all', NULL, '{"type": "route", "path": "/photos"}', NULL, 'default'),
    (344, 'photos', 1, 'Popular', 'menu.photos.popular', NULL, '{"type": "route", "path": "/photos/popular"}', NULL, 'default'),
    (345, 'photos', 2, 'Updated', 'menu.photos.updated', NULL, '{"type": "route", "path": "/photos/updated"}', NULL, 'default'),
    (346, 'videos', 0, 'All', 'menu.videos.all', NULL, '{"type": "route", "path": "/videos"}', NULL, 'default'),
    (347, 'videos', 1, 'Popular', 'menu.videos.popular', NULL, '{"type": "route", "path": "/videos/popular"}', NULL, 'default'),
    (348, 'videos', 2, 'Updated', 'menu.videos.updated', NULL, '{"type": "route", "path": "/videos/updated"}', NULL, 'default'),
    (349, 'files', 0, 'All', 'menu.files.all', NULL, '{"type": "route", "path": "/files"}', NULL, 'default'),
    (350, 'files', 1, 'Popular', 'menu.files.popular', NULL, '{"type": "route", "path": "/files/popular"}', NULL, 'default'),
    (351, 'files', 2, 'Updated', 'menu.files.updated', NULL, '{"type": "route", "path": "/files/updated"}', NULL, 'default'),
    (352, 'albums', 0, 'All', 'menu.albums.all', NULL, '{"type": "route", "path": "/albums"}', NULL, 'default'),
    (353, 'albums', 1, 'Popular', 'menu.albums.popular', NULL, '{"type": "route", "path": "/albums/popular"}', NULL, 'default'),
    (354, 'albums', 2, 'Updated', 'menu.albums.updated', NULL, '{"type": "route", "path": "/albums/updated"}', NULL, 'default'),
    (355, 'events', 0, 'Upcoming', 'menu.events.upcoming', NULL, '{"type": "route", "path": "/events"}', NULL, 'default'),
    (356, 'events', 1, 'Past', 'menu.events.past', NULL, '{"type": "route", "path": "/events/past"}', NULL, 'default'),
    (357, 'people', 0, 'All', 'menu.people.all', NULL, '{"type": "route", "path": "/people"}', NULL, 'default'),
    (358, 'people', 1, 'Featured', 'menu.people.featured', NULL, '{"type": "route", "path": "/people/featured"}', NULL, 'default'),
    (359, 'groups', 0, 'All', 'menu.groups.all', NULL, '{"type": "route", "path": "/groups"}', NULL, 'default'),
    (360, 'groups', 1, 'Yours', 'menu.groups.mine', NULL, '{"type": "route", "path": "/groups?show=mine"}', '{member}', 'default'),
    (361, 'groups', 2, 'Featured', 'menu.groups.featured', NULL, '{"type": "route", "path": "/groups/featured"}', NULL, 'default')
ON CONFLICT DO NOTHING;

-- The tab pages: each a copy of its section's page (layout, design, who may
-- see it), its list block's parameters changed.
INSERT INTO pages (id, uri, layout, title_key, visible_to, system, design, section)
SELECT v.id, v.uri, p.layout, v.title_key, p.visible_to, p.system, p.design, p.section
FROM (VALUES
    (90, '/posts', '/posts/popular', 'page.posts.popular'),
    (91, '/posts', '/posts/featured', 'page.posts.featured'),
    (92, '/photos', '/photos/popular', 'page.photos.popular'),
    (93, '/photos', '/photos/updated', 'page.photos.updated'),
    (94, '/videos', '/videos/popular', 'page.videos.popular'),
    (95, '/videos', '/videos/updated', 'page.videos.updated'),
    (96, '/files', '/files/popular', 'page.files.popular'),
    (97, '/files', '/files/updated', 'page.files.updated'),
    (98, '/albums', '/albums/popular', 'page.albums.popular'),
    (99, '/albums', '/albums/updated', 'page.albums.updated'),
    (100, '/events', '/events/past', 'page.events.past'),
    (101, '/people', '/people/featured', 'page.people.featured'),
    (102, '/groups', '/groups/featured', 'page.groups.featured')
) AS v (id, base, uri, title_key)
JOIN pages p ON p.uri = v.base
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT v.block_id, v.page_id, b.cell, b.position, b.kind, b.params || v.params::jsonb, b.title_key
FROM (VALUES
    (360, 90, '/posts', 'posts.list', '{"sort": "popular"}'),
    (361, 91, '/posts', 'posts.list', '{"sort": "featured"}'),
    (362, 92, '/photos', 'photos.list', '{"sort": "popular"}'),
    (363, 93, '/photos', 'photos.list', '{"sort": "updated"}'),
    (364, 94, '/videos', 'videos.list', '{"sort": "popular"}'),
    (365, 95, '/videos', 'videos.list', '{"sort": "updated"}'),
    (366, 96, '/files', 'files.list', '{"sort": "popular"}'),
    (367, 97, '/files', 'files.list', '{"sort": "updated"}'),
    (368, 98, '/albums', 'albums.list', '{"sort": "popular"}'),
    (369, 99, '/albums', 'albums.list', '{"sort": "updated"}'),
    (370, 100, '/events', 'events.list', '{"when": "past"}'),
    (371, 101, '/people', 'identity.people', '{"featured": true}'),
    (372, 102, '/groups', 'groups.list', '{"featured": true}')
) AS v (block_id, page_id, base, kind, params)
JOIN pages p ON p.uri = v.base
JOIN page_blocks b ON b.page_id = p.id AND b.kind = v.kind
JOIN pages tab ON tab.id = v.page_id
ON CONFLICT DO NOTHING;

UPDATE page_sections SET submenu = name
WHERE name IN ('posts', 'photos', 'videos', 'files', 'albums', 'events', 'people', 'groups')
    AND submenu IS NULL;

-- Events' header action was worded by the create page's title; it gets an
-- action's words, as the other modules' have.
UPDATE menu_items SET label = 'Create an event', label_key = 'menu.new_event'
WHERE id = 323 AND label_key = 'page.new_event';
