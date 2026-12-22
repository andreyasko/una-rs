-- The other modules' tabs as discussions have them (docs/list-navigation.md):
-- a tab's list takes its order from the address, Popular is the month's top,
-- Featured is a filter, and the Updated tabs, a sort alone, leave the menus.
-- Each change is made only where the seeded value is still there.

UPDATE page_blocks b SET url_overrides = true
FROM pages p
WHERE b.page_id = p.id AND b.cell = 'main' AND NOT b.url_overrides
  AND (p.uri, b.kind) IN (
    ('/posts', 'posts.list'), ('/posts/popular', 'posts.list'), ('/posts/featured', 'posts.list'),
    ('/photos', 'photos.list'), ('/photos/popular', 'photos.list'), ('/photos/updated', 'photos.list'),
    ('/videos', 'videos.list'), ('/videos/popular', 'videos.list'), ('/videos/updated', 'videos.list'),
    ('/files', 'files.list'), ('/files/popular', 'files.list'), ('/files/updated', 'files.list'),
    ('/albums', 'albums.list'), ('/albums/popular', 'albums.list'), ('/albums/updated', 'albums.list')
  );

UPDATE page_blocks b SET params = '{"sort": "top", "period": "month"}'::jsonb
FROM pages p
WHERE b.page_id = p.id AND b.cell = 'main' AND b.params = '{"sort": "popular"}'::jsonb
  AND (p.uri, b.kind) IN (
    ('/posts/popular', 'posts.list'), ('/photos/popular', 'photos.list'),
    ('/videos/popular', 'videos.list'), ('/files/popular', 'files.list'),
    ('/albums/popular', 'albums.list')
  );

UPDATE page_blocks b SET params = '{"featured": true}'::jsonb
FROM pages p
WHERE b.page_id = p.id AND p.uri = '/posts/featured' AND b.kind = 'posts.list'
  AND b.params = '{"sort": "featured"}'::jsonb;

UPDATE menu_items SET enabled = false
WHERE enabled AND (menu, target->>'path') IN (
    ('photos', '/photos/updated'), ('videos', '/videos/updated'),
    ('files', '/files/updated'), ('albums', '/albums/updated')
);

-- Posts' categories beside their list, as discussions' are (ids past the
-- 390s that earlier files took).
UPDATE pages SET layout = 'sidebar_left'
WHERE uri IN ('/posts', '/posts/popular', '/posts/featured') AND layout = 'single'
  AND NOT EXISTS (SELECT 1 FROM page_blocks b WHERE b.page_id = pages.id AND b.cell = 'side');

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, p.id, 'side', 0, 'posts.categories', '{}'::jsonb, 'block.categories'
FROM (VALUES (410, '/posts'), (411, '/posts/popular'), (412, '/posts/featured')) AS b (id, uri)
JOIN pages p ON p.uri = b.uri AND p.layout = 'sidebar_left'
WHERE NOT EXISTS (SELECT 1 FROM page_blocks x WHERE x.page_id = p.id AND x.cell = 'side')
ON CONFLICT (id) DO NOTHING;
