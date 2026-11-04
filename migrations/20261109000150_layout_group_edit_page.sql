-- The page for editing a group. Like the starting site, Studio edits it; a
-- site that already has a page at this path keeps its own.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (42, '/groups/{id}/edit', 'single', 'page.edit_group', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 58, p.id, 'main', 0, 'layout.form', '{"name": "groups.edit"}'::jsonb, NULL
FROM pages p
-- Only onto the page added above, not onto a site's own page with that id.
WHERE p.id = 42 AND p.uri = '/groups/{id}/edit'
ON CONFLICT DO NOTHING;
