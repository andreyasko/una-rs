-- A page to add a profile to the account (a person or an organization), which
-- the account menu's profile switcher links to, as UNA's "add profile" items.

INSERT INTO pages (id, uri, layout, title_key, visible_to) VALUES
    (64, '/profiles/new', 'single', 'page.new_profile', '{member}')
ON CONFLICT DO NOTHING;

INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title_key)
SELECT 212, p.id, 'main', 0, 'layout.form', '{"name": "identity.new_profile"}'::jsonb, NULL
FROM pages p
-- Only onto the page added above, not onto a site's own page with that id.
WHERE p.id = 64 AND p.uri = '/profiles/new'
ON CONFLICT DO NOTHING;
