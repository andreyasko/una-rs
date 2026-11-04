-- A page to chat with an agent. Like the starting site, Studio edits it; a
-- site that already has a page at this path keeps its own.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (43, '/agents/{id}', 'single', 'page.agent', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 61, p.id, 'main', 0, 'agents.chat', '{}'::jsonb, NULL
FROM pages p
-- Only onto the page added above, not onto a site's own page with that id.
WHERE p.id = 43 AND p.uri = '/agents/{id}'
ON CONFLICT DO NOTHING;
