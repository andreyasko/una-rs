-- A profile's page is named by its type (docs/web-member-profiles.md,
-- "Types of profile"): a person's is /people/{id}, an organization's
-- /organizations/{id}, as UNA has a page of each. The starting site's
-- profile page becomes the people's, and the organizations' starts as a
-- copy of it, blocks and all, which Studio then composes apart.
-- /profiles/{id} still resolves, as the page of the profile's type.

UPDATE pages SET uri = '/people/{id}', updated_at = now()
WHERE id = 9 AND uri = '/profiles/{id}'
    AND NOT EXISTS (SELECT 1 FROM pages WHERE uri = '/people/{id}');

INSERT INTO pages (id, uri, layout, title, title_key, visible_to, submenu, design)
SELECT 79, '/organizations/{id}', layout, title, 'page.organization', visible_to, submenu, design
FROM pages WHERE id = 9 AND uri = '/people/{id}'
    AND NOT EXISTS (SELECT 1 FROM pages WHERE uri = '/organizations/{id}')
ON CONFLICT DO NOTHING;

-- The copies take the ids after the highest a block has, in the order of
-- the originals: on the starting site, 236 to 240.
INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title, title_key,
                         visible_to, platforms, enabled, design, description,
                         description_key, icon, header_icon)
SELECT (SELECT max(id) FROM page_blocks) + row_number() OVER (ORDER BY b.cell, b.position, b.id),
       79, b.cell, b.position, b.kind, b.params, b.title, b.title_key, b.visible_to,
       b.platforms, b.enabled, b.design, b.description, b.description_key, b.icon,
       b.header_icon
FROM page_blocks b
WHERE b.page_id = 9
    AND EXISTS (SELECT 1 FROM pages WHERE id = 79 AND uri = '/organizations/{id}')
    AND NOT EXISTS (SELECT 1 FROM page_blocks WHERE page_id = 79);
