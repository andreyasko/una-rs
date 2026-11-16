-- The page an email's unsubscribe link opens (`/unsubscribe?token=`): it
-- switches off the emails the link was sent with, then offers the
-- notification settings. Open to everyone: the link must work signed out.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (78, '/unsubscribe', 'single', 'page.unsubscribe', NULL)
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 235, p.id, 'main', 0, 'layout.form', '{"name": "identity.unsubscribe"}', NULL
-- Only onto the page added above, not onto a site's own page with that id.
FROM pages p WHERE p.id = 78 AND p.uri = '/unsubscribe'
ON CONFLICT DO NOTHING;
