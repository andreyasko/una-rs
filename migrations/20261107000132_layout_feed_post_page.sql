-- A page for one feed post, with its comments, like the post page.
INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (24, '/feed-posts/{id}', 'single', 'page.feed_post', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT b.id, b.page_id, 'main', b.position, b.kind, '{}'::jsonb, b.title_key
FROM (VALUES
    (34, 24, '/feed-posts/{id}', 0, 'timeline.feed_post', NULL),
    (35, 24, '/feed-posts/{id}', 1, 'social.comments', 'block.comments')
) AS b (id, page_id, uri, position, kind, title_key)
JOIN pages p ON p.id = b.page_id AND p.uri = b.uri
ON CONFLICT DO NOTHING;
