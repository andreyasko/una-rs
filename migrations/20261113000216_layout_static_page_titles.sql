-- About, Terms and Privacy title their text as UNA's pages title their
-- blocks ("About", "Terms of Service", "Privacy Policy"). A block a site
-- titled itself keeps its title.
UPDATE page_blocks b
SET title_key = t.title_key
FROM (VALUES
    (200, '/about', 'block.about'),
    (201, '/terms', 'block.terms'),
    (202, '/privacy', 'block.privacy')
) AS t (id, uri, title_key)
JOIN pages p ON p.uri = t.uri
WHERE b.id = t.id AND b.page_id = p.id AND b.kind = 'layout.text'
    AND b.title = '' AND b.title_key IS NULL;
