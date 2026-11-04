-- Pages and menu entries for photos, videos, files and albums. Like the
-- starting site, Studio edits them; a site that already has a page at one
-- of these paths keeps its own.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (25, '/photos', 'single', 'page.photos', NULL),
    (26, '/photos/{id}', 'single', 'page.photo', NULL),
    (27, '/photos/new', 'single', 'page.new_photos', '{member}'),
    (28, '/photos/{id}/edit', 'single', 'page.edit_photo', '{member}'),
    (29, '/videos', 'single', 'page.videos', NULL),
    (30, '/videos/{id}', 'single', 'page.video', NULL),
    (31, '/videos/new', 'single', 'page.new_video', '{member}'),
    (32, '/videos/{id}/edit', 'single', 'page.edit_video', '{member}'),
    (33, '/files', 'single', 'page.files', NULL),
    (34, '/files/{id}', 'single', 'page.file', NULL),
    (35, '/files/new', 'single', 'page.new_file', '{member}'),
    (36, '/files/{id}/edit', 'single', 'page.edit_file', '{member}'),
    (37, '/albums', 'single', 'page.albums', NULL),
    (38, '/albums/{id}', 'single', 'page.album', NULL),
    (39, '/albums/new', 'single', 'page.new_album', '{member}'),
    (40, '/albums/{id}/edit', 'single', 'page.edit_album', '{member}'),
    (41, '/albums/{id}/add', 'single', 'page.add_to_album', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', b.position, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (36, 25, '/photos', 0, 'photos.list', '{}', NULL),
    (37, 26, '/photos/{id}', 0, 'photos.view', '{}', NULL),
    (38, 26, '/photos/{id}', 1, 'social.comments', '{}', 'block.comments'),
    (39, 27, '/photos/new', 0, 'layout.form', '{"name": "photos.new"}', NULL),
    (40, 28, '/photos/{id}/edit', 0, 'layout.form', '{"name": "photos.edit"}', NULL),
    (41, 29, '/videos', 0, 'videos.list', '{}', NULL),
    (42, 30, '/videos/{id}', 0, 'videos.view', '{}', NULL),
    (43, 30, '/videos/{id}', 1, 'social.comments', '{}', 'block.comments'),
    (44, 31, '/videos/new', 0, 'layout.form', '{"name": "videos.new"}', NULL),
    (45, 32, '/videos/{id}/edit', 0, 'layout.form', '{"name": "videos.edit"}', NULL),
    (46, 33, '/files', 0, 'files.list', '{}', NULL),
    (47, 34, '/files/{id}', 0, 'files.view', '{}', NULL),
    (48, 34, '/files/{id}', 1, 'social.comments', '{}', 'block.comments'),
    (49, 35, '/files/new', 0, 'layout.form', '{"name": "files.new"}', NULL),
    (50, 36, '/files/{id}/edit', 0, 'layout.form', '{"name": "files.edit"}', NULL),
    (51, 37, '/albums', 0, 'albums.list', '{}', NULL),
    (52, 38, '/albums/{id}', 0, 'albums.view', '{}', NULL),
    (53, 38, '/albums/{id}', 1, 'albums.items', '{}', NULL),
    (54, 38, '/albums/{id}', 2, 'social.comments', '{}', 'block.comments'),
    (55, 39, '/albums/new', 0, 'layout.form', '{"name": "albums.new"}', NULL),
    (56, 40, '/albums/{id}/edit', 0, 'layout.form', '{"name": "albums.edit"}', NULL),
    (57, 41, '/albums/{id}/add', 0, 'layout.form', '{"name": "albums.add"}', NULL)
) AS b (id, page_id, uri, position, kind, params, title_key)
-- Only onto the pages added above, not onto a site's own page with that id.
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;

INSERT INTO menu_items (id, menu, position, label, label_key, icon, target, visible_to) VALUES
    (14, 'main', 5, 'Photos', 'menu.photos', 'image', '{"type": "route", "path": "/photos"}', NULL),
    (15, 'main', 6, 'Videos', 'menu.videos', 'video', '{"type": "route", "path": "/videos"}', NULL),
    (16, 'main', 7, 'Files', 'menu.files', 'file', '{"type": "route", "path": "/files"}', NULL),
    (17, 'main', 8, 'Albums', 'menu.albums', 'images', '{"type": "route", "path": "/albums"}', NULL),
    (18, 'account', 11, 'Add photos', 'menu.new_photos', 'image-plus', '{"type": "route", "path": "/photos/new"}', '{member}'),
    (19, 'account', 12, 'Add a video', 'menu.new_video', 'video', '{"type": "route", "path": "/videos/new"}', '{member}'),
    (20, 'account', 13, 'Add files', 'menu.new_file', 'file-plus', '{"type": "route", "path": "/files/new"}', '{member}'),
    (21, 'account', 14, 'Create an album', 'menu.new_album', 'images', '{"type": "route", "path": "/albums/new"}', '{member}')
ON CONFLICT DO NOTHING;

-- Sign out last, after the new entries.
UPDATE menu_items SET position = 20 WHERE id = 7 AND menu = 'account' AND label_key = 'menu.sign_out';
