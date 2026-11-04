-- A profile's latest photos and videos beside its timeline. Like the
-- starting site, Studio edits them; `"{id}"` takes the profile from the path.

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, p.id, 'side', b.position, b.kind, b.params::jsonb, b.title_key
FROM (VALUES
    (59, 0, 'photos.list', '{"author": "{id}", "limit": 6}', 'block.photos'),
    (60, 1, 'videos.list', '{"author": "{id}", "limit": 4}', 'block.videos')
) AS b (id, position, kind, params, title_key)
-- Only onto the starting site's profile page, not onto a site's own page with that id.
JOIN pages p ON p.id = 9 AND p.uri = '/profiles/{id}'
ON CONFLICT DO NOTHING;
