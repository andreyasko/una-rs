-- A profile's information (its fields' values the viewer may see) at the
-- top of its side column, as UNA's profile page has its Info block. The
-- side column's blocks move down one, in two steps, since no two of them
-- may share a position at any moment; their order stays.

UPDATE page_blocks SET position = -(position + 1)
WHERE page_id = 9 AND cell = 'side' AND position >= 0
    AND EXISTS (SELECT 1 FROM pages WHERE id = 9 AND uri = '/profiles/{id}')
    AND NOT EXISTS (SELECT 1 FROM page_blocks WHERE id = 233);
UPDATE page_blocks SET position = -position
WHERE page_id = 9 AND cell = 'side' AND position < 0;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 233, p.id, 'side', 0, 'fields.profile_info', '{}', 'block.profile_info'
-- Only onto the starting site's profile page, not onto a site's own page with that id.
FROM pages p WHERE p.id = 9 AND p.uri = '/profiles/{id}'
ON CONFLICT DO NOTHING;
