-- A search page, as UNA's search results page: the words come from the URL
-- (`/search?q=rust`) into its blocks, found content (under the search box)
-- first, then people. Like the starting site, Studio edits it; a site that
-- already has a page at this path keeps its own.

INSERT INTO pages (id, uri, layout, title_key, visible_to, system) VALUES
    (63, '/search', 'single', 'page.search', NULL, true)
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, p.id, 'main', b.position, b.kind, '{}'::jsonb, b.title_key
FROM (VALUES
    (210, 1, 'search.profiles', 'block.people'),
    (211, 0, 'search.content', 'block.results')
) AS b (id, position, kind, title_key)
CROSS JOIN pages p
-- Only onto the page added above, not onto a site's own page with that id.
WHERE p.id = 63 AND p.uri = '/search'
ON CONFLICT DO NOTHING;
